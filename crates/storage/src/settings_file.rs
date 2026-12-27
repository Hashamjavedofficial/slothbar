use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

use slothbar_core::settings::Settings;

use crate::StorageError;

/// Loads settings, or the defaults if there is no file yet.
///
/// # Errors
///
/// Returns an error when the file cannot be read or is not valid. Do not save over it without
/// asking the user.
pub fn load_settings(path: &Path) -> Result<Settings, StorageError> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text)
            .map_err(|error| StorageError::InvalidSettings(error.message().to_owned())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(error.into()),
    }
}

/// Saves settings so that a crash leaves either the old file or the new one.
///
/// # Errors
///
/// Returns an error when the file cannot be written. The old file is unchanged.
pub fn save_settings(path: &Path, settings: &Settings) -> Result<(), StorageError> {
    let text = toml::to_string_pretty(settings)
        .map_err(|error| StorageError::InvalidSettings(error.to_string()))?;
    let temporary = path.with_extension("toml.new");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use slothbar_core::settings::ThemeChoice;

    use super::*;

    #[test]
    fn settings_are_replaced_and_an_invalid_file_is_reported() {
        let directory = tempfile::tempdir().expect("creates a directory");
        let path = directory.path().join("settings.toml");
        assert_eq!(load_settings(&path).expect("defaults"), Settings::default());

        for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
            let settings = Settings {
                theme,
                ..Settings::default()
            };
            save_settings(&path, &settings).expect("saves");
            assert_eq!(load_settings(&path).expect("loads"), settings);
        }

        fs::write(&path, "theme = 5").expect("writes");
        assert!(matches!(
            load_settings(&path),
            Err(StorageError::InvalidSettings(_))
        ));
    }
}
