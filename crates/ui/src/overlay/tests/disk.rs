//! The disk overlay.

use slothbar_core::disk::{DiskHealth, DiskKind};
use slothbar_core::{SourceId, Unavailable, UnavailableKind};

use super::*;

#[test]
fn the_disk_overlay_lists_what_each_program_reads_and_writes() {
    let mut screen = Screen::open(Metric::Disk);
    for part in [
        "Read 12.4 MB/s",
        "Write ",
        "Busy: 14%",
        "Free: ",
        "Code, Disk reading rate 391.1 kB/s, Disk writing rate 156.4 kB/s, \
         Reading and writing together 547.5 kB/s",
    ] {
        assert!(screen.shows(part), "{part}: {:#?}", screen.labels());
    }
    assert_eq!(screen.overlays.open_metric(), Some(Metric::Disk));
    // The busiest program comes first, whether it reads or writes.
    let sort = |screen: &Screen| screen.overlays.windows[0].table.sort;
    assert_eq!(sort(&screen), AppColumn::DiskBoth);
    screen.click("Write ");
    assert_eq!(sort(&screen), AppColumn::DiskWrite);
    screen.frame(Vec::new());
    let sorted = |label: &String| {
        label.starts_with("Write ") && label.ends_with("applications are sorted by it")
    };
    assert!(screen.labels().iter().any(sorted), "{:#?}", screen.labels());
    screen
        .overlays
        .select(screen.now.monotonic - Duration::from_secs(60));
    screen.frame(Vec::new());
    screen.frame(Vec::new());
    assert!(screen.shows("Read and write 1"), "{:#?}", screen.labels());
}

#[test]
fn the_disk_use_of_today_is_shown_once_the_user_has_turned_it_on() {
    let mut screen = Screen::open(Metric::Disk);
    assert!(screen.shows("Totals by day and month are off"));
    screen.actions.clear();
    screen.click("Set up");
    assert!(screen.actions.contains(&Action::OpenDisks(None)));

    screen.settings.usage.record_disk_use = true;
    screen.usage.disk_today = Reading::pending();
    screen.frame(Vec::new());
    assert!(screen.shows("Adding up today"));
    screen.usage.disk_today = Reading::Available((3_000_000_000, 1_500_000));
    screen.frame(Vec::new());
    assert!(
        screen.shows("Today 3.0 GB read, 1.5 MB written"),
        "{:#?}",
        screen.labels()
    );
    assert!(screen.overlays.shows_disk_use());
}

#[test]
fn a_computer_that_hides_the_disk_use_of_programs_says_so() {
    let mut screen = Screen::new();
    screen.snapshot = sample::limited(screen.now);
    screen.click_metric(Metric::Disk);
    assert!(screen.shows("Read 12.4 MB/s"));
    assert!(
        screen.shows("Use per application needs a permission"),
        "{:#?}",
        screen.labels()
    );
}

/// Changes what the disks say about themselves.
fn with_disks(screen: &mut Screen, change: impl FnOnce(&mut Vec<DiskHealth>)) {
    let slot = &mut screen.snapshot.slots.disk_health;
    let (at, old) = slot.last_good.take().expect("the sample has disks");
    let mut sample = (*old).clone();
    change(&mut sample.disks);
    let sample = Arc::new(sample);
    slot.reading = Reading::Available(Arc::clone(&sample));
    slot.last_good = Some((at, sample));
}

#[test]
fn the_disk_overlay_shows_health_and_everything_ever_written() {
    let mut screen = Screen::open(Metric::Disk);
    let row = "Details of C: Example SSD 1 TB, Health: Good, 94% of its rated life left, \
               21.4 TB written in total (TBW), 35.9 TB read in total, 44 °C, \
               Switched on for 3120 hours";
    assert!(screen.shows(row), "{:#?}", screen.labels());
    screen.actions.clear();
    screen.click(row);
    let disk = SourceId::new("Example SSD 1 TB");
    assert!(screen.actions.contains(&Action::OpenDisks(Some(disk))));
}

#[test]
fn the_disk_that_needs_attention_comes_first_with_the_reason() {
    let mut screen = Screen::new();
    with_disks(&mut screen, |disks| {
        disks.truncate(1);
        let mut worn = disks[0].clone();
        worn.id = SourceId::new("worn");
        worn.volumes = vec!["E:".to_owned()];
        worn.life_left_percent = Reading::Available(4);
        let mut third = disks[0].clone();
        third.id = SourceId::new("third");
        disks.extend([worn, third]);
    });
    screen.click_metric(Metric::Disk);
    assert!(
        screen.shows("E: Only 4% of the rated endurance is left."),
        "{:#?}",
        screen.labels()
    );
    let first = screen
        .labels()
        .iter()
        .find(|label| label.starts_with("Details of "))
        .cloned()
        .expect("disks are listed");
    assert!(
        first.contains("E: Example SSD 1 TB, Health: Caution"),
        "{first}"
    );
}

#[test]
fn a_disk_without_health_never_looks_healthy() {
    let silent = |disk: &mut DiskHealth| {
        *disk = DiskHealth {
            id: disk.id.clone(),
            name: disk.name.clone(),
            kind: disk.kind,
            ..DiskHealth::default()
        }
    };
    let mut screen = Screen::new();
    with_disks(&mut screen, |disks| {
        silent(&mut disks[0]);
        let denied = Unavailable::new(UnavailableKind::PermissionDenied);
        disks[0].warnings = denied.clone().into();
        disks[0].failure_predicted = denied.into();
    });
    screen.click_metric(Metric::Disk);
    assert!(
        screen.shows("Details of Example SSD 1 TB, No permission to read the health"),
        "{:#?}",
        screen.labels()
    );

    let mut screen = Screen::new();
    with_disks(&mut screen, |disks| {
        silent(&mut disks[0]);
        disks[0].kind = DiskKind::Virtual;
        disks.truncate(1);
    });
    screen.click_metric(Metric::Disk);
    assert!(screen.shows("This is a virtual disk, so it has no health of its own"));

    let mut screen = Screen::new();
    screen.snapshot.slots.disk_health = slothbar_core::Slot::default();
    screen.click_metric(Metric::Disk);
    assert!(screen.shows("Reading the health"), "{:#?}", screen.labels());
}
