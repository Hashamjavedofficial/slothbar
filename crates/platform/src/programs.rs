//! Ending other programs, after the user has confirmed it.
//!
//! No rights are asked for, so a program of another user or one that runs as administrator stays
//! out of reach. Programs that the session needs are refused, whatever the caller says.

use slothbar_core::ending::{EndRefusal, EndRequest, Ending};
use slothbar_core::sample::ProcessKey;

use crate::os;

/// Whether the user may be offered to end this process. It looks only at the id and the name, so
/// that it is cheap enough for every row of a list. [`end`] checks more.
#[must_use]
pub fn may_end(process: ProcessKey, name: &str) -> bool {
    process.pid != 0 && process.pid != std::process::id() && !is_needed(name)
}

/// Ends the processes of a request. Ones that are gone already count as ended.
///
/// It returns once the system has accepted the request, and the program can take longer to go.
///
/// # Errors
///
/// Returns why nothing or only a part was ended. A protected process among them stops the request
/// before anything has happened.
pub fn end(request: &EndRequest) -> Result<(), EndRefusal> {
    if request
        .processes
        .iter()
        .any(|process| matches!(process.pid, 0) || process.pid == std::process::id())
    {
        return Err(EndRefusal::Protected);
    }
    match request.how {
        Ending::Ask => os::programs::ask(&request.processes),
        Ending::Force => os::programs::force(&request.processes),
    }
}

/// Whether the session ends or the desktop breaks without the program called `name`.
pub(crate) fn is_needed(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    os::programs::NEEDED.iter().any(|needed| {
        needed
            .strip_suffix('*')
            .map_or(name == *needed, |start| name.starts_with(start))
    })
}

#[cfg(test)]
mod tests {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    use std::process::{Child, Command};

    use super::*;

    #[test]
    fn slothbar_never_ends_itself() {
        let own = ProcessKey {
            pid: std::process::id(),
            start: 1,
        };
        assert!(!may_end(own, "anything"));
        for how in [Ending::Ask, Ending::Force] {
            let processes = vec![own];
            assert_eq!(
                end(&EndRequest { processes, how }),
                Err(EndRefusal::Protected)
            );
        }
    }

    #[test]
    fn programs_that_the_session_needs_are_not_offered() {
        let key = ProcessKey {
            pid: 4242,
            start: 1,
        };
        #[cfg(windows)]
        let needed = ["explorer.exe", "CSRSS.EXE", "dwm.exe", "System"];
        #[cfg(target_os = "linux")]
        let needed = ["systemd", "gnome-shell", "Xorg", "kwin_wayland"];
        #[cfg(target_os = "macos")]
        let needed = ["launchd", "WindowServer", "loginwindow", "Finder"];
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        for name in needed {
            assert!(!may_end(key, name), "{name}");
        }
        assert!(may_end(key, "chrome.exe"));
        assert!(may_end(key, "explorer-like"));
    }

    /// A program that does nothing for a minute.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn sleeper() -> Child {
        #[cfg(windows)]
        let (program, arguments) = ("ping", ["-n", "60", "127.0.0.1"].as_slice());
        #[cfg(not(windows))]
        let (program, arguments) = ("sleep", ["60"].as_slice());
        Command::new(program)
            .args(arguments)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("starts")
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn key_of(child: &Child) -> ProcessKey {
        let pid = child.id();
        ProcessKey {
            pid,
            start: os::programs::started(pid).expect("runs"),
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_program_is_ended_at_once() {
        let mut children = [sleeper(), sleeper()];
        let request = EndRequest {
            processes: children.iter().map(key_of).collect(),
            how: Ending::Force,
        };
        assert_eq!(end(&request), Ok(()));
        for child in &mut children {
            assert!(!child.wait().expect("ends").success());
        }
        // It has ended, which is what was asked for.
        assert_eq!(end(&request), Ok(()));
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn another_program_with_the_same_id_is_left_alone() {
        let mut child = sleeper();
        let mut key = key_of(&child);
        key.start -= 1;
        for how in [Ending::Ask, Ending::Force] {
            let processes = vec![key];
            assert_eq!(end(&EndRequest { processes, how }), Ok(()));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(child.try_wait().expect("can be asked").is_none());
        child.kill().expect("ends");
        child.wait().expect("ends");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_asked_to_close() {
        use std::os::unix::process::ExitStatusExt;

        let mut child = sleeper();
        let processes = vec![key_of(&child)];
        let how = Ending::Ask;
        assert_eq!(end(&EndRequest { processes, how }), Ok(()));
        assert_eq!(child.wait().expect("ends").signal(), Some(libc::SIGTERM));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_of_the_system_is_refused() {
        let first = ProcessKey {
            pid: 1,
            start: os::programs::started(1).unwrap_or(0),
        };
        let processes = vec![first];
        let how = Ending::Ask;
        assert_eq!(
            end(&EndRequest { processes, how }),
            Err(EndRefusal::Protected)
        );
    }
}
