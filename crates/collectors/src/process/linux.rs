//! The process list from `/proc`.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::io;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use slothbar_core::sample::{ProcessKey, ProcessRole, ProcessSample};
use slothbar_core::{CollectorError, Reading, Timestamp, Unavailable, UnavailableKind};

use super::ended::{Bytes, Counted, Ended};
use super::rates::{Tracker, Usage};
use super::roles;

/// Finding out what forked processes share takes about 3 milliseconds per gigabyte, so it is not
/// done for every sample.
const SHARED_INTERVAL: Duration = Duration::from_secs(10);

/// Milliseconds in a clock tick, the unit of processor time and start stamps. It is the same on
/// every architecture that SlothBar supports.
const TICK: u64 = 10;

pub(super) struct Source {
    /// When the computer started, in seconds since the Unix epoch.
    booted_at: Option<u64>,
    tracker: Tracker,
    ended: Ended,
    /// What rarely changes while a process runs.
    known: HashMap<ProcessKey, Identity>,
    previous: Option<Timestamp>,
}

struct Identity {
    /// The name as the kernel gives it. A process changes it when it starts another program.
    short: Arc<str>,
    name: Arc<str>,
    role: Reading<ProcessRole>,
    shared: Option<Shared>,
    seen: bool,
}

/// What a process shares with the ones it was forked from or has forked.
struct Shared {
    measured_at: Timestamp,
    /// Its anonymous memory at that time.
    anonymous: u64,
    /// The part of it that the other processes account for.
    elsewhere: u64,
}

impl Shared {
    fn is_outdated(&self, now: Timestamp, anonymous: u64) -> bool {
        const MIB: u64 = 1 << 20;
        now.elapsed_since(self.measured_at) >= SHARED_INTERVAL
            || anonymous.abs_diff(self.anonymous) > self.anonymous / 8 + MIB
    }
}

/// The number of bytes that a `/proc` file gives as `Name:  123 kB`.
fn bytes(text: &str, name: &str) -> Option<u64> {
    let kilobytes = text.lines().find_map(|line| line.strip_prefix(name))?;
    let kilobytes: u64 = kilobytes.split_whitespace().next()?.parse().ok()?;
    Some(kilobytes * 1024)
}

/// How much of a process's anonymous memory counts towards the processes it shares that memory
/// with, from the text of `smaps_rollup`. The kernel divides each page evenly.
fn counted_elsewhere(rollup: &str) -> Option<u64> {
    Some(bytes(rollup, "Anonymous:")?.saturating_sub(bytes(rollup, "Pss_Anon:")?))
}

/// What `/proc/<pid>/stat` says about a process.
struct Status {
    key: ProcessKey,
    short: Arc<str>,
    parent_pid: u32,
    cpu: Duration,
}

impl Status {
    fn parse(pid: u32, text: &str) -> Option<Self> {
        let key = ProcessKey::from_proc_stat(pid, text)?;
        let (before, after) = text.rsplit_once(')')?;
        let mut fields = after.split_whitespace();
        // The process state comes first.
        let parent_pid = fields.nth(1)?.parse().ok()?;
        // Time in programs and time in the kernel, the 14th and 15th field of the line.
        let user: u64 = fields.nth(9)?.parse().ok()?;
        let kernel: u64 = fields.next()?.parse().ok()?;
        Some(Self {
            key,
            short: Arc::from(before.split_once('(')?.1),
            parent_pid,
            cpu: Duration::from_millis((user + kernel) * TICK),
        })
    }
}

