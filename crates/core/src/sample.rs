//! The values that collectors measure.
//!
//! Units are part of each field's name or documentation. Percentages run from 0 to 100. A field
//! that some systems cannot measure is a [`Reading`], so its absence always has a reason.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::counter::CounterStep;
use crate::reading::{Reading, UnavailableKind};
use crate::source::SourceId;
use crate::units::bytes_per_second;

/// Processor utilization and state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuSample {
    /// The processor's marketing name.
    pub model: Reading<String>,
    /// Physical core count.
    pub physical_cores: Reading<usize>,
    /// Utilization of the whole machine, where 100 means every logical processor is busy.
    pub utilization: Reading<f32>,
    /// One entry per logical processor.
    pub logical: Vec<LogicalCpu>,
    /// Package temperature in degrees Celsius.
    pub temperature_celsius: Reading<f32>,
    /// Package power in watts.
    pub power_watts: Reading<f32>,
    /// Load averages over 1, 5 and 15 minutes. Windows has no equivalent.
    pub load_average: Reading<[f64; 3]>,
    /// Seconds since the operating system started.
    pub uptime_seconds: u64,
}

/// One logical processor.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LogicalCpu {
    /// Utilization of this processor.
    pub utilization: Reading<f32>,
    /// Current frequency in megahertz.
    pub frequency_mhz: Reading<u64>,
    /// Whether this is a performance or an efficiency core.
    pub kind: Reading<CoreKind>,
}

/// The class of a core on hybrid processors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreKind {
    /// Optimized for speed.
    Performance,
    /// Optimized for power use.
    Efficiency,
}

/// Physical memory and swap, in bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySample {
    /// Memory fitted in the computer. More than `total` when firmware or a GPU reserves some.
    pub installed: Reading<u64>,
    /// Memory visible to the operating system.
    pub total: u64,
    /// Total minus available.
    pub used: u64,
    /// Memory that programs can obtain without swapping.
    pub available: u64,
    /// File cache that can be reclaimed.
    pub cached: Reading<u64>,
    /// Memory held in compressed form.
    pub compressed: Reading<u64>,
    /// Swap or page file capacity.
    pub swap_total: u64,
    /// Swap or page file in use.
    pub swap_used: u64,
    /// How short of memory the operating system says it is.
    pub pressure: Reading<MemoryPressure>,
}

/// The operating system's own judgement of memory shortage. It is not derived from the used
/// percentage, because a full cache is not a shortage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryPressure {
    /// No shortage.
    Normal,
    /// Programs sometimes wait for memory. Windows does not report this level.
    Elevated,
    /// The system is short of memory.
    High,
}

impl MemorySample {
    /// Used memory as a percentage of the total.
    #[must_use]
    pub fn used_percent(&self) -> Reading<f32> {
        if self.total == 0 {
            return Reading::unsupported();
        }
        Reading::Available((self.used as f64 / self.total as f64 * 100.0) as f32)
    }
}

/// All graphics processors.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuSample {
    /// One entry per device.
    pub devices: Vec<GpuDevice>,
}

/// One graphics processor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuDevice {
    /// Stable identity.
    pub id: SourceId,
    /// Display name.
    pub name: String,
    /// Whether the device is integrated or dedicated.
    pub class: Reading<GpuClass>,
    /// The busiest engine's utilization. Engines run in parallel, so this is never their sum.
    pub utilization: Reading<f32>,
    /// Utilization per engine.
    pub engines: Vec<GpuEngine>,
    /// Dedicated video memory in use, in bytes.
    pub dedicated_used: Reading<u64>,
    /// Dedicated video memory capacity, in bytes.
    pub dedicated_total: Reading<u64>,
    /// Shared or unified system memory in use, in bytes.
    pub shared_used: Reading<u64>,
    /// Temperature in degrees Celsius.
    pub temperature_celsius: Reading<f32>,
    /// Core clock in megahertz.
    pub clock_mhz: Reading<u64>,
    /// Power draw in watts.
    pub power_watts: Reading<f32>,
    /// Fan speed in revolutions per minute.
    pub fan_rpm: Reading<u32>,
}

