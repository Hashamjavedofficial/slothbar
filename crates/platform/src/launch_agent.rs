//! Start at sign-in on macOS, through a launch agent in the user's library folder.
//!
//! macOS lists it under Login Items, where the user can switch it off. That switch is stored
//! elsewhere and is not visible here.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::ShellError;
use crate::autostart::{Autostart, AutostartState, BACKGROUND_ARGUMENT};
use crate::unix::replace_file;

const LABEL: &str = "io.github.hashamjavedofficial.SlothBar";

/// The launch agent of the current user.
pub struct LaunchAgent {
    path: PathBuf,
    contents: String,
}

impl LaunchAgent {
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "used on macOS"))]
    pub fn new(executable: &Path) -> Result<Self, ShellError> {
        let home = std::env::home_dir()
            .ok_or_else(|| ShellError::System("no home folder was found".to_owned()))?;
        Self::in_folder(&home.join("Library/LaunchAgents"), executable)
    }

    fn in_folder(folder: &Path, executable: &Path) -> Result<Self, ShellError> {
        // macOS runs a downloaded application from a random folder until the user moves it.
        if executable
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
        {
            return Err(ShellError::System(
                "move SlothBar to the Applications folder and open it again".to_owned(),
            ));
        }
        let executable = executable
            .to_str()
            .filter(|path| !path.contains(char::is_control))
            .ok_or_else(|| {
                ShellError::System("the program's path contains unusual characters".to_owned())
            })?
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        Ok(Self {
            path: folder.join(format!("{LABEL}.plist")),
            contents: format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{executable}</string>
		<string>{BACKGROUND_ARGUMENT}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
</dict>
</plist>
"#
            ),
        })
    }
}

impl Autostart for LaunchAgent {
    fn state(&self) -> Result<AutostartState, ShellError> {
        match fs::read_to_string(&self.path) {
            Ok(contents) if contents == self.contents => Ok(AutostartState::Enabled),
            Ok(_) => Ok(AutostartState::EnabledElsewhere),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(AutostartState::Disabled),
            Err(error) => Err(ShellError::System(error.to_string())),
        }
    }

    fn set(&self, enabled: bool) -> Result<(), ShellError> {
        // The file takes effect at the next sign-in. Loading it now would start a second copy.
        let result = if enabled {
            replace_file(&self.path, &self.contents)
        } else {
            match fs::remove_file(&self.path) {
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                result => result,
            }
        };
        result.map_err(|error| ShellError::System(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_repairs_and_removes_the_agent() {
        let folder = tempfile::tempdir().expect("creates a folder");
        let folder = folder.path().join("LaunchAgents");
        let agent = |path: &str| LaunchAgent::in_folder(&folder, Path::new(path)).expect("valid");
        let (old, new) = (agent("/Volumes/SlothBar/a"), agent("/Applications/R&D/a"));
        assert_eq!(new.state().expect("reads"), AutostartState::Disabled);
        old.set(true).expect("writes");
        assert_eq!(
            new.state().expect("reads"),
            AutostartState::EnabledElsewhere
        );
        new.set(true).expect("writes");
        assert_eq!(new.state().expect("reads"), AutostartState::Enabled);
        let text = fs::read_to_string(&new.path).expect("reads");
        assert!(text.contains("<string>/Applications/R&amp;D/a</string>"));
        new.set(false).expect("removes");
        new.set(false).expect("removing nothing is fine");
        assert_eq!(new.state().expect("reads"), AutostartState::Disabled);
    }

    #[test]
    fn refuses_a_temporary_location() {
        let path = Path::new("/private/var/folders/x/AppTranslocation/1/d/SlothBar.app/a");
        assert!(LaunchAgent::in_folder(Path::new("/tmp"), path).is_err());
    }
}
