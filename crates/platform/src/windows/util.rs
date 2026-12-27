//! Small helpers for calling Windows.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext,
};

use crate::ShellError;

/// A kernel object that is closed when dropped.
pub(super) struct Owned(pub(super) HANDLE);

// SAFETY: kernel handles belong to the process, not to a thread.
unsafe impl Send for Owned {}
// SAFETY: as above, and the kernel synchronizes every use.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is open and nothing else closes it.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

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

/// Makes physical pixels the default for every thread and window of this process.
pub(super) fn use_physical_pixels_everywhere() {
    // SAFETY: a constant is passed. The call fails without effect if a manifest or an earlier call
    // has already decided.
    let result =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if let Err(error) = result {
        tracing::debug!(%error, "the scaling mode was already set");
    }
}

/// Reports positions on this thread in physical pixels, whatever the process does by default.
/// Dropping it brings back the earlier mode.
pub(super) struct PhysicalPixels(DPI_AWARENESS_CONTEXT);

impl PhysicalPixels {
    pub(super) fn on_this_thread() -> Self {
        // SAFETY: a constant is passed, and the call changes only this thread.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for PhysicalPixels {
    fn drop(&mut self) {
        // A failed change returned nothing to go back to.
        if !self.0.0.is_null() {
            // SAFETY: the value comes from the same function on this thread.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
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