/// The class of a graphics processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuClass {
    /// Shares system memory.
    Integrated,
    /// Has its own memory.
    Dedicated,
}

/// Activity of one kind of GPU engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuEngine {
    /// The engine.
    pub kind: GpuEngineKind,
    /// Its utilization.
    pub utilization: Reading<f32>,
}

/// Kinds of GPU engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuEngineKind {
    /// Graphics rendering.
    ThreeD,
    /// General computation.
    Compute,
    /// Video encoding.
    VideoEncode,
    /// Video decoding.
    VideoDecode,
    /// Memory transfers.
    Copy,
    /// Anything else the driver reports.
    Other,
}

/// All network interfaces.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NetworkSample {
    /// One entry per interface, including those not selected.
    pub interfaces: Vec<InterfaceSample>,
    /// The interfaces that make up the headline rate, and why.
    pub selection: ResolvedSelection,
}

impl NetworkSample {
    /// The combined rate of the selected interfaces.
    ///
    /// Selected interfaces known to be disconnected are skipped. The result is pending until every
    /// other selected interface has a rate, so a new adapter never makes the total look too low.
    #[must_use]
    pub fn selected_rate(&self) -> Reading<TransferRate> {
        let mut total = TransferRate::default();
        let mut any = false;
        for interface in &self.interfaces {
            if !self.selection.ids.contains(&interface.id)
                || interface.connected.value() == Some(&false)
            {
                continue;
            }
            match interface.rate() {
                Reading::Available(rate) => {
                    total.received += rate.received;
                    total.transmitted += rate.transmitted;
                    any = true;
                }
                missing @ Reading::Unavailable(_) => return missing,
            }
        }
        if any {
            Reading::Available(total)
        } else {
            crate::reading::Unavailable::new(crate::reading::UnavailableKind::Disconnected)
                .with_detail("No monitored network adapter is connected")
                .with_recovery("Connect a network or choose another adapter")
                .into()
        }
    }
}

/// Which interfaces were chosen for the headline rate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedSelection {
    /// Identities of the chosen interfaces.
    pub ids: Vec<SourceId>,
    /// A short explanation for the user.
    pub explanation: String,
}

/// One network interface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InterfaceSample {
    /// Stable identity.
    pub id: SourceId,
    /// Display name.
    pub name: String,
    /// What kind of interface it is.
    pub kind: InterfaceKind,
    /// Whether it is connected, where known.
    pub connected: Reading<bool>,
    /// When SlothBar saw it connect, in milliseconds since the Unix epoch. Unavailable if it was
    /// already connected when monitoring began.
    pub connected_since: Reading<i64>,
    /// Cumulative bytes received, as the operating system reports them.
    pub received_total: u64,
    /// Cumulative bytes transmitted, as the operating system reports them.
    pub transmitted_total: u64,
    /// The latest received interval. Accounting must use this and not the totals.
    pub received: CounterStep,
    /// The latest transmitted interval. Accounting must use this and not the totals.
    pub transmitted: CounterStep,
}

impl InterfaceSample {
    /// The transfer rate over the latest interval.
    #[must_use]
    pub fn rate(&self) -> Reading<TransferRate> {
        let rate = |step: CounterStep| match step {
            CounterStep::Delta { amount, elapsed } => bytes_per_second(amount, elapsed),
            _ => None,
        };
        match (rate(self.received), rate(self.transmitted)) {
            (Some(received), Some(transmitted)) => Reading::Available(TransferRate {
                received,
                transmitted,
            }),
            _ => Reading::pending(),
        }
    }
}

/// Transfer rates in bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransferRate {
    /// Download, in bytes per second.
    pub received: f64,
    /// Upload, in bytes per second.
    pub transmitted: f64,
}