impl Source {
    pub(super) fn open() -> Result<Self, CollectorError> {
        let booted_at = fs::read_to_string("/proc/stat").ok().and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("btime ")?.trim().parse().ok())
        });
        Ok(Self {
            booted_at,
            tracker: Tracker::default(),
            ended: Ended::default(),
            known: HashMap::new(),
            previous: None,
        })
    }

    pub(super) fn read(
        &mut self,
        now: Timestamp,
    ) -> Result<(Vec<ProcessSample>, bool), CollectorError> {
        let entries = fs::read_dir("/proc")
            .map_err(|_| CollectorError::Failed("Could not read the process list".to_owned()))?;
        let elapsed = self
            .previous
            .replace(now)
            .map(|then| now.elapsed_since(then));
        let processors = crate::cpu::online()
            .unwrap_or_else(|| thread::available_parallelism().map_or(1, usize::from));
        let mut listed = Vec::with_capacity(self.known.len() + 16);
        for entry in entries.flatten() {
            // Threads are not listed here. Their time is already part of their process.
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok())
            else {
                continue;
            };
            // A process that has just ended is left out.
            let Some(status) = fs::read(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|text| Status::parse(pid, &String::from_utf8_lossy(&text)))
            else {
                continue;
            };
            let disk = input_output(pid);
            listed.push((status, disk));
        }
        let counted: Vec<_> = listed
            .iter()
            .map(|(status, disk)| Counted {
                key: status.key,
                parent_pid: status.parent_pid,
                bytes: disk.as_ref().ok().copied(),
            })
            .collect();
        let own = self.ended.separate(&counted);
        let processes = listed
            .into_iter()
            .map(|(status, disk)| {
                let disk = disk.map(|raw| own.get(&status.key).copied().unwrap_or(raw));
                self.describe(&status, disk, now, elapsed, processors)
            })
            .collect();
        self.tracker.finish();
        self.known
            .retain(|_, identity| std::mem::take(&mut identity.seen));
        Ok((processes, elapsed.is_some()))
    }

    fn describe(
        &mut self,
        status: &Status,
        disk: Result<Bytes, Unavailable>,
        now: Timestamp,
        elapsed: Option<Duration>,
        processors: usize,
    ) -> ProcessSample {
        let key = status.key;
        let (read, written) = *disk.as_ref().unwrap_or(&(0, 0));
        let usage = Usage {
            cpu: status.cpu,
            read,
            written,
        };
        let rates = self.tracker.observe(key, usage, elapsed, processors);
        let (disk_read_rate, disk_write_rate) = match &disk {
            Ok(_) => (rates.read, rates.written),
            Err(reason) => (reason.clone().into(), reason.clone().into()),
        };
        let (disk_read_total, disk_write_total) = match disk {
            Ok((read, written)) => (Reading::Available(read), Reading::Available(written)),
            Err(reason) => (reason.clone().into(), reason.into()),
        };

        let identity = match self.known.entry(key) {
            Entry::Occupied(known) => {
                let known = known.into_mut();
                if known.short != status.short {
                    *known = Identity::read(key.pid, &status.short);
                }
                known
            }
            Entry::Vacant(new) => new.insert(Identity::read(key.pid, &status.short)),
        };
        identity.seen = true;

        // The name in it can be cut inside a letter.
        let details = fs::read(format!("/proc/{}/status", key.pid)).unwrap_or_default();
        let details = String::from_utf8_lossy(&details);
        // Kernel threads have no memory of their own.
        let memory = bytes(&details, "VmRSS:").unwrap_or(0);
        let private = bytes(&details, "RssAnon:")
            .map(|anonymous| identity.private(key.pid, anonymous, now).min(memory));
        ProcessSample {
            key,
            started_at: self
                .booted_at
                .map(|booted_at| booted_at + key.start * TICK / 1000),
            parent_pid: (status.parent_pid != 0).then_some(status.parent_pid),
            name: Arc::clone(&identity.name),
            cpu: rates.cpu,
            memory,
            private_memory: Reading::from_option(private),
            role: identity.role.clone(),
            threads: Reading::from_option(
                details
                    .lines()
                    .find_map(|line| line.strip_prefix("Threads:")?.trim().parse().ok()),
            ),
            disk_read_rate,
            disk_write_rate,
            disk_read_total,
            disk_write_total,
        }
    }
}

impl Identity {
    fn read(pid: u32, short: &Arc<str>) -> Self {
        let name = full_name(pid, short);
        let role = roles::is_known(&name)
            .then(|| fs::read(format!("/proc/{pid}/cmdline")).ok())
            .flatten()
            .and_then(|line| {
                let line = String::from_utf8_lossy(&line).replace('\0', " ");
                roles::from_arguments(&name, &line)
            });
        Self {
            short: Arc::clone(short),
            name,
            role: Reading::from_option(role),
            shared: None,
            seen: true,
        }
    }

