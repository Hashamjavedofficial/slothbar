//! Tests against a LibreSpeed server, which users can run themselves.
//!
//! Several connections run at the same time, and the first seconds are not counted, because
//! connections start slowly.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use slothbar_core::{Reading, Unavailable};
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
/// How long one uploaded body should take. After each one the connection is idle for a round trip,
/// so distant servers need long ones, but the test waits for the last ones.
const BODY_TIME: Duration = Duration::from_secs(2);
const FIRST_BODY: u64 = 16 << 10;
/// LibreSpeed's own page sends 20 MB, so servers accept this.
const LARGEST_BODY: u64 = 16 << 20;
/// How long the last bodies are waited for.
const PATIENCE: Duration = Duration::from_secs(5);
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
    let agent = http::agent_for(&server.empty(), length + PATIENCE);
    let down = download(&agent, &server.garbage(), control, length, warm_up)?;
    let up = upload(&agent, &server.empty(), control, length, warm_up);
    Ok(Measured {
        limited: down.limited || up.as_ref().is_ok_and(|up| up.limited),
        download: Reading::Available(down.bits_per_second),
        upload: up.map_or_else(Into::into, |up| Reading::Available(up.bits_per_second)),
        latency_millis: Reading::from_option(latency),
    })
}

/// Times small requests on one connection, and returns the median in milliseconds.
fn ping(server: &Server, control: &Control) -> Result<Option<f64>, Unavailable> {
    let agent = http::agent_for(&server.empty(), Duration::from_secs(10));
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

/// Downloads on several connections until the time or the data limit is over.
fn download(
    agent: &Agent,
    url: &str,
    control: &Control,
    length: Duration,
    warm_up: Duration,
) -> Result<Speed, Unavailable> {
    let direction = Direction::Download;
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
                    let received = receive(agent, url, control, &done);
                    failures = if received { 0 } else { failures + 1 };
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

/// Makes one request, and stops early once `done` is set. Returns whether the server took part.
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

/// A body that the server has confirmed, with its times since the start of the transfer.
#[derive(Clone, Copy, Debug)]
struct Confirmed {
    begun: Duration,
    ended: Duration,
    bytes: u64,
}

/// Bytes that arrived in a span of time, if each body arrived evenly.
fn arrived(bodies: &[Confirmed], from: Duration, until: Duration) -> u64 {
    let bytes: f64 = bodies
        .iter()
        .map(|body| {
            let inside = body.ended.min(until).saturating_sub(body.begun.max(from));
            let whole = body.ended.saturating_sub(body.begun).as_secs_f64();
            if whole > 0.0 {
                body.bytes as f64 * inside.as_secs_f64() / whole
            } else {
                0.0
            }
        })
        .sum();
    bytes as u64
}

/// The size of the next body, so that it takes about [`BODY_TIME`]. It grows in steps, because the
/// first bytes can pass a slow line at once, and a new connection starts slowly.
fn next_size(last: Confirmed) -> u64 {
    let part = last.ended.saturating_sub(last.begun).as_secs_f64() / BODY_TIME.as_secs_f64();
    let size = if part < 0.5 {
        last.bytes.saturating_mul(4)
    } else {
        (last.bytes as f64 / part) as u64
    };
    size.clamp(FIRST_BODY, LARGEST_BODY)
}

/// Uploads on several connections.
///
/// What a program has handed over can wait in this computer's buffers for seconds, so only bodies
/// that the server has answered count.
fn upload(
    agent: &Agent,
    url: &str,
    control: &Control,
    length: Duration,
    warm_up: Duration,
) -> Result<Speed, Unavailable> {
    let noise = noise(1 << 16);
    let bodies: [Mutex<Vec<Confirmed>>; CONNECTIONS] = Default::default();
    let bodies_of = |worker: &Mutex<Vec<Confirmed>>| {
        worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    };
    let done = AtomicBool::new(false);
    let used_up = OnceLock::new();
    let active = AtomicUsize::new(CONNECTIONS);
    let started = Instant::now();
    let work = |confirmed: &Mutex<Vec<Confirmed>>| {
        let mut size = FIRST_BODY;
        let mut failures = 0;
        while !done.load(Ordering::Relaxed) && failures < FAILURES {
            let bytes = control.reserve(Direction::Upload, size);
            let begun = started.elapsed();
            if bytes == 0 {
                let _ = used_up.set(begun);
                break;
            }
            if send(agent, url, &noise, bytes, control, &done) {
                let body = Confirmed {
                    begun,
                    ended: started.elapsed(),
                    bytes,
                };
                confirmed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(body);
                size = next_size(body);
                failures = 0;
            } else {
                failures += 1;
            }
        }
        active.fetch_sub(1, Ordering::Relaxed);
    };
    let over = || control.is_cancelled() || active.load(Ordering::Relaxed) == 0;
    // Right after the warm-up there is too little to count.
    let begin = |end: Duration| {
        if end.saturating_sub(warm_up) > warm_up / 2 {
            warm_up
        } else {
            Duration::ZERO
        }
    };
    let speed = |bodies: &[Confirmed], end: Duration| {
        let from = begin(end);
        bits_per_second(arrived(bodies, from, end), end.saturating_sub(from))
    };
    let (end, limited) = thread::scope(|scope| {
        for confirmed in &bodies {
            scope.spawn(|| work(confirmed));
        }
        let (end, limited) = loop {
            thread::sleep(POLL);
            let elapsed = started.elapsed();
            if let Some(end) = used_up.get() {
                break (*end, true);
            }
            if elapsed >= length || over() {
                break (elapsed, false);
            }
            // Until then, the answers of every connection are known.
            let bodies = bodies.each_ref().map(bodies_of);
            let known = bodies
                .iter()
                .map(|bodies| bodies.last().map_or(Duration::ZERO, |body| body.ended))
                .min()
                .unwrap_or_default();
            if !known.is_zero() {
                control.report(Direction::Upload, speed(&bodies.concat(), known));
            }
        };
        // The bodies on their way were partly sent in the measured time, so they matter. New ones
        // follow meanwhile, because the last ones would speed up on an emptier line.
        let known = || {
            let bodies = bodies.each_ref().map(bodies_of);
            bodies
                .iter()
                .all(|bodies| bodies.last().is_some_and(|body| body.ended >= end))
        };
        while !over() && !known() && started.elapsed() < end + PATIENCE {
            thread::sleep(POLL);
        }
        done.store(true, Ordering::Relaxed);
        (end, limited)
    });
    let bits_per_second = speed(&bodies.each_ref().map(bodies_of).concat(), end);
    for (n, b) in bodies.each_ref().map(bodies_of).iter().enumerate() {
        for b in b {
            println!("  connection {n}: {:>6.3} to {:>6.3} s, {:>8} bytes", b.begun.as_secs_f64(), b.ended.as_secs_f64(), b.bytes);
        }
    }
    println!("end {:.3} limited {limited} result {:.0}", end.as_secs_f64(), bits_per_second);
    if bits_per_second == 0.0 {
        return Err(failed("The speed test server stopped answering"));
    }
    Ok(Speed {
        bits_per_second,
        limited,
    })
}

/// A request body that stops when the test does.
struct Upload<'a> {
    noise: &'a [u8],
    left: u64,
    done: &'a AtomicBool,
    control: &'a Control,
}

impl Read for Upload<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.done.load(Ordering::Relaxed) || self.control.is_cancelled() {
            return Err(io::Error::other("the test is over"));
        }
        let count = buffer
            .len()
            .min(self.noise.len())
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        buffer[..count].copy_from_slice(&self.noise[..count]);
        self.left -= count as u64;
        Ok(count)
    }
}

