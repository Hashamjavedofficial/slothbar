//! Invented measurements for the example and the tests. No value comes from a real computer.

use std::sync::Arc;
use std::time::Duration;

use slothbar_core::counter::CounterStep;
use slothbar_core::disk::{DiskAttribute, DiskHealth, DiskHealthSample, DiskInterface, DiskKind};
use slothbar_core::reading::{Reading, Unavailable, UnavailableKind};
use slothbar_core::sample::{
    AdapterAddress, AdapterDetails, AdapterDetailsSample, CoreKind, CpuSample, DiskActivity,
    DiskActivitySample, GpuClass, GpuDevice, GpuEngine, GpuEngineKind, GpuSample, InterfaceKind,
    InterfaceSample, LogicalCpu, MemoryPressure, MemorySample, NetworkSample, ProcessGpu,
    ProcessGpuTable, ProcessKey, ProcessNetwork, ProcessNetworkTable, ProcessRole, ProcessSample,
    ProcessTable, PublicAddressSample, ResolvedSelection, StorageCapacitySample, TransferRate,
    Volume,
};
use slothbar_core::snapshot::Slot;
use slothbar_core::{Snapshot, SourceId, Timestamp};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
/// 27 December 2026, 14:33 UTC.
const START_MILLIS: i64 = 1_798_381_980_000;
/// How long the sample computer had been running at [`START_MILLIS`].
const UPTIME: Duration = Duration::from_secs(20_000);

/// The moment `after` the sample starts.
pub fn at(after: Duration) -> Timestamp {
    Timestamp {
        unix_millis: START_MILLIS + after.as_millis() as i64,
        monotonic: UPTIME + after,
    }
}

/// The identity of a sample process that started `minutes` before the sample.
pub fn key(pid: u32, minutes: u64) -> ProcessKey {
    ProcessKey {
        pid,
        start: (START_MILLIS / 1000) as u64 - minutes * 60,
    }
}

/// A value that wanders around `middle`, the same on every run.
pub fn wave(seconds: f64, middle: f64, spread: f64, phase: f64) -> f64 {
    let slow = (seconds / 37.0 + phase).sin();
    let quick = (seconds / 5.3 + phase * 2.0).sin() * (seconds / 2.1 + phase).cos();
    // One clear spike to click on, about two minutes before the end of the sample.
    let spike = (-((seconds + 125.0) / 14.0).powi(2)).exp() * 2.5;
    (middle + spread * (0.6 * slow + 0.4 * quick + spike)).max(0.0)
}

fn good<T>(at: Timestamp, value: T) -> Slot<T> {
    let value = Arc::new(value);
    Slot {
        reading: Reading::Available(Arc::clone(&value)),
        attempted_at: Some(at),
        last_good: Some((at, value)),
    }
}

/// The first GPU's identity.
pub fn gpu_id() -> SourceId {
    SourceId::new("gpu-0")
}

/// What a sample process uses on average.
#[derive(Clone, Copy)]
struct Load {
    /// Share of the CPU.
    cpu: f64,
    memory_mib: u64,
    /// Share of the GPU.
    gpu: f64,
    /// Bytes per second.
    download: f64,
    upload: f64,
}

const fn load(cpu: f64, memory_mib: u64, gpu: f64, download: f64, upload: f64) -> Load {
    Load {
        cpu,
        memory_mib,
        gpu,
        download,
        upload,
    }
}

/// Name, process id, and minutes since it started.
const PROGRAMS: [(&str, u32, u64, Load); 12] = [
    (
        "Code.exe",
        11_204,
        190,
        load(2.4, 620, 0.8, 24_000.0, 9_000.0),
    ),
    ("chrome.exe", 8_832, 221, load(1.1, 480, 0.0, 0.0, 0.0)),
    ("explorer.exe", 5_120, 300, load(1.9, 212, 0.4, 0.0, 0.0)),
    (
        "Video Editor.exe",
        7_420,
        48,
        load(5.6, 1_740, 12.3, 0.0, 0.0),
    ),
    (
        "Antimalware Service.exe",
        3_984,
        300,
        load(1.6, 188, 0.0, 0.0, 0.0),
    ),
    (
        "Music.exe",
        9_410,
        95,
        load(0.6, 240, 0.2, 180_000.0, 6_000.0),
    ),
    (
        "Cloud Sync.exe",
        6_020,
        299,
        load(0.9, 164, 0.0, 212_000.0, 840_000.0),
    ),
    (
        "Mail.exe",
        10_100,
        150,
        load(0.2, 310, 0.0, 4_000.0, 1_000.0),
    ),
    ("Notes.exe", 12_330, 12, load(0.1, 96, 0.0, 0.0, 0.0)),
    ("Calculator.exe", 12_990, 4, load(0.0, 41, 0.0, 0.0, 0.0)),
    ("System", 4, 333, load(0.7, 3, 0.0, 900.0, 400.0)),
    (
        "Window Manager.exe",
        1_420,
        333,
        load(1.2, 130, 6.1, 0.0, 0.0),
    ),
];

