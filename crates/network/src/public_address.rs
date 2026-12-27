//! The address that other computers see, from a service that the user allows.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use slothbar_core::sample::{PublicAddressChange, PublicAddressSample};
use slothbar_core::settings::PublicAddressSettings;
use slothbar_core::{
    Collector, CollectorError, Payload, Reading, Timestamp, Topic, Unavailable, UnavailableKind,
};
use ureq::config::IpFamily;

use crate::details::LinkState;
use crate::{http, system};

/// How long an answer is trusted while the local network stays the same.
const REFRESH: Duration = Duration::from_secs(30 * 60);
/// How soon a failed lookup is repeated.
const RETRY: Duration = Duration::from_secs(5 * 60);
/// How soon to look for the answer of a running lookup.
const POLL: Duration = Duration::from_millis(500);
/// The longest lookup.
const LIMIT: Duration = Duration::from_secs(10);

/// The user's settings for the lookup, shared so that a change applies to the next sample.
#[derive(Clone, Debug, Default)]
pub struct SharedPublicAddress(Arc<Mutex<PublicAddressSettings>>);

impl SharedPublicAddress {
    /// Replaces the settings.
    pub fn set(&self, settings: PublicAddressSettings) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = settings;
    }

    fn get(&self) -> PublicAddressSettings {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Answer {
    v4: Reading<Ipv4Addr>,
    v6: Reading<Ipv6Addr>,
}

type Ask = Arc<dyn Fn(&PublicAddressSettings) -> Answer + Send + Sync>;
type ReadLink = Box<dyn FnMut() -> Result<LinkState, CollectorError> + Send>;

/// Asks a service for the public address, rarely, and at once when the network changes.
///
/// The addresses stay in memory. They are not written to the log or the database.
pub struct PublicAddressCollector {
    settings: SharedPublicAddress,
    ask: Ask,
    read_link: ReadLink,
    /// The settings and the network that the answer belongs to.
    asked_for: Option<(PublicAddressSettings, LinkState)>,
    /// A lookup must not hold up the engine, so it has its own thread.
    pending: Option<Receiver<Answer>>,
    asked_at: Option<Timestamp>,
    wait: Duration,
    sample: PublicAddressSample,
    known: Known,
}

/// The latest addresses, which survive a failed lookup so that a change is still noticed.
#[derive(Default)]
struct Known {
    v4: Option<Ipv4Addr>,
    v6: Option<Ipv6Addr>,
}

impl PublicAddressCollector {
    /// Creates a collector that contacts the service once `settings` allow it.
    #[must_use]
    pub fn new(settings: SharedPublicAddress) -> Self {
        Self::with(settings, Arc::new(ask), Box::new(system::link_state))
    }

    fn with(settings: SharedPublicAddress, ask: Ask, read_link: ReadLink) -> Self {
        Self {
            settings,
            ask,
            read_link,
            asked_for: None,
            pending: None,
            asked_at: None,
            wait: REFRESH,
            sample: PublicAddressSample {
                v4: Reading::pending(),
                v6: Reading::pending(),
                checked_at: None,
                change: None,
            },
            known: Known::default(),
        }
    }

    fn start(&mut self, now: Timestamp, settings: PublicAddressSettings) {
        let (sender, receiver) = mpsc::channel();
        let ask = Arc::clone(&self.ask);
        let spawned = thread::Builder::new()
            .name("public-address".to_owned())
            .spawn(move || {
                // Nobody waits for the answer once the user turned the lookup off.
                let _ = sender.send(ask(&settings));
            });
        self.pending = spawned.is_ok().then_some(receiver);
        self.asked_at = Some(now);
        self.wait = RETRY;
    }

    fn finish(&mut self, now: Timestamp, answer: Answer) {
        if let Reading::Available(new) = answer.v4
            && let Some(old) = self.known.v4.replace(new)
            && old != new
        {
            self.sample.change = Some(PublicAddressChange {
                at: now.unix_millis,
                from: IpAddr::V4(old),
                to: IpAddr::V4(new),
            });
        }
        if let Reading::Available(new) = answer.v6
            && let Some(old) = self.known.v6.replace(new)
            && network(old) != network(new)
        {
            self.sample.change = Some(PublicAddressChange {
                at: now.unix_millis,
                from: IpAddr::V6(old),
                to: IpAddr::V6(new),
            });
        }
        let answered = answer.v4.value().is_some() || answer.v6.value().is_some();
        if answered {
            self.sample.checked_at = Some(now.unix_millis);
        }
        self.wait = if answered { REFRESH } else { RETRY };
        self.sample.v4 = answer.v4;
        self.sample.v6 = answer.v6;
    }
}

/// The part of an IPv6 address that belongs to the connection. Computers change the rest every day
/// for privacy, which is not news.
fn network(address: Ipv6Addr) -> [u16; 4] {
    let [a, b, c, d, ..] = address.segments();
    [a, b, c, d]
}

impl Collector for PublicAddressCollector {
    fn topic(&self) -> Topic {
        Topic::PublicAddress
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let settings = self.settings.get();
        if !settings.enabled {
            *self = Self::with(
                self.settings.clone(),
                Arc::clone(&self.ask),
                std::mem::replace(&mut self.read_link, Box::new(|| Ok(LinkState::default()))),
            );
            return Err(CollectorError::Disabled(
                "Finding the public address asks an internet service, so it is off until you turn it on"
                    .to_owned(),
            ));
        }
        let link = (self.read_link)().unwrap_or_default();
        let wanted = (settings, link);
        if self.asked_for.as_ref() != Some(&wanted) {
            // An answer for the previous network would be wrong for this one.
            self.pending = None;
            self.asked_at = None;
            self.sample.v4 = Reading::pending();
            self.sample.v6 = Reading::pending();
            self.asked_for = Some(wanted.clone());
        }
        let (settings, link) = wanted;
        if link.connected == Some(false) || link.default_route == Some(false) {
            let reason = Unavailable::new(UnavailableKind::Disconnected)
                .with_detail("No network is connected");
            self.sample.v4 = reason.clone().into();
            self.sample.v6 = reason.into();
            return Ok(self.sample.clone().into());
        }
        match self.pending.as_ref().map(Receiver::try_recv) {
            Some(Ok(answer)) => {
                self.pending = None;
                self.finish(now, answer);
            }
            Some(Err(TryRecvError::Disconnected)) => self.pending = None,
            Some(Err(TryRecvError::Empty)) => {}
            None => {
                let due = self
                    .asked_at
                    .is_none_or(|asked| now.elapsed_since(asked) >= self.wait);
                if due {
                    self.start(now, settings);
                }
            }
        }
        Ok(self.sample.clone().into())
    }

    fn warm_up(&self) -> Option<Duration> {
        self.pending.is_some().then_some(POLL)
    }
}

/// Asks for both addresses at the same time.
fn ask(settings: &PublicAddressSettings) -> Answer {
    thread::scope(|scope| {
        let v6 = scope.spawn(|| match settings.v6_url.trim() {
            "" => Unavailable::new(UnavailableKind::Disabled)
                .with_detail("No service for IPv6 is set")
                .into(),
            url => fetch(url, IpFamily::Ipv6Only),
        });
        Answer {
            v4: fetch(settings.v4_url.trim(), IpFamily::Ipv4Only),
            v6: v6.join().unwrap_or_else(|_| Reading::unsupported()),
        }
    })
}

fn failed(detail: &'static str) -> Unavailable {
    Unavailable::new(UnavailableKind::Error).with_detail(detail)
}

fn fetch<A: std::str::FromStr>(url: &str, family: IpFamily) -> Reading<A> {
    // Somebody on the way could change an answer that is not encrypted.
    if !url.starts_with("https://") {
        return failed("The address of the service must start with https://")
            .with_recovery("Correct it in Settings")
            .into();
    }
    // The service may redirect, but not to an address without encryption.
    let response = http::agent(LIMIT, family)
        .get(url)
        .config()
        .https_only(true)
        .build()
        .call();
    let mut response = match response {
        Ok(response) => response,
        Err(_) if family == IpFamily::Ipv6Only => {
            return Unavailable::new(UnavailableKind::Unsupported)
                .with_detail("This connection did not reach the service over IPv6")
                .into();
        }
        Err(_) => return failed("The service for the public address did not answer").into(),
    };
    let text = response
        .body_mut()
        .with_config()
        .limit(256)
        .read_to_string();
    parse(text.as_deref().unwrap_or_default())
}

fn parse<A: std::str::FromStr>(text: &str) -> Reading<A> {
    text.trim().parse().map_or_else(
        |_| failed("The service did not answer with an address").into(),
        Reading::Available,
    )
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::time::Instant;

    use super::*;

    struct Bench {
        collector: PublicAddressCollector,
        settings: SharedPublicAddress,
        answers: Arc<Mutex<VecDeque<Answer>>>,
        link: Arc<Mutex<LinkState>>,
        now: Timestamp,
    }

    fn answer(v4: &str, v6: &str) -> Answer {
        Answer {
            v4: parse(v4),
            v6: parse(v6),
        }
    }

    fn bench(answers: impl IntoIterator<Item = Answer>) -> Bench {
        let settings = SharedPublicAddress::default();
        settings.set(PublicAddressSettings {
            enabled: true,
            ..PublicAddressSettings::default()
        });
        let answers = Arc::new(Mutex::new(answers.into_iter().collect::<VecDeque<_>>()));
        let link = Arc::new(Mutex::new(LinkState {
            connected: Some(true),
            default_route: Some(true),
            ..LinkState::default()
        }));
        let (queue, state) = (Arc::clone(&answers), Arc::clone(&link));
        Bench {
            collector: PublicAddressCollector::with(
                settings.clone(),
                Arc::new(move |_| {
                    let next = queue.lock().expect("lock").pop_front();
                    next.expect("no lookup was expected")
                }),
                Box::new(move || Ok(state.lock().expect("lock").clone())),
            ),
            settings,
            answers,
            link,
            now: Timestamp {
                unix_millis: 1_000_000,
                monotonic: Duration::ZERO,
            },
        }
    }

    impl Bench {
        fn collect(&mut self) -> Result<PublicAddressSample, CollectorError> {
            match self.collector.collect(self.now)? {
                Payload::PublicAddress(sample) => Ok((*sample).clone()),
                other => panic!("wrong topic {:?}", other.topic()),
            }
        }

        /// Moves the clock, and waits for a lookup if that starts one.
        fn after(&mut self, time: Duration) -> PublicAddressSample {
            self.now.monotonic += time;
            self.now.unix_millis += i64::try_from(time.as_millis()).expect("short");
            let mut sample = self.collect().expect("enabled");
            let started = Instant::now();
            while self.collector.warm_up().is_some() {
                assert!(started.elapsed() < Duration::from_secs(10), "no answer");
                thread::sleep(Duration::from_millis(1));
                sample = self.collect().expect("enabled");
            }
            sample
        }

        fn lookups_left(&self) -> usize {
            self.answers.lock().expect("lock").len()
        }
    }

    #[test]
    fn nothing_is_asked_while_it_is_off() {
        let mut bench = bench([answer("192.0.2.1", "")]);
        bench.settings.set(PublicAddressSettings::default());
        assert!(matches!(bench.collect(), Err(CollectorError::Disabled(_))));
        assert_eq!(bench.lookups_left(), 1);
    }

    #[test]
    fn it_asks_rarely_and_reports_a_change() {
        let mut bench = bench([
            answer("192.0.2.1", "none"),
            answer("192.0.2.1", "none"),
            answer("192.0.2.2", "none"),
        ]);
        let first = bench.after(Duration::ZERO);
        assert_eq!(first.v4, Reading::Available(Ipv4Addr::new(192, 0, 2, 1)));
        assert!(first.v6.reason().is_some());
        assert_eq!(first.change, None, "the first address is not a change");

        bench.after(Duration::from_secs(29 * 60));
        assert_eq!(bench.lookups_left(), 2, "asked again too soon");
        bench.after(Duration::from_secs(60));
        assert_eq!(bench.lookups_left(), 1);
        let changed = bench.after(REFRESH);
        assert_eq!(
            changed.change,
            Some(PublicAddressChange {
                at: bench.now.unix_millis,
                from: "192.0.2.1".parse().expect("address"),
                to: "192.0.2.2".parse().expect("address"),
            })
        );
    }

    #[test]
    fn a_failed_lookup_is_repeated_soon_and_hides_no_change() {
        let mut bench = bench([
            answer("192.0.2.1", ""),
            answer("", ""),
            answer("192.0.2.2", ""),
        ]);
        let first = bench.after(Duration::ZERO);
        let failed = bench.after(REFRESH);
        assert!(
            failed.v4.reason().is_some(),
            "an old address is not current"
        );
        assert_eq!(failed.checked_at, first.checked_at);
        assert!(bench.after(RETRY).change.is_some());
    }

    #[test]
    fn another_network_is_asked_about_at_once() {
        let mut bench = bench([answer("192.0.2.1", ""), answer("192.0.2.2", "")]);
        bench.after(Duration::ZERO);
        bench.link.lock().expect("lock").gateway = Some("10.0.0.1:0".parse().expect("address"));
        assert!(bench.after(Duration::from_secs(60)).change.is_some());
        assert_eq!(bench.lookups_left(), 0);
    }

    #[test]
    fn without_a_network_nothing_is_asked() {
        let mut bench = bench([answer("192.0.2.1", "")]);
        bench.link.lock().expect("lock").default_route = Some(false);
        let sample = bench.after(Duration::ZERO);
        assert_eq!(
            sample.v4.reason().map(|reason| reason.kind),
            Some(UnavailableKind::Disconnected)
        );
        assert_eq!(bench.lookups_left(), 1);
    }

    #[test]
    fn a_new_ipv6_privacy_address_is_not_a_change() {
        let mut bench = bench([
            answer("192.0.2.1", "2001:db8:1:2:aaaa::1"),
            answer("192.0.2.1", "2001:db8:1:2:bbbb::2"),
            answer("192.0.2.1", "2001:db8:1:3::1"),
        ]);
        bench.after(Duration::ZERO);
        assert_eq!(bench.after(REFRESH).change, None);
        assert!(bench.after(REFRESH).change.is_some());
    }

    #[test]
    fn answers_and_services_are_checked() {
        assert_eq!(
            parse::<Ipv4Addr>(" 192.0.2.1\n"),
            Reading::Available(Ipv4Addr::new(192, 0, 2, 1))
        );
        for wrong in ["", "<html>", "2001:db8::1", "192.0.2.1, 10.0.0.1"] {
            assert!(parse::<Ipv4Addr>(wrong).reason().is_some(), "{wrong}");
        }
        let plain = fetch::<Ipv4Addr>("http://127.0.0.1:1/", IpFamily::Ipv4Only);
        let detail = plain.reason().and_then(|reason| reason.detail.clone());
        assert!(detail.is_some_and(|detail| detail.contains("https")));
    }
}
