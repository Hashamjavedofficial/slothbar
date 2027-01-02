//! What disks report about themselves.
//!
//! Every question here is one that Windows allows without administrator rights: disks are opened
//! without the right to read or write their contents. Only the disk's own descriptions and counters
//! are asked for, and nothing is sent that changes a disk.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::mem::offset_of;

use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
    GetLogicalDrives, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, DISK_EXTENT, DISK_GEOMETRY_EX,
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_STORAGE_PREDICT_FAILURE, IOCTL_STORAGE_QUERY_PROPERTY,
    ProtocolTypeAta, ProtocolTypeNvme, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_ID,
    STORAGE_PROPERTY_QUERY, STORAGE_PROTOCOL_DATA_DESCRIPTOR, STORAGE_PROTOCOL_SPECIFIC_DATA,
    STORAGE_PROTOCOL_TYPE, STORAGE_TEMPERATURE_DATA_DESCRIPTOR, STORAGE_TEMPERATURE_INFO,
    StorageAdapterProtocolSpecificProperty, StorageDeviceProperty,
    StorageDeviceProtocolSpecificProperty, StorageDeviceSeekPenaltyProperty,
    StorageDeviceTemperatureProperty, VOLUME_DISK_EXTENTS,
};
use windows::Win32::System::Power::GetDevicePowerState;
use windows::core::{BOOL, PCWSTR};

use super::{OwnedHandle, as_bytes, error, wide};
use crate::layout;
pub use crate::layout::{DriveDescription, DriveTemperature};

// The offsets that `layout` uses.
const _: () = {
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, VendorIdOffset) == 12);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset) == 16);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductRevisionOffset) == 20);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, SerialNumberOffset) == 24);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType) == 28);
    assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, RawDeviceProperties) == 36);
    assert!(offset_of!(STORAGE_PROPERTY_QUERY, AdditionalParameters) == 8);
    assert!(offset_of!(STORAGE_PROTOCOL_DATA_DESCRIPTOR, ProtocolSpecificData) == 8);
    assert!(offset_of!(STORAGE_PROTOCOL_SPECIFIC_DATA, ProtocolDataOffset) == 16);
    assert!(offset_of!(STORAGE_PROTOCOL_SPECIFIC_DATA, ProtocolDataLength) == 20);
    assert!(size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>() == 40);
    assert!(offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty) == 8);
    assert!(offset_of!(DISK_GEOMETRY_EX, DiskSize) == 24);
    assert!(offset_of!(VOLUME_DISK_EXTENTS, Extents) == 8);
    assert!(size_of::<DISK_EXTENT>() == 24);
    assert!(offset_of!(DISK_EXTENT, DiskNumber) == 0);
    assert!(offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, WarningTemperature) == 10);
    assert!(offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, InfoCount) == 12);
    assert!(offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, TemperatureInfo) == 24);
    assert!(offset_of!(STORAGE_TEMPERATURE_INFO, Temperature) == 2);
};

/// Size of a page of an `NVMe` description.
const IDENTIFY: usize = 4096;
/// Size of an ATA sector, and of both kinds of health report.
const SECTOR: usize = 512;

/// A disk or volume, opened without access to its contents.
pub struct Drive(OwnedHandle);

impl Drive {
    /// Opens the disk with this number, as the Windows disk management counts them.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such disk.
    pub fn open(number: u32) -> io::Result<Self> {
        Self::at(&format!(r"\\.\PhysicalDrive{number}"))
    }

    fn at(path: &str) -> io::Result<Self> {
        let path = wide(path);
        // SAFETY: the path ends with a zero and outlives the call.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                // No access to the contents. Asking for it would need administrator rights.
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .map_err(error)?;
        Ok(Self(OwnedHandle(handle)))
    }

    /// Whether the disk is switched on. Asking does not wake it up.
    #[must_use]
    pub fn is_awake(&self) -> bool {
        let mut on = BOOL(0);
        // SAFETY: the handle is open and `on` outlives the call.
        let known = unsafe { GetDevicePowerState(self.0.0, &raw mut on) };
        !known.as_bool() || on.as_bool()
    }

