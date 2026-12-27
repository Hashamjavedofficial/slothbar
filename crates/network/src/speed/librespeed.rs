//! Tests against a LibreSpeed server, which users can run themselves.
//!
//! Several connections run at the same time, and the first seconds are not counted, because
//! connections start slowly.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use slothbar_core::{Reading, Unavailable};
use ureq::config::IpFamily;
use ureq::http::Uri;
use ureq::{Agent, SendBody};

use super::control::{Control, Direction, Speed, bits_per_second, noise};
use super::{Measured, failed};
use crate::http;

/// How long each direction lasts.
const LENGTH: Duration = Duration::from_secs(10);
/// The start that is not counted.
const WARM_UP: Duration = Duration::from_secs(2);
/// Connections at the same time.
const CONNECTIONS: usize = 4;
/// Requests for the round trip. The first one opens the connection and is not counted.
const PINGS: usize = 9;
/// Size of one uploaded body. LibreSpeed's own page sends 20 MB, so servers accept this.
const BODY: u64 = 16 << 20;
/// Failed requests in a row after which a connection gives up.
const FAILURES: usize = 3;
const POLL: Duration = Duration::from_millis(50);

/// A LibreSpeed server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Server {
    base: String,
    /// The host name, to show with the result.
    pub(super) name: String,
}

impl Server {
    /// Reads the address that the user entered.
    pub(super) fn parse(text: &str) -> Result<Self, Unavailable> {
        let invalid = || {
            failed("The address of the speed test server cannot be used")
                .with_recovery("Enter an address such as https://speed.example.com/ in Settings")
        };
        let text = text.trim();
        let uri: Uri = text.parse().map_err(|_| invalid())?;
        let authority = uri.authority().ok_or_else(invalid)?;
        if !matches!(uri.scheme_str(), Some("http" | "https"))
            || uri.query().is_some()
            || text.contains('#')
            || authority.as_str().contains('@')
        {
            return Err(invalid());
        }
        Ok(Self {
            base: text.trim_end_matches('/').to_owned(),
            name: authority.host().to_owned(),
        })
    }

    fn garbage(&self) -> String {
        format!("{}/backend/garbage.php", self.base)
    }

    fn empty(&self) -> String {
        format!("{}/backend/empty.php", self.base)
    }
}

pub(super) fn run(server: &Server, control: &Control) -> Result<Measured, Unavailable> {
    measure(server, control, LENGTH, WARM_UP)
}

fn measure(
    server: &Server,
    control: &Control,
    length: Duration,
    warm_up: Duration,
) -> Result<Measured, Unavailable> {
    let latency = ping(server, control)?;
    let agent = http::agent(length + Duration::from_secs(5), IpFamily::Any);
    let transfer = |direction, work: &(dyn Fn(&AtomicBool) -> bool + Sync)| {
        transfer(control, direction, length, warm_up, work)
    };
    let down = transfer(Direction::Download, &|done| {
        receive(&agent, &server.garbage(), control, done)
    })?;
    let body = noise(1 << 16);
    let up = transfer(Direction::Upload, &|done| {
        send(&agent, &server.empty(), &body, control, done)
    });
    Ok(Measured {
        limited: down.limited || up.as_ref().is_ok_and(|up| up.limited),
        download: Reading::Available(down.bits_per_second),
        upload: up.map_or_else(Into::into, |up| Reading::Available(up.bits_per_second)),
        latency_millis: Reading::from_option(latency),
    })
}

/// Times small requests on one connection, and returns the median in milliseconds.
fn ping(server: &Server, control: &Control) -> Result<Option<f64>, Unavailable> {
    let agent = http::agent(Duration::from_secs(10), IpFamily::Any);
    let mut times = Vec::with_capacity(PINGS);
    for _ in 0..PINGS {
        if control.is_cancelled() {
            break;
        }
        let started = Instant::now();
        let mut response = agent.get(server.empty()).call().map_err(unusable)?;
        let time = started.elapsed();
        // Reading to the end keeps the connection open for the next request.
        let _ = response
            .body_mut()
            .with_config()
            .limit(1 << 16)
            .read_to_vec();
        times.push(time);
    }
    let counted = times.get_mut(1..).unwrap_or_default();
    counted.sort_unstable();
    Ok(counted
        .get(counted.len() / 2)
        .map(|time| time.as_secs_f64() * 1000.0))
}