/// Processes below the browser and the editor: parent, role and process id.
const CHILDREN: [(u32, ProcessRole, u32, Load); 9] = [
    (
        8_832,
        ProcessRole::Renderer,
        9_120,
        load(3.1, 612, 0.0, 0.0, 0.0),
    ),
    (
        8_832,
        ProcessRole::Renderer,
        9_188,
        load(0.4, 340, 0.0, 0.0, 0.0),
    ),
    (
        8_832,
        ProcessRole::Renderer,
        9_244,
        load(0.0, 128, 0.0, 0.0, 0.0),
    ),
    (
        8_832,
        ProcessRole::Gpu,
        8_990,
        load(1.9, 488, 6.4, 0.0, 0.0),
    ),
    (
        8_832,
        ProcessRole::Utility,
        9_004,
        load(1.0, 96, 0.0, 3_575_000.0, 137_000.0),
    ),
    (
        11_204,
        ProcessRole::Extension,
        11_880,
        load(4.1, 820, 0.0, 12_000.0, 2_000.0),
    ),
    (
        11_204,
        ProcessRole::LanguageServer,
        12_416,
        load(2.6, 610, 0.0, 0.0, 0.0),
    ),
    (
        11_204,
        ProcessRole::Gpu,
        11_310,
        load(0.5, 210, 1.1, 0.0, 0.0),
    ),
    (
        11_204,
        ProcessRole::CrashHandler,
        11_212,
        load(0.0, 12, 0.0, 0.0, 0.0),
    ),
];

/// Everything a computer with a full set of sensors would report at `now`.
pub fn snapshot(now: Timestamp) -> Snapshot {
    let seconds = now.monotonic.as_secs_f64() - UPTIME.as_secs_f64();
    let mut snapshot = Snapshot {
        sequence: (seconds * 10.0) as u64,
        ..Snapshot::default()
    };
    snapshot.slots.cpu = good(now, cpu(seconds));
    snapshot.slots.memory = good(now, memory());
    snapshot.slots.gpu = good(now, gpu(seconds));
    snapshot.slots.network = good(now, network(seconds));
    snapshot.slots.adapter_details = good(now, adapters());
    snapshot.slots.public_address = good(
        now,
        PublicAddressSample {
            v4: Reading::Available([203, 0, 113, 7].into()),
            v6: Reading::unsupported(),
            checked_at: Some(now.unix_millis),
            change: None,
        },
    );
    snapshot.slots.disk_activity = good(now, disks(seconds));
    snapshot.slots.disk_health = good(now, disk_health());
    snapshot.slots.storage_capacity = good(now, volumes());
    let (processes, gpu, network) = processes(seconds);
    snapshot.slots.processes = good(now, processes);
    snapshot.slots.process_gpu = good(now, gpu);
    snapshot.slots.process_network = good(now, network);
    snapshot
}

fn disks(seconds: f64) -> DiskActivitySample {
    let disk = |name: &str, read: f64, written: f64, busy: f64| DiskActivity {
        id: SourceId::new(name),
        name: name.to_owned(),
        read_rate: Reading::Available(wave(seconds, read, read / 2.0, 0.0)),
        write_rate: Reading::Available(wave(seconds, written, written / 2.0, 1.0)),
        read_ops: Reading::Available(120.0),
        write_ops: Reading::Available(80.0),
        busy_percent: Reading::Available(wave(seconds, busy, busy / 2.0, 0.0) as f32),
    };
    DiskActivitySample {
        devices: vec![
            disk("Example SSD 1 TB", 12_400_000.0, 5_200_000.0, 14.0),
            disk("Example HDD 2 TB", 0.0, 310_000.0, 3.0),
        ],
    }
}

