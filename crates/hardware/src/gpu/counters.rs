//! Interprets the Windows GPU counters. Safe and portable, so its tests run everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;

use slothbar_core::Reading;
use slothbar_core::sample::{GpuEngine, GpuEngineKind};

/// Identifies an adapter in counter names: the high and low part of its LUID.
pub(super) type AdapterKey = (u32, u32);

/// What a counter instance is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Instance {
    /// Missing in counters for a whole adapter.
    pub(super) pid: Option<u32>,
    pub(super) adapter: AdapterKey,
    /// The physical adapter among linked ones, and the engine on it.
    pub(super) node: (u32, u32),
    pub(super) kind: GpuEngineKind,
}

/// Reads names such as `pid_812_luid_0x00000000_0x0000D1A2_phys_0_eng_3_engtype_VideoDecode` and
/// `luid_0x00000000_0x0000D1A2_phys_0`.
pub(super) fn parse(name: &str) -> Option<Instance> {
    let (name, engine_type) = name.split_once("_engtype_").unwrap_or((name, ""));
    let mut parts = name.split('_');
    let mut instance = Instance {
        pid: None,
        adapter: (0, 0),
        node: (0, 0),
        kind: kind(engine_type),
    };
    let mut has_adapter = false;
    let hexadecimal = |text: &str| u32::from_str_radix(text.strip_prefix("0x")?, 16).ok();
    while let Some(label) = parts.next() {
        let value = parts.next()?;
        match label {
            "pid" => instance.pid = Some(value.parse().ok()?),
            "luid" => {
                instance.adapter = (hexadecimal(value)?, hexadecimal(parts.next()?)?);
                has_adapter = true;
            }
            "phys" => instance.node.0 = value.parse().ok()?,
            "eng" => instance.node.1 = value.parse().ok()?,
            _ => return None,
        }
    }
    has_adapter.then_some(instance)
}

/// Drivers name their engines freely, as in "3D", "Compute_0", "High Priority Compute" or
/// "Video Codec 0".
fn kind(engine_type: &str) -> GpuEngineKind {
    let name = engine_type.to_ascii_lowercase().replace([' ', '_'], "");
    if name.contains("decode") {
        GpuEngineKind::VideoDecode
    } else if name.contains("encode") {
        GpuEngineKind::VideoEncode
    } else if name.contains("3d") || name.starts_with("graphics") {
        GpuEngineKind::ThreeD
    } else if name.contains("compute") || name.starts_with("cuda") {
        GpuEngineKind::Compute
    } else if name.starts_with("copy") {
        GpuEngineKind::Copy
    } else {
        GpuEngineKind::Other
    }
}

/// Adds up the use of each engine over the processes that share it.
#[derive(Debug, Default)]
pub(super) struct EngineLoad {
    nodes: HashMap<(AdapterKey, (u32, u32)), (GpuEngineKind, f64)>,
}

impl EngineLoad {
    pub(super) fn add(&mut self, instance: Instance, percent: f64) {
        let node = self
            .nodes
            .entry((instance.adapter, instance.node))
            .or_insert((instance.kind, 0.0));
        node.1 += percent.max(0.0);
    }

    /// One entry per kind of engine. If a device has several engines of a kind, the busiest one
    /// counts. Different engines work at the same time, so adding them up would mean nothing.
    pub(super) fn engines(&self, adapter: AdapterKey) -> Vec<GpuEngine> {
        let mut engines: Vec<(GpuEngineKind, f64)> = Vec::new();
        for (_, (kind, percent)) in self.nodes.iter().filter(|((key, _), _)| *key == adapter) {
            match engines.iter_mut().find(|(known, _)| known == kind) {
                Some((_, busiest)) => *busiest = busiest.max(*percent),
                None => engines.push((*kind, *percent)),
            }
        }
        engines.sort_by_key(|(kind, _)| *kind as u8);
        engines
            .into_iter()
            .map(|(kind, percent)| GpuEngine {
                kind,
                utilization: Reading::Available(percent.min(100.0) as f32),
            })
            .collect()
    }
}