    /// Maker, model, serial number and connection, which Windows keeps in memory.
    ///
    /// # Errors
    ///
    /// Returns an error if Windows refuses.
    pub fn description(&self) -> io::Result<DriveDescription> {
        let answer = self.property(StorageDeviceProperty, 1024)?;
        layout::drive_description(answer.bytes()).ok_or_else(incomplete)
    }

    /// Whether it has moving parts, if Windows knows.
    #[must_use]
    pub fn spins(&self) -> Option<bool> {
        let answer = self.property(StorageDeviceSeekPenaltyProperty, 16).ok()?;
        answer.bytes().get(8).map(|byte| *byte != 0)
    }

    /// Size in bytes.
    #[must_use]
    pub fn capacity(&self) -> Option<u64> {
        let answer = self.ask(IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 256).ok()?;
        let size = answer.bytes().get(24..32)?.try_into().ok()?;
        u64::try_from(i64::from_ne_bytes(size)).ok()
    }

    /// Temperature, if Windows or the disk's driver knows it.
    #[must_use]
    pub fn temperature(&self) -> DriveTemperature {
        self.property(StorageDeviceTemperatureProperty, 1024)
            .ok()
            .and_then(|answer| layout::drive_temperature(answer.bytes()))
            .unwrap_or_default()
    }

    /// The description of an `NVMe` controller, 4096 bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if this is no `NVMe` disk or its driver does not pass questions on.
    pub fn nvme_identify(&self) -> io::Result<Vec<u8>> {
        let property = StorageAdapterProtocolSpecificProperty;
        self.protocol(property, ProtocolTypeNvme, [1, 1, 0], IDENTIFY)
    }

    /// The health log of an `NVMe` disk, 512 bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if this is no `NVMe` disk or its driver does not pass questions on.
    pub fn nvme_health(&self) -> io::Result<Vec<u8>> {
        let property = StorageDeviceProtocolSpecificProperty;
        self.protocol(property, ProtocolTypeNvme, [2, 2, 0], SECTOR)
    }

    /// The description of an ATA disk, 512 bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if this is no ATA disk or its driver does not pass questions on.
    pub fn ata_identify(&self) -> io::Result<Vec<u8>> {
        let property = StorageDeviceProtocolSpecificProperty;
        self.protocol(property, ProtocolTypeAta, [1, 0, 0], SECTOR)
    }

    /// One page of a log of an ATA disk, 512 bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if this is no ATA disk or its driver does not pass questions on.
    pub fn ata_log(&self, log: u8, page: u8) -> io::Result<Vec<u8>> {
        let property = StorageDeviceProtocolSpecificProperty;
        let question = [2, u32::from(log), u32::from(page)];
        self.protocol(property, ProtocolTypeAta, question, SECTOR)
    }

    /// Whether the disk expects to fail soon, and its health data of 512 bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if the disk does not support this, as `NVMe` and most USB disks.
    pub fn failure_prediction(&self) -> io::Result<(bool, Vec<u8>)> {
        let answer = self.ask(IOCTL_STORAGE_PREDICT_FAILURE, &[], 4 + SECTOR)?;
        let (predicted, data) = answer.bytes().split_at_checked(4).ok_or_else(incomplete)?;
        Ok((predicted.iter().any(|byte| *byte != 0), data.to_vec()))
    }

    fn property(&self, property: STORAGE_PROPERTY_ID, size: usize) -> io::Result<Answer> {
        // The second number asks for the value itself.
        let query = [property.0.cast_unsigned(), 0, 0];
        self.ask(IOCTL_STORAGE_QUERY_PROPERTY, &query, size)
    }