fn disk_health() -> DiskHealthSample {
    let ok = Reading::Available;
    let count = |name: &str, id, value, worst, threshold, raw| DiskAttribute {
        id: Some(id),
        name: name.to_owned(),
        value: Some(value),
        worst: Some(worst),
        threshold: Some(threshold),
        raw: Some(raw),
    };
    DiskHealthSample {
        disks: vec![
            DiskHealth {
                id: SourceId::new("Example SSD 1 TB"),
                name: "Example SSD 1 TB".to_owned(),
                kind: DiskKind::Ssd,
                interface: Reading::Available(DiskInterface::Nvme),
                firmware: Reading::Available("1B2QEXM7".to_owned()),
                serial: Reading::Available("EXAMPLE-1".to_owned()),
                capacity: ok(1_000_204_886_016),
                volumes: vec!["C:".to_owned()],
                life_left_percent: Reading::Available(94),
                written_bytes: ok(21_400_000_000_000),
                read_bytes: ok(35_900_000_000_000),
                temperature_celsius: Reading::Available(44.0),
                temperature_limit_celsius: Reading::Available(82.0),
                power_on_hours: ok(3_120),
                power_cycles: ok(842),
                unsafe_shutdowns: ok(17),
                spare_percent: Reading::Available(100),
                spare_threshold_percent: Reading::Available(10),
                media_errors: ok(0),
                warnings: Reading::Available(Vec::new()),
                ..DiskHealth::default()
            },
            DiskHealth {
                id: SourceId::new("Example HDD 2 TB"),
                name: "Example HDD 2 TB".to_owned(),
                kind: DiskKind::HardDisk,
                interface: Reading::Available(DiskInterface::Sata),
                rotation_rpm: Reading::Available(7_200),
                capacity: ok(2_000_398_934_016),
                volumes: vec!["D:".to_owned()],
                life_left_percent: Reading::unsupported(),
                written_bytes: ok(48_000_000_000_000),
                read_bytes: ok(61_500_000_000_000),
                temperature_celsius: Reading::Available(38.0),
                power_on_hours: ok(26_400),
                power_cycles: ok(1_930),
                failure_predicted: Reading::Available(false),
                reallocated_sectors: ok(8),
                pending_sectors: ok(0),
                uncorrectable_sectors: ok(0),
                warnings: Reading::unsupported(),
                attributes: vec![
                    count("Replaced sectors", 5, 100, 100, 10, 8),
                    count("Hours switched on", 9, 64, 64, 0, 26_400),
                    count("Unreadable sectors", 197, 200, 200, 0, 0),
                ],
                ..DiskHealth::default()
            },
        ],
    }
}

fn volumes() -> StorageCapacitySample {
    let volume = |mount: &str, total: u64, available: u64| Volume {
        id: SourceId::new(mount),
        mount: mount.to_owned(),
        total,
        available,
    };
    StorageCapacitySample {
        volumes: vec![
            volume("C:\\", 1_000_000_000_000, 312_000_000_000),
            volume("D:\\", 2_000_000_000_000, 1_240_000_000_000),
        ],
    }
}

fn cpu(seconds: f64) -> CpuSample {
    CpuSample {
        model: Reading::Available("Example 16-thread CPU".to_owned()),
        physical_cores: Reading::Available(12),
        utilization: Reading::Available(wave(seconds, 24.0, 9.0, 0.0).min(100.0) as f32),
        logical: (0..16)
            .map(|index| LogicalCpu {
                utilization: Reading::Available(
                    wave(seconds, 22.0, 16.0, f64::from(index) * 1.7).min(100.0) as f32,
                ),
                frequency_mhz: Reading::Available(if index < 8 { 3_800 } else { 2_600 }),
                kind: Reading::Available(if index < 8 {
                    CoreKind::Performance
                } else {
                    CoreKind::Efficiency
                }),
            })
            .collect(),
        temperature_celsius: Reading::Available(61.0),
        power_watts: Reading::unsupported(),
        load_average: Reading::unsupported(),
        uptime_seconds: 20_000,
    }
}

fn memory() -> MemorySample {
    MemorySample {
        installed: Reading::Available(16 * GIB),
        total: 15 * GIB + 700 * MIB,
        used: 9 * GIB + 200 * MIB,
        available: 6 * GIB + 500 * MIB,
        cached: Reading::Available(4 * GIB),
        compressed: Reading::Available(620 * MIB),
        swap_total: 4 * GIB,
        swap_used: 310 * MIB,
        pressure: Reading::Available(MemoryPressure::Normal),
    }
}

