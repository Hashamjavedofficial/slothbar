//! Shared measurement contracts and the monitoring engine for SlothBar.
//!
//! This crate has no dependency on a user interface, a database or an operating system API.
//! Collectors produce [`Update`]s, the [`engine`] applies them to a [`Snapshot`], and every
//! consumer (strip, overlays, dashboard, CLI, storage) reads the same snapshot.

pub mod activity;
pub mod applications;
pub mod apps;
pub mod clock;
pub mod collector;
pub mod counter;
pub mod demand;
pub mod disk;
pub mod ending;
pub mod engine;
pub mod history;
pub mod layout;
pub mod overlay;
pub mod reading;
pub mod sample;
pub mod sampling;
pub mod settings;
pub mod shortcut;
pub mod snapshot;
pub mod source;
pub mod speed;
pub mod units;
pub mod usage;

pub use activity::{ActivityLog, ActivityRecorder};
pub use clock::{Clock, ManualClock, SystemClock, Timestamp, Uptime};
pub use collector::{Collector, CollectorError, Payload, Topic, Update};
pub use counter::{CounterStep, CounterTracker, CounterWidth, GapReason};
pub use demand::{Demand, DemandGuard};
pub use engine::{Engine, EngineBuilder, EngineView, ObservationSink, SinkError};
pub use history::History;
pub use reading::{Reading, Unavailable, UnavailableKind};
pub use snapshot::{Slot, Snapshot};
pub use source::{SessionId, SourceId};