/// The busiest engine.
pub(super) fn busiest(engines: &[GpuEngine]) -> Option<f32> {
    engines
        .iter()
        .filter_map(|engine| engine.utilization.value().copied())
        .reduce(f32::max)
}

/// Video memory of one process on one adapter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Memory {
    pub(super) dedicated: Option<u64>,
    pub(super) shared: Option<u64>,
}

/// Use of adapters by processes.
#[derive(Debug, Default)]
pub(super) struct ProcessLoad {
    engines: HashMap<(u32, AdapterKey, GpuEngineKind), f64>,
    memory: HashMap<(u32, AdapterKey), Memory>,
}

/// One process on one kind of engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ProcessUse {
    pub(super) pid: u32,
    pub(super) adapter: AdapterKey,
    pub(super) kind: GpuEngineKind,
    pub(super) percent: Option<f32>,
    pub(super) memory: Memory,
}

impl ProcessLoad {
    pub(super) fn add_engine(&mut self, instance: Instance, percent: f64) {
        if let Some(pid) = instance.pid {
            let busiest = self
                .engines
                .entry((pid, instance.adapter, instance.kind))
                .or_default();
            *busiest = busiest.max(percent);
        }
    }

    pub(super) fn add_memory(&mut self, instance: Instance, set: impl FnOnce(&mut Memory)) {
        if let Some(pid) = instance.pid {
            set(self.memory.entry((pid, instance.adapter)).or_default());
        }
    }

