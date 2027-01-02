//! Groups processes into applications.
//!
//! A process joins its parent's application only if both have the same executable name and the
//! parent started first. Anything less certain stays separate, because a shell or a launcher is
//! the parent of many unrelated programs. The start time also keeps a reused process id out of
//! a group it never belonged to.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::reading::{Reading, Unavailable};
use crate::sample::{
    GpuEngineKind, ProcessGpu, ProcessGpuTable, ProcessKey, ProcessNetwork, ProcessNetworkTable,
    ProcessRole, ProcessSample, ProcessTable, TransferRate,
};
use crate::source::SourceId;

/// One application: a process and the descendants that share its executable.
#[derive(Clone, Debug, PartialEq)]
pub struct Application {
    /// The topmost process. It identifies the application for as long as that process runs.
    pub root: ProcessKey,
    /// When that process started, in seconds since the Unix epoch.
    pub started_at: Option<u64>,
    /// The executable's name.
    pub name: Arc<str>,
    /// What the whole application uses.
    pub usage: Usage,
    /// Every process in it. The root comes first, then the others by identity.
    pub members: Vec<Member>,
}

impl Application {
    /// The number of processes below the root.
    #[must_use]
    pub fn child_count(&self) -> usize {
        self.members.len().saturating_sub(1)
    }

    /// Whether `key` is one of its processes.
    #[must_use]
    pub fn contains(&self, key: ProcessKey) -> bool {
        self.members.iter().any(|member| member.key == key)
    }
}

/// One process of an application.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    /// Identity.
    pub key: ProcessKey,
    /// Start time in seconds since the Unix epoch.
    pub started_at: Option<u64>,
    /// Executable name.
    pub name: Arc<str>,
    /// What it does within the application, where known.
    pub role: Reading<ProcessRole>,
    /// What the process uses.
    pub usage: Usage,
}

/// Resources in use by a process or an application.
///
/// In an application, each value is the sum of the processes that reported one. It is missing
/// only if none did.
#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    /// Share of the whole machine's processor time.
    pub cpu: Reading<f32>,
    /// Memory in bytes, for ranking and display: private memory where it is known, and resident
    /// memory otherwise. `private_memory` says which.
    pub memory: u64,
    /// Resident memory in bytes. Pages shared by several processes count once for each, so an
    /// application's sum is an upper bound.
    pub resident_memory: u64,
    /// Memory that no other process shares. Adding it up counts nothing twice.
    pub private_memory: Reading<u64>,
    /// Threads.
    pub threads: Reading<u32>,
    /// Bytes per second read from disk.
    pub disk_read: Reading<f64>,
    /// Bytes per second written to disk.
    pub disk_write: Reading<f64>,
    /// Bytes read from disk since each process started. Processes that have ended are not
    /// included.
    pub disk_read_total: Reading<u64>,
    /// Bytes written to disk since each process started.
    pub disk_write_total: Reading<u64>,
    /// GPU use.
    pub gpu: Reading<GpuUsage>,
    /// Network use.
    pub network: Reading<NetworkUsage>,
}

/// GPU use of a process or an application.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuUsage {
    /// Utilization of the busiest engine. Engines run at the same time, so they are never added
    /// together.
    pub percent: Reading<f32>,
    /// The busiest engine, or `None` if the GPU is not in use.
    pub engine: Option<GpuEngineKind>,
    /// Dedicated video memory in bytes.
    pub dedicated: Reading<u64>,
    /// Shared memory in bytes.
    pub shared: Reading<u64>,
}

/// Network use of a process or an application.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkUsage {
    /// Current rates.
    pub rate: Reading<TransferRate>,
    /// Bytes received since monitoring of each process began.
    pub received: Reading<u64>,
    /// Bytes transmitted since monitoring of each process began.
    pub transmitted: Reading<u64>,
    /// Open connections.
    pub connections: Reading<u32>,
}

