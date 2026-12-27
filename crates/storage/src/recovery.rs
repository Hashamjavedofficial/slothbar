//! Backups, and opening a database that may be damaged.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OpenFlags, backup::Backup, params};

use crate::{History, StorageError, schema};

/// What happened to a database that was damaged or missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    /// When the backup that replaced it was made, in UTC milliseconds. `None` if there was no
    /// good backup, so history starts again.
    pub restored_from: Option<i64>,
}

impl History {
    /// Opens the database like [`History::open`], and recovers if the file is damaged, or if it
    /// is missing or empty although there is a backup.
    ///
    /// The damaged file is kept next to the database, and the last good backup takes its place.
    /// Deleting all history deletes the backups too, so it cannot come back this way.
    ///
    /// # Errors
    ///
    /// Returns an error for any other failure, such as a missing permission or a full disk. The
    /// database and its backup are then left alone, so the next start can try again.
    pub fn open_or_recover(path: &Path) -> Result<(Self, Option<Recovery>), StorageError> {
        let backup = backup_path(path);
        let lost = backup.exists() && is_empty(path)?;
        if lost {
            tracing::warn!("the history database is missing or empty");
        } else {
            match Self::open(path).and_then(|history| {
                check(&history.connection)?;
                Ok(history)
            }) {
                Ok(history) => return Ok((history, None)),
                Err(error) if is_damage(&error) => {
                    tracing::warn!(%error, "the history database is damaged");
                }
                Err(error) => return Err(error),
            }
        }

        // Prepare the copy first. If the disk is full, nothing has changed yet.
        let replacement = with_suffix(path, ".new");
        let restored_from = if backup.exists() {
            match verify(&backup) {
                Ok(()) => {
                    copy_whole(&backup, &replacement)?;
                    Some(modified_at(&backup))
                }
                Err(error) if is_damage(&error) => None,
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        // An empty file must not replace the copy of a damaged one from an earlier attempt.
        let damaged = copy_path(path, "damaged");
        for suffix in ["", "-wal", "-shm"] {
            let file = with_suffix(path, suffix);
            if lost {
                remove_if_present(&file)?;
            } else {
                replace_if_present(&file, &with_suffix(&damaged, suffix))?;
            }
        }
        if restored_from.is_some() {
            fs::rename(&replacement, path)?;
        }
        Ok((Self::open(path)?, Some(Recovery { restored_from })))
    }

    /// Saves a verified copy next to the database. It replaces the previous backup only when it
    /// is good, so a damaged database never overwrites its last good backup.
    ///
    /// This works on a read-only connection while another one records.
    ///
    /// # Errors
    ///
    /// Returns an error when the copy fails or is damaged. The previous backup is unchanged.
    pub fn back_up(&self) -> Result<(), StorageError> {
        match &self.path {
            Some(path) => back_up_to(&self.connection, &backup_path(path)),
            None => Ok(()),
        }
    }

    /// When the last backup was made, in UTC milliseconds.
    #[must_use]
    pub fn backed_up_at(&self) -> Option<i64> {
        let backup = backup_path(self.path.as_deref()?);
        backup.exists().then(|| modified_at(&backup))
    }

    /// Replaces all history with the last backup. The current history is kept in a separate copy
    /// first.
    pub(crate) fn restore(&mut self) -> Result<(), StorageError> {
        let path = self.path.clone().ok_or(StorageError::NoBackup)?;
        let backup = backup_path(&path);
        if !backup.exists() {
            return Err(StorageError::NoBackup);
        }
        verify(&backup)?;
        back_up_to(&self.connection, &copy_path(&path, "before-restore"))?;
        let source = open_copy(&backup)?;
        // Copying everything in one step means that readers see the old history or the new one.
        Backup::new(&source, &mut self.connection)?.run_to_completion(
            i32::MAX,
            Duration::from_millis(50),
            None,
        )?;
        schema::migrate(&mut self.connection)
    }

    /// Checks the whole database for damage.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Damaged`] if it finds any.
    pub fn check(&self) -> Result<(), StorageError> {
        check(&self.connection)
    }
}

fn check(connection: &Connection) -> Result<(), StorageError> {
    let result: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if result == "ok" {
        Ok(())
    } else {
        Err(StorageError::Damaged)
    }
}

fn is_damage(error: &StorageError) -> bool {
    match error {
        StorageError::Damaged => true,
        StorageError::Database(error) => matches!(
            error.sqlite_error_code(),
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
        ),
        _ => false,
    }
}

/// Whether there is no database at `path`, or one in which nothing was ever created.
fn is_empty(path: &Path) -> Result<bool, StorageError> {
    match fs::metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error.into()),
        Ok(file) if file.len() == 0 => return Ok(true),
        Ok(_) => {}
    }
    // The first migration sets the version. Damage is found when the database is opened.
    Ok(open_copy(path)
        .and_then(|connection| schema::version(&connection))
        .is_ok_and(|version| version == 0))
}