/// Kinds of network interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceKind {
    /// Wired Ethernet.
    Ethernet,
    /// Wi-Fi.
    WiFi,
    /// Cellular modem.
    Mobile,
    /// VPN tunnel. Its traffic is also carried by a physical interface.
    Vpn,
    /// Virtual machine, container or bridge interface.
    Virtual,
    /// Loopback.
    Loopback,
    /// Could not be classified.
    Unknown,
}

impl InterfaceKind {
    /// Whether the interface is hardware, so its traffic is not a copy of another interface's.
    #[must_use]
    pub const fn is_physical(self) -> bool {
        matches!(self, Self::Ethernet | Self::WiFi | Self::Mobile)
    }
}

/// How each adapter is connected. Addresses are personal data: hide them in privacy mode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdapterDetailsSample {
    /// One entry per adapter, with the same identities as [`NetworkSample::interfaces`].
    pub adapters: Vec<AdapterDetails>,
    /// Name servers the system uses, most preferred first.
    pub dns_servers: Reading<Vec<IpAddr>>,
}

/// The connection details of one adapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdapterDetails {
    /// Same identity as in [`InterfaceSample`].
    pub id: SourceId,
    /// Display name.
    pub name: String,
    /// The hardware or driver description.
    pub description: Reading<String>,
    /// What kind of interface it is.
    pub kind: InterfaceKind,
    /// Whether it is connected, where known.
    pub connected: Reading<bool>,
    /// IPv4 and IPv6 addresses of this computer on the adapter.
    pub addresses: Reading<Vec<AdapterAddress>>,
    /// Gateways reached through the adapter.
    pub gateways: Reading<Vec<IpAddr>>,
    /// Negotiated link speed.
    pub link_speed: Reading<LinkSpeed>,
    /// Wi-Fi signal quality, where 100 means -50 dBm or better and 0 means -100 dBm or worse.
    pub wifi_signal_percent: Reading<u8>,
    /// Wi-Fi network name. Personal data.
    pub wifi_name: Reading<String>,
}

/// An address with the length of its network prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterAddress {
    /// The address.
    pub address: IpAddr,
    /// Bits that identify the network.
    pub prefix: u8,
}

/// Link speed in bits per second. It limits the local link, not the internet connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkSpeed {
    /// Receiving.
    pub receive: u64,
    /// Transmitting.
    pub transmit: u64,
}

/// Disk activity per device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskActivitySample {
    /// One entry per device.
    pub devices: Vec<DiskActivity>,
}

impl DiskActivitySample {
    /// The combined rate of all devices.
    ///
    /// The result is pending until every device that can report has a rate, so a new device never
    /// makes the total look too low. Devices that cannot report are left out.
    #[must_use]
    pub fn total_rate(&self) -> Reading<DiskRate> {
        let mut total = DiskRate::default();
        let mut missing = None;
        let mut any = false;
        for device in &self.devices {
            match (&device.read_rate, &device.write_rate) {
                (Reading::Available(read), Reading::Available(written)) => {
                    total.read += read;
                    total.written += written;
                    any = true;
                }
                (Reading::Unavailable(reason), _) | (_, Reading::Unavailable(reason)) => {
                    if reason.kind == UnavailableKind::Pending {
                        return Reading::pending();
                    }
                    missing = Some(reason.clone());
                }
            }
        }
        match missing {
            _ if any => Reading::Available(total),
            Some(reason) => reason.into(),
            None => Reading::unsupported(),
        }
    }
}

/// Disk rates in bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskRate {
    /// Bytes per second read.
    pub read: f64,
    /// Bytes per second written.
    pub written: f64,
}

/// Activity of one disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiskActivity {
    /// Stable identity.
    pub id: SourceId,
    /// Display name.
    pub name: String,
    /// Bytes per second read.
    pub read_rate: Reading<f64>,
    /// Bytes per second written.
    pub write_rate: Reading<f64>,
    /// Completed reads per second.
    pub read_ops: Reading<f64>,
    /// Completed writes per second.
    pub write_ops: Reading<f64>,
    /// Share of the interval in which the disk had work to do.
    pub busy_percent: Reading<f32>,
}

