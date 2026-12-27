//! Processor layout.
#![allow(unsafe_code)]

use std::io;

use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationProcessorCore,
};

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
}
