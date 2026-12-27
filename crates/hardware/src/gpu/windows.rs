use std::collections::HashMap;
use std::io;
use std::time::Duration;

use nvml_wrapper::Nvml;
use slothbar_core::sample::{GpuClass, GpuDevice, ProcessGpu, ProcessGpuTable, ProcessKey};
use slothbar_core::{
    Collector, CollectorError, Payload, Reading, SourceId, Timestamp, Topic, Unavailable,
    UnavailableKind,
};
use slothbar_native::counters::{Counter, Query};
use slothbar_native::gpu::{Adapter, Adapters, Hybrid, performance};
use slothbar_native::processes::ProcessList;

use super::GpuProvider;
use super::counters::{AdapterKey, EngineLoad, ProcessLoad, busiest, parse};
use super::idle::{IdleWatch, asleep};
use super::nvidia;
use crate::WARM_UP;

const INTEL: u32 = 0x8086;
const NVIDIA: u32 = 0x10DE;

/// Reads every graphics processor from the sources that Task Manager uses. Power in watts comes
/// from NVIDIA's library, because Windows itself gives only a percentage.
#[derive(Default)]
pub(super) struct WindowsGpus {
    open: Option<Open>,
    nvidia: Nvidia,
}

struct Open {
    adapters: Adapters,
    devices: Vec<(Adapter, SourceId, IdleWatch)>,
    /// Missing if this Windows version has no GPU counters.
    counters: Option<Counters>,
}

struct Counters {
    query: Query,
    engines: Counter,
    dedicated: Counter,
    shared: Counter,
}

/// NVIDIA's library, loaded when a device first needs it.
#[derive(Default)]
enum Nvidia {
    #[default]
    Unopened,
    Missing,
    Ready(Box<Nvml>),
}

fn key(adapter: &Adapter) -> AdapterKey {
    (adapter.luid.high, adapter.luid.low)
}

/// An identity that survives a restart, which the LUID does not.
fn identity(adapter: &Adapter) -> SourceId {
    let numbers = [adapter.vendor]
        .into_iter()
        .chain(adapter.model)
        .chain(adapter.address.into_iter().flatten());
    let bytes: Vec<u8> = numbers.flat_map(u32::to_le_bytes).collect();
    SourceId::from_parts("gpu", &[&bytes])
}

fn class(adapter: &Adapter) -> Reading<GpuClass> {
    Reading::from_option(match (adapter.hybrid, adapter.vendor) {
        (Some(Hybrid::Integrated), _) => Some(GpuClass::Integrated),
        (Some(Hybrid::Discrete), _) | (None, NVIDIA) => Some(GpuClass::Dedicated),
        // Intel's integrated processors reserve little memory. Its cards have gigabytes.
        (None, INTEL) if adapter.dedicated_memory <= 512 << 20 => Some(GpuClass::Integrated),
        (None, INTEL) => Some(GpuClass::Dedicated),
        // AMD's integrated processors can reserve as much as a small card has.
        _ => None,
    })
}

impl Counters {
    fn open() -> io::Result<Self> {
        let mut query = Query::open()?;
        Ok(Self {
            engines: query.add(r"\GPU Engine(*)\Utilization Percentage")?,
            dedicated: query.add(r"\GPU Adapter Memory(*)\Dedicated Usage")?,
            shared: query.add(r"\GPU Adapter Memory(*)\Shared Usage")?,
            query,
        })
    }

    fn read(&mut self) -> io::Result<(EngineLoad, [HashMap<AdapterKey, u64>; 2])> {
        self.query.collect()?;
        let mut load = EngineLoad::default();
        self.query.read(self.engines, |name, percent| {
            if let Some(instance) = parse(name) {
                load.add(instance, percent);
            }
        })?;
        let mut memory = [HashMap::new(), HashMap::new()];
        for (counter, used) in [self.dedicated, self.shared].into_iter().zip(&mut memory) {
            self.query.read(counter, |name, bytes| {
                if let Some(instance) = parse(name) {
                    *used.entry(instance.adapter).or_default() += bytes as u64;
                }
            })?;
        }
        Ok((load, memory))
    }
}

impl Open {
    fn new() -> io::Result<Self> {
        let adapters = Adapters::open()?;
        let devices = adapters
            .list()
            .into_iter()
            .map(|adapter| {
                let id = identity(&adapter);
                (adapter, id, IdleWatch::default())
            })
            .collect();
        Ok(Self {
            adapters,
            devices,
            counters: Counters::open().ok(),
        })
    }
}

