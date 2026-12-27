//! Linux keeps 15 bytes of a program's name, which can end in the middle of a letter.
#![cfg(target_os = "linux")]

use std::fs;
use std::net::TcpListener;

use slothbar_core::{Clock, Collector, Payload, SystemClock};
use slothbar_network::ProcessNetworkCollector;

#[test]
fn a_name_cut_inside_a_letter_does_not_hide_the_connections() {
    fs::write("/proc/self/comm", "программа").expect("renames this program");
    let _open = TcpListener::bind("127.0.0.1:0").expect("listens");

    let Payload::ProcessNetwork(table) = ProcessNetworkCollector::default()
        .collect(SystemClock::new().now())
        .expect("collects")
    else {
        panic!("the collector returns the network use of processes")
    };

    assert!(
        table
            .entries
            .iter()
            .any(|entry| entry.process.pid == std::process::id()),
        "this program has an open port and is not listed"
    );
}
