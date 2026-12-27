//! Start at sign-in through an entry in the user's `autostart` folder, which GNOME, KDE Plasma,
//! Xfce and other desktops read.

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::ShellError;
use crate::autostart::{Autostart, AutostartState, BACKGROUND_ARGUMENT};
use crate::unix::replace_file;

/// The autostart entry of the current user.
pub struct DesktopEntry {
    path: PathBuf,
    program: String,
    command: String,
}

impl DesktopEntry {
    pub fn new(executable: &Path) -> Result<Self, ShellError> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::home_dir().map(|home| home.join(".config")))
            .ok_or_else(|| ShellError::System("no home folder was found".to_owned()))?;
        let app_image = std::env::var_os("APPIMAGE");
        let mounted_at = std::env::var_os("APPDIR");
        let program = stable_path(executable, app_image.as_deref(), mounted_at.as_deref());
        Self::in_folder(&config.join("autostart"), program)
    }

    fn in_folder(folder: &Path, program: &Path) -> Result<Self, ShellError> {
        Ok(Self {
            path: folder.join("slothbar.desktop"),
            command: format!("{} {BACKGROUND_ARGUMENT}", quote(program)?),
            // `quote` has refused paths that are not text.
            program: program.to_string_lossy().replace('\\', r"\\"),
        })
    }
}

/// An AppImage runs from a mount whose path changes every time, so its own file is started instead.
fn stable_path<'a>(
    executable: &'a Path,
    app_image: Option<&'a OsStr>,
    mounted_at: Option<&OsStr>,
) -> &'a Path {
    match (app_image, mounted_at) {
        (Some(app_image), Some(mounted_at)) if executable.starts_with(mounted_at) => {
            Path::new(app_image)
        }
        _ => executable,
    }
}

/// Quotes a program for the `Exec` key.
fn quote(program: &Path) -> Result<String, ShellError> {
    let program = program
        .to_str()
        .filter(|program| !program.contains(char::is_control))
        .ok_or_else(|| {
            ShellError::System("the program's path contains unusual characters".to_owned())
        })?;
    let mut quoted = String::from("\"");
    for character in program.chars() {
        match character {
            // The format unescapes twice: once for any value and once for quoted arguments.
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str(r"\\");
                quoted.push(character);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    Ok(quoted)
}

impl Autostart for DesktopEntry {
    fn state(&self) -> Result<AutostartState, ShellError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(AutostartState::Disabled);
            }
            Err(error) => return Err(ShellError::System(error.to_string())),
        };
        let value = |key: &str| {
            text.lines()
                .filter_map(|line| line.split_once('='))
                .find(|(found, _)| found.trim() == key)
                .map(|(_, value)| value.trim())
        };
        // Desktop settings switch an entry off with one of these instead of deleting it.
        let off =
            value("Hidden") == Some("true") || value("X-GNOME-Autostart-enabled") == Some("false");
        Ok(match value("Exec") {
            _ if off => AutostartState::Disabled,
            Some(command) if command == self.command => AutostartState::Enabled,
            _ => AutostartState::EnabledElsewhere,
        })
    }

    fn set(&self, enabled: bool) -> Result<(), ShellError> {
        let result = if enabled {
            // Desktops skip the entry when the program in `TryExec` was deleted.
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName=SlothBar\nComment=Desktop monitor\n\
                 TryExec={}\nExec={}\nIcon=slothbar\nTerminal=false\n\
                 X-GNOME-Autostart-enabled=true\n",
                self.program, self.command
            );
            replace_file(&self.path, &entry)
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
    fn follows_changes_made_elsewhere() {
        let folder = tempfile::tempdir().expect("creates a folder");
        let folder = folder.path().join("autostart");
        let entry = DesktopEntry::in_folder(&folder, Path::new("/opt/a/slothbar")).expect("valid");
        let state = |entry: &DesktopEntry| entry.state().expect("reads");
        assert_eq!(state(&entry), AutostartState::Disabled);
        entry.set(false).expect("removing nothing is fine");

        entry.set(true).expect("writes");
        assert_eq!(state(&entry), AutostartState::Enabled);
        let moved = DesktopEntry::in_folder(&folder, Path::new("/opt/b/slothbar")).expect("valid");
        assert_eq!(state(&moved), AutostartState::EnabledElsewhere);

        let text = fs::read_to_string(&entry.path).expect("reads");
        fs::write(&entry.path, format!("{text}Hidden=true\n")).expect("writes");
        assert_eq!(state(&entry), AutostartState::Disabled);
        entry.set(true).expect("writes");
        assert_eq!(state(&entry), AutostartState::Enabled);
        entry.set(false).expect("removes");
        assert_eq!(state(&entry), AutostartState::Disabled);
    }

    #[test]
    fn quotes_special_characters() {
        let quoted = |path: &str| quote(Path::new(path)).expect("valid");
        assert_eq!(
            quoted("/opt/My Apps/slothbar"),
            r#""/opt/My Apps/slothbar""#
        );
        assert_eq!(quoted("/a$b%c"), r#""/a\\$b%%c""#);
        assert!(quote(Path::new("/a\nExec=evil")).is_err());
    }

    #[test]
    fn an_app_image_starts_from_its_own_file() {
        let (image, mount) = (
            OsStr::new("/home/u/SlothBar.AppImage"),
            OsStr::new("/tmp/m"),
        );
        let inside = Path::new("/tmp/m/usr/bin/slothbar");
        assert_eq!(
            stable_path(inside, Some(image), Some(mount)),
            Path::new(image)
        );
        // Another AppImage started this one, so its variables say nothing about SlothBar.
        let outside = Path::new("/usr/bin/slothbar");
        assert_eq!(stable_path(outside, Some(image), Some(mount)), outside);
    }
}
