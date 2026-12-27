//! Measurement Lab's ndt7 test: one connection, up to ten seconds in each direction.
//!
//! See <https://github.com/m-lab/ndt-server/blob/main/spec/ndt7-protocol.md>.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use serde::Deserialize;
use slothbar_core::{Reading, Unavailable};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Bytes, Error, Message, WebSocket};
use ureq::config::IpFamily;

use super::control::{Control, Counted, Direction, Speed, bits_per_second, noise};
use super::{Measured, failed};
use crate::http;

/// Finds servers that are near and have capacity.
const LOCATE: &str = "https://locate.measurementlab.net/v2/nearest/ndt/ndt7";
const PROTOCOL: &str = "net.measurementlab.ndt.v7";
/// Time for a connection and its handshakes.
const HANDSHAKE: Duration = Duration::from_secs(7);
/// How long a call may block before the test looks at the clock again.
const POLL: Duration = Duration::from_millis(500);
/// The length of the upload. The server ends the download.
const UPLOAD: Duration = Duration::from_secs(10);
/// The specification allows ending any direction after this time.
const LONGEST: Duration = Duration::from_secs(13);
/// A connection that breaks sooner than this has not measured much.
const SHORTEST: Duration = Duration::from_secs(5);
/// How long the server may take to report its last count.
const GOODBYE: Duration = Duration::from_secs(3);
/// Time between two looks at the server's reports during the upload.
const LISTEN: Duration = Duration::from_millis(250);
const FIRST_MESSAGE: usize = 1 << 13;
const LARGEST_MESSAGE: usize = 1 << 20;

/// Where to run both directions of a test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Endpoint {
    pub(super) download: String,
    pub(super) upload: String,
}

/// Measures with the nearest server.
pub(super) fn run(control: &Control) -> Result<Measured, Unavailable> {
    measure(&locate()?, control)
}

fn locate() -> Result<Vec<Endpoint>, Unavailable> {
    let agent = http::agent(Duration::from_secs(15), IpFamily::Any);
    let mut response = agent
        .get(LOCATE)
        .query("client_name", "slothbar")
        .query("client_version", env!("CARGO_PKG_VERSION"))
        .call()
        .map_err(|error| match error {
            ureq::Error::StatusCode(429 | 503) => busy(),
            _ => failed("Measurement Lab could not be reached"),
        })?;
    if response.status() == 204 {
        return Err(busy());
    }
    let text = response
        .body_mut()
        .with_config()
        .limit(1 << 20)
        .read_to_string()
        .map_err(|_| failed("Measurement Lab sent no usable answer"))?;
    let endpoints = parse_servers(&text);
    if endpoints.is_empty() {
        return Err(busy());
    }
    Ok(endpoints)
}

fn busy() -> Unavailable {
    failed("Measurement Lab has no free server right now").with_recovery("Try again later")
}

/// Reads the answer of the locate service, and keeps servers with an encrypted address for both
/// directions.
fn parse_servers(text: &str) -> Vec<Endpoint> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        results: Vec<Server>,
    }
    #[derive(Deserialize)]
    struct Server {
        urls: Urls,
    }
    #[derive(Deserialize)]
    struct Urls {
        #[serde(rename = "wss:///ndt/v7/download")]
        download: Option<String>,
        #[serde(rename = "wss:///ndt/v7/upload")]
        upload: Option<String>,
    }
    let Ok(answer) = serde_json::from_str::<Answer>(text) else {
        return Vec::new();
    };
    answer
        .results
        .into_iter()
        .filter_map(|server| {
            let secure = |url: &String| url.starts_with("wss://");
            Some(Endpoint {
                download: server.urls.download.filter(secure)?,
                upload: server.urls.upload.filter(secure)?,
            })
        })
        .collect()
}

