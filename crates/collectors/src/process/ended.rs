//! Keeps the disk use of ended programs apart from that of the program that started them.
//!
//! When a process ends, Linux adds its disk counters to those of its parent. A shell would appear
//! to read and write everything that its commands did, a second time.

use std::collections::HashMap;

use slothbar_core::sample::ProcessKey;

/// Bytes read and written since a process started.
pub(in crate::process) type Bytes = (u64, u64);

/// One process with its counters as the kernel gives them, if it may be asked.
pub(in crate::process) struct Counted {
    pub(in crate::process) key: ProcessKey,
    pub(in crate::process) parent_pid: u32,
    pub(in crate::process) bytes: Option<Bytes>,
}

#[derive(Default)]
struct Known {
    parent_pid: u32,
    raw: Bytes,
    /// The part of `raw` that came from ended children.
    inherited: Bytes,
    /// What ended children had used, until it appears in `raw`. The flag marks those that have
    /// already been waited for.
    expected: Vec<(Bytes, bool)>,
}

/// Remembers the counters of the previous round.
#[derive(Default)]
pub(in crate::process) struct Ended {
    known: HashMap<ProcessKey, Known>,
}

impl Ended {
    /// What each process used itself, for those with counters. A child that ended before it was
    /// ever listed still counts for its parent.
    pub(in crate::process) fn separate(
        &mut self,
        processes: &[Counted],
    ) -> HashMap<ProcessKey, Bytes> {
        let mut previous = std::mem::take(&mut self.known);
        let mut ended = HashMap::new();
        let mut current = HashMap::with_capacity(processes.len());
        for process in processes {
            let known = previous.remove(&process.key);
            current.insert(process.key.pid, (process, known.unwrap_or_default()));
        }
        for (key, known) in previous {
            ended.insert(key.pid, known);
        }
        for child in ended.values() {
            if child.raw == (0, 0) {
                continue;
            }
            // If the parent ended too, its own parent got both.
            let mut heir = child.parent_pid;
            for _ in 0..ended.len() {
                match ended.get(&heir) {
                    Some(parent) if !current.contains_key(&heir) => heir = parent.parent_pid,
                    _ => break,
                }
            }
            if let Some((_, parent)) = current.get_mut(&heir) {
                parent.expected.push((child.raw, false));
            }
        }
        let mut own = HashMap::with_capacity(processes.len());
        for (_, (process, mut known)) in current {
            let Some(raw) = process.bytes else { continue };
            let mut new = (
                raw.0.saturating_sub(known.raw.0),
                raw.1.saturating_sub(known.raw.1),
            );
            known.expected.retain_mut(|((read, written), waited)| {
                if *read <= new.0 && *written <= new.1 {
                    new = (new.0 - *read, new.1 - *written);
                    known.inherited.0 += *read;
                    known.inherited.1 += *written;
                    return false;
                }
                // The parent can have been read just before the child ended. If nothing arrives in
                // the next round either, the parent does not collect its children.
                !std::mem::replace(waited, true)
            });
            known.raw = raw;
            known.parent_pid = process.parent_pid;
            own.insert(
                process.key,
                (
                    raw.0.saturating_sub(known.inherited.0),
                    raw.1.saturating_sub(known.inherited.1),
                ),
            );
            self.known.insert(process.key, known);
        }
        own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn key(pid: u32) -> ProcessKey {
        ProcessKey { pid, start: 7 }
    }

    fn round(ended: &mut Ended, processes: &[(u32, u32, Bytes)]) -> HashMap<u32, Bytes> {
        let processes: Vec<_> = processes
            .iter()
            .map(|(pid, parent_pid, bytes)| Counted {
                key: key(*pid),
                parent_pid: *parent_pid,
                bytes: Some(*bytes),
            })
            .collect();
        ended
            .separate(&processes)
            .into_iter()
            .map(|(key, bytes)| (key.pid, bytes))
            .collect()
    }

    #[test]
    fn an_ended_child_does_not_count_for_its_parent_again() {
        let mut ended = Ended::default();
        round(&mut ended, &[(1, 0, (5, 5)), (2, 1, (100, 200))]);
        // It used 10 more before it ended, which nobody saw, and the parent 3 more.
        let own = round(&mut ended, &[(1, 0, (118, 205))]);
        assert_eq!(own[&1], (18, 5));
        let own = round(&mut ended, &[(1, 0, (120, 205))]);
        assert_eq!(own[&1], (20, 5));
    }

    #[test]
    fn a_grandparent_receives_what_its_ended_descendants_used() {
        let mut ended = Ended::default();
        let before = [(1, 0, (0, 0)), (2, 1, (10, 0)), (3, 2, (100, 0))];
        round(&mut ended, &before);
        let own = round(&mut ended, &[(1, 0, (110, 0))]);
        assert_eq!(own[&1], (0, 0));
    }

    #[test]
    fn the_counters_of_a_child_can_arrive_one_round_later() {
        let mut ended = Ended::default();
        round(&mut ended, &[(1, 0, (0, 0)), (2, 1, (100, 0))]);
        let own = round(&mut ended, &[(1, 0, (4, 0))]);
        assert_eq!(own[&1], (4, 0));
        let own = round(&mut ended, &[(1, 0, (106, 0))]);
        assert_eq!(own[&1], (6, 0));
    }

    #[test]
    fn a_parent_that_does_not_collect_its_children_keeps_its_own_use() {
        let mut ended = Ended::default();
        round(&mut ended, &[(1, 0, (0, 0)), (2, 1, (100, 0))]);
        for total in [10, 20] {
            let own = round(&mut ended, &[(1, 0, (total, 0))]);
            assert_eq!(own[&1], (total, 0));
        }
        // Too late to be the child's.
        let own = round(&mut ended, &[(1, 0, (500, 0))]);
        assert_eq!(own[&1], (500, 0));
    }

    #[test]
    fn the_past_of_a_process_stays_when_it_is_first_seen() {
        let own = round(&mut Ended::default(), &[(1, 0, (900, 30))]);
        assert_eq!(own[&1], (900, 30));
    }
}
