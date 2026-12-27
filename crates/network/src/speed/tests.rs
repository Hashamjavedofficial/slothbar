use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use slothbar_core::SystemClock;
use slothbar_core::speed::SpeedTestPhase;

use super::*;

const WAIT: Duration = Duration::from_secs(10);

fn mlab(per_day: u8) -> SpeedTestSettings {
    SpeedTestSettings {
        server: Some(SpeedTestServer::MLab),
        per_day,
        ..SpeedTestSettings::default()
    }
}

struct Bench {
    tester: SpeedTester,
    results: Receiver<SpeedTestResult>,
}

fn bench(run: Box<Run>) -> Bench {
    let (sender, results) = mpsc::channel();
    let tester = SpeedTester::with(
        Arc::new(SystemClock::new()),
        TestRunning::default(),
        &[],
        Arc::new(|| {}),
        Box::new(move |result| {
            let _ = sender.send(result.clone());
        }),
        run,
        Box::new(|| true),
    );
    Bench { tester, results }
}

fn wait_until(condition: impl Fn() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < WAIT, "nothing happened");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Runs until it is cancelled, as a test on a very slow connection does.
fn endless() -> Box<Run> {
    Box::new(|_, control| {
        control.report(Direction::Download, 5e6);
        while !control.is_cancelled() {
            thread::sleep(Duration::from_millis(1));
        }
        Err(failed("cancelled"))
    })
}

fn complete() -> Box<Run> {
    Box::new(|_, control| {
        control.count(Direction::Download, 3_000);
        control.count(Direction::Upload, 1_000);
        Ok(Measured {
            download: Reading::Available(24e6),
            upload: Reading::Available(8e6),
            latency_millis: Reading::Available(12.0),
            limited: false,
        })
    })
}

#[test]
fn no_test_runs_until_a_server_is_chosen() {
    let bench = bench(Box::new(|_, _| panic!("contacted a server")));
    let reason = bench.tester.start().expect_err("refused");
    assert_eq!(reason.kind, UnavailableKind::Disabled);
    bench.tester.set(SpeedTestSettings {
        per_day: 4,
        ..SpeedTestSettings::default()
    });
    let status = bench.tester.status();
    assert_eq!(status.next_scheduled, None, "a schedule needs a server too");
    assert_eq!(status.running, None);
}

#[test]
fn a_manual_test_reports_its_result_and_its_data() {
    let bench = bench(complete());
    bench.tester.set(mlab(0));
    bench.tester.start().expect("allowed");
    let result = bench.results.recv_timeout(WAIT).expect("a result");
    assert_eq!(result.trigger, SpeedTestTrigger::Manual);
    assert_eq!(result.server, "M-Lab");
    assert_eq!((result.received, result.transmitted), (3_000, 1_000));
    let status = bench.tester.status();
    assert_eq!(status.latest, Some(result));
    assert_eq!(status.problem, None);
}

#[test]
fn a_running_test_shows_progress_and_can_be_cancelled() {
    let bench = bench(endless());
    bench.tester.set(mlab(0));
    bench.tester.start().expect("allowed");
    let running = || bench.tester.status().running;
    wait_until(|| running().is_some_and(|test| test.bits_per_second == Some(5e6)));
    assert_eq!(
        running().map(|test| test.phase),
        Some(SpeedTestPhase::Download)
    );
    assert!(bench.tester.shared.running.get());
    bench.tester.start().expect("a second request is harmless");

    bench.tester.cancel();
    wait_until(|| running().is_none());
    assert!(!bench.tester.shared.running.get());
    let status = bench.tester.status();
    assert_eq!((status.latest, status.problem), (None, None));
    assert!(bench.results.try_recv().is_err(), "no result is recorded");
}

#[test]
fn removing_the_server_ends_the_running_test() {
    let bench = bench(endless());
    bench.tester.set(mlab(1));
    bench.tester.start().expect("allowed");
    wait_until(|| bench.tester.status().running.is_some());
    bench.tester.set(SpeedTestSettings::default());
    wait_until(|| bench.tester.status().running.is_none());
    assert_eq!(bench.tester.status().next_scheduled, None);
}

#[test]
fn a_failed_test_keeps_the_last_result() {
    let failing = Arc::new(AtomicBool::new(false));
    let fail = Arc::clone(&failing);
    let succeed = complete();
    let bench = bench(Box::new(move |server, control| {
        if fail.load(Ordering::Relaxed) {
            return Err(failed("no server"));
        }
        succeed(server, control)
    }));
    bench.tester.set(mlab(0));
    bench.tester.start().expect("allowed");
    bench.results.recv_timeout(WAIT).expect("a result");
    failing.store(true, Ordering::Relaxed);
    bench.tester.start().expect("allowed");
    wait_until(|| bench.tester.status().problem.is_some());
    assert!(bench.tester.status().latest.is_some());
    bench.tester.forget();
    assert!(bench.tester.status().latest.is_none());
}

#[test]
fn an_address_is_checked_before_it_is_used() {
    use librespeed::Server;
    for (text, name) in [
        ("https://speed.example.com/", "speed.example.com"),
        (" http://192.168.1.5:8080 ", "192.168.1.5"),
        ("https://example.com/tools/speed/", "example.com"),
    ] {
        assert_eq!(Server::parse(text).expect(text).name, name);
    }
    for bad in [
        "",
        "speed.example.com",
        "ftp://example.com",
        "https://",
        "https://user:secret@example.com/",
        "https://example.com/?a=b",
        "https://example.com/#a",
    ] {
        assert!(Server::parse(bad).is_err(), "{bad}");
    }
}
