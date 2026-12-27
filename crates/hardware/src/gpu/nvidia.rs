//! NVIDIA's management library, which comes with the driver. It is loaded at run time and is never
//! required.

use std::ffi::OsString;

use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::{Device, Nvml};

/// Readings of one device. A missing value is one that this model does not give.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct NvidiaReadings {
    pub(super) temperature: Option<f32>,
    pub(super) clock_mhz: Option<u64>,
    pub(super) power_watts: Option<f32>,
    pub(super) fan_rpm: Option<u32>,
}

/// Opens the library, or gives `None` if there is no NVIDIA driver.
pub(super) fn open() -> Option<Nvml> {
    // The driver installs the library in the system folder. Naming the full path keeps a file of
    // the same name in another folder from being loaded.
    #[cfg(windows)]
    let path = {
        let mut path = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        path.push(r"\System32\nvml.dll");
        path
    };
    // The name without a number exists only where development files are installed.
    #[cfg(not(windows))]
    let path = OsString::from("libnvidia-ml.so.1");
    let path: OsString = path;
    Nvml::builder().lib_path(&path).init().ok()
}

/// Reads one device.
pub(super) fn read(device: &Device<'_>) -> NvidiaReadings {
    NvidiaReadings {
        temperature: device
            .temperature(TemperatureSensor::Gpu)
            .ok()
            .map(|celsius| celsius as f32),
        clock_mhz: device.clock_info(Clock::Graphics).ok().map(u64::from),
        power_watts: device
            .power_usage()
            .ok()
            .map(|milliwatts| milliwatts as f32 / 1000.0),
        fan_rpm: device.fan_speed_rpm(0).ok(),
    }
}