impl From<&ProcessNetwork> for NetworkUsage {
    fn from(entry: &ProcessNetwork) -> Self {
        Self {
            rate: entry.rate.clone(),
            received: entry.received.clone(),
            transmitted: entry.transmitted.clone(),
            connections: entry.connections.clone(),
        }
    }
}

/// Groups `processes` and adds up what each group uses.
///
/// `gpu` and `network` are the matching per-process tables, or why there are none. `device`
/// limits GPU use to one device. Without it, the busiest engine of any device counts.
#[must_use]
pub fn group(
    processes: &ProcessTable,
    gpu: &Reading<Arc<ProcessGpuTable>>,
    network: &Reading<Arc<ProcessNetworkTable>>,
    device: Option<&SourceId>,
) -> Vec<Application> {
    let roots = find_roots(&processes.processes);
    let mut gpu_entries: HashMap<ProcessKey, Vec<&ProcessGpu>> = HashMap::new();
    if let Reading::Available(table) = gpu {
        for entry in &table.entries {
            if device.is_none_or(|device| *device == entry.device) {
                gpu_entries.entry(entry.process).or_default().push(entry);
            }
        }
    }
    let network_entries: HashMap<ProcessKey, &ProcessNetwork> = match network {
        Reading::Available(table) => table.entries.iter().map(|e| (e.process, e)).collect(),
        Reading::Unavailable(_) => HashMap::new(),
    };

    let absent = absent_usage(
        network
            .value()
            .map_or(&ProcessNetworkTable::default(), |t| t),
    );

    // A BTreeMap gives the result a stable order.
    let mut groups: BTreeMap<ProcessKey, Vec<&ProcessSample>> = BTreeMap::new();
    for (process, root) in processes.processes.iter().zip(roots) {
        groups.entry(root).or_default().push(process);
    }
    groups
        .into_iter()
        .map(|(root, mut processes)| {
            processes.sort_by_key(|process| (process.key != root, process.key));
            let members: Vec<_> = processes
                .iter()
                .map(|process| Member {
                    key: process.key,
                    started_at: process.started_at,
                    name: Arc::clone(&process.name),
                    role: process.role.clone(),
                    usage: Usage {
                        cpu: process.cpu.clone(),
                        memory: process
                            .private_memory
                            .value()
                            .copied()
                            .unwrap_or(process.memory),
                        resident_memory: process.memory,
                        private_memory: process.private_memory.clone(),
                        threads: process.threads.clone(),
                        disk_read: process.disk_read_rate.clone(),
                        disk_write: process.disk_write_rate.clone(),
                        disk_read_total: process.disk_read_total.clone(),
                        disk_write_total: process.disk_write_total.clone(),
                        gpu: match gpu {
                            Reading::Available(_) => Reading::Available(gpu_usage(
                                gpu_entries.get(&process.key).map_or(&[], Vec::as_slice),
                            )),
                            Reading::Unavailable(reason) => reason.clone().into(),
                        },
                        network: match network {
                            Reading::Available(_) => Reading::Available(
                                network_entries
                                    .get(&process.key)
                                    .map_or_else(|| absent.clone(), |entry| (*entry).into()),
                            ),
                            Reading::Unavailable(reason) => reason.clone().into(),
                        },
                    },
                })
                .collect();
            let entries: Vec<_> = processes
                .iter()
                .filter_map(|process| gpu_entries.get(&process.key))
                .flatten()
                .copied()
                .collect();
            Application {
                root,
                started_at: processes[0].started_at,
                name: Arc::clone(&processes[0].name),
                usage: total(&members, gpu, &entries),
                members,
            }
        })
        .collect()
}