/// Storage capacity per volume.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageCapacitySample {
    /// One entry per mounted volume.
    pub volumes: Vec<Volume>,
}

/// One mounted volume.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
    /// Stable identity.
    pub id: SourceId,
    /// Mount point or drive letter.
    pub mount: String,
    /// Capacity in bytes.
    pub total: u64,
    /// Free bytes available to the user.
    pub available: u64,
}

/// Temperature and other sensors.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SensorSample {
    /// One entry per sensor.
    pub sensors: Vec<Sensor>,
}

/// One sensor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sensor {
    /// Stable identity.
    pub id: SourceId,
    /// Label reported by the hardware.
    pub label: String,
    /// What it measures, which also fixes the unit.
    pub kind: SensorKind,
    /// The value.
    pub value: Reading<f32>,
}

/// Kinds of sensor and their units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensorKind {
    /// Degrees Celsius.
    Temperature,
    /// Revolutions per minute.
    FanSpeed,
    /// Volts.
    Voltage,
    /// Amperes.
    Current,
    /// Watts.
    Power,
}

/// All batteries.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BatterySample {
    /// One entry per battery.
    pub batteries: Vec<Battery>,
}

/// One battery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Battery {
    /// Stable identity.
    pub id: SourceId,
    /// Display name.
    pub name: String,
    /// Charge level.
    pub charge_percent: Reading<f32>,
    /// Whether it is charging.
    pub charging: Reading<bool>,
    /// Power flow in watts, positive while charging.
    pub power_watts: Reading<f32>,
    /// Estimated seconds until empty, or until full while charging.
    pub remaining_seconds: Reading<u64>,
    /// Full-charge capacity as a percentage of the design capacity.
    pub health_percent: Reading<f32>,
    /// Completed charge cycles.
    pub cycles: Reading<u32>,
    /// Energy the battery holds when full, in watt-hours.
    pub full_capacity_wh: Reading<f32>,
    /// Energy the battery was designed to hold, in watt-hours.
    pub design_capacity_wh: Reading<f32>,
}

/// Running processes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcessTable {
    /// One entry per process, in no particular order.
    pub processes: Vec<ProcessSample>,
}

/// Identifies one process for its whole life.
///
/// The start stamp makes the identity safe when the operating system reuses a process id.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct ProcessKey {
    /// Operating system process id.
    pub pid: u32,
    /// When it started, as the operating system records it: clock ticks since the computer started
    /// on Linux, units of 100 nanoseconds on Windows and seconds on macOS. Setting the clock does
    /// not change it.
    ///
    /// Later processes have larger stamps, as long as the clock is not set back on Windows or
    /// macOS. It means nothing else, so show
    /// [`ProcessSample::started_at`] instead.
    pub start: u64,
}

impl ProcessKey {
    /// Reads the identity of a Linux process from the text of its `/proc/<pid>/stat`.
    #[must_use]
    pub fn from_proc_stat(pid: u32, stat: &str) -> Option<Self> {
        // The name is in parentheses and can contain spaces and parentheses itself. The start
        // follows as the 22nd field, and the name is the second.
        let (_, fields) = stat.rsplit_once(')')?;
        let start = fields.split_whitespace().nth(19)?.parse().ok()?;
        Some(Self { pid, start })
    }
}

/// One process.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcessSample {
    /// Identity.
    pub key: ProcessKey,
    /// Start time in seconds since the Unix epoch, for display.
    pub started_at: Option<u64>,
    /// Parent process id. Check start stamps before treating it as a relationship.
    pub parent_pid: Option<u32>,
    /// Executable name.
    pub name: Arc<str>,
    /// Share of the whole machine's processor time, on the same scale as
    /// [`CpuSample::utilization`].
    pub cpu: Reading<f32>,
    /// Resident memory in bytes. Shared pages are counted in every process that maps them, so
    /// adding up processes gives too much.
    pub memory: u64,
    /// The part of `memory` that belongs to this process alone, so that adding it up counts nothing
    /// twice. On Linux, forked processes that still share a page each count their part of it.
    pub private_memory: Reading<u64>,
    /// What the process does within a multi-process application.
    pub role: Reading<ProcessRole>,
    /// Thread count.
    pub threads: Reading<u32>,
    /// Bytes per second read. Windows counts every kind of file, including network files.
    pub disk_read_rate: Reading<f64>,
    /// Bytes per second written, counted like `disk_read_rate`.
    pub disk_write_rate: Reading<f64>,
    /// Bytes read since the process started, counted like `disk_read_rate`. On Linux, this can
    /// include programs that it started and that ended before they were measured.
    #[serde(default)]
    pub disk_read_total: Reading<u64>,
    /// Bytes written since the process started, counted like `disk_read_total`.
    #[serde(default)]
    pub disk_write_total: Reading<u64>,
}