    /// Passes a question on to the disk: a kind of data, and two numbers that depend on it.
    fn protocol(
        &self,
        property: STORAGE_PROPERTY_ID,
        protocol: STORAGE_PROTOCOL_TYPE,
        [kind, value, detail]: [u32; 3],
        size: usize,
    ) -> io::Result<Vec<u8>> {
        const HEADER: usize = size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>();
        let query = [
            property.0.cast_unsigned(),
            0,
            protocol.0.cast_unsigned(),
            kind,
            value,
            detail,
            HEADER as u32,
            size as u32,
            0,
            0,
            0,
            0,
        ];
        let answer = self.ask(IOCTL_STORAGE_QUERY_PROPERTY, &query, 8 + HEADER + size)?;
        let data = layout::protocol_data(answer.bytes()).ok_or_else(incomplete)?;
        Ok(data.to_vec())
    }

    /// Sends one question with room for an answer of `size` bytes.
    fn ask(&self, code: u32, question: &[u32], size: usize) -> io::Result<Answer> {
        // Some drivers expect that the question has as much room as the answer.
        let mut input = vec![0_u32; size.div_ceil(4).max(question.len())];
        input[..question.len()].copy_from_slice(question);
        let mut output = vec![0_u64; size.div_ceil(8)];
        let mut length = 0;
        let sent = (!question.is_empty()).then_some(input.as_ptr().cast::<c_void>());
        let sent_size = sent.map_or(0, |_| size_of_val(input.as_slice()));
        // SAFETY: the handle is open, both buffers have the given sizes and outlive the call, which
        // ends before it returns because the handle was not opened for overlapped use.
        unsafe {
            DeviceIoControl(
                self.0.0,
                code,
                sent,
                sent_size as u32,
                Some(output.as_mut_ptr().cast::<c_void>()),
                size_of_val(output.as_slice()) as u32,
                Some(&raw mut length),
                None,
            )
        }
        .map_err(error)?;
        Ok(Answer {
            buffer: output,
            length: length as usize,
        })
    }
}

struct Answer {
    buffer: Vec<u64>,
    length: usize,
}

impl Answer {
    fn bytes(&self) -> &[u8] {
        as_bytes(&self.buffer, self.length)
    }
}

fn incomplete() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "incomplete answer")
}

/// The drive letters of this computer's own disks, each with the numbers of its disks.
#[must_use]
pub fn volumes() -> Vec<(char, Vec<u32>)> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    // SAFETY: has no arguments.
    let letters = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(index, _)| letters & (1 << index) != 0)
        .filter_map(|(_, letter)| {
            let root = wide(&format!(r"{letter}:\"));
            // SAFETY: the path ends with a zero and outlives the call.
            let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
            // Network drives are left out, because asking them can take long.
            if !matches!(kind, REMOVABLE | FIXED) {
                return None;
            }
            let volume = Drive::at(&format!(r"\\.\{letter}:")).ok()?;
            let answer = volume
                .ask(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], 1024)
                .ok()?;
            Some((letter, layout::volume_disks(answer.bytes())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_disks_say_is_consistent() {
        assert!(Drive::open(9_999).is_err());
        let disks: Vec<u32> = (0..32).filter(|n| Drive::open(*n).is_ok()).collect();
        for number in &disks {
            let drive = Drive::open(*number).expect("was there just now");
            // Wine and some virtual disks answer none of these. Real ones must not disagree.
            if let (Ok(log), Ok(identify)) = (drive.nvme_health(), drive.nvme_identify()) {
                assert_eq!((log.len(), identify.len()), (SECTOR, IDENTIFY));
            }
            if let Ok((_, data)) = drive.failure_prediction() {
                assert_eq!(data.len(), SECTOR);
            }
            if let Some(size) = drive.capacity() {
                assert!(size > 0);
            }
            println!(
                "disk {number}: {:?}, spins {:?}, {:?}, awake {}",
                drive.description().map(|it| it.bus),
                drive.spins(),
                drive.temperature(),
                drive.is_awake(),
            );
        }
        for (letter, numbers) in volumes() {
            println!("{letter}: {numbers:?}");
        }
    }
}
