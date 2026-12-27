//! Internet quality from small active probes.
//!
//! Nothing is sent until the user turns the checks on. A round every few seconds sends up to three
//! pings (or TCP connections) to each target, one or two pings to the gateway, and one query to a
//! name server. The answers are only timed: no content is read, and nothing about this computer is
//! sent beyond what any connection reveals.

mod dns;
mod probe;
mod verdict;

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use slothbar_core::sample::{QualitySample, TargetQuality};
use slothbar_core::settings::{ProbeTarget, QualitySettings};
use slothbar_core::{
    Collector, CollectorError, Payload, Reading, Timestamp, Topic, Unavailable, UnavailableKind,
};

use crate::details::LinkState;
use crate::speed::TestRunning;
use probe::{Outcome, Prober, SystemProber};
use verdict::{Evidence, Gateway, Verdicts};

/// Probes per target and round.
const PROBES: usize = 3;
/// Pause between probes of one target, so that a short burst of loss does not hit all of them.
const SPACING: Duration = Duration::from_millis(100);
/// The least time that a probe waits. It waits for the rest of the round if that is longer, so
/// that a slow connection does not look like a broken one.
const TIMEOUT: Duration = Duration::from_millis(900);
/// How long the system's name server may take before others are asked as well.
const HEDGE: Duration = Duration::from_millis(600);
/// Time for all probes of a round. It stays below the engine's shutdown limit.
const ROUND: Duration = Duration::from_millis(1850);
/// Rounds that packet loss covers.
const LOSS_ROUNDS: usize = 30;
/// Rounds that jitter covers.
const JITTER_ROUNDS: usize = 6;
/// Delay before a failed round is checked again.
const RECHECK: Duration = Duration::from_secs(3);

/// The user's settings for internet quality, shared so that a change applies to the next round.
#[derive(Clone, Debug, Default)]
pub struct SharedQuality(Arc<Mutex<QualitySettings>>);

