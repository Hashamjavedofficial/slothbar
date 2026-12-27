//! What a series of checks says about the connection.

use std::collections::VecDeque;
use std::time::Duration;

use slothbar_core::Timestamp;
use slothbar_core::sample::{ConnectionState, Outage, OutageEnd};

/// Failed rounds in a row that confirm a failure.
const CONFIRM: u32 = 2;
/// Outages kept in memory.
const MAX_OUTAGES: usize = 100;
/// Without a check for this long, nobody knows what happened in between.
const SHORTEST_GAP: Duration = Duration::from_secs(60);

/// What one round observed.
#[derive(Clone, Debug)]
pub(super) struct Evidence {
    /// Whether any adapter is connected, if known.
    pub connected: Option<bool>,
    /// Whether there is a way out of the local network, if known.
    pub default_route: Option<bool>,
    pub gateway: Gateway,
    /// Targets that answered.
    pub answered: usize,
    /// Targets that did not.
    pub silent: usize,
    /// Whether any target has ever answered on this network. Some networks block every check.
    pub answered_before: bool,
    /// Whether names resolve, if that was checked.
    pub names_resolve: Option<bool>,
}

/// What is known about the gateway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gateway {
    Answers,
    /// It answered before and does not now.
    WentSilent,
    /// It never answered, or could not be asked.
    Unknown,
}

/// The state to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Verdict {
    pub state: ConnectionState,
    pub explanation: String,
    pub since: i64,
}

/// Turns rounds into states and outages. One failed round never confirms a failure.
#[derive(Default)]
pub(super) struct Verdicts {
    /// The latest round and the time between the two before it.
    previous: Option<(Timestamp, Option<Duration>)>,
    /// Consecutive rounds in which nothing answered, and when the first of them was.
    down: Option<(u32, i64)>,
    /// Consecutive rounds with this lesser failure.
    degraded: Option<(ConnectionState, u32)>,
    state: Option<(ConnectionState, i64)>,
    up_since: Option<i64>,
    outages: VecDeque<Outage>,
    unconfirmed: bool,
}

impl Verdicts {
    pub(super) fn judge(&mut self, now: Timestamp, evidence: &Evidence) -> Verdict {
        self.notice_gap(now);
        self.unconfirmed = false;
        let (state, explanation) = if evidence.answered > 0 {
            self.recover(now);
            self.judge_working(evidence)
        } else {
            self.judge_silent(now, evidence)
        };
        let since = match self.state {
            Some((current, since)) if current == state => since,
            _ => now.unix_millis,
        };
        self.state = Some((state, since));
        Verdict {
            state,
            explanation: explanation.to_owned(),
            since,
        }
    }

    /// Whether the latest round found a failure that needs another look.
    pub(super) fn is_unconfirmed(&self) -> bool {
        self.unconfirmed
    }

    pub(super) fn up_since(&self) -> Option<i64> {
        self.up_since
    }

    pub(super) fn outages(&self) -> Vec<Outage> {
        self.outages.iter().copied().collect()
    }

    /// Checks stopped, so later rounds do not continue the earlier ones.
    pub(super) fn interrupt(&mut self) {
        if let Some(outage) = self.ongoing() {
            outage.end = OutageEnd::Unknown;
        }
        *self = Self {
            outages: std::mem::take(&mut self.outages),
            ..Self::default()
        };
    }

    /// A round was left out on purpose, which is not a gap in monitoring.
    pub(super) fn skip(&mut self, now: Timestamp) {
        self.notice_gap(now);
    }

    fn notice_gap(&mut self, now: Timestamp) {
        let mut interval = None;
        if let Some((then, earlier)) = self.previous {
            let elapsed = now.elapsed_since(then);
            // Sleep can stop the monotonic clock while the wall clock keeps going.
            let wall = u64::try_from(now.unix_millis.saturating_sub(then.unix_millis)).unwrap_or(0);
            let passed = elapsed.max(Duration::from_millis(wall));
            let usual = earlier.unwrap_or(elapsed);
            if passed > SHORTEST_GAP.max(usual * 3) {
                self.interrupt();
            } else {
                interval = Some(elapsed);
            }
        }
        self.previous = Some((now, interval));
    }

    fn ongoing(&mut self) -> Option<&mut Outage> {
        self.outages
            .back_mut()
            .filter(|outage| outage.end == OutageEnd::Ongoing)
    }

    fn recover(&mut self, now: Timestamp) {
        self.down = None;
        let recovered = self.ongoing().map(|outage| {
            outage.end = OutageEnd::Recovered;
            // The clock may have been set back.
            outage.until = now.unix_millis.max(outage.started_at);
        });
        if recovered.is_some() || self.up_since.is_none() {
            self.up_since = Some(now.unix_millis);
        }
    }