impl GpuProvider for WindowsGpus {
    fn name(&self) -> &'static str {
        "windows"
    }

    fn read(&mut self, now: Timestamp) -> Result<Vec<GpuDevice>, CollectorError> {
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.adapters.is_outdated())
        {
            self.open = None;
        }
        let open = match &mut self.open {
            Some(open) => open,
            None => self.open.insert(Open::new().map_err(|_| {
                CollectorError::Unsupported("Windows reports no graphics processor".to_owned())
            })?),
        };
        let loads = open.counters.as_mut().map(Counters::read);
        let (load, [dedicated, shared]) = match loads {
            Some(Ok(loads)) => loads,
            Some(Err(_)) => {
                // Open the counters again next time.
                self.open = None;
                return Err(CollectorError::Failed(
                    "Could not read the GPU counters".to_owned(),
                ));
            }
            None => Default::default(),
        };
        // Use is a difference, so the first reading has none. A device without engines later on is
        // one that nothing uses.
        let measured = open
            .counters
            .as_ref()
            .is_some_and(|counters| counters.query.samples() >= 2);

        let mut nvidia_needed = false;
        let devices = open
            .devices
            .iter_mut()
            .map(|(adapter, id, idle)| {
                let engines = load.engines(key(adapter));
                let utilization = if open.counters.is_none() {
                    no_counters()
                } else if measured {
                    Reading::Available(busiest(&engines).unwrap_or(0.0))
                } else {
                    Reading::pending()
                };
                let busy = utilization.value().is_some_and(|percent| *percent > 0.0);
                let may_read = idle.may_read(now, busy) || adapter.hybrid != Some(Hybrid::Discrete);
                let memory = |used: &HashMap<AdapterKey, u64>| match used.get(&key(adapter)) {
                    Some(bytes) => Reading::Available(*bytes),
                    None if open.counters.is_none() => no_counters(),
                    None => Reading::unsupported(),
                };
                let mut device = GpuDevice {
                    id: id.clone(),
                    name: adapter.name.clone(),
                    class: class(adapter),
                    utilization,
                    engines,
                    dedicated_used: memory(&dedicated),
                    dedicated_total: Reading::Available(adapter.dedicated_memory),
                    shared_used: memory(&shared),
                    temperature_celsius: asleep(),
                    clock_mhz: asleep(),
                    power_watts: asleep(),
                    fan_rpm: asleep(),
                };
                if may_read {
                    nvidia_needed |= adapter.vendor == NVIDIA;
                    read_sensors(&mut device, adapter, &mut self.nvidia);
                }
                device
            })
            .collect();
        if !nvidia_needed {
            // An open library could keep the device awake too.
            self.nvidia.close();
        }
        Ok(devices)
    }

    fn warm_up(&self) -> Option<Duration> {
        let waiting = self.open.as_ref().is_some_and(|open| {
            open.counters
                .as_ref()
                .is_some_and(|counters| counters.query.samples() < 2)
        });
        waiting.then_some(WARM_UP)
    }

    fn suspend(&mut self) {
        self.open = None;
        self.nvidia.close();
    }
}

fn no_counters<T>() -> Reading<T> {
    Unavailable::new(UnavailableKind::Unsupported)
        .with_detail("This computer has no GPU performance counters")
        .with_recovery("Update the graphics driver")
        .into()
}

fn read_sensors(device: &mut GpuDevice, adapter: &Adapter, nvidia: &mut Nvidia) {
    let windows = performance(adapter.luid).unwrap_or_default();
    let vendor = if adapter.vendor == NVIDIA {
        nvidia.read(adapter).unwrap_or_default()
    } else {
        nvidia::NvidiaReadings::default()
    };
    device.temperature_celsius = Reading::from_option(windows.temperature.or(vendor.temperature));
    device.clock_mhz = Reading::from_option(
        windows
            .clock_hz
            .map(|hertz| hertz / 1_000_000)
            .or(vendor.clock_mhz),
    );
    device.fan_rpm = Reading::from_option(windows.fan_rpm.or(vendor.fan_rpm));
    device.power_watts = Reading::from_option(vendor.power_watts);
}

impl Nvidia {
    fn read(&mut self, adapter: &Adapter) -> Option<nvidia::NvidiaReadings> {
        if matches!(self, Self::Unopened) {
            *self = nvidia::open().map_or(Self::Missing, |library| Self::Ready(Box::new(library)));
        }
        let Self::Ready(library) = self else {
            return None;
        };
        let [bus, device, _] = adapter.address?;
        let found = (0..library.device_count().ok()?)
            .filter_map(|index| library.device_by_index(index).ok())
            .find(|candidate| {
                candidate
                    .pci_info()
                    .is_ok_and(|place| (place.bus, place.device) == (bus, device))
            })?;
        Some(nvidia::read(&found))
    }

    /// Closes the library, but remembers that there is none.
    fn close(&mut self) {
        if matches!(self, Self::Ready(_)) {
            *self = Self::Unopened;
        }
    }
}

/// Measures GPU use per process and engine.
///
/// The memory figures are those of Task Manager's "Dedicated GPU memory" column. Microsoft documents
/// that they can be too high on some Windows 10 versions.
#[derive(Default)]
pub struct ProcessGpuCollector {
    open: Option<OpenProcesses>,
}

struct OpenProcesses {
    query: Query,
    engines: Counter,
    dedicated: Counter,
    shared: Counter,
    processes: ProcessList,
    adapters: Adapters,
    ids: HashMap<AdapterKey, SourceId>,
}