fn gpu(seconds: f64) -> GpuSample {
    let engine = |kind, middle: f64, phase| GpuEngine {
        kind,
        utilization: Reading::Available(wave(seconds, middle, middle / 3.0, phase) as f32),
    };
    let busiest = wave(seconds, 18.0, 6.0, 0.5) as f32;
    GpuSample {
        devices: vec![
            GpuDevice {
                id: gpu_id(),
                name: "Example Graphics 4060".to_owned(),
                class: Reading::Available(GpuClass::Dedicated),
                utilization: Reading::Available(busiest),
                engines: vec![
                    engine(GpuEngineKind::ThreeD, 18.0, 0.5),
                    engine(GpuEngineKind::Compute, 4.0, 1.0),
                    engine(GpuEngineKind::VideoEncode, 9.0, 2.0),
                    engine(GpuEngineKind::VideoDecode, 3.0, 3.0),
                ],
                dedicated_used: Reading::Available(2 * GIB + 700 * MIB),
                dedicated_total: Reading::Available(8 * GIB),
                shared_used: Reading::Available(310 * MIB),
                temperature_celsius: Reading::Available(54.0),
                clock_mhz: Reading::Available(1_830),
                power_watts: Reading::Available(38.0),
                fan_rpm: Reading::unsupported(),
            },
            GpuDevice {
                id: SourceId::new("gpu-1"),
                name: "Example Integrated Graphics".to_owned(),
                class: Reading::Available(GpuClass::Integrated),
                utilization: Reading::Available(2.0),
                engines: vec![engine(GpuEngineKind::ThreeD, 2.0, 0.1)],
                dedicated_used: Reading::unsupported(),
                dedicated_total: Reading::unsupported(),
                shared_used: Reading::Available(140 * MIB),
                temperature_celsius: Reading::unsupported(),
                clock_mhz: Reading::unsupported(),
                power_watts: Reading::unsupported(),
                fan_rpm: Reading::unsupported(),
            },
        ],
    }
}

fn network(seconds: f64) -> NetworkSample {
    let step = |rate: f64| CounterStep::Delta {
        amount: rate as u64,
        elapsed: Duration::from_secs(1),
    };
    let id = SourceId::new("wifi");
    NetworkSample {
        interfaces: vec![InterfaceSample {
            id: id.clone(),
            name: "Wi-Fi".to_owned(),
            kind: InterfaceKind::WiFi,
            connected: Reading::Available(true),
            connected_since: Reading::Available(START_MILLIS - 22_320_000),
            received_total: 4_800_000_000,
            transmitted_total: 1_100_000_000,
            received: step(download(seconds)),
            transmitted: step(upload(seconds)),
        }],
        selection: ResolvedSelection {
            ids: vec![id],
            explanation: "Measured on Wi-Fi".to_owned(),
        },
    }
}

/// Bytes per second received by the computer.
pub fn download(seconds: f64) -> f64 {
    wave(seconds, 4_050_000.0, 1_900_000.0, 0.3)
}

/// Bytes per second transmitted by the computer.
pub fn upload(seconds: f64) -> f64 {
    wave(seconds, 1_020_000.0, 300_000.0, 1.3)
}

fn adapters() -> AdapterDetailsSample {
    AdapterDetailsSample {
        adapters: vec![AdapterDetails {
            id: SourceId::new("wifi"),
            name: "Wi-Fi".to_owned(),
            description: Reading::Available("Example Wi-Fi 6 adapter".to_owned()),
            kind: InterfaceKind::WiFi,
            connected: Reading::Available(true),
            addresses: Reading::Available(vec![AdapterAddress {
                // Reserved for documentation.
                address: [192, 0, 2, 14].into(),
                prefix: 24,
            }]),
            gateways: Reading::Available(vec![[192, 0, 2, 1].into()]),
            link_speed: Reading::unsupported(),
            wifi_signal_percent: Reading::Available(84),
            wifi_name: Reading::unsupported(),
        }],
        dns_servers: Reading::unsupported(),
    }
}