/// The root of each process's group, in the same order as `processes`.
fn find_roots(processes: &[ProcessSample]) -> Vec<ProcessKey> {
    let by_pid: HashMap<u32, &ProcessSample> = processes
        .iter()
        .map(|process| (process.key.pid, process))
        .collect();
    processes
        .iter()
        .map(|process| {
            let mut top = process;
            // Two processes can have the same start stamp, so they could each claim to be
            // the other's parent. The limit ends such a loop.
            for _ in 0..processes.len() {
                let parent = top
                    .parent_pid
                    .and_then(|pid| by_pid.get(&pid))
                    .filter(|parent| {
                        parent.key != top.key
                            && parent.key.start <= top.key.start
                            && parent.name.eq_ignore_ascii_case(&top.name)
                    });
                match parent {
                    Some(parent) => top = parent,
                    None => break,
                }
            }
            top.key
        })
        .collect()
}

/// Adds the available values, or keeps the first reason if there are none.
fn sum<T: Clone, S>(
    readings: impl Iterator<Item = Reading<T>>,
    zero: S,
    add: impl Fn(S, T) -> S,
) -> Reading<S>
where
    S: Clone,
{
    let mut total = None;
    let mut reason = None;
    for reading in readings {
        match reading {
            Reading::Available(value) => {
                total = Some(add(total.unwrap_or_else(|| zero.clone()), value));
            }
            Reading::Unavailable(why) => {
                reason.get_or_insert(why);
            }
        }
    }
    match (total, reason) {
        (Some(total), _) => Reading::Available(total),
        (None, Some(reason)) => reason.into(),
        (None, None) => Reading::Available(zero),
    }
}

fn total(
    members: &[Member],
    gpu: &Reading<Arc<ProcessGpuTable>>,
    gpu_entries: &[&ProcessGpu],
) -> Usage {
    let usage = || members.iter().map(|member| &member.usage);
    Usage {
        cpu: sum(usage().map(|u| u.cpu.clone()), 0.0, |a, b: f32| a + b)
            .map(|percent| percent.min(100.0)),
        memory: usage().fold(0, |total, u| total.saturating_add(u.memory)),
        resident_memory: usage().fold(0, |total, u| total.saturating_add(u.resident_memory)),
        private_memory: sum(
            usage().map(|u| u.private_memory.clone()),
            0,
            u64::saturating_add,
        ),
        threads: sum(usage().map(|u| u.threads.clone()), 0, u32::saturating_add),
        disk_read: sum(usage().map(|u| u.disk_read.clone()), 0.0, |a, b: f64| a + b),
        disk_write: sum(usage().map(|u| u.disk_write.clone()), 0.0, |a, b: f64| {
            a + b
        }),
        disk_read_total: sum(
            usage().map(|u| u.disk_read_total.clone()),
            0,
            u64::saturating_add,
        ),
        disk_write_total: sum(
            usage().map(|u| u.disk_write_total.clone()),
            0,
            u64::saturating_add,
        ),
        gpu: match gpu {
            Reading::Available(_) => Reading::Available(gpu_usage(gpu_entries)),
            Reading::Unavailable(reason) => reason.clone().into(),
        },
        network: network_total(members),
    }
}

/// Adds up each network value on its own. A provider can count connections without being allowed
/// to measure bytes, and those bytes must stay missing.
fn network_total(members: &[Member]) -> Reading<NetworkUsage> {
    let mut known = Vec::with_capacity(members.len());
    for member in members {
        match &member.usage.network {
            Reading::Available(usage) => known.push(usage),
            Reading::Unavailable(reason) => return reason.clone().into(),
        }
    }
    let known = || known.iter();
    Reading::Available(NetworkUsage {
        rate: sum(
            known().map(|usage| usage.rate.clone()),
            TransferRate::default(),
            |a, b: TransferRate| TransferRate {
                received: a.received + b.received,
                transmitted: a.transmitted + b.transmitted,
            },
        ),
        received: sum(
            known().map(|usage| usage.received.clone()),
            0,
            u64::saturating_add,
        ),
        transmitted: sum(
            known().map(|usage| usage.transmitted.clone()),
            0,
            u64::saturating_add,
        ),
        connections: sum(
            known().map(|usage| usage.connections.clone()),
            0,
            u32::saturating_add,
        ),
    })
}

