//! Process facts from `/proc` that `sysinfo` leaves out.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::sync::Arc;

use slothbar_core::sample::{ProcessKey, ProcessRole, ProcessSample};
use slothbar_core::{Reading, Unavailable, UnavailableKind};

use super::super::roles;

#[derive(Default)]
pub(super) struct Detail {
    /// What never changes while a process runs.
    known: HashMap<ProcessKey, Identity>,
}

struct Identity {
    name: Arc<str>,
    role: Reading<ProcessRole>,
    seen: bool,
}

impl Detail {
    pub(super) fn fill(&mut self, sample: &mut ProcessSample) {
        let pid = sample.key.pid;
        if let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) {
            let field = |name: &str| -> Option<u64> {
                let rest = status.lines().find_map(|line| line.strip_prefix(name))?;
                rest.split_whitespace().next()?.parse().ok()
            };
            sample.threads = Reading::from_option(
                field("Threads:").and_then(|threads| u32::try_from(threads).ok()),
            );
            // Anonymous memory is private to the process, apart from pages that a child still
            // shares with its parent after a fork.
            sample.private_memory = Reading::from_option(
                field("RssAnon:").map(|kilobytes| (kilobytes * 1024).min(sample.memory)),
            );
        }
        let identity = self.known.entry(sample.key).or_insert_with(|| {
            let name = full_name(pid, &sample.name);
            let role = roles::is_known(&name)
                .then(|| fs::read(format!("/proc/{pid}/cmdline")).ok())
                .flatten()
                .and_then(|line| {
                    let line = String::from_utf8_lossy(&line).replace('\0', " ");
                    roles::from_arguments(&name, &line)
                });
            Identity {
                name,
                role: Reading::from_option(role),
                seen: true,
            }
        });
        identity.seen = true;
        sample.name = Arc::clone(&identity.name);
        sample.role = identity.role.clone();
    }

    pub(super) fn finish(&mut self) {
        self.known
            .retain(|_, identity| std::mem::take(&mut identity.seen));
    }
}

/// Linux cuts process names after 15 bytes. The name of the executable completes such a name, if this
/// user may see it.
fn full_name(pid: u32, short: &Arc<str>) -> Arc<str> {
    if short.len() == 15
        && let Ok(path) = fs::read_link(format!("/proc/{pid}/exe"))
        && let Some(name) = path.file_name().and_then(|name| name.to_str())
        && name.starts_with(&**short)
    {
        // The kernel marks a program that was updated while it runs.
        return Arc::from(name.trim_end_matches(" (deleted)"));
    }
    Arc::clone(short)
}

/// Bytes read and written that really came from or went to a disk.
pub(super) fn input_output(pid: u32) -> Result<(u64, u64), Reading<f64>> {
    let text = fs::read_to_string(format!("/proc/{pid}/io")).map_err(|error| {
        if error.kind() == io::ErrorKind::PermissionDenied {
            Unavailable::new(UnavailableKind::PermissionDenied)
                .with_detail("This process belongs to another user")
                .into()
        } else {
            Reading::unsupported()
        }
    })?;
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.trim().parse().ok())
            .ok_or_else(Reading::unsupported)
    };
    Ok((field("read_bytes:")?, field("write_bytes:")?))
}