/// What a process does within a multi-process application such as a browser or code editor.
///
/// Collectors derive it from the arguments of applications known to label their processes, and keep
/// nothing else of the command line. Every other process has no role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessRole {
    /// The process that started the others.
    Main,
    /// Draws a page or window.
    Renderer,
    /// Talks to the graphics driver.
    Gpu,
    /// Runs browser extensions.
    Extension,
    /// A helper service, such as network or audio. Current Visual Studio Code versions also run
    /// their extension host as one, without saying which.
    Utility,
    /// A language server started by an editor.
    LanguageServer,
    /// Waits to report a crash.
    CrashHandler,
}

/// GPU use per process.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcessGpuTable {
    /// One entry per process, device and engine in use. A process that only holds video memory has
    /// one entry with a utilization of zero.
    ///
    /// Memory belongs to the process and device, so entries that differ only in their engine repeat
    /// it. Count it once.
    pub entries: Vec<ProcessGpu>,
}

/// One process's use of one GPU engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProcessGpu {
    /// The process.
    pub process: ProcessKey,
    /// The device.
    pub device: SourceId,
    /// The engine.
    pub engine: GpuEngineKind,
    /// The process's share of the engine.
    pub utilization: Reading<f32>,
    /// Dedicated video memory in bytes.
    pub dedicated_memory: Reading<u64>,
    /// Shared memory in bytes.
    pub shared_memory: Reading<u64>,
}

/// Network use per process.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcessNetworkTable {
    /// One entry per process.
    pub entries: Vec<ProcessNetwork>,
    /// Traffic that could not be tied to a process.
    pub unattributed: Reading<TransferRate>,
    /// Open connections that could not be tied to a process.
    pub unattributed_connections: u32,
    /// Events the operating system dropped since the previous sample.
    pub dropped_events: u64,
}

/// One process's network use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProcessNetwork {
    /// The process.
    pub process: ProcessKey,
    /// Current transfer rate.
    pub rate: Reading<TransferRate>,
    /// Bytes received since monitoring of the process began.
    pub received: Reading<u64>,
    /// Bytes transmitted since monitoring of the process began.
    pub transmitted: Reading<u64>,
    /// Open TCP connections, without listening sockets. UDP has no connections to count.
    pub connections: Reading<u32>,
}

/// Open sockets and who owns them. Endpoints are personal data: keep them in memory only, and
/// hide them in privacy mode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConnectionTable {
    /// One entry per socket.
    pub connections: Vec<Connection>,
}

/// One socket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    /// The owner, or `None` if the system does not tell this user.
    pub process: Option<ProcessKey>,
    /// The transport protocol.
    pub protocol: TransportProtocol,
    /// This computer's end.
    pub local: SocketAddr,
    /// The other end. `None` for listening and unconnected sockets.
    pub remote: Option<SocketAddr>,
    /// The TCP state. `None` for UDP, which has none.
    pub state: Option<TcpState>,
}

/// Transport protocols.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportProtocol {
    /// TCP.
    Tcp,
    /// UDP, which also carries QUIC.
    Udp,
}

/// States of a TCP socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TcpState {
    /// Waiting for incoming connections.
    Listening,
    /// Being set up.
    Opening,
    /// Open.
    Established,
    /// Being closed.
    Closing,
    /// Closed, and kept briefly to absorb late packets.
    TimeWait,
}

