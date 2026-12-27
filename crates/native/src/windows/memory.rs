//! Memory facts that performance counters do not give.
#![allow(unsafe_code)]

use std::io;

use windows::Win32::System::Memory::{
    CreateMemoryResourceNotification, LowMemoryResourceNotification,
    QueryMemoryResourceNotification,
};
use windows::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory;
use windows::core::BOOL;

use super::OwnedHandle;

/// Bytes of memory fitted in the computer, according to its firmware.
///
/// # Errors
///
/// Returns an error if the firmware tables are missing or damaged, as in some virtual machines.
pub fn installed() -> io::Result<u64> {
    let mut kilobytes = 0;
    // SAFETY: the pointer is writable.
    unsafe { GetPhysicallyInstalledSystemMemory(&mut kilobytes) }.map_err(super::error)?;
    Ok(kilobytes.saturating_mul(1024))
}

/// The signal with which Windows tells programs to free memory.
pub struct LowMemory(OwnedHandle);

impl LowMemory {
    /// Opens the signal.
    ///
    /// # Errors
    ///
    /// Returns the system's error.
    pub fn open() -> io::Result<Self> {
        // SAFETY: has no preconditions, and the new handle has one owner.
        let handle = unsafe { CreateMemoryResourceNotification(LowMemoryResourceNotification) };
        Ok(Self(OwnedHandle(handle.map_err(super::error)?)))
    }

    /// Whether Windows is short of memory now.
    ///
    /// # Errors
    ///
    /// Returns the system's error.
    pub fn is_low(&self) -> io::Result<bool> {
        let mut low = BOOL::default();
        // SAFETY: the handle is open and the pointer is writable.
        unsafe { QueryMemoryResourceNotification(self.0.0, &mut low) }.map_err(super::error)?;
        Ok(low.as_bool())
    }
}