impl OpenProcesses {
    fn new() -> io::Result<Self> {
        let mut query = Query::open()?;
        let adapters = Adapters::open()?;
        Ok(Self {
            engines: query.add(r"\GPU Engine(*)\Utilization Percentage")?,
            dedicated: query.add(r"\GPU Process Memory(*)\Dedicated Usage")?,
            shared: query.add(r"\GPU Process Memory(*)\Shared Usage")?,
            query,
            processes: ProcessList::default(),
            ids: adapters
                .list()
                .iter()
                .map(|adapter| (key(adapter), identity(adapter)))
                .collect(),
            adapters,
        })
    }

    fn read(&mut self) -> io::Result<ProcessGpuTable> {
        self.query.collect()?;
        let mut load = ProcessLoad::default();
        self.query.read(self.engines, |name, percent| {
            if let Some(instance) = parse(name) {
                load.add_engine(instance, percent);
            }
        })?;
        self.query.read(self.dedicated, |name, bytes| {
            if let Some(instance) = parse(name) {
                load.add_memory(instance, |memory| memory.dedicated = Some(bytes as u64));
            }
        })?;
        self.query.read(self.shared, |name, bytes| {
            if let Some(instance) = parse(name) {
                load.add_memory(instance, |memory| memory.shared = Some(bytes as u64));
            }
        })?;
        // Counters name only the process id. The list, read right after, gives the start time.
        self.processes.refresh()?;
        let mut started = HashMap::new();
        self.processes.for_each(|entry, _| {
            started.insert(entry.pid, entry.started_at());
        });
        let entries = load
            .entries(self.query.samples() >= 2)
            .into_iter()
            .filter_map(|entry| {
                Some(ProcessGpu {
                    process: ProcessKey {
                        pid: entry.pid,
                        // A process that has just ended is left out.
                        started_at: *started.get(&entry.pid)?,
                    },
                    // Software renderers are not in the list of devices.
                    device: self.ids.get(&entry.adapter)?.clone(),
                    engine: entry.kind,
                    utilization: entry
                        .percent
                        .map_or_else(Reading::pending, Reading::Available),
                    dedicated_memory: Reading::from_option(entry.memory.dedicated),
                    shared_memory: Reading::from_option(entry.memory.shared),
                })
            })
            .collect();
        Ok(ProcessGpuTable { entries })
    }
}

impl Collector for ProcessGpuCollector {
    fn topic(&self) -> Topic {
        Topic::ProcessGpu
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.adapters.is_outdated())
        {
            self.open = None;
        }
        let open = match &mut self.open {
            Some(open) => open,
            None => self.open.insert(OpenProcesses::new().map_err(|_| {
                CollectorError::Unsupported(
                    "This computer has no GPU performance counters".to_owned(),
                )
            })?),
        };
        match open.read() {
            Ok(table) => Ok(table.into()),
            Err(_) => {
                self.open = None;
                Err(CollectorError::Failed(
                    "Could not read the GPU counters".to_owned(),
                ))
            }
        }
    }

    fn warm_up(&self) -> Option<Duration> {
        let waiting = self
            .open
            .as_ref()
            .is_some_and(|open| open.query.samples() < 2);
        waiting.then_some(WARM_UP)
    }

    fn suspend(&mut self) {
        self.open = None;
    }
}

#[cfg(test)]
mod tests {
    use slothbar_native::gpu::Luid;

    use super::*;

    fn adapter(vendor: u32, dedicated: u64, hybrid: Option<Hybrid>) -> Adapter {
        Adapter {
            luid: Luid { high: 0, low: 1 },
            name: "Test".to_owned(),
            vendor,
            model: [1, 2, 3],
            address: Some([1, 0, 0]),
            dedicated_memory: dedicated,
            hybrid,
        }
    }

    #[test]
    fn a_class_is_only_claimed_when_it_is_known() {
        const AMD: u32 = 0x1002;
        let class = |vendor, gigabytes: u64, hybrid| {
            class(&adapter(vendor, gigabytes << 30, hybrid))
                .value()
                .copied()
        };
        assert_eq!(class(INTEL, 0, None), Some(GpuClass::Integrated));
        assert_eq!(class(INTEL, 8, None), Some(GpuClass::Dedicated));
        assert_eq!(class(NVIDIA, 2, None), Some(GpuClass::Dedicated));
        assert_eq!(
            class(AMD, 2, Some(Hybrid::Integrated)),
            Some(GpuClass::Integrated)
        );
        assert_eq!(class(AMD, 2, None), None);
    }

    #[test]
    fn identity_does_not_depend_on_the_session() {
        let first = adapter(NVIDIA, 1, None);
        let mut second = first.clone();
        second.luid = Luid { high: 5, low: 6 };
        assert_eq!(identity(&first), identity(&second));
        second.address = Some([2, 0, 0]);
        assert_ne!(identity(&first), identity(&second));
    }
}