impl TcpState {
    /// Whether the socket is a connection that still exists.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Opening | Self::Established | Self::Closing)
    }
}

/// The addresses that other computers see. Personal data: hide them in privacy mode and never store
/// them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicAddressSample {
    /// The IPv4 address.
    pub v4: Reading<Ipv4Addr>,
    /// The IPv6 address. Many connections have none.
    pub v6: Reading<Ipv6Addr>,
    /// When the service last answered, in milliseconds since the Unix epoch.
    pub checked_at: Option<i64>,
    /// The latest change since monitoring began. `at` identifies it.
    pub change: Option<PublicAddressChange>,
}

/// A public address that was replaced by another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicAddressChange {
    /// When it was noticed, in milliseconds since the Unix epoch.
    pub at: i64,
    /// The previous address.
    pub from: IpAddr,
    /// The new address.
    pub to: IpAddr,
}

/// Internet quality from active probes. Times are in milliseconds since the Unix epoch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QualitySample {
    /// Round-trip latency to the fastest target in the latest round, in milliseconds.
    pub latency_millis: Reading<f64>,
    /// Mean difference between consecutive round trips to the same target, in milliseconds.
    pub jitter_millis: Reading<f64>,
    /// Probes lost in the recent window, as a percentage of those sent. Targets that never
    /// answered are left out, because they say nothing about the connection.
    pub loss_percent: Reading<f32>,
    /// Time for a name server to answer, in milliseconds.
    pub dns_millis: Reading<f64>,
    /// Round-trip latency to the gateway, in milliseconds. Many gateways never answer.
    pub gateway_millis: Reading<f64>,
    /// What the evidence says about the connection.
    pub state: ConnectionState,
    /// The evidence in one sentence.
    pub explanation: String,
    /// When the state began.
    pub state_since: i64,
    /// Start of the current period without an outage or a gap in monitoring.
    pub up_since: Option<i64>,
    /// The latest result of each target.
    pub targets: Vec<TargetQuality>,
    /// Recent outages, oldest first. The list is bounded, and `started_at` identifies an entry.
    pub outages: Vec<Outage>,
}

/// What the probes of one target found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TargetQuality {
    /// The target as the user wrote it.
    pub target: String,
    /// Median round trip of the latest round, in milliseconds.
    pub latency_millis: Reading<f64>,
    /// Probes lost in the recent window, as a percentage of those sent.
    pub loss_percent: Reading<f32>,
}

/// A confirmed loss of connectivity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outage {
    /// The first failed round. The real start is up to one interval earlier.
    pub started_at: i64,
    /// The recovery, or the last failed round if there was none yet.
    pub until: i64,
    /// What failed.
    pub cause: ConnectionState,
    /// How it ended.
    pub end: OutageEnd,
}

/// How an outage ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutageEnd {
    /// Still going on.
    Ongoing,
    /// Connectivity returned.
    Recovered,
    /// Monitoring stopped or the computer slept, so the real end is unknown.
    Unknown,
}

/// The state of the internet connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    /// Probes succeed.
    Online,
    /// No local network link.
    LocalDown,
    /// The gateway does not answer.
    GatewayUnreachable,
    /// Addresses answer but names do not resolve.
    DnsFailure,
    /// One endpoint fails while others answer.
    EndpointFailure,
    /// Every independent endpoint fails.
    Offline,
    /// Not enough evidence.
    Uncertain,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linux_identity_survives_odd_program_names() {
        let stat = "812 (tricky) S 1 (x) R 1 812 812 0 -1 4194304 100 0 0 0 5 3 0 0 20 0 1 0 \
                    987654 2000 300 18446744073709551615";
        let key = ProcessKey {
            pid: 812,
            start: 987_654,
        };
        assert_eq!(ProcessKey::from_proc_stat(812, stat), Some(key));
        assert_eq!(ProcessKey::from_proc_stat(812, "812 (cut off) S 1"), None);
    }
}