    /// The part of `anonymous` memory that this process accounts for.
    fn private(&mut self, pid: u32, anonymous: u64, now: Timestamp) -> u64 {
        let shared = self
            .shared
            .take()
            .filter(|shared| !shared.is_outdated(now, anonymous))
            .unwrap_or_else(|| Shared {
                measured_at: now,
                anonymous,
                // Other users' processes do not allow this, and count in full.
                elsewhere: fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
                    .ok()
                    .and_then(|rollup| counted_elsewhere(&rollup))
                    .unwrap_or(0),
            });
        anonymous.saturating_sub(self.shared.insert(shared).elsewhere)
    }
}

/// Linux cuts process names after 15 bytes. The name of the executable completes such a name, if this
/// user may see it.
fn full_name(pid: u32, short: &Arc<str>) -> Arc<str> {
    let whole = whole_letters(short);
    if (short.len() == 15 || whole.len() < short.len())
        && let Ok(path) = fs::read_link(format!("/proc/{pid}/exe"))
        && let Some(name) = path.file_name().and_then(|name| name.to_str())
        && name.starts_with(whole)
    {
        // The kernel marks a program that was updated while it runs.
        return Arc::from(name.trim_end_matches(" (deleted)"));
    }
    Arc::from(whole)
}

/// Drops the sign that stands for half a letter at the end of a cut name.
fn whole_letters(short: &str) -> &str {
    match short.trim_end_matches(char::REPLACEMENT_CHARACTER) {
        "" => short,
        whole => whole,
    }
}

/// Bytes read and written that really came from or went to a disk.
fn input_output(pid: u32) -> Result<Bytes, Unavailable> {
    let text = fs::read_to_string(format!("/proc/{pid}/io")).map_err(|error| {
        if error.kind() == io::ErrorKind::PermissionDenied {
            Unavailable::new(UnavailableKind::PermissionDenied)
                .with_detail("This process belongs to another user")
        } else {
            Unavailable::new(UnavailableKind::Unsupported)
        }
    })?;
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.trim().parse().ok())
            .ok_or_else(|| Unavailable::new(UnavailableKind::Unsupported))
    };
    Ok((field("read_bytes:")?, field("write_bytes:")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    #[test]
    fn reads_a_line_with_an_odd_name() {
        let line = "812 (a) b (c) S 44 812 812 0 -1 4194304 100 0 0 0 250 50 0 0 20 0 1 0 987654 0";
        let status = Status::parse(812, line).expect("is complete");
        assert_eq!((status.key.pid, status.key.start), (812, 987_654));
        assert_eq!((&*status.short, status.parent_pid), ("a) b (c", 44));
        assert_eq!(status.cpu, Duration::from_secs(3));
        assert!(Status::parse(812, "812 (cut) S 44").is_none());
    }

    #[test]
    fn a_cut_letter_is_not_shown() {
        let cut = String::from_utf8_lossy(&"программа".as_bytes()[..15]);
        assert_eq!(whole_letters(&cut), "програм");
        assert_eq!(whole_letters("firefox"), "firefox");
        assert_eq!(whole_letters("\u{fffd}"), "\u{fffd}");
    }

    #[test]
    fn pages_shared_after_a_fork_are_divided() {
        // One of two processes that share 400 MiB and have 10 MiB each for themselves.
        let rollup = "Rss: 430080 kB\nPss: 215040 kB\nPss_Anon: 215040 kB\n\
                      Anonymous:      419840 kB\n";
        assert_eq!(counted_elsewhere(rollup), Some(200 * MIB));
        // Older kernels do not give this.
        assert_eq!(counted_elsewhere("Rss: 5 kB\nAnonymous: 5 kB\n"), None);
    }

    #[test]
    fn sharing_is_measured_again_after_a_while_or_a_clear_change() {
        use slothbar_core::{Clock, ManualClock};
        let clock = ManualClock::new(0);
        let shared = Shared {
            measured_at: clock.now(),
            anonymous: 80 * MIB,
            elsewhere: 0,
        };
        clock.advance(Duration::from_secs(9));
        assert!(!shared.is_outdated(clock.now(), 90 * MIB));
        assert!(shared.is_outdated(clock.now(), 92 * MIB));
        assert!(shared.is_outdated(clock.now(), 0));
        clock.advance(Duration::from_secs(1));
        assert!(shared.is_outdated(clock.now(), 80 * MIB));
    }
}