    /// Engines in use, and one entry for each process that uses none but holds memory. `measured`
    /// says whether engine use is known yet.
    pub(super) fn entries(&self, measured: bool) -> Vec<ProcessUse> {
        let memory = |pid, adapter| {
            self.memory
                .get(&(pid, adapter))
                .copied()
                .unwrap_or_default()
        };
        let mut entries: Vec<_> = self
            .engines
            .iter()
            .filter(|(_, percent)| **percent > 0.0)
            .map(|(&(pid, adapter, kind), percent)| ProcessUse {
                pid,
                adapter,
                kind,
                percent: Some(percent.min(100.0) as f32),
                memory: memory(pid, adapter),
            })
            .collect();
        let active: std::collections::HashSet<_> = entries
            .iter()
            .map(|entry| (entry.pid, entry.adapter))
            .collect();
        entries.extend(
            self.memory
                .iter()
                .filter(|(owner, memory)| {
                    !active.contains(*owner)
                        && memory.dedicated.unwrap_or(0) + memory.shared.unwrap_or(0) > 0
                })
                .map(|(&(pid, adapter), memory)| ProcessUse {
                    pid,
                    adapter,
                    kind: GpuEngineKind::ThreeD,
                    percent: measured.then_some(0.0),
                    memory: *memory,
                }),
        );
        entries.sort_by_key(|entry| (entry.pid, entry.adapter, entry.kind as u8));
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTEL: &str = "luid_0x00000000_0x0000AAAA_phys_0";
    const NVIDIA: &str = "luid_0x00000001_0x0000BBBB_phys_0";

    fn engine(pid: u32, adapter: &str, index: u32, kind: &str) -> Instance {
        parse(&format!("pid_{pid}_{adapter}_eng_{index}_engtype_{kind}")).expect("parses")
    }

    #[test]
    fn reads_counter_names() {
        assert_eq!(
            parse("pid_812_luid_0x00000000_0x0000D1A2_phys_0_eng_3_engtype_VideoDecode"),
            Some(Instance {
                pid: Some(812),
                adapter: (0, 0xD1A2),
                node: (0, 3),
                kind: GpuEngineKind::VideoDecode,
            })
        );
        let adapter = parse(NVIDIA).expect("parses");
        assert_eq!((adapter.pid, adapter.adapter), (None, (1, 0xBBBB)));
        for name in ["", "_Total", "pid_x_luid_0x0_0x1", "pid_5", "luid_1_2"] {
            assert_eq!(parse(name), None, "{name}");
        }
    }

    #[test]
    fn groups_the_engine_names_of_different_drivers() {
        use GpuEngineKind::{Compute, Copy, Other, ThreeD, VideoDecode, VideoEncode};
        for (name, expected) in [
            ("3D", ThreeD),
            ("High Priority 3D", ThreeD),
            ("Graphics_1", ThreeD),
            ("Compute_0", Compute),
            ("Cuda", Compute),
            ("Copy", Copy),
            ("VideoDecode", VideoDecode),
            ("Video Encode 1", VideoEncode),
            // AMD uses one engine for both directions.
            ("Video Codec 0", Other),
            ("", Other),
        ] {
            assert_eq!(kind(name), expected, "{name}");
        }
    }

    #[test]
    fn simultaneous_engines_are_not_added_up() {
        let mut load = EngineLoad::default();
        // Two processes share the 3D engine, and one also decodes video on two engines.
        load.add(engine(1, NVIDIA, 0, "3D"), 30.0);
        load.add(engine(2, NVIDIA, 0, "3D"), 25.0);
        load.add(engine(2, NVIDIA, 1, "VideoDecode"), 40.0);
        load.add(engine(2, NVIDIA, 2, "VideoDecode"), 10.0);
        load.add(engine(1, INTEL, 0, "3D"), 3.0);

        let engines = load.engines((1, 0xBBBB));
        let kinds: Vec<_> = engines.iter().map(|engine| engine.kind).collect();
        assert_eq!(kinds, [GpuEngineKind::ThreeD, GpuEngineKind::VideoDecode]);
        assert_eq!(engines[1].utilization, Reading::Available(40.0));
        assert_eq!(busiest(&engines), Some(55.0));
        assert_eq!(busiest(&load.engines((0, 0xAAAA))), Some(3.0));
        assert_eq!(busiest(&load.engines((9, 9))), None);
    }

    #[test]
    fn rounding_never_shows_more_than_a_full_engine() {
        let mut load = EngineLoad::default();
        load.add(engine(1, NVIDIA, 0, "3D"), 70.0);
        load.add(engine(2, NVIDIA, 0, "3D"), 30.4);
        assert_eq!(busiest(&load.engines((1, 0xBBBB))), Some(100.0));
    }

    #[test]
    fn a_process_that_only_holds_memory_has_one_entry() {
        let mut load = ProcessLoad::default();
        load.add_engine(engine(1, NVIDIA, 0, "3D"), 20.0);
        load.add_engine(engine(1, NVIDIA, 4, "Copy"), 5.0);
        load.add_engine(engine(2, NVIDIA, 0, "3D"), 0.0);
        load.add_engine(engine(3, NVIDIA, 0, "3D"), 0.0);
        for (pid, bytes) in [(1, 100), (2, 50), (3, 0)] {
            let instance = parse(&format!("pid_{pid}_{NVIDIA}")).expect("parses");
            load.add_memory(instance, |memory| memory.dedicated = Some(bytes));
        }
        let entries = load.entries(true);
        let shown: Vec<_> = entries
            .iter()
            .map(|entry| (entry.pid, entry.kind, entry.percent, entry.memory.dedicated))
            .collect();
        assert_eq!(
            shown,
            [
                (1, GpuEngineKind::ThreeD, Some(20.0), Some(100)),
                (1, GpuEngineKind::Copy, Some(5.0), Some(100)),
                (2, GpuEngineKind::ThreeD, Some(0.0), Some(50)),
            ]
        );
        // Before the second sample, use is unknown and not zero.
        assert_eq!(ProcessLoad::default().entries(false), []);
        assert_eq!(load.entries(false)[2].percent, None);
    }
}