/// Combines entries of one or more processes. Shares of the same engine add up, and different
/// engines do not.
fn gpu_usage(entries: &[&ProcessGpu]) -> GpuUsage {
    let mut engines: Vec<(&SourceId, GpuEngineKind, f32)> = Vec::new();
    let mut missing = None;
    // Every entry of a process repeats its memory on that device, so take it once.
    let mut memory: HashMap<(ProcessKey, &SourceId), [Reading<u64>; 2]> = HashMap::new();
    for entry in entries {
        match &entry.utilization {
            Reading::Available(percent) => {
                match engines
                    .iter_mut()
                    .find(|(device, kind, _)| **device == entry.device && *kind == entry.engine)
                {
                    Some((.., sum)) => *sum += percent,
                    None => engines.push((&entry.device, entry.engine, *percent)),
                }
            }
            Reading::Unavailable(reason) => {
                missing.get_or_insert(reason);
            }
        }
        memory
            .entry((entry.process, &entry.device))
            .and_modify(|known| {
                for (known, new) in known
                    .iter_mut()
                    .zip([&entry.dedicated_memory, &entry.shared_memory])
                {
                    if new.value() > known.value() {
                        *known = new.clone();
                    }
                }
            })
            .or_insert_with(|| [entry.dedicated_memory.clone(), entry.shared_memory.clone()]);
    }
    let busiest = engines
        .into_iter()
        .map(|(_, kind, percent)| (kind, percent.min(100.0)))
        .max_by(|a, b| a.1.total_cmp(&b.1));
    let memory_total = |index: usize| {
        sum(
            memory.values().map(|pair| pair[index].clone()),
            0,
            u64::saturating_add,
        )
    };
    GpuUsage {
        percent: match (busiest, missing) {
            (Some((_, percent)), _) => Reading::Available(percent),
            (None, Some(reason)) => reason.clone().into(),
            (None, None) => Reading::Available(0.0),
        },
        engine: busiest
            .filter(|(_, percent)| *percent > 0.0)
            .map(|(kind, _)| kind),
        dedicated: memory_total(0),
        shared: memory_total(1),
    }
}

