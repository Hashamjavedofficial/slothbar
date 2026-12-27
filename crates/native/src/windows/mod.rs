//! Windows interfaces.

pub mod apps;
pub mod counters;
pub mod elevation;
pub mod gpu;
pub mod memory;
pub mod network;
pub mod pipe;
pub mod power;
pub mod processes;
pub mod processors;
pub mod trace;
pub mod wifi;

use std::io;

use windows::Win32::Foundation::{CloseHandle, HANDLE, NTSTATUS, RtlNtStatusToDosError};

/// A kernel handle that is closed when dropped.
struct OwnedHandle(HANDLE);

// SAFETY: kernel handles belong to the process and are valid on every thread.
#[allow(unsafe_code)]
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: this is the only owner of an open handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn error(error: windows::core::Error) -> io::Error {
    io::Error::from(error)
}

/// Turns a status of the native interface into an error with the usual Windows code.
fn status_error(status: NTSTATUS) -> io::Error {
    // SAFETY: converts a number and has no preconditions.
    #[allow(unsafe_code)]
    let code = unsafe { RtlNtStatusToDosError(status) };
    io::Error::from_raw_os_error(code.cast_signed())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Text up to the first zero.
fn text(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// The bytes of a buffer that Windows filled. `u64` elements keep it aligned.
fn as_bytes(buffer: &[u64], length: usize) -> &[u8] {
    let length = length.min(size_of_val(buffer));
    // SAFETY: the range is inside `buffer`, initialized, and any byte is a valid `u8`.
    #[allow(unsafe_code)]
    unsafe {
        std::slice::from_raw_parts(buffer.as_ptr().cast(), length)
    }
}
