use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nvml_wrapper::{Device, Nvml};
use slothbar_core::sample::{GpuClass, GpuDevice, GpuEngine, GpuEngineKind};
use slothbar_core::{CollectorError, Reading, SourceId, Timestamp};

use super::GpuProvider;
use super::idle::{IdleWatch, asleep};
use super::nvidia;
use crate::sensors::hwmon;

const NVIDIA: &str = "0x10de";
/// How long to leave an idle NVIDIA device alone before looking whether it is in use again.
const PAUSE: Duration = Duration::from_secs(30);

fn text(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn number(path: impl AsRef<Path>) -> Option<u64> {
    text(path)?.parse().ok()
}

/// Whether the kernel has switched the device off to save power. Reading most files would switch
/// it on again.
fn is_suspended(device: &Path) -> bool {
    text(device.join("power/runtime_status")).as_deref() == Some("suspended")
}

/// Graphics cards by their entry in `/sys/class/drm`, without their connectors.
fn cards(root: &Path) -> Vec<PathBuf> {
    let mut cards: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            name.to_str()
                .and_then(|name| name.strip_prefix("card"))
                .is_some_and(|number| {
                    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
                })
        })
        .map(|entry| entry.path().join("device"))
        .collect();
    cards.sort();
    cards
}

fn empty_device(id: SourceId, name: String) -> GpuDevice {
    GpuDevice {
        id,
        name,
        class: Reading::unsupported(),
        utilization: Reading::unsupported(),
        engines: Vec::new(),
        dedicated_used: Reading::unsupported(),
        dedicated_total: Reading::unsupported(),
        shared_used: Reading::unsupported(),
        temperature_celsius: Reading::unsupported(),
        clock_mhz: Reading::unsupported(),
        power_watts: Reading::unsupported(),
        fan_rpm: Reading::unsupported(),
    }
}

/// Reads AMD and Intel graphics processors from files that their kernel drivers provide.
///
/// AMD gives use, memory and sensors. Intel gives only its clock without administrator rights.
pub(super) struct DrmGpus {
    root: PathBuf,
    /// Found once, because looking a name up means reading a large file.
    known: Vec<(PathBuf, SourceId, String)>,
}

impl Default for DrmGpus {
    fn default() -> Self {
        Self::at(Path::new("/sys/class/drm"))
    }
}

impl DrmGpus {
    fn at(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            known: Vec::new(),
        }
    }

    fn identify(&mut self, device: &Path) -> (SourceId, String) {
        if let Some((_, id, name)) = self.known.iter().find(|(path, _, _)| path == device) {
            return (id.clone(), name.clone());
        }
        let vendor = text(device.join("vendor")).unwrap_or_default();
        let model = text(device.join("device")).unwrap_or_default();
        let place = device
            .canonicalize()
            .ok()
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        let id = SourceId::from_parts(
            "gpu",
            &[vendor.as_bytes(), model.as_bytes(), place.as_bytes()],
        );
        let name = text(device.join("product_name"))
            .or_else(|| {
                ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"]
                    .iter()
                    .find_map(|path| model_name(&fs::read_to_string(path).ok()?, &vendor, &model))
            })
            .unwrap_or_else(|| {
                match vendor.as_str() {
                    "0x1002" => "AMD graphics",
                    "0x8086" => "Intel graphics",
                    _ => "Graphics processor",
                }
                .to_owned()
            });
        self.known
            .push((device.to_owned(), id.clone(), name.clone()));
        (id, name)
    }
}

/// Finds a model in the list of PCI devices that most distributions install.
fn model_name(list: &str, vendor: &str, model: &str) -> Option<String> {
    let (vendor, model) = (vendor.strip_prefix("0x")?, model.strip_prefix("0x")?);
    list.lines()
        .skip_while(|line| !line.starts_with(vendor))
        .skip(1)
        .take_while(|line| line.starts_with(['\t', '#']))
        .find_map(|line| line.strip_prefix('\t')?.strip_prefix(model))
        .map(|name| name.trim().to_owned())
}

