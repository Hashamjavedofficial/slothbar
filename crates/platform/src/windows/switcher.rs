//! Keeping small windows out of Alt+Tab.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowTextW, SetWindowLongW,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use super::util::from_wide;

pub(super) fn show_only(main_window: Option<&str>) {
    let mut windows = Vec::<HWND>::new();
    // SAFETY: `collect` matches the expected signature. It gets the address of `windows`, which
    // outlives the call and is not used elsewhere during it.
    unsafe {
        // The result only repeats what `collect` returned.
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(collect),
            LPARAM(&raw mut windows as isize),
        );
    }
    for window in windows {
        // SAFETY: these calls accept any window handle, and fail for one that is gone.
        let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) }.cast_unsigned();
        let Some(hidden) = hidden_style(style) else {
            continue;
        };
        if main_window.is_some_and(|main_window| title(window) == main_window) {
            continue;
        }
        // SAFETY: as above. The window belongs to this thread, and only its style changes.
        unsafe { SetWindowLongW(window, GWL_EXSTYLE, hidden.cast_signed()) };
    }
}

/// The style that keeps a window out of Alt+Tab, or `None` for one that never asked to be in it.
fn hidden_style(style: u32) -> Option<u32> {
    (style & WS_EX_APPWINDOW.0 != 0).then_some(style & !WS_EX_APPWINDOW.0 | WS_EX_TOOLWINDOW.0)
}

fn title(window: HWND) -> String {
    let mut text = [0; 64];
    // SAFETY: the buffer outlives the call, which gets its length.
    unsafe { GetWindowTextW(window, &mut text) };
    from_wide(&text)
}

unsafe extern "system" fn collect(window: HWND, windows: LPARAM) -> BOOL {
    // SAFETY: `show_only` passes the address of its list and waits for this call.
    unsafe { (*(windows.0 as *mut Vec<HWND>)).push(window) };
    true.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_windows_that_ask_for_alt_tab_change() {
        // The styles of an overlay on Windows 11, and of the strip.
        assert_eq!(hidden_style(0x0004_0118), Some(0x0000_0198));
        assert_eq!(hidden_style(0x0808_0088), None);
        assert_eq!(hidden_style(0x0000_0198), None);
    }
}