fn processes(seconds: f64) -> (ProcessTable, ProcessGpuTable, ProcessNetworkTable) {
    let mut table = ProcessTable::default();
    let mut gpu = ProcessGpuTable::default();
    let mut network = ProcessNetworkTable {
        unattributed: Reading::Available(TransferRate {
            received: 26_000.0,
            transmitted: 11_000.0,
        }),
        unattributed_connections: 3,
        ..ProcessNetworkTable::default()
    };
    let programs = PROGRAMS
        .iter()
        .map(|(name, pid, minutes, load)| (*name, key(*pid, *minutes), None, None, *load));
    let children = CHILDREN.iter().map(|(parent, role, pid, load)| {
        let (name, minutes) = PROGRAMS
            .iter()
            .find(|program| program.1 == *parent)
            .map_or(("", 1), |program| (program.0, program.2));
        (
            name,
            key(*pid, minutes - 1),
            Some(*parent),
            Some(*role),
            *load,
        )
    });
    for (name, key, parent, role, load) in programs.chain(children) {
        // Every process moves on its own.
        let vary = |value: f64| {
            if value == 0.0 {
                0.0
            } else {
                wave(seconds, value, value / 4.0, f64::from(key.pid))
            }
        };
        table.processes.push(ProcessSample {
            key,
            started_at: Some(key.start),
            parent_pid: parent,
            name: name.into(),
            cpu: Reading::Available(vary(load.cpu) as f32),
            memory: (load.memory_mib + 60) * MIB,
            private_memory: Reading::Available(load.memory_mib * MIB),
            role: Reading::from_option(role),
            threads: Reading::Available(8 + (load.memory_mib / 12) as u32),
            disk_read_rate: Reading::Available(vary(load.cpu * 40_000.0)),
            disk_write_rate: Reading::Available(vary(load.cpu * 16_000.0)),
            disk_read_total: Reading::Available((load.cpu * 90.0) as u64 * MIB),
            disk_write_total: Reading::Available((load.cpu * 36.0) as u64 * MIB),
        });
        if load.gpu > 0.0 {
            gpu.entries.push(ProcessGpu {
                process: key,
                device: gpu_id(),
                engine: GpuEngineKind::ThreeD,
                utilization: Reading::Available(vary(load.gpu) as f32),
                dedicated_memory: Reading::Available((load.gpu * 60.0) as u64 * MIB),
                shared_memory: Reading::Available(12 * MIB),
            });
        }
        if load.download > 0.0 || load.upload > 0.0 {
            network.entries.push(ProcessNetwork {
                process: key,
                rate: Reading::Available(TransferRate {
                    received: vary(load.download),
                    transmitted: vary(load.upload),
                }),
                received: Reading::Available((load.download * 500.0) as u64),
                transmitted: Reading::Available((load.upload * 500.0) as u64),
                connections: Reading::Available(1 + (load.download / 120_000.0) as u32),
            });
        }
    }
    (table, gpu, network)
}

/// A computer that reports little, as if permissions and drivers were missing.
pub fn limited(now: Timestamp) -> Snapshot {
    let mut snapshot = snapshot(now);
    let denied = || {
        Unavailable::new(UnavailableKind::PermissionDenied)
            .with_detail("The system shows other users' activity to administrators only")
    };
    snapshot.slots.gpu = Slot {
        reading: Unavailable::new(UnavailableKind::Unsupported)
            .with_detail("This graphics driver does not report how busy it is")
            .into(),
        attempted_at: Some(now),
        last_good: None,
    };
    snapshot.slots.process_gpu.reading = denied().into();
    snapshot.slots.process_network.reading = denied().into();
    if let Reading::Available(table) = &snapshot.slots.processes.reading {
        let mut table = ProcessTable::clone(table);
        for process in &mut table.processes {
            process.disk_read_rate = denied().into();
            process.disk_write_rate = denied().into();
            process.disk_read_total = denied().into();
            process.disk_write_total = denied().into();
        }
        snapshot.slots.processes = good(now, table);
    }
    snapshot
}

/// Windows before the user has allowed SlothBar to measure the speeds of applications.
pub fn without_app_speeds(now: Timestamp) -> Snapshot {
    let mut snapshot = snapshot(now);
    let denied = || {
        Unavailable::new(UnavailableKind::PermissionDenied)
            .with_detail("Windows shares the traffic of each application only with administrators")
    };
    if let Reading::Available(table) = &snapshot.slots.process_network.reading {
        let mut table = ProcessNetworkTable::clone(table);
        table.unattributed = denied().into();
        for entry in &mut table.entries {
            entry.rate = denied().into();
            entry.received = denied().into();
            entry.transmitted = denied().into();
        }
        let table = Arc::new(table);
        snapshot.slots.process_network.last_good = Some((now, Arc::clone(&table)));
        snapshot.slots.process_network.reading = Reading::Available(table);
    }
    snapshot
}