impl GpuProvider for DrmGpus {
    fn name(&self) -> &'static str {
        "drm"
    }

    fn read(&mut self, _: Timestamp) -> Result<Vec<GpuDevice>, CollectorError> {
        let mut found = Vec::new();
        for path in cards(&self.root) {
            let vendor = text(path.join("vendor"));
            // NVIDIA's driver gives nothing here. Virtual displays have no vendor.
            if vendor.is_none() || vendor.as_deref() == Some(NVIDIA) {
                continue;
            }
            let (id, name) = self.identify(&path);
            let mut device = empty_device(id, name);
            if is_suspended(&path) {
                device.utilization = Reading::Available(0.0);
                device.dedicated_used = asleep();
                device.shared_used = asleep();
                device.temperature_celsius = asleep();
                device.clock_mhz = asleep();
                device.power_watts = asleep();
                device.fan_rpm = asleep();
                found.push(device);
                continue;
            }
            device.utilization = Reading::from_option(
                number(path.join("gpu_busy_percent")).map(|percent| percent.min(100) as f32),
            );
            device.dedicated_used = Reading::from_option(number(path.join("mem_info_vram_used")));
            device.dedicated_total = Reading::from_option(number(path.join("mem_info_vram_total")));
            device.shared_used = Reading::from_option(number(path.join("mem_info_gtt_used")));
            let intel_clock = path
                .parent()
                .and_then(|card| number(card.join("gt_act_freq_mhz")));
            device.clock_mhz = Reading::from_option(intel_clock.filter(|clock| *clock > 0));
            if let Some(monitor) = fs::read_dir(path.join("hwmon"))
                .ok()
                .and_then(|mut entries| entries.next()?.ok())
            {
                let monitor = monitor.path();
                let first = |names: &[&str]| {
                    names
                        .iter()
                        .find_map(|name| number(monitor.join(name)))
                        .map(|value| value as f64)
                };
                device.temperature_celsius = Reading::from_option(
                    first(&["temp1_input"]).map(|value| (value * hwmon::MILLI) as f32),
                );
                device.power_watts = Reading::from_option(
                    first(&["power1_average", "power1_input"])
                        .map(|value| (value * hwmon::MICRO) as f32),
                );
                device.fan_rpm = Reading::from_option(
                    number(monitor.join("fan1_input")).and_then(|rpm| u32::try_from(rpm).ok()),
                );
                if let Some(hertz) = number(monitor.join("freq1_input")) {
                    device.clock_mhz = Reading::Available(hertz / 1_000_000);
                }
            }
            found.push(device);
        }
        Ok(found)
    }

    fn suspend(&mut self) {
        self.known.clear();
    }
}

/// Reads NVIDIA graphics processors with the library that comes with their driver.
#[derive(Default)]
pub(super) struct NvidiaGpus {
    library: Option<Nvml>,
    missing: bool,
    idle: IdleWatch,
    /// The devices as last seen, shown while they are left alone.
    devices: Vec<GpuDevice>,
    paused_at: Option<Timestamp>,
}

impl NvidiaGpus {
    /// Entries of NVIDIA devices, and whether all of them can switch themselves off.
    fn entries() -> (Vec<PathBuf>, bool) {
        let entries: Vec<_> = cards(Path::new("/sys/class/drm"))
            .into_iter()
            .filter(|path| text(path.join("vendor")).as_deref() == Some(NVIDIA))
            .collect();
        let can_sleep = !entries.is_empty()
            && entries
                .iter()
                .all(|path| text(path.join("power/control")).as_deref() == Some("auto"));
        (entries, can_sleep)
    }

    fn sleeping(&self) -> Vec<GpuDevice> {
        self.devices
            .iter()
            .cloned()
            .map(|device| GpuDevice {
                utilization: Reading::Available(0.0),
                engines: Vec::new(),
                dedicated_used: asleep(),
                temperature_celsius: asleep(),
                clock_mhz: asleep(),
                power_watts: asleep(),
                fan_rpm: asleep(),
                ..device
            })
            .collect()
    }
}

