//! Backups, and opening a database that may be damaged.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OpenFlags, Transaction, backup::Backup, params};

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
    /// The damaged file is kept next to the database under a name of its own, and the last good
    /// backup takes its place.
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
        let damaged = unused_copy_path(path, "damaged");
        for suffix in ["", "-wal", "-shm"] {
            let file = with_suffix(path, suffix);
            if lost {
                remove_if_present(&file)?;
            } else {
                rename_if_present(&file, &with_suffix(&damaged, suffix))?;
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
    /// first, and every copy has its own name.
    ///
    /// What was already shown or written stays known, so that no alert or report is repeated.
    pub(crate) fn restore(&mut self) -> Result<(), StorageError> {
        let path = self.path.clone().ok_or(StorageError::NoBackup)?;
        let backup = backup_path(&path);
        if !backup.exists() {
            return Err(StorageError::NoBackup);
        }
        verify(&backup)?;
        back_up_to(&self.connection, &unused_copy_path(&path, "before-restore"))?;
        let alerts = self.alerts()?;
        let reported_until = self.reported_until()?;
        let source = open_copy(&backup)?;
        // Copying everything in one step means that readers see the old history or the new one.
        Backup::new(&source, &mut self.connection)?.run_to_completion(
            i32::MAX,
            Duration::from_millis(50),
            None,
        )?;
        schema::migrate(&mut self.connection)?;
        self.remember_alerts(&alerts)?;
        if let Some(until) = reported_until.max(self.reported_until()?) {
            self.set_reported_until(until)?;
        }
        Ok(())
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
    let written = copy_database(connection, &temporary)
        .and_then(|()| verify(&temporary))
        .and_then(|()| put_in_place(&temporary, target));
    if written.is_err() {
        // The error matters more than a leftover file, which the next backup removes.
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Writes a compact copy of the database to `target`, in place of an unfinished earlier one.
fn copy_database(connection: &Connection, target: &Path) -> Result<(), StorageError> {
    remove_if_present(target)?;
    remove_if_present(&with_suffix(target, "-journal"))?;
    let name = target.to_str().ok_or_else(|| {
        StorageError::Io(std::io::Error::new(
            ErrorKind::InvalidInput,
            "the folder name is not valid text",
        ))
    })?;
    connection.execute("VACUUM INTO ?1", params![name])?;
    Ok(())
}

/// Moves a finished file to `target` once it is on the disk.
fn put_in_place(finished: &Path, target: &Path) -> Result<(), StorageError> {
    fs::OpenOptions::new()
        .write(true)
        .open(finished)?
        .sync_all()?;
    Ok(fs::rename(finished, target)?)
}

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

/// A copy path that no file uses yet: `history.<what>.db`, `history.<what>-2.db` and so on.
fn unused_copy_path(database: &Path, what: &str) -> PathBuf {
    let used = |path: &PathBuf| {
        ["", "-wal", "-shm"]
            .iter()
            .any(|suffix| with_suffix(path, suffix).exists())
    };
    let mut path = copy_path(database, what);
    let mut number = 1_u32;
    while used(&path) {
        number += 1;
        path = copy_path(database, &format!("{what}-{number}"));
    }
    path
}

pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

/// Every copy that SlothBar made of `database` and that exists.
pub(crate) fn copies(database: &Path) -> std::io::Result<Vec<PathBuf>> {
    let folder = match database.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let mut copies = Vec::new();
    for file in fs::read_dir(folder)? {
        let path = file?.path();
        if is_copy(database, &path) {
            copies.push(path);
        }
    }
    Ok(copies)
}

/// Removes copies that were never finished, because the program stopped while it wrote them. Call
/// this before anything writes a copy.
pub(crate) fn remove_unfinished_copies(database: &Path) -> Result<(), StorageError> {
    for copy in copies(database)? {
        let name = copy.to_string_lossy();
        if name.ends_with(".new") || name.ends_with(".new-journal") {
            remove_if_present(&copy)?;
        }
    }
    Ok(())
}

/// The copies made before a restore or an update, which stay until the user deletes history.
pub(crate) fn intact_copies(database: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut copies = copies(database)?;
    let (backup, damaged) = (backup_path(database), copy_path(database, "damaged"));
    let damaged = damaged.with_extension("");
    copies.retain(|copy| {
        let is_damaged = copy
            .to_string_lossy()
            .starts_with(&*damaged.to_string_lossy());
        copy.extension().is_some_and(|extension| extension == "db")
            && *copy != backup
            && !is_damaged
    });
    Ok(copies)
}

/// Whether `file` has a name that SlothBar gives to copies of `database`.
fn is_copy(database: &Path, file: &Path) -> bool {
    let name = |path: &Path| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
    };
    let (Some(name), Some(database_name), Some(stem)) =
        (name(file), name(database), database.file_stem())
    else {
        return false;
    };
    if name == format!("{database_name}.new") {
        return true;
    }
    let Some(what) = name
        .strip_prefix(&*stem.to_string_lossy())
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| {
            ["", "-wal", "-shm", "-journal", ".new", ".new-journal"]
                .iter()
                .find_map(|suffix| rest.strip_suffix(suffix)?.strip_suffix(".db"))
        })
    else {
        return false;
    };
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    what == "backup"
        || what.strip_prefix('v').is_some_and(is_number)
        || ["damaged", "before-restore"].iter().any(|kind| {
            what.strip_prefix(kind).is_some_and(|rest| {
                rest.is_empty() || rest.strip_prefix('-').is_some_and(is_number)
            })
        })
}

/// Runs `change` on a copy and leaves nothing of the old content in the file, if `needed` says that
/// there is something to do.
///
/// A new file is prepared and then takes the place of the copy. If the program stops halfway, the
/// copy is as it was, and the next call starts again.
pub(crate) fn change_copy(
    copy: &Path,
    needed: impl FnOnce(&Connection) -> Result<bool, StorageError>,
    change: impl FnOnce(&Transaction<'_>) -> Result<(), StorageError>,
) -> Result<(), StorageError> {
    // An interrupted change of an earlier version can have left a journal. SQLite undoes that
    // change when it may write, and otherwise refuses to read.
    let connection = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    if !needed(&connection)? {
        return Ok(());
    }
    let replacement = with_suffix(copy, ".new");
    let prepared = (|| {
        copy_database(&connection, &replacement)?;
        drop(connection);
        let mut new = Connection::open_with_flags(&replacement, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        // An unfinished file is thrown away, so nothing has to be written down to undo changes.
        new.pragma_update(None, "journal_mode", "MEMORY")?;
        let transaction = new.transaction()?;
        change(&transaction)?;
        transaction.commit()?;
        new.execute_batch("VACUUM")?;
        drop(new);
        put_in_place(&replacement, copy)
    })();
    if prepared.is_err() {
        // The error matters more than a leftover file, which the next attempt removes.
        let _ = fs::remove_file(&replacement);
    }
    prepared
}

pub(crate) fn remove_copies(database: &Path) -> Result<(), StorageError> {
    for copy in copies(database)? {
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

fn rename_if_present(from: &Path, to: &Path) -> Result<(), StorageError> {
    match fs::rename(from, to) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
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
