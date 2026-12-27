use std::collections::BTreeMap;
use std::time::Duration;

use slothbar_core::sample::InterfaceSample;
use slothbar_core::units::bytes_per_second;
use slothbar_core::{
    CounterStep, ObservationSink, Payload, SessionId, SinkError, SourceId, Update,
};

use crate::{History, StorageError, TrafficMinute};

/// Unwritten rows kept while the disk is failing: a day for ten adapters.
const MAX_PENDING: usize = 10 * 24 * 60;

/// Accounts network traffic per interface and minute, and writes once per minute.
///
/// An interval counts towards the minute in which it ended. The current minute is written at
/// shutdown and replaced by its final total if the same session continues.
pub struct TrafficRecorder {
    history: History,
    session: SessionId,
    pending: BTreeMap<(i64, SessionId, SourceId), TrafficMinute>,
    current_minute: Option<i64>,
}

impl TrafficRecorder {
    /// Creates a recorder. `session` must differ between runs.
    #[must_use]
    pub const fn new(history: History, session: SessionId) -> Self {
        Self {
            history,
            session,
            pending: BTreeMap::new(),
            current_minute: None,
        }
    }

    /// Writes all pending rows, including the current minute.
    ///
    /// # Errors
    ///
    /// Returns an error when the write fails. The rows stay pending.
    pub fn write(&mut self) -> Result<(), StorageError> {
        self.write_before(i64::MAX)
    }

    /// The database being written.
    #[must_use]
    pub const fn history(&self) -> &History {
        &self.history
    }

    fn write_before(&mut self, minute: i64) -> Result<(), StorageError> {
        let rows: Vec<_> = self
            .pending
            .values()
            .filter(|row| row.minute < minute)
            .cloned()
            .collect();
        if !rows.is_empty() {
            self.history.write_minutes(&rows)?;
            // Keep the current minute so that a later write replaces it with the full total.
            let keep_from = self
                .current_minute
                .map_or(minute, |current| current.min(minute));
            self.pending
                .retain(|(row_minute, ..), _| *row_minute >= keep_from);
        }
        Ok(())
    }

    fn add(&mut self, minute: i64, interface: &InterfaceSample) {
        let count = |step| match step {
            CounterStep::Delta { amount, elapsed } => Some((amount, elapsed)),
            _ => None,
        };
        let (received, transmitted) = (count(interface.received), count(interface.transmitted));
        if received.is_none() && transmitted.is_none() {
            return;
        }
        let row = self
            .pending
            .entry((minute, self.session, interface.id.clone()))
            .or_insert_with(|| TrafficMinute {
                session: self.session,
                source: interface.id.clone(),
                name: interface.name.clone(),
                minute,
                received: 0,
                transmitted: 0,
                observed: Duration::ZERO,
                peak_received: 0.0,
                peak_transmitted: 0.0,
            });
        let mut observed = Duration::ZERO;
        for (step, total, peak) in [
            (received, &mut row.received, &mut row.peak_received),
            (transmitted, &mut row.transmitted, &mut row.peak_transmitted),
        ] {
            if let Some((amount, elapsed)) = step {
                *total = total.saturating_add(amount);
                *peak = peak.max(bytes_per_second(amount, elapsed).unwrap_or(0.0));
                observed = observed.max(elapsed);
            }
        }
        row.observed += observed;
    }
}

impl ObservationSink for TrafficRecorder {
    fn observe(&mut self, update: &Update) -> Result<(), SinkError> {
        let Ok(Payload::Network(network)) = &update.result else {
            return Ok(());
        };
        let minute = update.at.unix_millis.div_euclid(60_000);
        if self.current_minute.is_some_and(|current| minute < current) {
            // The wall clock moved back. A new key stops this minute from replacing one that was
            // already written.
            self.session.0 += 1;
        }
        for interface in &network.interfaces {
            self.add(minute, interface);
        }
        let previous = self.current_minute.replace(minute);
        if previous.is_some_and(|previous| previous != minute) {
            let written = self.write_before(minute);
            while self.pending.len() > MAX_PENDING {
                self.pending.pop_first();
            }
            written.map_err(|error| SinkError(error.to_string()))?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), SinkError> {
        self.write().map_err(|error| SinkError(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::sample::{InterfaceKind, NetworkSample, ResolvedSelection};
    use slothbar_core::{Reading, Timestamp, Topic};

    use super::*;

    fn update(second: u64, bytes: u64) -> Update {
        let step = CounterStep::Delta {
            amount: bytes,
            elapsed: Duration::from_secs(1),
        };
        Update {
            topic: Topic::Network,
            at: Timestamp {
                unix_millis: i64::try_from(second * 1000).expect("small"),
                monotonic: Duration::from_secs(second),
            },
            took: Duration::ZERO,
            result: Ok(NetworkSample {
                interfaces: vec![InterfaceSample {
                    id: SourceId::new("a"),
                    name: "eth0".to_owned(),
                    kind: InterfaceKind::Ethernet,
                    connected: Reading::Available(true),
                    connected_since: slothbar_core::Reading::pending(),
                    received_total: 0,
                    transmitted_total: 0,
                    received: step,
                    transmitted: CounterStep::Baseline,
                }],
                selection: ResolvedSelection::default(),
            }
            .into()),
        }
    }

    fn total(recorder: &TrafficRecorder) -> (u64, u64) {
        recorder
            .history()
            .traffic_total(&SourceId::new("a"), i64::MIN, i64::MAX)
            .expect("queries")
    }

    #[test]
    fn every_byte_is_stored_once_across_minutes_and_repeated_flushes() {
        let history = History::in_memory().expect("opens");
        let mut recorder = TrafficRecorder::new(history, SessionId(1));
        for second in 0..150 {
            recorder.observe(&update(second, 7)).expect("records");
            if second % 40 == 0 {
                recorder.flush().expect("writes");
            }
        }
        recorder.flush().expect("writes");
        recorder.flush().expect("writes");
        assert_eq!(total(&recorder), (150 * 7, 0));
    }

    #[test]
    fn setting_the_clock_back_does_not_overwrite_a_written_minute() {
        let history = History::in_memory().expect("opens");
        let mut recorder = TrafficRecorder::new(history, SessionId(1));
        for second in [10, 70, 130, 10, 70, 130] {
            recorder.observe(&update(second, 100)).expect("records");
        }
        recorder.flush().expect("writes");
        assert_eq!(total(&recorder), (600, 0));
    }

    #[test]
    fn a_restart_within_the_same_minute_adds_to_the_earlier_session() {
        let directory = tempfile::tempdir().expect("creates a directory");
        let path = directory.path().join("history.db");
        for session in 1..=2 {
            let history = History::open(&path).expect("opens");
            let mut recorder = TrafficRecorder::new(history, SessionId(session));
            recorder.observe(&update(5, 100)).expect("records");
            recorder.flush().expect("writes");
        }
        let recorder = TrafficRecorder::new(History::open(&path).expect("opens"), SessionId(3));
        assert_eq!(total(&recorder), (200, 0));
    }

    #[test]
    fn a_newer_database_is_refused() {
        let directory = tempfile::tempdir().expect("creates a directory");
        let path = directory.path().join("history.db");
        rusqlite::Connection::open(&path)
            .and_then(|connection| connection.pragma_update(None, "user_version", 999))
            .expect("prepares");
        assert!(matches!(
            History::open(&path),
            Err(StorageError::NewerSchema { found: 999, .. })
        ));
    }
}
