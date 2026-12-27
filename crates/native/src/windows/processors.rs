//! Processor layout and use.
#![allow(unsafe_code)]

use std::io;

use windows::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS, SystemProcessorPerformanceInformation,
};
use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationProcessorCore,
};
use windows::Win32::System::Threading::{GetActiveProcessorCount, GetActiveProcessorGroupCount};

pub use crate::layout::ProcessorTimes;

/// The time each logical processor has spent, in processor order.
///
/// This needs no performance counters, which can be missing or damaged.
///
/// # Errors
///
/// Returns the system's error.
pub fn times() -> io::Result<Vec<ProcessorTimes>> {
    // The bindings lack this one.
    windows::core::link!("ntdll.dll" "system" fn NtQuerySystemInformationEx(
        class: SYSTEM_INFORMATION_CLASS,
        input: *const core::ffi::c_void,
        input_length: u32,
        output: *mut core::ffi::c_void,
        output_length: u32,
        returned: *mut u32,
    ) -> NTSTATUS);

    // SAFETY: has no preconditions.
    let groups = unsafe { GetActiveProcessorGroupCount() };
    let mut found = Vec::new();
    for group in 0..groups.max(1) {
        // SAFETY: has no preconditions.
        let count = unsafe { GetActiveProcessorCount(group) } as usize;
        // Six numbers of 8 bytes for each processor.
        let mut buffer = vec![0_u64; count * 6];
        let size = u32::try_from(size_of_val(&*buffer)).map_err(io::Error::other)?;
        let mut used = 0;
        let output = buffer.as_mut_ptr().cast();
        let status = if groups > 1 {
            // SAFETY: the input is a readable group number of 2 bytes. The output is writable,
            // aligned to 8 bytes and `size` bytes long.
            unsafe {
                NtQuerySystemInformationEx(
                    SystemProcessorPerformanceInformation,
                    (&raw const group).cast(),
                    size_of_val(&group) as u32,
                    output,
                    size,
                    &mut used,
                )
            }
        } else {
            // SAFETY: the output is writable, aligned to 8 bytes and `size` bytes long.
            unsafe {
                NtQuerySystemInformation(
                    SystemProcessorPerformanceInformation,
                    output,
                    size,
                    &mut used,
                )
            }
        };
        if status.is_err() {
            return Err(super::status_error(status));
        }
        let used = (used as usize).min(size as usize);
        found.extend(crate::layout::processor_times(super::as_bytes(
            &buffer, used,
        )));
    }
    Ok(found)
}

/// The efficiency class of each logical processor. A higher class is faster and uses more power.
/// On a processor with one kind of core, all classes are equal.
///
/// # Errors
///
/// Returns the system's error.
pub fn efficiency_classes() -> io::Result<Vec<u8>> {
    let mut size = 0;
    // SAFETY: without a buffer, the call only writes the size. It reports that as an error.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut size) };
    let mut buffer = vec![0_u64; (size as usize).div_ceil(8)];
    // SAFETY: the buffer is writable, aligned to 8 bytes and at least `size` bytes long.
    unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
        )
    }
    .map_err(super::error)?;
    Ok(crate::layout::efficiency_classes(super::as_bytes(
        &buffer,
        size as usize,
    )))
}

#[cfg(test)]
mod tests {
    #[test]
    fn covers_every_processor() {
        let classes = super::efficiency_classes().expect("reads the processor layout");
        let processors = std::thread::available_parallelism().expect("has processors");
        assert!(classes.len() >= processors.get());
    }

    #[test]
    fn times_grow_on_every_processor() {
        let before = super::times().expect("reads the times");
        let processors = std::thread::available_parallelism().expect("has processors");
        assert!(before.len() >= processors.get());
        std::thread::sleep(std::time::Duration::from_millis(200));
        let after = super::times().expect("reads the times");
        assert_eq!(before.len(), after.len());
        for (before, after) in before.iter().zip(&after) {
            assert!(after.total > before.total, "{before:?} {after:?}");
            assert!(after.idle >= before.idle && after.idle <= after.total);
        }
    }
}