    fn judge_working(&mut self, evidence: &Evidence) -> (ConnectionState, &'static str) {
        let problem = if evidence.names_resolve == Some(false) {
            Some((
                ConnectionState::DnsFailure,
                "Addresses answer, but names cannot be looked up",
            ))
        } else if evidence.silent > 0 {
            Some((
                ConnectionState::EndpointFailure,
                "One of the checked addresses does not answer, but others do",
            ))
        } else {
            None
        };
        let Some((state, explanation)) = problem else {
            self.degraded = None;
            return (ConnectionState::Online, "The internet answers");
        };
        let count = match self.degraded {
            Some((current, count)) if current == state => count.saturating_add(1),
            _ => 1,
        };
        self.degraded = Some((state, count));
        if count < CONFIRM {
            self.unconfirmed = true;
            return (
                ConnectionState::Online,
                "The internet answers. One check failed and is being repeated",
            );
        }
        (state, explanation)
    }

    fn judge_silent(
        &mut self,
        now: Timestamp,
        evidence: &Evidence,
    ) -> (ConnectionState, &'static str) {
        self.degraded = None;
        let (state, explanation) = if evidence.connected == Some(false) {
            (ConnectionState::LocalDown, "No network is connected")
        } else if evidence.default_route == Some(false) {
            (
                ConnectionState::LocalDown,
                "The local network offers no way to the internet",
            )
        } else if evidence.silent == 0 {
            return (
                ConnectionState::Uncertain,
                "No check could be made, so nothing is known",
            );
        } else if evidence.gateway == Gateway::WentSilent {
            (
                ConnectionState::GatewayUnreachable,
                "The router stopped answering",
            )
        } else if !evidence.answered_before && evidence.names_resolve == Some(true) {
            return (
                ConnectionState::Uncertain,
                "Names can be looked up, but no checked address has ever answered here. This network may block the checks",
            );
        } else if evidence.silent == 1 {
            return (
                ConnectionState::Uncertain,
                "The only checked address does not answer. A second one would show whether the internet is down",
            );
        } else if evidence.gateway == Gateway::Answers {
            (
                ConnectionState::Offline,
                "The router answers, but nothing beyond it does",
            )
        } else {
            (
                ConnectionState::Offline,
                "None of the checked addresses answers",
            )
        };

        let (count, first) = match self.down {
            Some((count, first)) => (count.saturating_add(1), first),
            None => (1, now.unix_millis),
        };
        self.down = Some((count, first));
        if count < CONFIRM {
            self.unconfirmed = true;
            return match state {
                // The system itself says so. Only the outage still waits for confirmation.
                ConnectionState::LocalDown => (state, explanation),
                _ => (
                    ConnectionState::Uncertain,
                    "Nothing answered the latest check. It is being repeated",
                ),
            };
        }
        self.up_since = None;
        if let Some(outage) = self.ongoing() {
            outage.until = now.unix_millis.max(outage.started_at);
        } else {
            if self.outages.len() == MAX_OUTAGES {
                self.outages.pop_front();
            }
            self.outages.push_back(Outage {
                started_at: first,
                until: now.unix_millis.max(first),
                cause: state,
                end: OutageEnd::Ongoing,
            });
        }
        (state, explanation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> Timestamp {
        Timestamp {
            unix_millis: i64::try_from(seconds * 1000).expect("small"),
            monotonic: Duration::from_secs(seconds),
        }
    }

    fn working() -> Evidence {
        Evidence {
            connected: Some(true),
            default_route: Some(true),
            gateway: Gateway::Answers,
            answered: 3,
            silent: 0,
            answered_before: true,
            names_resolve: Some(true),
        }
    }

    fn silent() -> Evidence {
        Evidence {
            answered: 0,
            silent: 3,
            names_resolve: Some(false),
            ..working()
        }
    }

    fn states(rounds: &[Evidence]) -> (Vec<ConnectionState>, Verdicts) {
        let mut verdicts = Verdicts::default();
        let states = rounds
            .iter()
            .zip(0..)
            .map(|(evidence, index)| verdicts.judge(at(index * 10), evidence).state)
            .collect();
        (states, verdicts)
    }

    #[test]
    fn one_failed_round_is_not_an_outage() {
        use ConnectionState::{Online, Uncertain};
        let (states, verdicts) = states(&[working(), silent(), working()]);
        assert_eq!(states, [Online, Uncertain, Online]);
        assert!(verdicts.outages().is_empty());
        assert_eq!(verdicts.up_since(), Some(0), "the connection did not end");
    }

    #[test]
    fn each_failure_is_told_apart() {
        for (evidence, expected) in [
            (silent(), ConnectionState::Offline),
            (
                Evidence {
                    gateway: Gateway::Unknown,
                    ..silent()
                },
                ConnectionState::Offline,
            ),
            (
                Evidence {
                    gateway: Gateway::WentSilent,
                    ..silent()
                },
                ConnectionState::GatewayUnreachable,
            ),
            (
                Evidence {
                    connected: Some(false),
                    silent: 0,
                    ..silent()
                },
                ConnectionState::LocalDown,
            ),
            (
                Evidence {
                    default_route: Some(false),
                    silent: 0,
                    ..silent()
                },
                ConnectionState::LocalDown,
            ),
            (
                Evidence {
                    names_resolve: Some(false),
                    ..working()
                },
                ConnectionState::DnsFailure,
            ),
            (
                Evidence {
                    answered: 2,
                    silent: 1,
                    ..working()
                },
                ConnectionState::EndpointFailure,
            ),
            // A company network may let only its own proxy out.
            (
                Evidence {
                    answered_before: false,
                    names_resolve: Some(true),
                    ..silent()
                },
                ConnectionState::Uncertain,
            ),
            // Monitoring began during an outage.
            (
                Evidence {
                    answered_before: false,
                    ..silent()
                },
                ConnectionState::Offline,
            ),
            // A single target may be down itself.
            (
                Evidence {
                    silent: 1,
                    ..silent()
                },
                ConnectionState::Uncertain,
            ),
            // Pings are not allowed, so nothing was sent.
            (
                Evidence {
                    silent: 0,
                    gateway: Gateway::Unknown,
                    ..silent()
                },
                ConnectionState::Uncertain,
            ),
        ] {
            let (states, verdicts) = states(&[working(), evidence.clone(), evidence.clone()]);
            assert_eq!(states[2], expected, "{evidence:?}");
            let is_outage = matches!(
                expected,
                ConnectionState::Offline
                    | ConnectionState::GatewayUnreachable
                    | ConnectionState::LocalDown
            );
            assert_eq!(verdicts.outages().len(), usize::from(is_outage));
        }
    }

    #[test]
    fn an_outage_runs_from_the_first_failure_to_the_recovery() {
        let (_, verdicts) = states(&[working(), silent(), silent(), silent(), working()]);
        assert_eq!(
            verdicts.outages(),
            [Outage {
                started_at: 10_000,
                until: 40_000,
                cause: ConnectionState::Offline,
                end: OutageEnd::Recovered,
            }]
        );
        assert_eq!(verdicts.up_since(), Some(40_000));
    }

    #[test]
    fn sleep_is_not_part_of_an_outage() {
        let (_, mut verdicts) = states(&[working(), silent(), silent()]);
        // The monotonic clock stood still during eight hours of sleep.
        let woke = Timestamp {
            unix_millis: 8 * 3_600_000,
            monotonic: Duration::from_secs(21),
        };
        let verdict = verdicts.judge(woke, &silent());
        assert_eq!(verdict.state, ConnectionState::Uncertain);
        let outages = verdicts.outages();
        assert_eq!(outages.len(), 1, "the network needs a moment after waking");
        assert_eq!(outages[0].until, 20_000);
        assert_eq!(outages[0].end, OutageEnd::Unknown);
    }

    #[test]
    fn a_long_interval_is_not_mistaken_for_sleep() {
        let mut verdicts = Verdicts::default();
        for round in 0..4 {
            verdicts.judge(at(round * 50), &working());
        }
        assert_eq!(verdicts.up_since(), Some(0));
    }

    #[test]
    fn stopping_the_checks_ends_an_outage_without_claiming_recovery() {
        let (_, mut verdicts) = states(&[silent(), silent()]);
        verdicts.interrupt();
        assert_eq!(verdicts.outages()[0].end, OutageEnd::Unknown);
        verdicts.judge(at(30), &working());
        assert_eq!(verdicts.outages().len(), 1);
        assert_eq!(verdicts.outages()[0].end, OutageEnd::Unknown);
    }

    #[test]
    fn the_outage_list_is_bounded() {
        let rounds: Vec<_> = (0..MAX_OUTAGES + 5)
            .flat_map(|_| [silent(), silent(), working()])
            .collect();
        let (_, verdicts) = states(&rounds);
        assert_eq!(verdicts.outages().len(), MAX_OUTAGES);
    }
}
