//! The process list, read with one system call.
//!
//! This is the list Task Manager uses. It includes processes of other users and protected
//! processes, needs no handle per process and gives the start time of each.
#![allow(unsafe_code)]

use std::io;

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::STATUS_INFO_LENGTH_MISMATCH;

pub use crate::layout::ProcessEntry;
use crate::layout::processes;

/// The latest process list. Keeps its buffer between calls.
#[derive(Default)]
pub struct ProcessList {
    buffer: Vec<u64>,
    used: usize,
}

impl ProcessList {
    /// Reads the list again.
    ///
    /// # Errors
    ///
    /// Returns the system's error. The list is then empty.
    pub fn refresh(&mut self) -> io::Result<()> {
        self.used = 0;
        if self.buffer.is_empty() {
            self.buffer.resize(32 * 1024, 0);
        }
        // Processes can start between two attempts, so allow a few.
        for _ in 0..8 {
            let size = u32::try_from(size_of_val(&*self.buffer)).unwrap_or(u32::MAX);
            let mut needed = 0;
            // SAFETY: the buffer is writable, aligned to 8 bytes and `size` bytes long.
            let status = unsafe {
                NtQuerySystemInformation(
                    SystemProcessInformation,
                    self.buffer.as_mut_ptr().cast(),
                    size,
                    &mut needed,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                let needed = (needed.max(size) as usize).div_ceil(8);
                self.buffer.resize(needed + needed / 8 + 1024, 0);
                continue;
            }
            if status.is_err() {
                return Err(super::status_error(status));
            }
            self.used = needed as usize;
            return Ok(());
        }
        Err(io::Error::other("the process list keeps growing"))
    }

    /// Calls `each` for every process, with its executable name. `name` is reused, so copy it.
    pub fn for_each(&self, mut each: impl FnMut(ProcessEntry, &str)) {
        let mut name = String::new();
        processes(
            super::as_bytes(&self.buffer, self.used),
            self.buffer.as_ptr().addr(),
            |entry, utf16| {
                name.clear();
                let units = utf16
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_ne_bytes([pair[0], pair[1]]));
                name.extend(
                    char::decode_utf16(units)
                        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)),
                );
                each(entry, &name);
            },
        );
    }

    /// Frees the buffer, which can be a megabyte or more.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_this_process() {
        let mut list = ProcessList::default();
        list.refresh().expect("reads the process list");
        let mut own = None;
        list.for_each(|entry, name| {
            if entry.pid == std::process::id() {
                own = Some((entry, name.to_owned()));
            }
        });
        let (entry, name) = own.expect("lists this process");
        assert!(name.ends_with(".exe"), "{name}");
        assert!(entry.threads > 0);
        assert!(entry.working_set > 0);
        assert!(entry.started_at() > 1_700_000_000);
    }
}
