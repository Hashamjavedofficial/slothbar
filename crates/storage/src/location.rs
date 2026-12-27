use std::env;
use std::path::PathBuf;

/// The folder for settings and history, or `None` if there is no home folder. It may not exist
/// yet. `SLOTHBAR_DATA_DIR` overrides it.
#[must_use]
pub fn data_directory() -> Option<PathBuf> {
    if let Some(directory) = env::var_os("SLOTHBAR_DATA_DIR") {
        return Some(directory.into());
    }
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if cfg!(windows) {
        absolute("LOCALAPPDATA").map(|path| path.join("SlothBar"))
    } else if cfg!(target_os = "macos") {
        env::home_dir().map(|home| home.join("Library/Application Support/SlothBar"))
    } else {
        absolute("XDG_DATA_HOME")
            .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
            .map(|path| path.join("slothbar"))
    }
}