impl GpuProvider for NvidiaGpus {
    fn name(&self) -> &'static str {
        "nvidia"
    }

    fn read(&mut self, now: Timestamp) -> Result<Vec<GpuDevice>, CollectorError> {
        let (entries, can_sleep) = Self::entries();
        // Without such a device, a missing driver is nothing to tell anyone about.
        let missing = if entries.is_empty() {
            Ok(Vec::new())
        } else {
            Err(CollectorError::Unsupported(
                "NVIDIA's own driver is not installed".to_owned(),
            ))
        };
        if self.missing {
            return missing;
        }
        if can_sleep {
            let suspended = entries.iter().all(|path| is_suspended(path));
            let resting = self
                .paused_at
                .is_some_and(|then| now.elapsed_since(then) < PAUSE);
            if suspended || resting {
                self.library = None;
                if self.devices.is_empty() {
                    self.devices = entries
                        .iter()
                        .map(|path| {
                            let place = path
                                .canonicalize()
                                .ok()
                                .and_then(|path| path.file_name()?.to_str().map(str::to_owned));
                            let id = nvidia_id(&place.unwrap_or_default());
                            empty_device(id, "NVIDIA graphics".to_owned())
                        })
                        .collect();
                }
                return Ok(self.sleeping());
            }
        }
        if self.library.is_none() {
            self.library = nvidia::open();
            self.missing = self.library.is_none();
        }
        let Some(library) = &self.library else {
            return missing;
        };
        let count = library
            .device_count()
            .map_err(|_| CollectorError::Failed("The NVIDIA driver does not answer".to_owned()))?;
        let devices: Vec<_> = (0..count)
            .filter_map(|index| library.device_by_index(index).ok())
            .map(|device| describe(&device))
            .collect();
        let busy = devices.iter().any(|device| {
            device
                .utilization
                .value()
                .is_some_and(|percent| *percent > 0.0)
        });
        self.devices.clone_from(&devices);
        // The first look counts as work, so that a device is watched for a while before it rests.
        let first = self.paused_at.take().is_some() || !self.idle.was_busy();
        if can_sleep && !self.idle.may_read(now, busy || first) {
            self.library = None;
            self.paused_at = Some(now);
        }
        Ok(devices)
    }

    fn suspend(&mut self) {
        *self = Self {
            missing: self.missing,
            ..Self::default()
        };
    }
}

/// The driver writes a place as `00000000:01:00.0` and the kernel as `0000:01:00.0`. Both must
/// lead to the same device.
fn nvidia_id(place: &str) -> SourceId {
    let place = place.trim_start_matches('0').to_ascii_lowercase();
    SourceId::from_parts("gpu", &[b"nvidia", place.as_bytes()])
}