impl SharedQuality {
    /// Replaces the settings.
    pub fn set(&self, settings: QualitySettings) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = settings;
    }

    fn get(&self) -> QualitySettings {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

type ReadLink = Box<dyn FnMut() -> Result<LinkState, CollectorError> + Send>;

/// Measures latency, jitter, packet loss and name resolution, and tells kinds of failure apart.
pub struct QualityCollector {
    settings: SharedQuality,
    prober: Arc<dyn Prober>,
    read_link: ReadLink,
    windows: HashMap<ProbeTarget, Window>,
    /// Gateways that have answered. Silence from any other one proves nothing.
    responsive_gateways: HashSet<IpAddr>,
    /// Gateways through which a target has answered. `None` stands for an unknown one.
    open_gateways: HashSet<Option<IpAddr>>,
    verdicts: Verdicts,
    test_running: TestRunning,
    latest: Option<QualitySample>,
}

/// Recent results of one target.
#[derive(Default)]
struct Window {
    ever_answered: bool,
    rounds: VecDeque<Round>,
}

struct Round {
    /// Other targets answered when this one did not, so the connection was not the cause.
    only_target: bool,
    sent: u32,
    lost: u32,
    /// Differences between consecutive round trips, in milliseconds.
    changes: Vec<f64>,
}

/// What one round found out about one target.
struct Finding {
    round_trips: Vec<Duration>,
    lost: u32,
    /// Why nothing could be sent.
    unusable: Option<Unavailable>,
}

impl QualityCollector {
    /// Creates a collector that probes the real network once `settings` allow it, except while a
    /// speed test is running.
    #[must_use]
    pub fn new(settings: SharedQuality, test_running: TestRunning) -> Self {
        Self {
            test_running,
            ..Self::with(
                settings,
                Arc::new(SystemProber),
                Box::new(crate::system::link_state),
            )
        }
    }

    fn with(settings: SharedQuality, prober: Arc<dyn Prober>, read_link: ReadLink) -> Self {
        Self {
            settings,
            prober,
            read_link,
            windows: HashMap::new(),
            responsive_gateways: HashSet::new(),
            open_gateways: HashSet::new(),
            verdicts: Verdicts::default(),
            test_running: TestRunning::default(),
            latest: None,
        }
    }

    fn sample(&mut self, now: Timestamp, settings: &QualitySettings) -> QualitySample {
        let link = (self.read_link)().unwrap_or_default();
        let targets: Vec<(&String, Result<ProbeTarget, &'static str>)> = settings
            .targets
            .iter()
            .take(QualitySettings::MAX_TARGETS)
            .map(|text| (text, text.parse()))
            .collect();
        self.windows
            .retain(|known, _| targets.iter().any(|(_, t)| t.as_ref() == Ok(known)));

        let offline = link.connected == Some(false) || link.default_route == Some(false);
        let probes = if offline {
            Probes::default()
        } else {
            send(&self.prober, &link, &targets, &settings.dns_name)
        };

        if let (Some(address), Some(Outcome::Answered(_))) = (link.gateway, &probes.gateway) {
            self.responsive_gateways.insert(address.ip());
        }
        let gateway = match (&probes.gateway, link.gateway) {
            (Some(Outcome::Answered(_)), _) => Gateway::Answers,
            (Some(Outcome::Lost), Some(address))
                if self.responsive_gateways.contains(&address.ip()) =>
            {
                Gateway::WentSilent
            }
            _ => Gateway::Unknown,
        };
        let answered = |finding: &Finding| !finding.round_trips.is_empty();
        let usable: Vec<_> = probes
            .targets
            .iter()
            .flatten()
            .filter(|finding| finding.unusable.is_none())
            .collect();
        let any_answered = usable.iter().any(|finding| answered(finding));
        let through = link.gateway.map(|address| address.ip());
        if any_answered {
            self.open_gateways.insert(through);
        }
        let verdict = self.verdicts.judge(
            now,
            &Evidence {
                connected: link.connected,
                default_route: link.default_route,
                gateway,
                answered: usable.iter().filter(|finding| answered(finding)).count(),
                silent: usable.iter().filter(|finding| !answered(finding)).count(),
                answered_before: self.open_gateways.contains(&through),
                names_resolve: probes.names_resolve,
            },
        );

        // One dead target says nothing about the connection, so its loss stays out of the total
        // while others answer.
        let mut results = Vec::with_capacity(targets.len());
        for (index, (text, target)) in targets.iter().enumerate() {
            let target = match target {
                Ok(target) => target,
                Err(problem) => {
                    let reason = || Unavailable::new(UnavailableKind::Error).with_detail(*problem);
                    results.push(TargetQuality {
                        target: (*text).clone(),
                        latency_millis: reason().into(),
                        loss_percent: reason().into(),
                    });
                    continue;
                }
            };
            let window = self.windows.entry(target.clone()).or_default();
            let finding = probes.targets.get(index).and_then(Option::as_ref);
            let latency_millis = match finding {
                None => no_connection().into(),
                Some(Finding {
                    unusable: Some(reason),
                    ..
                }) => reason.clone().into(),
                Some(finding) => {
                    window.record(finding, any_answered);
                    median_millis(&finding.round_trips)
                        .map_or_else(|| no_answer().into(), Reading::Available)
                }
            };
            results.push(TargetQuality {
                target: (*text).clone(),
                latency_millis,
                loss_percent: window.loss(),
            });
        }

        let fastest = results
            .iter()
            .filter_map(|result| result.latency_millis.value().copied())
            .reduce(f64::min);
        let missing = || {
            results
                .iter()
                .find_map(|result| result.latency_millis.reason().cloned())
                .unwrap_or_else(|| {
                    Unavailable::new(UnavailableKind::Disabled)
                        .with_detail("No address to check is set")
                        .with_recovery("Add one in Settings")
                })
        };
        QualitySample {
            latency_millis: fastest.map_or_else(|| missing().into(), Reading::Available),
            jitter_millis: self.jitter(),
            loss_percent: self.loss(),
            dns_millis: match (&probes.dns, offline) {
                (_, true) => no_connection().into(),
                (Some(Outcome::Answered(time)), _) => Reading::Available(millis(*time)),
                (Some(Outcome::Lost), _) => no_answer().into(),
                (Some(Outcome::Unusable(reason)), _) => reason.clone().into(),
                (None, _) => Unavailable::new(UnavailableKind::Unsupported)
                    .with_detail("The system's name server is not known")
                    .into(),
            },
            gateway_millis: match (probes.gateway, offline) {
                (_, true) => no_connection().into(),
                (Some(Outcome::Answered(time)), _) => Reading::Available(millis(time)),
                (Some(Outcome::Lost), _) if gateway == Gateway::WentSilent => no_answer().into(),
                (Some(Outcome::Lost), _) => Unavailable::new(UnavailableKind::Unsupported)
                    .with_detail("The gateway does not answer pings")
                    .into(),
                (Some(Outcome::Unusable(reason)), _) => reason.into(),
                (None, _) => Unavailable::new(UnavailableKind::Unsupported)
                    .with_detail("The gateway's address is not known")
                    .into(),
            },
            state: verdict.state,
            explanation: verdict.explanation,
            state_since: verdict.since,
            up_since: self.verdicts.up_since(),
            targets: results,
            outages: self.verdicts.outages(),
        }
    }

    fn jitter(&self) -> Reading<f64> {
        let changes: Vec<f64> = self
            .windows
            .values()
            .flat_map(|window| window.rounds.iter().rev().take(JITTER_ROUNDS))
            .flat_map(|round| round.changes.iter().copied())
            .collect();
        if changes.is_empty() {
            return Reading::pending();
        }
        Reading::Available(changes.iter().sum::<f64>() / changes.len() as f64)
    }

    fn loss(&self) -> Reading<f32> {
        percent_lost(
            self.windows
                .values()
                .filter(|window| window.ever_answered)
                .flat_map(|window| &window.rounds)
                .filter(|round| !round.only_target),
        )
    }
}

impl Collector for QualityCollector {
    fn topic(&self) -> Topic {
        Topic::Quality
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let settings = self.settings.get();
        if !settings.enabled {
            self.suspend();
            return Err(CollectorError::Disabled(
                "Internet quality checks contact other computers, so they are off until you turn them on"
                    .to_owned(),
            ));
        }
        // A speed test fills the connection, so probes would show delays and losses of its making.
        if let (true, Some(latest)) = (self.test_running.get(), &self.latest) {
            self.verdicts.skip(now);
            return Ok(QualitySample {
                explanation: "Checks are paused while a speed test runs".to_owned(),
                ..latest.clone()
            }
            .into());
        }
        let sample = self.sample(now, &settings);
        self.latest = Some(sample.clone());
        Ok(sample.into())
    }

    /// Checks a failure again soon, so that a real outage is confirmed within seconds.
    fn warm_up(&self) -> Option<Duration> {
        self.verdicts.is_unconfirmed().then_some(RECHECK)
    }

    fn suspend(&mut self) {
        self.verdicts.interrupt();
        self.windows.clear();
        self.latest = None;
    }
}

impl Window {
    fn record(&mut self, finding: &Finding, others_answered: bool) {
        let answered = !finding.round_trips.is_empty();
        self.ever_answered |= answered;
        if self.rounds.len() == LOSS_ROUNDS {
            self.rounds.pop_front();
        }
        self.rounds.push_back(Round {
            only_target: !answered && others_answered,
            sent: finding.lost + finding.round_trips.len() as u32,
            lost: finding.lost,
            changes: finding
                .round_trips
                .windows(2)
                .map(|pair| (millis(pair[1]) - millis(pair[0])).abs())
                .collect(),
        });
    }

    fn loss(&self) -> Reading<f32> {
        if self.ever_answered {
            percent_lost(self.rounds.iter())
        } else {
            Unavailable::new(UnavailableKind::Pending)
                .with_detail("It has not answered yet, so it may ignore these checks")
                .into()
        }
    }
}

fn percent_lost<'a>(rounds: impl Iterator<Item = &'a Round>) -> Reading<f32> {
    let (sent, lost) = rounds.fold((0, 0), |(sent, lost), round| {
        (sent + round.sent, lost + round.lost)
    });
    if sent == 0 {
        return Reading::pending();
    }
    Reading::Available((f64::from(lost) / f64::from(sent) * 100.0) as f32)
}

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn median_millis(times: &[Duration]) -> Option<f64> {
    let mut times = times.to_vec();
    times.sort_unstable();
    let middle = times.len() / 2;
    match times.len() {
        0 => None,
        length if length % 2 == 1 => Some(millis(times[middle])),
        _ => Some(f64::midpoint(
            millis(times[middle - 1]),
            millis(times[middle]),
        )),
    }
}

fn no_answer() -> Unavailable {
    Unavailable::new(UnavailableKind::Disconnected).with_detail("No answer to the latest check")
}

fn no_connection() -> Unavailable {
    Unavailable::new(UnavailableKind::Disconnected).with_detail("No network is connected")
}

/// The raw results of one round.
#[derive(Default)]
struct Probes {
    /// In the order of the targets. `None` for one that could not be read.
    targets: Vec<Option<Finding>>,
    gateway: Option<Outcome>,
    dns: Option<Outcome>,
    names_resolve: Option<bool>,
}

/// Sends the probes of one round at the same time and waits for all of them.
fn send(
    prober: &Arc<dyn Prober>,
    link: &LinkState,
    targets: &[(&String, Result<ProbeTarget, &'static str>)],
    dns_name: &str,
) -> Probes {
    let deadline = Instant::now() + ROUND;
    thread::scope(|scope| {
        let targets: Vec<_> = targets
            .iter()
            .map(|(_, target)| {
                let target = target.as_ref().ok()?;
                Some(scope.spawn(move || probe_target(prober, target, deadline)))
            })
            .collect();
        let gateway = link.gateway.map(|address| {
            scope.spawn(move || match prober.echo(address, TIMEOUT) {
                // One lost ping is common on a busy Wi-Fi network.
                Outcome::Lost => prober.echo(address, remaining(deadline)),
                outcome => outcome,
            })
        });
        let names = scope.spawn(|| resolve(prober, &link.dns_servers, dns_name, deadline));

        // A probe that panics counts as one that was not made.
        let (dns, names_resolve) = names.join().unwrap_or_default();
        Probes {
            targets: targets
                .into_iter()
                .map(|probe| probe.and_then(|probe| probe.join().ok()))
                .collect(),
            gateway: gateway.and_then(|probe| probe.join().ok()),
            dns,
            names_resolve,
        }
    })
}

fn remaining(deadline: Instant) -> Duration {
    deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1))
}

fn probe_target(prober: &Arc<dyn Prober>, target: &ProbeTarget, deadline: Instant) -> Finding {
    let mut finding = Finding {
        round_trips: Vec::with_capacity(PROBES),
        lost: 0,
        unusable: None,
    };
    let address = match target.host.parse::<IpAddr>() {
        Ok(address) => Some(address),
        Err(_) => prober.look_up(&target.host, remaining(deadline)),
    };
    let Some(address) = address else {
        // Whether names resolve is judged separately, so this is not a lost probe.
        finding.unusable = Some(
            Unavailable::new(UnavailableKind::Error).with_detail("The name could not be looked up"),
        );
        return finding;
    };
    let address = SocketAddr::new(address, target.port.unwrap_or(0));
    // A shorter wait than `TIMEOUT` would count a slow answer as lost.
    let time_for_probe =
        |pause: Duration| deadline.saturating_duration_since(Instant::now()) >= pause + TIMEOUT;
    if !time_for_probe(Duration::ZERO) {
        finding.unusable = Some(
            Unavailable::new(UnavailableKind::Error)
                .with_detail("Looking up the name took too long for a check"),
        );
        return finding;
    }
    for index in 0..PROBES {
        if index > 0 {
            if !time_for_probe(SPACING) {
                break;
            }
            thread::sleep(SPACING);
        }
        let outcome = match target.port {
            Some(_) => prober.connect(address, remaining(deadline)),
            None => prober.echo(address, remaining(deadline)),
        };
        match outcome {
            Outcome::Answered(time) => finding.round_trips.push(time),
            Outcome::Lost => finding.lost += 1,
            Outcome::Unusable(reason) => {
                finding.unusable = Some(reason);
                break;
            }
        }
    }
    finding
}

/// Times the system's own name server. If it does not answer soon, asks a second one and the system
/// itself, because the system may use an encrypted or a VPN's server that it does not list.
fn resolve(
    prober: &Arc<dyn Prober>,
    servers: &[SocketAddr],
    name: &str,
    deadline: Instant,
) -> (Option<Outcome>, Option<bool>) {
    let query = |server: SocketAddr| prober.query(server, name, remaining(deadline));
    let answered = |outcome: &Option<Outcome>| matches!(outcome, Some(Outcome::Answered(_)));
    thread::scope(|scope| {
        let (sender, first) = mpsc::channel();
        if let Some(server) = servers.first().copied() {
            scope.spawn(move || sender.send(query(server)));
        } else {
            drop(sender);
        }
        let early = first.recv_timeout(HEDGE).ok();
        if answered(&early) {
            return (early, Some(true));
        }
        let second = servers
            .get(1)
            .copied()
            .map(|server| scope.spawn(move || query(server)));
        let resolves = prober.look_up(name, remaining(deadline)).is_some();
        // The first server may still answer late.
        let first = early.or_else(|| first.recv().ok());
        let second = second.and_then(|query| query.join().ok());
        let outcome = if answered(&first) {
            first
        } else {
            second.or(first)
        };
        let resolves = resolves || answered(&outcome);
        (outcome, Some(resolves))
    })
}

#[cfg(test)]
mod tests;
