use slothbar_core::{Clock, ManualClock, Payload, SystemClock};

use super::*;

/// Creates files with their directories, as a stand-in for `/proc` and `/sys`.
#[cfg(target_os = "linux")]
pub(crate) fn write_files(root: &std::path::Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().expect("has a directory")).expect("creates it");
        std::fs::write(path, text).expect("writes the file");
    }
}

#[test]
fn each_topic_has_one_collector() {
    let mut topics: Vec<_> = all().iter().map(|collector| collector.topic()).collect();
    let count = topics.len();
    topics.sort();
    topics.dedup();
    assert_eq!(topics.len(), count);
}

#[test]
fn memory_adds_up() {
    let now = ManualClock::new(0).now();
    let Payload::Memory(memory) = MemoryCollector::default().collect(now).expect("measures") else {
        panic!("unexpected payload")
    };
    assert!(memory.total > 0);
    assert_eq!(memory.used + memory.available, memory.total);
    if let Some(installed) = memory.installed.value() {
        assert!(*installed >= memory.total);
    }
}

#[test]
fn processor_use_needs_two_samples() {
    let clock = SystemClock::new();
    let mut collector = CpuCollector::default();
    let mut sample = || match collector.collect(clock.now()).expect("measures") {
        Payload::Cpu(cpu) => cpu,
        other => panic!("unexpected payload {other:?}"),
    };
    assert!(sample().utilization.value().is_none());
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL * 2);
    let second = sample();
    assert!(
        second
            .utilization
            .value()
            .is_some_and(|percent| (0.0..=100.0).contains(percent))
    );
    assert!(!second.logical.is_empty());
}
