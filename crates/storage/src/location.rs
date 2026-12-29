use std::path::{Path, PathBuf};
use std::{env, fs, io};

/// The folder for settings and history, or `None` if there is no home folder. It may not exist
/// yet. `SLOTHBAR_DATA_DIR` overrides it.
#[must_use]
pub fn data_directory() -> Option<PathBuf> {
    chosen_directory().or_else(default_directory)
}

/// Creates the folder from [`data_directory`] if needed, so that only the user can read it.
///
/// On Windows, the user's profile already keeps other users out. A folder that exists is closed
/// to them only if it is `SlothBar`'s own. One that `SLOTHBAR_DATA_DIR` names can have other uses.
///
/// # Errors
///
/// Returns an error if the folder cannot be created.
pub fn create_data_directory(directory: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)?;
    if default_directory().is_some_and(|default| default == directory)
        && let Err(error) = keep_private(directory)
    {
        tracing::warn!(%error, "other users may be able to read the data folder");
    }
    Ok(())
}

#[cfg(unix)]
fn keep_private(directory: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mode = fs::metadata(directory)?.permissions().mode();
    if mode & 0o077 == 0 {
        return Ok(());
    }
    fs::set_permissions(directory, fs::Permissions::from_mode(mode & 0o700))
}

#[cfg(not(unix))]
fn keep_private(_: &Path) -> io::Result<()> {
    Ok(())
}

fn chosen_directory() -> Option<PathBuf> {
    env::var_os("SLOTHBAR_DATA_DIR").map(PathBuf::from)
}

fn default_directory() -> Option<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if cfg!(windows) {
        absolute("LOCALAPPDATA").map(|path| path.join(windows_folder(package())))
    } else if cfg!(target_os = "macos") {
        env::home_dir().map(|home| home.join("Library/Application Support/SlothBar"))
    } else {
        absolute("XDG_DATA_HOME")
            .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
            .map(|path| path.join("slothbar"))
    }
}

/// Where the data is below the local application data. A package has a folder of its own. Windows
/// would redirect new files in any other place, but not files of a copy without a package, so
/// that a database and its log could end up in different folders.
fn windows_folder(package: Option<&str>) -> PathBuf {
    package.map_or_else(
        || PathBuf::from("SlothBar"),
        |family| Path::new("Packages").join(family).join("LocalState"),
    )
}

fn package() -> Option<&'static str> {
    #[cfg(windows)]
    return slothbar_native::package::family_name();
    #[cfg(not(windows))]
    None
}

#[cfg(test)]
mod folder_tests {
    use super::*;

    #[test]
    fn a_package_keeps_its_data_apart() {
        assert_eq!(windows_folder(None), Path::new("SlothBar"));
        assert_eq!(
            windows_folder(Some("SlothBar_123")),
            Path::new("Packages/SlothBar_123/LocalState")
        );
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).expect("exists").permissions().mode() & 0o777
    }

    #[test]
    fn other_users_cannot_read_the_data_folder() {
        let home = tempfile::tempdir().expect("creates a directory");
        let new = home.path().join("a/slothbar");
        create_data_directory(&new).expect("creates it");
        assert_eq!(mode(&new), 0o700);

        let open = home.path().join("open");
        fs::create_dir(&open).expect("creates it");
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).expect("opens it");
        // A folder that is not the default one can be shared on purpose.
        create_data_directory(&open).expect("accepts it");
        assert_eq!(mode(&open), 0o755);
        keep_private(&open).expect("closes it");
        assert_eq!(mode(&open), 0o700);
    }
}
