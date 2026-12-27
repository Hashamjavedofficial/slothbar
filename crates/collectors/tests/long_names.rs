//! Linux keeps 15 bytes of a program's name, which can end in the middle of a letter.
#![cfg(target_os = "linux")]

use std::fs;

use slothbar_collectors::ProcessCollector;
use slothbar_core::{Clock, Collector, Payload, SystemClock};

#[test]
fn a_name_cut_inside_a_letter_does_not_hide_the_memory() {
    fs::write("/proc/self/comm", "программа").expect("renames this program");
    let kept = fs::read("/proc/self/comm").expect("reads the name");
    assert!(
        String::from_utf8(kept).is_err(),
        "the name is cut inside a letter"
    );

    let Payload::Processes(table) = ProcessCollector::default()
        .collect(SystemClock::new().now())
        .expect("collects")
    else {
        panic!("the process collector returns processes")
    };
    let this = table
        .processes
        .iter()
        .find(|process| process.key.pid == std::process::id())
        .expect("lists this program");

    assert!(this.memory > 0, "memory is {}", this.memory);
    assert!(
        this.private_memory.value().is_some(),
        "private memory is {:?}",
        this.private_memory
    );
    assert!(
        this.threads.value().is_some(),
        "threads are {:?}",
        this.threads
    );
}