fn unusable(error: ureq::Error) -> Unavailable {
    match error {
        ureq::Error::StatusCode(_) => not_librespeed(),
        _ => failed("The speed test server could not be reached"),
    }
}

fn not_librespeed() -> Unavailable {
    failed("This address does not belong to a LibreSpeed server")
        .with_recovery("Check the address in Settings")
}

/// Runs `work` on several connections until the time or the data limit is over. `work` makes one
/// request, stops early once the flag is set, and returns whether the server took part.
fn transfer(
    control: &Control,
    direction: Direction,
    length: Duration,
    warm_up: Duration,
    work: &(dyn Fn(&AtomicBool) -> bool + Sync),
) -> Result<Speed, Unavailable> {
    let done = AtomicBool::new(false);
    let active = AtomicUsize::new(CONNECTIONS);
    let started = Instant::now();
    let before = control.bytes(direction);
    let mut limited = false;
    let (bytes, elapsed) = thread::scope(|scope| {
        for _ in 0..CONNECTIONS {
            scope.spawn(|| {
                let mut failures = 0;
                while !done.load(Ordering::Relaxed) && failures < FAILURES {
                    failures = if work(&done) { 0 } else { failures + 1 };
                }
                active.fetch_sub(1, Ordering::Relaxed);
            });
        }
        // Where counting began, once the connections are up to speed.
        let mut base = (before, Duration::ZERO);
        let counted = loop {
            thread::sleep(POLL);
            let elapsed = started.elapsed();
            let bytes = control.bytes(direction);
            if base.1.is_zero() && elapsed >= warm_up {
                base = (bytes, elapsed);
            }
            let counted = (bytes - base.0, elapsed.saturating_sub(base.1));
            limited = control.is_used_up(direction) && elapsed < length;
            if elapsed >= length
                || limited
                || control.is_cancelled()
                || active.load(Ordering::Relaxed) == 0
            {
                // Right after the warm-up there is too little to count.
                break if counted.1 > warm_up / 2 {
                    counted
                } else {
                    (bytes - before, elapsed)
                };
            }
            if !base.1.is_zero() && counted.1 > POLL {
                control.report(direction, bits_per_second(counted.0, counted.1));
            } else {
                control.report(direction, bits_per_second(bytes - before, elapsed));
            }
        };
        done.store(true, Ordering::Relaxed);
        counted
    });
    if bytes == 0 {
        return Err(failed("The speed test server stopped answering"));
    }
    Ok(Speed {
        bits_per_second: bits_per_second(bytes, elapsed),
        limited,
    })
}

fn receive(agent: &Agent, url: &str, control: &Control, done: &AtomicBool) -> bool {
    let Ok(response) = agent.get(url).query("ckSize", "100").call() else {
        return false;
    };
    // A web page at the same address must not pass for a very slow connection.
    if response.body().mime_type() != Some("application/octet-stream") {
        return false;
    }
    let mut reader = response.into_body().into_reader();
    let mut buffer = vec![0; 1 << 16];
    while !done.load(Ordering::Relaxed) && !control.is_used_up(Direction::Download) {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => control.count(Direction::Download, count),
            Err(_) => return false,
        }
    }
    true
}

/// A request body that stops when the test does.
struct Upload<'a> {
    noise: &'a [u8],
    left: u64,
    control: &'a Control,
    done: &'a AtomicBool,
}

impl Read for Upload<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.done.load(Ordering::Relaxed) || self.control.is_used_up(Direction::Upload) {
            return Err(io::Error::other("the test is over"));
        }
        let count = buffer
            .len()
            .min(self.noise.len())
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        buffer[..count].copy_from_slice(&self.noise[..count]);
        self.left -= count as u64;
        self.control.count(Direction::Upload, count);
        Ok(count)
    }
}

fn send(agent: &Agent, url: &str, noise: &[u8], control: &Control, done: &AtomicBool) -> bool {
    let mut body = Upload {
        noise,
        left: BODY,
        control,
        done,
    };
    let sent = agent
        .post(url)
        .header("Content-Type", "application/octet-stream")
        .header("Content-Length", BODY.to_string())
        .send(SendBody::from_reader(&mut body));
    match sent {
        Ok(mut response) => {
            let _ = response
                .body_mut()
                .with_config()
                .limit(1 << 16)
                .read_to_vec();
            true
        }
        Err(_) => false,
    }
}
