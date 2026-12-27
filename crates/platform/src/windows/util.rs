//! Small helpers for calling Windows.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::ShellError;

/// Text as Windows expects it, with its terminator.
pub(super) fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

/// Text up to its terminator.
pub(super) fn from_wide(text: &[u16]) -> String {
    let end = text.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

/// Copies text into a fixed buffer and always leaves room for the terminator. A character that
/// needs two units is never cut in half.
pub(super) fn copy(text: &str, buffer: &mut [u16]) {
    buffer.fill(0);
    let mut at = 0;
    for character in text.chars() {
        let end = at + character.len_utf16();
        if end >= buffer.len() {
            break;
        }
        character.encode_utf16(&mut buffer[at..end]);
        at = end;
    }
}

pub(super) fn system(error: impl ToString) -> ShellError {
    ShellError::System(error.to_string())
}

/// Keeps COM usable on this thread.
pub(super) struct Com(bool);

impl Com {
    pub(super) fn initialize() -> Self {
        // SAFETY: balanced by `CoUninitialize` on the same thread, because the value is not `Send`
        // in practice: it is created and dropped inside one thread's function.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: the matching initialization succeeded on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_leaves_a_terminator_and_whole_characters() {
        let mut buffer = [1; 4];
        copy("ab😀", &mut buffer);
        assert_eq!(from_wide(&buffer), "ab");
        assert_eq!(buffer[3], 0);
        copy("abc", &mut buffer);
        assert_eq!(from_wide(&buffer), "abc");
    }
}
