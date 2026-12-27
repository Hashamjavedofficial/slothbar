//! Starts a program with administrator rights, after Windows has asked the user.
#![allow(unsafe_code)]

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetProcessId};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, SW_HIDE,
};
use windows::core::{PCWSTR, w};

use super::{OwnedHandle, error, wide};

/// A program that was started with administrator rights.
pub struct ElevatedProcess {
    handle: OwnedHandle,
    id: u32,
}

impl ElevatedProcess {
    /// Its process id, which stays reserved while this value lives.
    #[must_use]
    pub const fn id(&self) -> u32 {
        self.id
    }

    /// Stands in for a helper in tests, without a prompt.
    #[cfg(test)]
    pub(super) fn own_process(id: u32) -> Self {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
        // SAFETY: opens this process, which exists.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, std::process::id()) };
        Self {
            handle: OwnedHandle(handle.expect("opens")),
            id,
        }
    }

    /// A process that has ended already.
    #[cfg(test)]
    pub(super) fn ended() -> Self {
        use std::os::windows::io::IntoRawHandle;
        use std::process::{Command, Stdio};
        // This test program lists its tests and ends.
        let mut child = Command::new(std::env::current_exe().expect("has a path"))
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()
            .expect("starts");
        child.wait().expect("ends");
        let id = child.id();
        Self {
            handle: OwnedHandle(HANDLE(child.into_raw_handle())),
            id,
        }
    }

    pub(super) const fn handle(&self) -> HANDLE {
        self.handle.0
    }
}

/// Starts `program` without a window. Blocks until the user has answered the prompt.
///
/// `argument` is passed as it is, so it must not contain spaces or quotes.
///
/// # Errors
///
/// Returns the Windows error 1223 if the user declined.
pub fn start(program: &Path, argument: &str) -> io::Result<ElevatedProcess> {
    // SAFETY: has no pointers. Windows recommends this before it opens a program.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let result = execute(program, argument);
    if com.is_ok() {
        // SAFETY: matches the successful call above on this thread.
        unsafe { CoUninitialize() };
    }
    result
}

fn execute(program: &Path, argument: &str) -> io::Result<ElevatedProcess> {
    let program: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    let argument = wide(argument);
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Wait here for the answer, keep the process handle, and leave errors to the caller.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        hwnd: own_foreground_window(),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(argument.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: every text ends with a zero and outlives the call.
    unsafe { ShellExecuteExW(&mut request) }.map_err(error)?;
    if request.hProcess.is_invalid() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let handle = OwnedHandle(request.hProcess);
    // SAFETY: the handle is open.
    let id = unsafe { GetProcessId(handle.0) };
    if id == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(ElevatedProcess { handle, id })
}

/// The active window, if it is ours. Windows shows the prompt in front only with an owner;
/// otherwise it can end up as a flashing icon in the taskbar.
fn own_foreground_window() -> HWND {
    let mut owner = 0;
    // SAFETY: reads properties of a window, which may be gone by now, into a live variable.
    unsafe {
        let window = GetForegroundWindow();
        GetWindowThreadProcessId(window, Some(&mut owner));
        if owner == GetCurrentProcessId() {
            window
        } else {
            HWND::default()
        }
    }
}