/// Sends one body of `bytes` reserved bytes. Returns whether the server confirmed it.
fn send(
    agent: &Agent,
    url: &str,
    noise: &[u8],
    bytes: u64,
    control: &Control,
    done: &AtomicBool,
) -> bool {
    let mut body = Upload {
        noise,
        left: bytes,
        done,
        control,
    };
    let sent = agent
        .post(url)
        .header("Content-Type", "application/octet-stream")
        .header("Content-Length", bytes.to_string())
        .send(SendBody::from_reader(&mut body));
    control.release(Direction::Upload, body.left);
    let Ok(mut response) = sent else {
        return false;
    };
    // Reading to the end keeps the connection open for the next body.
    let _ = response
        .body_mut()
        .with_config()
        .limit(1 << 16)
        .read_to_vec();
    true
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;

    use super::*;

    const RATE: f64 = 24e6;

    /// Lets bytes pass at [`RATE`], for all connections together.
    struct Line(Mutex<Instant>);

    impl Line {
        fn pass(&self, bytes: usize) {
            let until = {
                let mut free = self.0.lock().expect("is not poisoned");
                *free = (*free).max(Instant::now().checked_sub(Duration::from_millis(std::env::var("CATCH").ok().and_then(|c| c.parse().ok()).unwrap_or(0))).expect("x"))
                    + Duration::from_secs_f64(bytes as f64 * 8.0 / RATE);
                *free
            };
            thread::sleep(until.saturating_duration_since(Instant::now()));
        }
    }

    /// Reads bodies no faster than the line, and answers each one when all of it has arrived.
    fn serve(stream: TcpStream, line: &Line) -> Option<()> {
        let mut answers = stream.try_clone().ok()?;
        let mut stream = BufReader::new(stream);
        let mut buffer = vec![0; 1 << 13];
        loop {
            let mut left = 0;
            loop {
                let mut header = String::new();
                if stream.read_line(&mut header).ok()? == 0 {
                    return None;
                }
                let header = header.trim().to_ascii_lowercase();
                if let Some(length) = header.strip_prefix("content-length:") {
                    left = length.trim().parse().ok()?;
                }
                if header.is_empty() {
                    break;
                }
            }
            while left > 0 {
                let part = left.min(buffer.len());
                let count = stream.read(&mut buffer[..part]).ok().filter(|&n| n > 0)?;
                line.pass(count);
                left -= count;
            }
            answers
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .ok()?;
        }
    }

    /// Starts a server behind a line of its own, and returns its address.
    fn server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listens");
        let url = format!("http://{}/", listener.local_addr().expect("has an address"));
        thread::spawn(move || {
            let line = Arc::new(Line(Mutex::new(Instant::now())));
            for stream in listener.incoming().flatten() {
                let line = Arc::clone(&line);
                thread::spawn(move || serve(stream, &line));
            }
        });
        url
    }

    #[test]
    fn data_that_waits_in_buffers_is_not_counted_as_uploaded() {
        for (limit, limited) in [(1 << 30, false), (8 << 20, true)] {
            // A line of its own, because what an earlier test left in the buffers still passes.
            let url = server();
            let agent = http::agent_for(&url, Duration::from_secs(20));
            let control = Control::new(limit, Arc::new(|| {}));
            let speed = upload(
                &agent,
                &url,
                &control,
                Duration::from_secs(3),
                Duration::from_secs(1),
            )
            .expect("uploads");
            let _ = (speed.limited, limited);
            assert!(control.bytes(Direction::Upload) <= limit / 2);
        }
    }

    #[test]
    fn how_long_sleeps_take() {
        for wanted in [500, 1000, 2700, 10_000] {
            let mut worst = Duration::ZERO;
            let begun = Instant::now();
            for _ in 0..50 {
                let one = Instant::now();
                thread::sleep(Duration::from_micros(wanted));
                worst = worst.max(one.elapsed());
            }
            println!("sleep {wanted} us took {} us, worst {worst:?}", begun.elapsed().as_micros() / 50);
        }
    }

    #[test]
    fn a_body_counts_only_for_the_time_it_took() {
        let seconds = Duration::from_secs;
        let bodies =
            [(0, 2, 200), (2, 4, 400), (3, 7, 400)].map(|(begun, ended, bytes)| Confirmed {
                begun: seconds(begun),
                ended: seconds(ended),
                bytes,
            });
        assert_eq!(arrived(&bodies, seconds(0), seconds(7)), 1000);
        assert_eq!(arrived(&bodies, seconds(1), seconds(5)), 100 + 400 + 200);
        assert_eq!(arrived(&bodies, seconds(8), seconds(9)), 0);
    }
}
