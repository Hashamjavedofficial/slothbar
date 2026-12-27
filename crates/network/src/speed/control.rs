//! What a running test shares with the outside: progress, cancellation and the data limit.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use slothbar_core::speed::SpeedTestPhase;

/// The time between two progress reports.
const REPORT: Duration = Duration::from_millis(200);

/// One running test.
pub(super) struct Control {
    /// The most bytes in each direction.
    limit: u64,
    cancelled: AtomicBool,
    received: AtomicU64,
    transmitted: AtomicU64,
    view: Mutex<View>,
    on_change: Arc<dyn Fn() + Send + Sync>,
}

struct View {
    phase: SpeedTestPhase,
    bits_per_second: Option<f64>,
    reported: Instant,
}

/// The direction of a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Download,
    Upload,
}

impl From<Direction> for SpeedTestPhase {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::Download => Self::Download,
            Direction::Upload => Self::Upload,
        }
    }
}

impl Control {
    /// Creates a control for a test that may transfer `limit` bytes in total.
    pub(super) fn new(limit: u64, on_change: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            limit: limit / 2,
            cancelled: AtomicBool::new(false),
            received: AtomicU64::new(0),
            transmitted: AtomicU64::new(0),
            view: Mutex::new(View {
                phase: SpeedTestPhase::Connecting,
                bits_per_second: None,
                reported: Instant::now(),
            }),
            on_change,
        }
    }

    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn counter(&self, direction: Direction) -> &AtomicU64 {
        match direction {
            Direction::Download => &self.received,
            Direction::Upload => &self.transmitted,
        }
    }

    /// Counts bytes against the limit.
    pub(super) fn count(&self, direction: Direction, bytes: usize) {
        self.counter(direction)
            .fetch_add(bytes as u64, Ordering::Relaxed);
    }

    /// Counts up to `wanted` bytes that are about to be transferred, and returns how many the limit
    /// still allows.
    pub(super) fn reserve(&self, direction: Direction, wanted: u64) -> u64 {
        let allowed = |counted: u64| wanted.min(self.limit.saturating_sub(counted));
        let before =
            self.counter(direction)
                .update(Ordering::Relaxed, Ordering::Relaxed, |counted| {
                    counted + allowed(counted)
                });
        allowed(before)
    }

    /// Takes back reserved bytes that were not transferred.
    pub(super) fn release(&self, direction: Direction, bytes: u64) {
        self.counter(direction).fetch_sub(bytes, Ordering::Relaxed);
    }

    /// Bytes counted so far.
    pub(super) fn bytes(&self, direction: Direction) -> u64 {
        self.counter(direction).load(Ordering::Relaxed)
    }

    /// Whether the data limit is used up.
    pub(super) fn is_used_up(&self, direction: Direction) -> bool {
        self.bytes(direction) >= self.limit
    }

    /// Shows the speed so far. Calls between two reports are ignored.
    pub(super) fn report(&self, direction: Direction, bits_per_second: f64) {
        let mut view = self.view.lock().unwrap_or_else(PoisonError::into_inner);
        let phase = direction.into();
        if view.phase == phase && view.reported.elapsed() < REPORT {
            return;
        }
        *view = View {
            phase,
            bits_per_second: Some(bits_per_second),
            reported: Instant::now(),
        };
        drop(view);
        (self.on_change)();
    }

    pub(super) fn view(&self) -> (SpeedTestPhase, Option<f64>) {
        let view = self.view.lock().unwrap_or_else(PoisonError::into_inner);
        (view.phase, view.bits_per_second)
    }
}

/// A connection whose bytes count against the limit, including the encryption around them.
///
/// The socket is shared and not duplicated, because a duplicate has its own timeouts on Windows.
pub(super) struct Counted<'a> {
    pub(super) stream: Arc<TcpStream>,
    pub(super) control: &'a Control,
}

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = (&*self.stream).read(buffer)?;
        self.control.count(Direction::Download, count);
        Ok(count)
    }
}

impl Write for Counted<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let count = (&*self.stream).write(buffer)?;
        self.control.count(Direction::Upload, count);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.stream).flush()
    }
}

/// The speed of one direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Speed {
    pub(super) bits_per_second: f64,
    /// Whether the data limit ended it early.
    pub(super) limited: bool,
}

pub(super) fn bits_per_second(bytes: u64, elapsed: Duration) -> f64 {
    let seconds = elapsed.as_secs_f64();
    if seconds > 0.0 {
        bytes as f64 * 8.0 / seconds
    } else {
        0.0
    }
}

/// Bytes that cannot be compressed on the way.
pub(super) fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut bytes = Vec::with_capacity(length + 8);
    while bytes.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(length);
    bytes
}
