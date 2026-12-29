//! Starting at sign-in from a Windows app package.
//!
//! A package cannot use the `Run` key, because Windows keeps its registry changes to itself. Its
//! manifest declares a task instead, `packaging/windows/AppxManifest.xml`, and Windows lists it
//! under Settings > Apps > Startup.

use std::thread;

use windows::ApplicationModel::{StartupTask as Task, StartupTaskState};
use windows::core::h;

use super::util::system;
use crate::ShellError;
use crate::autostart::{Autostart, AutostartState};

pub(super) struct StartupTask;

impl Autostart for StartupTask {
    fn state(&self) -> Result<AutostartState, ShellError> {
        with_task(|task| Ok(autostart_state(task.State()?)))
    }

    fn set(&self, enabled: bool) -> Result<(), ShellError> {
        if !enabled {
            return with_task(|task| task.Disable());
        }
        refusal(with_task(|task| task.RequestEnableAsync()?.join())?)
            .map_or(Ok(()), |reason| Err(ShellError::System(reason.to_owned())))
    }
}

fn autostart_state(state: StartupTaskState) -> AutostartState {
    match state {
        StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => AutostartState::Enabled,
        _ => AutostartState::Disabled,
    }
}

/// Why the task is still off after SlothBar asked for it.
fn refusal(state: StartupTaskState) -> Option<&'static str> {
    match state {
        StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => None,
        StartupTaskState::DisabledByPolicy => Some("your organization does not allow it"),
        // Windows never overrides what the user chose there.
        _ => Some("turn on SlothBar in Windows, under Settings > Apps > Startup"),
    }
}

/// Runs `work` on a thread of its own. Waiting for an answer on the thread of a window could
/// block the answer.
fn with_task<T: Send>(
    work: impl FnOnce(&Task) -> windows::core::Result<T> + Send,
) -> Result<T, ShellError> {
    thread::scope(|scope| {
        scope
            // The task's name in the manifest.
            .spawn(|| work(&Task::GetAsync(h!("SlothBar"))?.join()?))
            .join()
    })
    .map_err(|_| ShellError::System("Windows did not answer".to_owned()))?
    .map_err(system)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `packaging/windows/check_store_package.ps1` runs this inside the installed package.
    #[test]
    #[ignore = "needs the installed package"]
    fn the_task_can_be_turned_on_and_off() {
        slothbar_native::package::family_name().expect("runs inside the package");
        assert_eq!(
            StartupTask.state().expect("reads"),
            AutostartState::Disabled
        );
        StartupTask.set(true).expect("turns on");
        assert_eq!(StartupTask.state().expect("reads"), AutostartState::Enabled);
        StartupTask.set(false).expect("turns off");
        assert_eq!(
            StartupTask.state().expect("reads"),
            AutostartState::Disabled
        );
    }

    #[test]
    fn a_task_that_stays_off_says_why() {
        for on in [StartupTaskState::Enabled, StartupTaskState::EnabledByPolicy] {
            assert_eq!(autostart_state(on), AutostartState::Enabled);
            assert_eq!(refusal(on), None);
        }
        for off in [
            StartupTaskState::Disabled,
            StartupTaskState::DisabledByUser,
            StartupTaskState::DisabledByPolicy,
        ] {
            assert_eq!(autostart_state(off), AutostartState::Disabled);
            assert!(refusal(off).is_some());
        }
    }
}