/// What to report for a process that is not in `table`.
///
/// It used no network, so each value is zero, but only if the provider measures that value at
/// all. Otherwise the value is missing for the same reason as everywhere else.
fn absent_usage(table: &ProcessNetworkTable) -> NetworkUsage {
    fn absent<'a, T: 'a>(
        mut readings: impl Iterator<Item = &'a Reading<T>> + Clone,
        fallback: Option<&Unavailable>,
        zero: T,
    ) -> Reading<T> {
        if readings.clone().any(|reading| reading.value().is_some()) {
            return Reading::Available(zero);
        }
        match readings.find_map(Reading::reason).or(fallback) {
            Some(reason) => reason.clone().into(),
            None => Reading::Available(zero),
        }
    }
    let entries = table.entries.iter();
    // With no entries, the unattributed rate still tells whether bytes are measured.
    let bytes = table.unattributed.reason();
    NetworkUsage {
        rate: absent(
            entries.clone().map(|entry| &entry.rate),
            bytes,
            TransferRate::default(),
        ),
        received: absent(entries.clone().map(|entry| &entry.received), bytes, 0),
        transmitted: absent(entries.clone().map(|entry| &entry.transmitted), bytes, 0),
        connections: absent(entries.map(|entry| &entry.connections), None, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading::UnavailableKind;

    fn process(pid: u32, start: u64, parent: u32, name: &str, cpu: f32) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, start },
            parent_pid: Some(parent),
            name: name.into(),
            cpu: Reading::Available(cpu),
            memory: 100,
            threads: Reading::Available(4),
            disk_read_rate: Reading::unsupported(),
            disk_write_rate: Reading::unsupported(),
            ..ProcessSample::default()
        }
    }

    fn grouped(processes: Vec<ProcessSample>) -> Vec<Application> {
        group(
            &ProcessTable { processes },
            &Reading::unsupported(),
            &Reading::unsupported(),
            None,
        )
    }

    #[test]
    fn disk_totals_add_up_over_the_processes_that_have_them() {
        let with_totals = |pid, parent, read, written| ProcessSample {
            disk_read_total: read,
            disk_write_total: written,
            ..process(pid, u64::from(pid), parent, "a", 0.0)
        };
        let groups = grouped(vec![
            with_totals(1, 0, Reading::Available(5), Reading::unsupported()),
            with_totals(2, 1, Reading::Available(7), Reading::unsupported()),
            with_totals(3, 1, Reading::unsupported(), Reading::unsupported()),
        ]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].usage.disk_read_total, Reading::Available(12));
        assert!(groups[0].usage.disk_write_total.reason().is_some());
    }

    #[test]
    fn descendants_with_the_same_executable_form_one_application() {
        let apps = grouped(vec![
            process(10, 100, 1, "chrome.exe", 1.0),
            process(11, 101, 10, "chrome.exe", 2.0),
            process(12, 102, 11, "Chrome.exe", 3.0),
            process(13, 103, 10, "helper.exe", 9.0),
        ]);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].usage.cpu, Reading::Available(6.0));
        assert_eq!(apps[0].usage.memory, 300);
        assert_eq!(apps[0].child_count(), 2);
        assert_eq!(apps[0].members[0].key, apps[0].root);
        assert_eq!(&*apps[1].name, "helper.exe");
    }

    #[test]
    fn a_reused_process_id_is_not_a_parent() {
        // Process 11's parent exited, and process id 10 now belongs to a newer process.
        let apps = grouped(vec![
            process(10, 500, 1, "worker", 1.0),
            process(11, 101, 10, "worker", 2.0),
        ]);
        assert_eq!(apps.len(), 2);
    }

    #[test]
    fn a_loop_of_parents_ends() {
        let apps = grouped(vec![
            process(10, 100, 11, "a", 1.0),
            process(11, 100, 10, "a", 1.0),
        ]);
        assert_eq!(apps.iter().map(|app| app.members.len()).sum::<usize>(), 2);
    }

    #[test]
    fn a_sum_skips_missing_values_and_keeps_the_reason_when_all_are_missing() {
        let mut starting = process(11, 101, 10, "a", 0.0);
        starting.cpu = Reading::pending();
        let apps = grouped(vec![process(10, 100, 1, "a", 5.0), starting]);
        assert_eq!(apps[0].usage.cpu, Reading::Available(5.0));
        assert_eq!(
            apps[0].usage.disk_read.reason().map(|reason| reason.kind),
            Some(UnavailableKind::Unsupported)
        );
    }

    #[test]
    fn shared_pages_are_left_out_where_private_memory_is_known() {
        let mut child = process(11, 101, 10, "a", 0.0);
        child.private_memory = Reading::Available(30);
        let usage = grouped(vec![process(10, 100, 1, "a", 0.0), child])
            .remove(0)
            .usage;
        assert_eq!((usage.memory, usage.resident_memory), (130, 200));
    }

    fn gpu_entry(pid: u32, device: &str, engine: GpuEngineKind, percent: f32) -> ProcessGpu {
        ProcessGpu {
            process: ProcessKey { pid, start: 100 },
            device: SourceId::new(device),
            engine,
            utilization: Reading::Available(percent),
            dedicated_memory: Reading::Available(50),
            shared_memory: Reading::unsupported(),
        }
    }

    #[test]
    fn gpu_engines_are_never_added_together_and_memory_counts_once() {
        let table = ProcessGpuTable {
            entries: vec![
                gpu_entry(10, "a", GpuEngineKind::ThreeD, 30.0),
                gpu_entry(10, "a", GpuEngineKind::VideoDecode, 40.0),
                gpu_entry(11, "a", GpuEngineKind::ThreeD, 25.0),
                gpu_entry(11, "b", GpuEngineKind::Copy, 90.0),
            ],
        };
        let processes = ProcessTable {
            processes: vec![
                process(10, 100, 1, "game", 0.0),
                process(11, 100, 10, "game", 0.0),
            ],
        };
        let usage = |device: Option<&SourceId>| {
            let gpu = Reading::Available(Arc::new(table.clone()));
            let apps = group(&processes, &gpu, &Reading::unsupported(), device);
            apps[0]
                .usage
                .gpu
                .value()
                .cloned()
                .expect("has a GPU reading")
        };
        let first = usage(Some(&SourceId::new("a")));
        assert_eq!(first.percent, Reading::Available(55.0));
        assert_eq!(first.engine, Some(GpuEngineKind::ThreeD));
        assert_eq!(first.dedicated, Reading::Available(100));
        assert!(first.shared.value().is_none());
        assert_eq!(usage(None).percent, Reading::Available(90.0));
    }

    #[test]
    fn a_refused_network_provider_never_becomes_zero() {
        let refused = Reading::Unavailable(Unavailable::new(UnavailableKind::PermissionDenied));
        let apps = group(
            &ProcessTable {
                processes: vec![process(10, 100, 1, "a", 0.0)],
            },
            &Reading::unsupported(),
            &refused,
            None,
        );
        assert_eq!(
            apps[0].usage.network.reason().map(|reason| reason.kind),
            Some(UnavailableKind::PermissionDenied)
        );
    }

    #[test]
    fn connections_without_measured_bytes_never_show_zero_speed() {
        let denied = || Unavailable::new(UnavailableKind::PermissionDenied);
        let table = |entries| {
            Reading::Available(Arc::new(ProcessNetworkTable {
                entries,
                unattributed: denied().into(),
                ..ProcessNetworkTable::default()
            }))
        };
        let entry = ProcessNetwork {
            process: ProcessKey {
                pid: 10,
                start: 100,
            },
            rate: denied().into(),
            received: denied().into(),
            transmitted: denied().into(),
            connections: Reading::Available(3),
        };
        // Process 11 belongs to the same application and has no connections.
        let processes = ProcessTable {
            processes: vec![
                process(10, 100, 1, "a", 0.0),
                process(11, 101, 10, "a", 0.0),
            ],
        };
        for (entries, connections) in [(vec![entry], 3), (Vec::new(), 0)] {
            let apps = group(&processes, &Reading::unsupported(), &table(entries), None);
            let members = apps[0].members.iter().map(|member| &member.usage);
            for usage in members.chain([&apps[0].usage]) {
                let network = usage.network.value().expect("has a reading");
                assert_eq!(
                    network.rate.reason().map(|reason| reason.kind),
                    Some(UnavailableKind::PermissionDenied)
                );
                assert!(network.received.value().is_none());
            }
            let total = apps[0].usage.network.value().expect("has a reading");
            assert_eq!(total.connections, Reading::Available(connections));
        }
    }

    #[test]
    fn a_process_without_traffic_is_zero_when_bytes_are_measured() {
        let network = ProcessNetworkTable {
            unattributed: Reading::Available(TransferRate::default()),
            ..ProcessNetworkTable::default()
        };
        let apps = group(
            &ProcessTable {
                processes: vec![process(10, 100, 1, "a", 0.0)],
            },
            &Reading::unsupported(),
            &Reading::Available(Arc::new(network)),
            None,
        );
        let usage = apps[0].usage.network.value().expect("has a reading");
        assert_eq!(usage.rate, Reading::Available(TransferRate::default()));
    }
}
