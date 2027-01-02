//! The disk overlay.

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
    assert!(screen.actions.contains(&Action::OpenDiskUse));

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