/// Uses the first server that accepts the test.
pub(super) fn measure(endpoints: &[Endpoint], control: &Control) -> Result<Measured, Unavailable> {
    let mut problem = busy();
    for endpoint in endpoints {
        if control.is_cancelled() {
            break;
        }
        match connect(&endpoint.download, control).and_then(|socket| download(socket, control)) {
            Ok((down, latency)) => {
                let up =
                    connect(&endpoint.upload, control).and_then(|socket| upload(socket, control));
                return Ok(Measured {
                    limited: down.limited || up.as_ref().is_ok_and(|up| up.limited),
                    download: Reading::Available(down.bits_per_second),
                    upload: up.map_or_else(Into::into, |up| Reading::Available(up.bits_per_second)),
                    latency_millis: Reading::from_option(latency),
                });
            }
            Err(reason) => problem = reason,
        }
    }
    Err(problem)
}

trait Duplex: Read + Write {}
impl<S: Read + Write> Duplex for S {}

struct Socket<'a> {
    messages: WebSocket<Box<dyn Duplex + 'a>>,
    /// The same connection, to change how long calls block.
    raw: Arc<TcpStream>,
}

fn connect<'a>(url: &str, control: &'a Control) -> Result<Socket<'a>, Unavailable> {
    let unreachable = || failed("The speed test server could not be reached");
    let mut request = url.into_client_request().map_err(|_| unreachable())?;
    let headers = request.headers_mut();
    headers.insert("Sec-WebSocket-Protocol", HeaderValue::from_static(PROTOCOL));
    headers.insert("User-Agent", HeaderValue::from_static(http::USER_AGENT));
    let secure = request.uri().scheme_str() == Some("wss");
    let host = request
        .uri()
        .host()
        .ok_or_else(unreachable)?
        .trim_matches(['[', ']'])
        .to_owned();
    let port = request
        .uri()
        .port_u16()
        .unwrap_or(if secure { 443 } else { 80 });

    let raw = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|_| unreachable())?
        .find_map(|address| TcpStream::connect_timeout(&address, HANDSHAKE).ok())
        .map(Arc::new)
        .ok_or_else(unreachable)?;
    let block_for = |limit| {
        raw.set_read_timeout(Some(limit))
            .and_then(|()| raw.set_write_timeout(Some(limit)))
            .map_err(|_| unreachable())
    };
    block_for(HANDSHAKE)?;
    let counted = Counted {
        stream: Arc::clone(&raw),
        control,
    };
    let stream: Box<dyn Duplex + 'a> = if secure {
        let name = ServerName::try_from(host).map_err(|_| unreachable())?;
        let session = http::tls()
            .and_then(|config| ClientConnection::new(config, name))
            .map_err(|_| failed("The encrypted connection could not be prepared"))?;
        Box::new(StreamOwned::new(session, counted))
    } else {
        Box::new(counted)
    };
    // Servers may send messages of up to 16 MiB.
    let config = WebSocketConfig::default()
        .max_message_size(Some(1 << 24))
        .max_frame_size(Some(1 << 24));
    let (messages, _) = tungstenite::client::client_with_config(request, stream, Some(config))
        .map_err(|_| failed("The speed test server refused the test"))?;
    block_for(POLL)?;
    Ok(Socket { messages, raw })
}

/// The part of the server's reports that is used here. Times are in microseconds.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase", default)]
struct Report {
    app_info: Option<Count>,
    #[serde(rename = "TCPInfo")]
    tcp_info: Option<TcpInfo>,
}

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase", default)]
struct Count {
    elapsed_time: Option<u64>,
    num_bytes: Option<u64>,
}

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase", default)]
struct TcpInfo {
    elapsed_time: Option<u64>,
    bytes_received: Option<u64>,
    #[serde(rename = "MinRTT")]
    min_rtt: Option<u64>,
}

impl Report {
    fn round_trip_millis(&self) -> Option<f64> {
        let micros = self.tcp_info.as_ref()?.min_rtt?;
        (micros > 0).then_some(micros as f64 / 1000.0)
    }