/// Copies a file so that `to` is either complete and on the disk, or does not exist.
fn copy_whole(from: &Path, to: &Path) -> Result<(), StorageError> {
    let copied = fs::copy(from, to)
        .and_then(|_| fs::OpenOptions::new().write(true).open(to))
        .and_then(|file| file.sync_all());
    if copied.is_err() {
        // The error matters more than a leftover file, which the next attempt overwrites.
        let _ = fs::remove_file(to);
    }
    Ok(copied?)
}

fn open_copy(path: &Path) -> Result<Connection, StorageError> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?)
}

fn verify(path: &Path) -> Result<(), StorageError> {
    let connection = open_copy(path)?;
    schema::check(&connection)?;
    check(&connection)
}

pub(crate) fn back_up_to(connection: &Connection, target: &Path) -> Result<(), StorageError> {
    let temporary = with_suffix(target, ".new");
    remove_if_present(&temporary)?;
    let written = (|| {
        let name = temporary.to_str().ok_or_else(|| {
            StorageError::Io(std::io::Error::new(
                ErrorKind::InvalidInput,
                "the folder name is not valid text",
            ))
        })?;
        connection.execute("VACUUM INTO ?1", params![name])?;
        verify(&temporary)?;
        fs::OpenOptions::new()
            .write(true)
            .open(&temporary)?
            .sync_all()?;
        fs::rename(&temporary, target)?;
        Ok(())
    })();
    if written.is_err() {
        // The error matters more than a leftover file, which the next backup removes.
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// The names of copies other than those made before a migration.
const COPIES: [&str; 3] = ["backup", "damaged", "before-restore"];

pub(crate) fn backup_path(database: &Path) -> PathBuf {
    copy_path(database, "backup")
}

pub(crate) fn migration_backup(database: &Path, version: u32) -> PathBuf {
    copy_path(database, &format!("v{version}"))
}

/// `history.db` becomes `history.<what>.db`.
fn copy_path(database: &Path, what: &str) -> PathBuf {
    let mut name = database.file_stem().unwrap_or_default().to_owned();
    name.push(format!(".{what}.db"));
    database.with_file_name(name)
}

pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

/// Every copy that SlothBar made of `database` and that exists.
pub(crate) fn copies(database: &Path) -> Vec<PathBuf> {
    COPIES
        .iter()
        .map(|what| copy_path(database, what))
        .chain((1..schema::supported()).map(|version| migration_backup(database, version)))
        .flat_map(|path| ["", "-wal", "-shm", ".new"].map(|suffix| with_suffix(&path, suffix)))
        .chain([with_suffix(database, ".new")])
        .filter(|path| path.exists())
        .collect()
}

pub(crate) fn remove_copies(database: &Path) -> Result<(), StorageError> {
    for copy in copies(database) {
        remove_if_present(&copy)?;
    }
    Ok(())
}

fn remove_if_present(path: &Path) -> Result<(), StorageError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Moves `from` to `to`, or removes an outdated `to` if there is no `from`.
fn replace_if_present(from: &Path, to: &Path) -> Result<(), StorageError> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == ErrorKind::NotFound => remove_if_present(to),
        result => Ok(result?),
    }
}

fn modified_at(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|file| file.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|age| i64::try_from(age.as_millis()).ok())
        .unwrap_or(0)
}