fn describe(device: &Device<'_>) -> GpuDevice {
    let id = device
        .pci_info()
        .map(|place| place.bus_id)
        .or_else(|_| device.uuid())
        .unwrap_or_default();
    let mut found = empty_device(
        nvidia_id(&id),
        device
            .name()
            .unwrap_or_else(|_| "NVIDIA graphics".to_owned()),
    );
    found.class = Reading::Available(GpuClass::Dedicated);
    // The library measures how long any program ran, without telling graphics from computation.
    let programs = device
        .utilization_rates()
        .ok()
        .map(|rates| rates.gpu as f32);
    let video = [
        (GpuEngineKind::VideoEncode, device.encoder_utilization()),
        (GpuEngineKind::VideoDecode, device.decoder_utilization()),
    ];
    found.engines = video
        .into_iter()
        .filter_map(|(kind, used)| {
            Some(GpuEngine {
                kind,
                utilization: Reading::Available(used.ok()?.utilization.min(100) as f32),
            })
        })
        .collect();
    found.utilization = Reading::from_option(
        found
            .engines
            .iter()
            .filter_map(|engine| engine.utilization.value().copied())
            .chain(programs)
            .reduce(f32::max),
    );
    if let Ok(memory) = device.memory_info() {
        found.dedicated_used = Reading::Available(memory.used);
        found.dedicated_total = Reading::Available(memory.total);
    }
    let readings = nvidia::read(device);
    found.temperature_celsius = Reading::from_option(readings.temperature);
    found.clock_mhz = Reading::from_option(readings.clock_mhz);
    found.power_watts = Reading::from_option(readings.power_watts);
    found.fan_rpm = Reading::from_option(readings.fan_rpm);
    found
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, ManualClock};

    use super::*;
    use crate::tests::write_files;

    #[test]
    fn reads_an_amd_card_and_skips_connectors_and_nvidia() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[
                ("card0/device/vendor", "0x10de\n"),
                ("card1-DP-1/device/vendor", "0x1002\n"),
                ("card1/device/vendor", "0x1002\n"),
                ("card1/device/device", "0xffff\n"),
                ("card1/device/gpu_busy_percent", "42\n"),
                ("card1/device/mem_info_vram_used", "1000\n"),
                ("card1/device/mem_info_vram_total", "8000\n"),
                ("card1/device/mem_info_gtt_used", "50\n"),
                ("card1/device/hwmon/hwmon3/temp1_input", "55000\n"),
                ("card1/device/hwmon/hwmon3/power1_average", "87000000\n"),
                ("card1/device/hwmon/hwmon3/fan1_input", "0\n"),
                ("card1/device/hwmon/hwmon3/freq1_input", "2100000000\n"),
            ],
        );
        let now = ManualClock::new(0).now();
        let devices = DrmGpus::at(root.path()).read(now).expect("reads");
        assert_eq!(devices.len(), 1);
        let card = &devices[0];
        assert_eq!(card.utilization, Reading::Available(42.0));
        assert_eq!(card.dedicated_used, Reading::Available(1000));
        assert_eq!(card.shared_used, Reading::Available(50));
        assert_eq!(card.temperature_celsius, Reading::Available(55.0));
        assert_eq!(card.power_watts, Reading::Available(87.0));
        assert_eq!(card.clock_mhz, Reading::Available(2100));
        assert_eq!(card.fan_rpm, Reading::Available(0), "the fan stands still");
    }

    #[test]
    fn a_suspended_card_is_not_touched() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[
                ("card0/device/vendor", "0x1002\n"),
                ("card0/device/power/runtime_status", "suspended\n"),
                ("card0/device/gpu_busy_percent", "42\n"),
            ],
        );
        let now = ManualClock::new(0).now();
        let devices = DrmGpus::at(root.path()).read(now).expect("reads");
        assert_eq!(devices[0].utilization, Reading::Available(0.0));
        assert!(
            devices[0]
                .temperature_celsius
                .reason()
                .is_some_and(|r| { r.kind == slothbar_core::UnavailableKind::Disabled })
        );
    }

    #[test]
    fn an_intel_processor_shows_its_clock_and_no_made_up_use() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[
                ("card0/device/vendor", "0x8086\n"),
                ("card0/gt_act_freq_mhz", "350\n"),
            ],
        );
        let now = ManualClock::new(0).now();
        let devices = DrmGpus::at(root.path()).read(now).expect("reads");
        assert_eq!(devices[0].clock_mhz, Reading::Available(350));
        assert_eq!(devices[0].utilization, Reading::unsupported());
    }

    #[test]
    fn a_sleeping_nvidia_device_keeps_its_identity() {
        assert_eq!(nvidia_id("00000000:0A:00.0"), nvidia_id("0000:0a:00.0"));
        assert_ne!(nvidia_id("00000000:01:00.0"), nvidia_id("0000:02:00.0"));
    }

    #[test]
    fn finds_names_in_the_device_list() {
        let list = "# comment\n1002  AMD\n\t73bf  Navi 21 [Radeon RX 6800]\n\t\t1002 0e3a  Sub\n\
                    8086  Intel\n\t73bf  Something else\n";
        assert_eq!(
            model_name(list, "0x1002", "0x73bf").as_deref(),
            Some("Navi 21 [Radeon RX 6800]")
        );
        assert_eq!(
            model_name(list, "0x8086", "0x73bf").as_deref(),
            Some("Something else")
        );
        assert_eq!(model_name(list, "0x1002", "0x0000"), None);
    }
}