    /// What arrived at the server. Bytes in this computer's buffers are not in it.
    fn received_speed(&self) -> Option<f64> {
        let tcp = self
            .tcp_info
            .as_ref()
            .and_then(|tcp| Some((tcp.bytes_received?, tcp.elapsed_time?)));
        let app = self
            .app_info
            .as_ref()
            .and_then(|app| Some((app.num_bytes?, app.elapsed_time?)));
        let (bytes, micros) = tcp
            .filter(|(bytes, _)| *bytes > 0)
            .or(app)
            .filter(|(_, micros)| *micros > 0)?;
        Some(bits_per_second(bytes, Duration::from_micros(micros)))
    }
}

fn is_timeout(error: &Error) -> bool {
    matches!(error, Error::Io(error) if matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    ))
}

fn broke_off() -> Unavailable {
    failed("The connection broke off during the speed test")
}

fn download(
    mut socket: Socket<'_>,
    control: &Control,
) -> Result<(Speed, Option<f64>), Unavailable> {
    let started = Instant::now();
    let mut bytes = 0;
    let mut latency = None;
    let mut limited = false;
    let mut broken = false;
    while started.elapsed() < LONGEST && !control.is_cancelled() {
        if control.is_used_up(Direction::Download) {
            limited = true;
            break;
        }
        match socket.messages.read() {
            Ok(Message::Binary(data)) => bytes += data.len() as u64,
            Ok(Message::Text(text)) => {
                bytes += text.len() as u64;
                let report: Report = serde_json::from_str(&text).unwrap_or_default();
                latency = report.round_trip_millis().or(latency);
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(error) if is_timeout(&error) => {}
            Err(_) => {
                broken = true;
                break;
            }
        }
        control.report(
            Direction::Download,
            bits_per_second(bytes, started.elapsed()),
        );
    }
    let elapsed = started.elapsed();
    // The other direction needs the whole line, so this one must not linger.
    let _ = socket.messages.close(None);
    let _ = socket.messages.flush();
    if bytes == 0 || (broken && elapsed < SHORTEST) {
        return Err(broke_off());
    }
    let speed = Speed {
        bits_per_second: bits_per_second(bytes, elapsed),
        limited,
    };
    Ok((speed, latency))
}

fn upload(mut socket: Socket<'_>, control: &Control) -> Result<Speed, Unavailable> {
    let noise = Bytes::from(noise(LARGEST_MESSAGE));
    let mut size = FIRST_MESSAGE;
    let mut sent = 0_u64;
    let mut reported = None;
    let mut listened = Instant::now();
    let mut limited = false;
    let mut broken = false;
    let started = Instant::now();
    while started.elapsed() < UPLOAD && !control.is_cancelled() {
        if control.is_used_up(Direction::Upload) {
            limited = true;
            break;
        }
        // Small first messages keep slow connections responsive.
        if size < LARGEST_MESSAGE && size as u64 <= sent / 16 {
            size *= 2;
        }
        match socket.messages.send(Message::Binary(noise.slice(..size))) {
            Ok(()) => {}
            // The message is buffered. It must leave before the next one.
            Err(error) if is_timeout(&error) => {
                while let Err(error) = socket.messages.flush() {
                    if !is_timeout(&error) || started.elapsed() >= UPLOAD || control.is_cancelled()
                    {
                        break;
                    }
                }
            }
            // The server may end the test, and then its last report still counts.
            Err(_) => {
                broken = true;
                break;
            }
        }
        sent += size as u64;
        if listened.elapsed() >= LISTEN {
            listened = Instant::now();
            // Take what has arrived, without waiting for more.
            if socket.raw.set_nonblocking(true).is_ok() {
                while let Ok(message) = socket.messages.read() {
                    reported = speed_in(&message).or(reported);
                }
                if socket.raw.set_nonblocking(false).is_err() {
                    broken = true;
                    break;
                }
            }
        }
        let speed = reported.unwrap_or_else(|| bits_per_second(sent, started.elapsed()));
        control.report(Direction::Upload, speed);
    }
    let elapsed = started.elapsed();

    let _ = socket.messages.close(None);
    let goodbye = Instant::now();
    while goodbye.elapsed() < GOODBYE && !control.is_cancelled() {
        match socket.messages.read() {
            Ok(message) => reported = speed_in(&message).or(reported),
            Err(error) if is_timeout(&error) => {}
            Err(_) => break,
        }
    }
    if sent == 0 || (broken && elapsed < SHORTEST) {
        return Err(broke_off());
    }
    Ok(Speed {
        bits_per_second: reported.unwrap_or_else(|| bits_per_second(sent, elapsed)),
        limited,
    })
}

fn speed_in(message: &Message) -> Option<f64> {
    match message {
        Message::Text(text) => serde_json::from_str::<Report>(text).ok()?.received_speed(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_encrypted_servers_with_both_directions_are_used() {
        let text = r#"{"results": [
            {"machine": "a", "location": {"city": "x"}, "urls": {
                "ws:///ndt/v7/download": "ws://a/d", "ws:///ndt/v7/upload": "ws://a/u",
                "wss:///ndt/v7/download": "wss://a/ndt/v7/download?access_token=1",
                "wss:///ndt/v7/upload": "wss://a/ndt/v7/upload?access_token=1"}},
            {"machine": "b", "urls": {"wss:///ndt/v7/download": "wss://b/d"}},
            {"machine": "c", "urls": {
                "wss:///ndt/v7/download": "ws://c/d", "wss:///ndt/v7/upload": "ws://c/u"}}
        ]}"#;
        assert_eq!(
            parse_servers(text),
            [Endpoint {
                download: "wss://a/ndt/v7/download?access_token=1".to_owned(),
                upload: "wss://a/ndt/v7/upload?access_token=1".to_owned(),
            }]
        );
        assert!(parse_servers("{}").is_empty());
        assert!(parse_servers("<html>").is_empty());
    }

    #[test]
    fn the_servers_count_is_preferred_and_missing_fields_are_tolerated() {
        let read = |text: &str| serde_json::from_str::<Report>(text).expect("parses");
        let full = read(
            r#"{"AppInfo": {"ElapsedTime": 1000000, "NumBytes": 1000000}, "Origin": "server",
                "ConnectionInfo": {"Client": "192.0.2.1:5"},
                "TCPInfo": {"BytesReceived": 1250000, "ElapsedTime": 1000000, "MinRTT": 12500}}"#,
        );
        assert_eq!(full.received_speed(), Some(10_000_000.0));
        assert_eq!(full.round_trip_millis(), Some(12.5));
        let app = read(r#"{"AppInfo": {"ElapsedTime": 1000000, "NumBytes": 1000000}}"#);
        assert_eq!(app.received_speed(), Some(8_000_000.0));
        assert_eq!(app.round_trip_millis(), None);
        assert_eq!(read("{}").received_speed(), None);
        let start = read(r#"{"TCPInfo": {"BytesReceived": 5, "ElapsedTime": 0, "MinRTT": 0}}"#);
        assert_eq!(start.received_speed(), None);
        assert_eq!(start.round_trip_millis(), None);
    }

    /// Set `SLOTHBAR_NDT7` to the address of an ndt-server, such as `wss://localhost:4443`.
    #[test]
    #[ignore = "needs a server"]
    fn a_real_server_accepts_the_test() {
        let server = std::env::var("SLOTHBAR_NDT7").expect("the address of a server");
        let endpoint = Endpoint {
            download: format!("{server}/ndt/v7/download"),
            upload: format!("{server}/ndt/v7/upload"),
        };
        let limit = std::env::var("SLOTHBAR_LIMIT").map_or(500, |text| text.parse().expect("MB"));
        let control = Control::new(limit * 1_000_000, Arc::new(|| {}));
        let result = measure(&[endpoint], &control).expect("a result");
        println!(
            "down {:?} up {:?} latency {:?} limited {} received {} transmitted {}",
            result.download.value().expect("a download"),
            result.upload.value().expect("an upload"),
            result.latency_millis.value(),
            result.limited,
            control.bytes(Direction::Download),
            control.bytes(Direction::Upload),
        );
    }
}
