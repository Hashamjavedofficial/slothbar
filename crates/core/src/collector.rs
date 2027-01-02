//! The contract between collectors and the engine.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::clock::Timestamp;
use crate::disk::DiskHealthSample;
use crate::reading::{Unavailable, UnavailableKind};
use crate::sample::{
    AdapterDetailsSample, BatterySample, ConnectionTable, CpuSample, DiskActivitySample, GpuSample,
    MemorySample, NetworkSample, ProcessGpuTable, ProcessNetworkTable, ProcessTable,
    PublicAddressSample, QualitySample, SensorSample, StorageCapacitySample,
};

/// Declares every topic once, so the topic list, payloads and snapshot slots cannot drift apart.
macro_rules! topics {
    ($($(#[$doc:meta])* $topic:ident($sample:ty) => $slot:ident,)+) => {
        /// A kind of measurement with its own schedule and its own collector.
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[serde(rename_all = "snake_case")]
        pub enum Topic {
            $($(#[$doc])* $topic,)+
        }

        impl Topic {
            /// Every topic.
            pub const ALL: &'static [Self] = &[$(Self::$topic,)+];
        }

        /// One successful measurement.
        #[derive(Clone, Debug)]
        pub enum Payload {
            $($(#[$doc])* $topic(Arc<$sample>),)+
        }

        impl Payload {
            /// The topic this payload belongs to.
            #[must_use]
            pub const fn topic(&self) -> Topic {
                match self {
                    $(Self::$topic(_) => Topic::$topic,)+
                }
            }
        }

        $(impl From<$sample> for Payload {
            fn from(sample: $sample) -> Self {
                Self::$topic(Arc::new(sample))
            }
        })+

        /// The latest state of every topic.
        #[derive(Clone, Debug, Default, Serialize)]
        pub struct Slots {
            $($(#[$doc])* pub $slot: crate::snapshot::Slot<$sample>,)+
        }

        impl Slots {
            pub(crate) fn apply(&mut self, update: &Update) {
                match (&update.result, update.topic) {
                    $((Ok(Payload::$topic(sample)), Topic::$topic) => {
                        self.$slot.succeed(update.at, Arc::clone(sample));
                    })+
                    $((Err(reason), Topic::$topic) => {
                        self.$slot.fail(update.at, reason.clone());
                    })+
                    (Ok(payload), topic) => {
                        tracing::error!(?topic, got = ?payload.topic(), "mismatched payload");
                    }
                }
            }
        }
    };
}

topics! {
    /// Processor utilization and state.
    Cpu(CpuSample) => cpu,
    /// Memory and swap.
    Memory(MemorySample) => memory,
    /// Network interfaces.
    Network(NetworkSample) => network,
    /// Addresses, gateways, link speed and signal strength of the adapters.
    AdapterDetails(AdapterDetailsSample) => adapter_details,
    /// Graphics processors.
    Gpu(GpuSample) => gpu,
    /// Disk throughput.
    DiskActivity(DiskActivitySample) => disk_activity,
    /// Details, wear and errors that disks report about themselves.
    DiskHealth(DiskHealthSample) => disk_health,
    /// Volume capacity.
    StorageCapacity(StorageCapacitySample) => storage_capacity,
    /// Temperatures, fans and power sensors.
    Sensors(SensorSample) => sensors,
    /// Batteries.
    Battery(BatterySample) => battery,
    /// Running processes.
    Processes(ProcessTable) => processes,
    /// GPU use per process.
    ProcessGpu(ProcessGpuTable) => process_gpu,
    /// Network use per process.
    ProcessNetwork(ProcessNetworkTable) => process_network,
    /// Open sockets with their endpoints and owners.
    Connections(ConnectionTable) => connections,
    /// Internet quality. Collectors for this topic send traffic and must be opt-in.
    Quality(QualitySample) => quality,
    /// The addresses other computers see. The collector asks a service and must be opt-in.
    PublicAddress(PublicAddressSample) => public_address,
}

/// Why a collector produced nothing.
#[derive(Debug, Error)]
pub enum CollectorError {
    /// The system does not provide the measurement.
    #[error("not supported: {0}")]
    Unsupported(String),
    /// The operating system refused access.
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    /// The device is gone.
    #[error("disconnected: {0}")]
    Disconnected(String),
    /// The user has not turned the measurement on.
    #[error("turned off: {0}")]
    Disabled(String),
    /// Anything else. The text is shown to the user, so it must not contain personal data.
    #[error("{0}")]
    Failed(String),
}

impl From<CollectorError> for Unavailable {
    fn from(error: CollectorError) -> Self {
        let (kind, detail) = match error {
            CollectorError::Unsupported(detail) => (UnavailableKind::Unsupported, detail),
            CollectorError::PermissionDenied(detail) => (UnavailableKind::PermissionDenied, detail),
            CollectorError::Disconnected(detail) => (UnavailableKind::Disconnected, detail),
            CollectorError::Disabled(detail) => (UnavailableKind::Disabled, detail),
            CollectorError::Failed(detail) => (UnavailableKind::Error, detail),
        };
        Self::new(kind).with_detail(detail)
    }
}

/// Measures one topic.
///
/// The engine gives each collector its own worker thread, so a slow or failing collector does not
/// delay the others. Keep handles and buffers between calls, and never launch a process or a
/// shell to take a reading.
pub trait Collector: Send {
    /// The topic this collector produces.
    fn topic(&self) -> Topic;

    /// Takes one measurement.
    ///
    /// # Errors
    ///
    /// Returns an error when the whole topic is unavailable. If only some fields are missing,
    /// return a payload whose missing fields are [`crate::Reading::Unavailable`].
    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError>;

    /// How soon to measure again when the latest result was only a baseline.
    ///
    /// Rates need two measurements. Returning a short delay after the first one gives a view that
    /// just opened its rates at once instead of after a full interval. The engine ignores the
    /// delay when the normal interval is shorter.
    fn warm_up(&self) -> Option<Duration> {
        None
    }

    /// Called when nothing needs the topic any more, or monitoring is paused.
    ///
    /// Release expensive handles here. Keep counter baselines: the interval is still accountable,
    /// or becomes an explicit gap if it grows too long.
    fn suspend(&mut self) {}
}

/// One collector run, successful or not.
#[derive(Clone, Debug)]
pub struct Update {
    /// The topic measured.
    pub topic: Topic,
    /// When the measurement started.
    pub at: Timestamp,
    /// How long the collector took.
    pub took: Duration,
    /// The measurement, or why there is none.
    pub result: Result<Payload, Unavailable>,
}
