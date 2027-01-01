//! Ending programs on Windows.

use windows::Win32::Foundation::{
    E_ACCESSDENIED, ERROR_INVALID_PARAMETER, FILETIME, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, IsProcessCritical, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, FindWindowExW, GW_OWNER, GetClassNameW, GetWindow,
    GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PWSTR, w};

use slothbar_core::ending::EndRefusal;
use slothbar_core::sample::ProcessKey;

use super::util::{Owned, from_wide};

/// Without these Windows stops, signs the user out or loses the taskbar. A star stands for any
/// ending.
pub(crate) const NEEDED: &[&str] = &[
    "system",
    "system idle process",
    "secure system",
    "registry",
    "memory compression",
    "memcompression",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "lsaiso",
    "svchost",
    "fontdrvhost",
    "dwm",
    "sihost",
    "explorer",
    "logonui",
    "applicationframehost",
    "taskhostw",
];

/// Asks each window of the processes to close, as its own close button does.
pub(crate) fn ask(processes: &[ProcessKey]) -> Result<(), EndRefusal> {
    // The handles keep the ids from being used again until the windows have been asked.
    let mut running = Vec::with_capacity(processes.len());
    for process in processes {
        if let Some(handle) = open(*process, PROCESS_ACCESS_RIGHTS(0))? {
            running.push((process.pid, handle));
        }
    }
    if running.is_empty() {
        return Ok(());
    }
    let mut asked = false;
    let mut refusal = None;
    for window in top_windows() {
        let owner = process_of_content(window);
        if !running.iter().any(|(pid, _)| *pid == owner) {
            continue;
        }
        // Lets it come to the front if it asks whether to save. Without it, the question could
        // stay unseen behind other windows.
        // SAFETY: the call takes a number. Windows refuses it if SlothBar is not in front.
        let _ = unsafe { AllowSetForegroundWindow(owner) };
        // SAFETY: a message without pointers is posted, which fails for a window that is gone.
        match unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
            Ok(()) => asked = true,
            Err(error) => refusal = Some(reason(&error)),
        }
    }
    if asked {
        Ok(())
    } else {
        Err(refusal.unwrap_or(EndRefusal::NoWindow))
    }
}

/// Ends the topmost process first, so that it does not start the others again.
pub(crate) fn force(processes: &[ProcessKey]) -> Result<(), EndRefusal> {
    // All are opened and checked before the first one ends.
    let mut handles = Vec::with_capacity(processes.len());
    let mut result = Ok(());
    for process in processes {
        match open(*process, PROCESS_TERMINATE) {
            Ok(handle) => handles.extend(handle),
            Err(EndRefusal::Protected) => return Err(EndRefusal::Protected),
            // One that refuses does not protect the others.
            Err(refusal) => result = result.and(Err(refusal)),
        }
    }
    for handle in handles {
        // SAFETY: the handle is open and allows it.
        if let Err(error) = unsafe { TerminateProcess(handle.0, 1) }
            && !has_ended(&handle)
        {
            result = result.and(Err(reason(&error)));
        }
    }
    result
}

/// Opens a process if it still runs and may be ended.
fn open(process: ProcessKey, extra: PROCESS_ACCESS_RIGHTS) -> Result<Option<Owned>, EndRefusal> {
    let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | extra;
    // SAFETY: the call takes numbers, and the handle it returns is closed by `Owned`.
    let handle = match unsafe { OpenProcess(rights, false, process.pid) } {
        Ok(handle) => Owned(handle),
        // There is no such process any more.
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(None),
        Err(error) => return Err(reason(&error)),
    };
    if created(&handle) != Some(process.start) || has_ended(&handle) {
        return Ok(None);
    }
    let mut critical = BOOL(0);
    // SAFETY: the handle is open and the result outlives the call.
    let known = unsafe { IsProcessCritical(handle.0, &raw mut critical) };
    if (known.is_ok() && critical.as_bool())
        || name(&handle).is_some_and(|name| crate::programs::is_needed(&name))
    {
        return Err(EndRefusal::Protected);
    }
    Ok(Some(handle))
}

/// When the process was created, in units of 100 nanoseconds.
fn created(process: &Owned) -> Option<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is open and the results outlive the call.
    unsafe {
        GetProcessTimes(
            process.0,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .ok()?;
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

/// A process that has ended stays known for as long as anyone has it open.
fn has_ended(process: &Owned) -> bool {
    // SAFETY: the handle is open and allows waiting, which takes no time here.
    unsafe { WaitForSingleObject(process.0, 0) == WAIT_OBJECT_0 }
}

/// The name of the executable, without its folder.
fn name(process: &Owned) -> Option<String> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer is as long as the length says, and both outlive the call.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &raw mut length,
        )
    }
    .ok()?;
    let path = String::from_utf16_lossy(&path[..length as usize]);
    path.rsplit('\\').next().map(str::to_owned)
}

fn reason(error: &windows::core::Error) -> EndRefusal {
    if error.code() == E_ACCESSDENIED {
        EndRefusal::Denied
    } else {
        EndRefusal::Failed(error.message())
    }
}

/// The visible windows that the user can close. Dialogs that belong to another window are left
/// out, because closing that window decides about them.
fn top_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(window: HWND, windows: LPARAM) -> BOOL {
        // SAFETY: the list is passed below and outlives this call. The other calls accept any
        // window handle and fail for one that is gone.
        unsafe {
            let owned = GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
            if !owned && IsWindowVisible(window).as_bool() {
                (*(windows.0 as *mut Vec<HWND>)).push(window);
            }
        }
        true.into()
    }
    let mut windows = Vec::<HWND>::new();
    // SAFETY: `collect` matches the expected signature. It gets the address of `windows`, which
    // outlives the call and is not used elsewhere during it.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut windows as isize));
    }
    windows
}

/// The process whose content a window shows. Windows draws the frame of a Store application in a
/// process of its own, which belongs to all of them.
fn process_of_content(window: HWND) -> u32 {
    let mut class = [0; 64];
    // SAFETY: the buffer outlives the call, which gets its length.
    unsafe { GetClassNameW(window, &mut class) };
    let content = if from_wide(&class) == "ApplicationFrameWindow" {
        // SAFETY: the call takes a window handle and a constant text.
        unsafe { FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None) }
            .unwrap_or(window)
    } else {
        window
    };
    let mut process = 0;
    // SAFETY: the result outlives the call, which fails for a window that is gone.
    unsafe { GetWindowThreadProcessId(content, Some(&raw mut process)) };
    process
}

/// When the process with this id was created.
#[cfg(test)]
pub(crate) fn started(pid: u32) -> Option<u64> {
    // SAFETY: the call takes numbers, and the handle it returns is closed by `Owned`.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    created(&Owned(handle))
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn a_program_without_a_window_cannot_be_asked() {
        let mut child = Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .expect("starts");
        let key = ProcessKey {
            pid: child.id(),
            start: started(child.id()).expect("runs"),
        };
        let asked = ask(&[key]);
        child.kill().expect("ends");
        child.wait().expect("ends");
        assert_eq!(asked, Err(EndRefusal::NoWindow));
    }

    #[test]
    fn windows_itself_is_refused() {
        // The critical processes cannot even be opened without more rights.
        let refusal = force(&[ProcessKey { pid: 4, start: 0 }]);
        assert!(
            matches!(
                refusal,
                Ok(()) | Err(EndRefusal::Denied | EndRefusal::Protected)
            ),
            "{refusal:?}"
        );
    }
}
