//! Tests that use the window as a user would, through what a screen reader sees.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use slothbar_core::layout::{Metric, Placement};
use slothbar_core::reading::{Unavailable, UnavailableKind};
use slothbar_core::sampling::SamplingMode;
use slothbar_core::settings::{InterfaceSelection, Settings, SpeedTestServer, ThemeChoice};
use slothbar_core::shortcut::ShortcutAction;
use slothbar_core::speed::{SpeedTestPhase, SpeedTestProgress, SpeedTestTrigger};
use slothbar_core::units::RateUnit;
use slothbar_core::usage::{Cycle, DataPlan, ReportFormat};
use slothbar_core::{Reading, Topic};
use slothbar_theme::Mode;
use slothbar_widgets::presets::Preset;

use crate::dashboard::Tab;
use crate::records::{Answers, Forget, Question};
use crate::testing::{Desk, at};
use crate::window::Section;
use crate::{Action, Notice, Page};

const SIZE: [f32; 2] = [972.0, 640.0];

fn open(page: Page) -> Harness<'static, Desk> {
    let mut desk = Desk::new();
    desk.window.open(page);
    let mut harness = desk.harness(SIZE);
    harness.run();
    harness
}

fn click(harness: &mut Harness<'_, Desk>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
}

/// Everything that can be read on screen, one line per text.
fn words(harness: &Harness<'_, Desk>) -> String {
    let mut words = String::new();
    let mut nodes = vec![harness.root()];
    while let Some(node) = nodes.pop() {
        let access = node.accesskit_node();
        for text in [access.label(), access.value()].into_iter().flatten() {
            words.push_str(&text);
            words.push('\n');
        }
        nodes.extend(node.children());
    }
    words
}

fn order(settings: &Settings) -> Vec<Metric> {
    settings
        .layout
        .items
        .iter()
        .map(|item| item.metric)
        .collect()
}

const PAGES: [Page; 16] = [
    Page::Onboarding,
    Page::Compact,
    Page::Dashboard(Tab::Timeline),
    Page::Dashboard(Tab::Network),
    Page::Dashboard(Tab::Hardware),
    Page::Dashboard(Tab::Applications),
    Page::Dashboard(Tab::Reports),
    Page::Settings(Section::General),
    Page::Settings(Section::Layout),
    Page::Settings(Section::Shortcuts),
    Page::Settings(Section::Measuring),
    Page::Settings(Section::Network),
    Page::Settings(Section::Plans),
    Page::Settings(Section::Privacy),
    Page::Settings(Section::Profiles),
    Page::Settings(Section::About),
];

/// Every page draws in every theme, at a small and a large size, with readings, before the first
/// reading and when nothing can be read, and none of them changes anything by itself.
#[test]
fn every_page_draws_in_every_state_and_asks_for_nothing() {
    let broken = || {
        let mut desk = Desk::starting();
        for topic in Topic::ALL {
            let reason = Unavailable::new(UnavailableKind::PermissionDenied)
                .with_detail("The system refused access");
            desk.fail(*topic, reason);
        }
        desk.host.autostart = Reading::unsupported();
        desk
    };
    for page in PAGES {
        for (index, mut desk) in [Desk::new(), Desk::starting(), broken()]
            .into_iter()
            .enumerate()
        {
            desk.mode = [Mode::Light, Mode::Dark, Mode::HighContrast][index];
            for size in [[1400.0, 900.0], [420.0, 480.0]] {
                let mut desk = desk.copy();
                desk.window.open(page);
                let mut harness = desk.harness(size);
                harness.run();
                assert_eq!(harness.state().actions, [], "{page:?} {size:?}");
                assert_eq!(harness.state().window.page(), page);
                assert!(!words(&harness).is_empty());
            }
        }
    }
}

#[test]
fn tabs_open_and_settings_lead_back_to_the_tab() {
    let mut harness = open(Page::default());
    click(&mut harness, "Hardware");
    assert_eq!(
        harness.state().window.page(),
        Page::Dashboard(Tab::Hardware)
    );
    click(&mut harness, "Settings");
    assert_eq!(
        harness.state().window.page(),
        Page::Settings(Section::General)
    );
    click(&mut harness, "Settings");
    assert_eq!(
        harness.state().window.page(),
        Page::Dashboard(Tab::Hardware)
    );
}

#[test]
fn only_the_open_page_is_measured() {
    let desk = Desk::new();
    let mut window = crate::MainWindow::new(&desk.settings);
    let topics = |window: &crate::MainWindow| window.topics(&desk.settings);
    assert!(topics(&window).contains(&Topic::Cpu));
    assert!(!topics(&window).contains(&Topic::AdapterDetails));
    window.open(Page::Dashboard(Tab::Network));
    assert!(topics(&window).contains(&Topic::AdapterDetails));
    window.open(Page::Settings(Section::General));
    assert!(topics(&window).is_empty());
    window.open(Page::Settings(Section::Layout));
    assert!(topics(&window).contains(&Topic::Cpu));
}

#[test]
fn a_missing_measurement_is_explained_and_never_zero() {
    let mut desk = Desk::starting();
    for topic in [Topic::Gpu, Topic::Cpu] {
        let reason = Unavailable::new(UnavailableKind::Unsupported)
            .with_detail("The driver reports nothing");
        desk.fail(topic, reason);
    }
    desk.window.open(Page::Dashboard(Tab::Hardware));
    let mut harness = desk.harness(SIZE);
    harness.run();
    let shown = words(&harness);
    assert!(shown.contains("The driver reports nothing"), "{shown}");
    assert!(!shown.contains("0%"), "{shown}");
    assert!(!shown.contains("0.0%"), "{shown}");
}

#[test]
fn privacy_mode_hides_addresses_and_network_names() {
    let secrets = ["192.0.2.", "198.51.100.7", "Example Home", "/data/slothbar"];
    let read = |hidden: bool| {
        let mut all = String::new();
        for page in PAGES {
            let mut desk = Desk::new();
            desk.settings.privacy_mode = hidden;
            // The servers to probe are typed by the user and shown where they are edited.
            desk.settings.quality.targets.clear();
            desk.window.open(page);
            let mut harness = desk.harness([1400.0, 2400.0]);
            harness.run();
            if page == Page::Dashboard(Tab::Network) {
                click(&mut harness, "Show open connections");
            }
            all.push_str(&words(&harness));
        }
        all
    };
    let (open, hidden) = (read(false), read(true));
    for secret in secrets {
        assert!(open.contains(secret), "{secret} should be shown normally");
        assert!(
            !hidden.contains(secret),
            "{secret} is visible in privacy mode"
        );
    }
}

#[test]
fn first_launch_sets_up_and_opens_the_dashboard() {
    let mut desk = Desk::new();
    desk.settings = Settings::default();
    desk.window = crate::MainWindow::new(&desk.settings);
    assert_eq!(desk.window.page(), Page::Onboarding);
    let mut harness = desk.harness(SIZE);
    harness.run();
    let shown = words(&harness);
    let start = shown
        .lines()
        .find(|line| line.starts_with("Start"))
        .expect("a button to begin")
        .to_owned();
    harness.get_by_role_and_label(Role::Button, &start).click();
    harness.run();
    assert!(harness.state().settings.onboarded);
    assert_eq!(harness.state().window.page(), Page::default());
    // Nothing that records more or contacts servers may be on without being asked for.
    assert!(!harness.state().settings.application_history);
    assert!(!harness.state().settings.quality.enabled);
}

#[test]
fn general_settings_apply_at_once() {
    let mut harness = open(Page::Settings(Section::General));
    click(&mut harness, "Theme: Dark");
    assert_eq!(harness.state().settings.theme, ThemeChoice::Dark);
    click(&mut harness, "Network speed: Bytes, MB/s");
    assert_eq!(harness.state().settings.units.rate, RateUnit::Bytes);
    click(&mut harness, "Start SlothBar when I sign in");
    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::SetAutostart(true))
    );
}

#[test]
fn the_layout_changes_only_when_it_is_applied() {
    let mut harness = open(Page::Settings(Section::Layout));
    let before = harness.state().settings.clone();
    click(&mut harness, "Gaming");
    assert_eq!(harness.state().settings, before);
    assert!(words(&harness).contains("Nothing has changed on your desktop yet"));

    click(&mut harness, "Cancel");
    assert!(!words(&harness).contains("Nothing has changed on your desktop yet"));
    assert_eq!(harness.state().actions, []);

    click(&mut harness, "Gaming");
    click(&mut harness, "Apply layout");
    let settings = &harness.state().settings;
    assert_eq!(Preset::of(&settings.layout), Some(Preset::Gaming));
    assert!(!harness.state().window.settings.has_draft(settings));
}

#[test]
fn a_changed_preset_can_be_reset() {
    let mut harness = open(Page::Settings(Section::Layout));
    click(&mut harness, "Developer");
    click(&mut harness, "Whole strip");
    click(&mut harness, "Arrangement: One line");
    let custom = harness.get_by_label("Custom");
    assert_eq!(custom.accesskit_node().is_selected(), Some(true));
    click(&mut harness, "Reset to Developer");
    click(&mut harness, "Apply layout");
    let layout = &harness.state().settings.layout;
    assert_eq!(Preset::of(layout), Some(Preset::Developer));
}

#[test]
fn metrics_can_be_moved_with_the_keyboard_and_the_mouse() {
    let mut harness = open(Page::Settings(Section::Layout));
    let before = order(&harness.state().settings);
    let row = |harness: &Harness<'_, Desk>, metric| {
        let name = format!("{}, ", crate::value::name(metric));
        let nodes = harness.get_all_by_role(Role::ListBoxOption);
        nodes
            .filter(|node| {
                let label = node.accesskit_node().label();
                label.is_some_and(|label| label.starts_with(&name) && label.contains("Alt"))
            })
            .map(|node| node.rect())
            .next()
            .expect("the metric has a row")
    };
    // Click the first row, then move it down twice and up once.
    let first = row(&harness, before[0]).center();
    harness.drag_at(first);
    harness.drop_at(first);
    harness.run();
    for key in [Key::ArrowDown, Key::ArrowDown, Key::ArrowUp] {
        harness.key_press_modifiers(Modifiers::ALT, key);
        harness.run();
    }
    click(&mut harness, "Apply layout");
    let moved = order(&harness.state().settings);
    assert_eq!(moved[..3], [before[1], before[0], before[2]]);

    // Drag the first row below the third.
    let from = row(&harness, moved[0]).center();
    let to = row(&harness, moved[2]).center_bottom() - egui::vec2(0.0, 2.0);
    harness.drag_at(from);
    harness.run();
    harness.hover_at(from + egui::vec2(0.0, 12.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
    click(&mut harness, "Apply layout");
    let dragged = order(&harness.state().settings);
    assert_eq!(dragged[..3], [moved[1], moved[2], moved[0]]);
}

#[test]
fn a_position_that_does_not_exist_here_is_explained() {
    let mut desk = Desk::new();
    desk.settings.layout.items[0].placement = Placement::SecondaryMonitor;
    desk.window.open(Page::Settings(Section::Layout));
    let mut harness = desk.harness(SIZE);
    harness.run();
    let shown = words(&harness);
    assert!(shown.contains("Only one monitor is connected."), "{shown}");
}

#[test]
fn custom_measuring_starts_from_what_is_in_use() {
    let mut harness = open(Page::Settings(Section::Measuring));
    let before = harness.state().settings.sampling.clone();
    click(&mut harness, "Custom");
    let after = harness.state().settings.sampling.clone();
    assert_eq!(after.mode, SamplingMode::Custom);
    for topic in Topic::ALL {
        assert_eq!(
            before.interval(*topic, false),
            after.interval(*topic, false)
        );
    }
}

#[test]
fn choosing_adapters_starts_from_the_ones_counted_now() {
    let mut harness = open(Page::Settings(Section::Network));
    click(&mut harness, "Only the ones ticked below");
    let InterfaceSelection::Only(ids) = &harness.state().settings.network else {
        panic!("the selection should be explicit");
    };
    assert_eq!(ids.len(), 1);
    click(&mut harness, "Work VPN");
    let InterfaceSelection::Only(ids) = &harness.state().settings.network else {
        panic!("the selection should be explicit");
    };
    assert_eq!(ids.len(), 2);
}

#[test]
fn profiles_are_saved_used_and_deleted_after_a_question() {
    let mut harness = open(Page::Settings(Section::Profiles));
    let field = harness.get_by_label("Profile name");
    field.focus();
    field.type_text("Work");
    harness.run();
    click(&mut harness, "Save profile");
    assert_eq!(harness.state().settings.profiles.len(), 1);

    harness.state_mut().settings.theme = ThemeChoice::HighContrast;
    harness.run();
    click(&mut harness, "Use Work");
    assert_eq!(harness.state().settings.theme, Settings::default().theme);

    click(&mut harness, "Delete Work");
    assert_eq!(harness.state().settings.profiles.len(), 1);
    click(&mut harness, "Cancel");
    assert_eq!(harness.state().settings.profiles.len(), 1);
    click(&mut harness, "Delete Work");
    click(&mut harness, "Delete profile");
    assert_eq!(harness.state().settings.profiles, []);
}

#[test]
fn history_is_deleted_only_after_a_question_that_says_how_much() {
    let mut harness = open(Page::Settings(Section::Privacy));
    assert_eq!(
        harness.state().window.questions(&Settings::default()).len(),
        2
    );
    assert!(words(&harness).contains("for 7 days"));
    click(&mut harness, "Forget applications");
    assert!(words(&harness).contains("48210 saved entries"));
    click(&mut harness, "Cancel");
    assert_eq!(harness.state().actions, []);

    click(&mut harness, "Delete all history");
    assert!(words(&harness).contains("412"));
    click(&mut harness, "Cancel");
    assert_eq!(harness.state().actions, []);

    // Without saved history, the last hour can still be forgotten.
    harness.state_mut().records = Answers(vec![(
        Question::Deletion(Forget::Applications),
        Err("Nothing is being saved".to_owned()),
    )]);
    harness.run();
    assert!(harness.query_by_label("Delete all history").is_none());
    click(&mut harness, "Forget applications");
    assert!(words(&harness).contains("only in memory"));
    harness
        .get_all_by_role_and_label(Role::Button, "Forget applications")
        .last()
        .expect("a button to confirm")
        .click();
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::Delete(Forget::Applications)]
    );
}

#[test]
fn an_imported_file_is_used_only_after_a_question() {
    let mut harness = open(Page::Settings(Section::Profiles));
    let imported = Settings {
        theme: ThemeChoice::Dark,
        ..Settings::default()
    };
    let pages = &mut harness.state_mut().window.settings;
    pages.propose_import(imported.clone());
    harness.run();
    click(&mut harness, "Cancel");
    assert_eq!(harness.state().actions, []);

    let pages = &mut harness.state_mut().window.settings;
    pages.propose_import(imported);
    harness.run();
    click(&mut harness, "Replace settings");
    assert_eq!(harness.state().settings.theme, ThemeChoice::Dark);
    assert!(harness.state().settings.onboarded);
}

#[test]
fn a_notice_offers_its_remedy_and_can_be_dismissed() {
    let mut desk = Desk::new();
    desk.host.notices.push(Notice {
        done: false,
        text: "The settings file cannot be read.".to_owned(),
        remedy: Some((
            "Start a new file".to_owned(),
            Box::new(Action::ReplaceSettingsFile),
        )),
    });
    let mut harness = desk.harness(SIZE);
    harness.run();
    click(&mut harness, "Start a new file");
    click(&mut harness, "Dismiss");
    let expected = [Action::ReplaceSettingsFile, Action::DismissNotice(0)];
    assert_eq!(harness.state().actions, expected);
}

#[test]
fn pausing_is_visible_and_can_be_undone() {
    let mut harness = open(Page::default());
    click(&mut harness, "Pause monitoring");
    assert!(words(&harness).contains("Monitoring is paused"));
    click(&mut harness, "Resume");
    assert!(!words(&harness).contains("Monitoring is paused"));
}

#[test]
fn a_moment_in_the_past_shows_its_own_readings() {
    let mut harness = open(Page::default());
    let now = words(&harness);
    harness.state_mut().window.look_at(Some(at(700)));
    harness.run();
    let then = words(&harness);
    assert_ne!(now, then);
    assert!(then.contains("14:28:47"), "{then}");
    click(&mut harness, "Back to now");
    assert_eq!(words(&harness), now);
}

fn plan(limit: u64) -> DataPlan {
    let mut plan = DataPlan::new("home", "Home internet");
    plan.limits.combined = Some(limit);
    plan
}

#[test]
fn a_report_shows_a_period_compares_it_and_can_be_saved() {
    let mut desk = Desk::new();
    desk.window.open(Page::Dashboard(Tab::Reports));
    let mut harness = desk.harness([972.0, 1300.0]);
    harness.run();
    let shown = words(&harness);
    assert!(shown.contains("Monday 2 March, so far"), "{shown}");
    // Nothing was measured on one day, and that is not a day without traffic.
    assert!(shown.contains("Saturday 21 February, Down not reported, Up not reported"));
    let row = |harness: &Harness<'_, Desk>, start: &str| {
        let shown = words(harness);
        let found = shown.lines().find(|line| line.starts_with(start));
        found.expect("a row").to_owned()
    };
    let saturday = row(&harness, "Saturday 21 February, Down");
    click(&mut harness, &saturday);
    let shown = words(&harness);
    assert!(shown.contains("nothing is known about this time"));
    assert!(shown.contains("99.") && shown.contains("The router does not answer"));

    click(&mut harness, "Divide by: Months");
    // The choice of a day does not carry over to months.
    assert!(!words(&harness).contains("nothing is known about this time"));
    let february = row(&harness, "February, Down");
    click(&mut harness, &february);
    click(&mut harness, "Save as CSV");
    let saved = harness.state().actions.last().cloned();
    let Some(Action::ExportReport { period, format, .. }) = saved else {
        panic!("no report was asked for: {saved:?}");
    };
    assert_eq!(period.first_day.to_string(), "2026-02-01");
    assert_eq!(period.last_day().to_string(), "2026-02-28");
    assert_eq!(format, ReportFormat::Csv);
}

#[test]
fn own_dates_are_added_up_together() {
    let mut harness = open(Page::Dashboard(Tab::Reports));
    click(&mut harness, "Divide by: Own dates");
    harness.run();
    assert!(words(&harness).contains("1 Mar to 2 Mar, so far"));
    let from = harness.get_by_label("From, as year, month and day");
    from.focus();
    from.type_text("x");
    harness.run();
    assert!(words(&harness).contains("Write two dates"));
}

#[test]
fn a_data_plan_shows_what_is_left_and_its_periods() {
    let mut desk = Desk::new();
    desk.settings.usage.plans = vec![plan(1_000_000_000_000)];
    desk.window.open(Page::Dashboard(Tab::Reports));
    let mut harness = desk.harness(SIZE);
    harness.run();
    assert!(words(&harness).contains("of 1.0 TB"));
    assert!(words(&harness).contains("a day keeps you within the limit"));
    click(&mut harness, "Show the periods of Home internet");
    let question = harness
        .state()
        .window
        .questions(&harness.state().settings)
        .remove(0);
    let cycle = Cycle::Month { day: 1 };
    assert!(matches!(question, Question::Periods { cycle: asked, .. } if asked == cycle));
}

#[test]
fn a_data_plan_counts_only_once_it_is_saved() {
    let mut harness = open(Page::Settings(Section::Plans));
    click(&mut harness, "Add a data plan");
    click(&mut harness, "Total limit");
    assert!(harness.state().settings.usage.plans.is_empty());
    assert!(words(&harness).contains("Give the plan a name."));
    let name = harness.get_by_label("Plan name");
    name.focus();
    name.type_text("Home");
    harness.run();
    click(&mut harness, "Add plan");
    let plans = harness.state().settings.usage.plans.clone();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].name, "Home");
    assert_eq!(plans[0].limits.combined, Some(100_000_000_000));
    assert!(harness.state().settings.usage.problems().is_empty());

    click(&mut harness, "Change Home");
    click(&mut harness, "90%");
    click(&mut harness, "Cancel");
    assert_eq!(harness.state().settings.usage.plans, plans);
    click(&mut harness, "Change Home");
    click(&mut harness, "90%");
    click(&mut harness, "Save plan");
    let changed = harness.state().settings.usage.plans[0].clone();
    assert_eq!(changed.alert_at, [50, 75, 100]);
    assert_eq!(changed.id, plans[0].id);

    click(&mut harness, "Delete Home");
    click(&mut harness, "Cancel");
    assert_eq!(harness.state().settings.usage.plans.len(), 1);
    click(&mut harness, "Delete Home");
    click(&mut harness, "Delete plan");
    assert!(harness.state().settings.usage.plans.is_empty());
}

#[test]
fn a_backup_replaces_history_only_after_a_question() {
    let mut desk = Desk::new();
    desk.window.open(Page::Settings(Section::Privacy));
    let mut harness = desk.harness([972.0, 1100.0]);
    harness.run();
    click(&mut harness, "Back up now");
    click(&mut harness, "Restore the backup");
    click(&mut harness, "Cancel");
    assert_eq!(harness.state().actions, [Action::BackUp]);
}

#[test]
fn a_moment_before_the_memory_says_why_nothing_is_known() {
    let mut desk = Desk::new();
    let long_ago = slothbar_core::Timestamp {
        unix_millis: at(0).unix_millis - 5 * 3_600_000,
        ..at(0)
    };
    desk.activity = slothbar_core::activity::ActivityLog::default();
    desk.window.look_at(Some(long_ago));
    let mut harness = desk.harness(SIZE);
    harness.run();
    click(&mut harness, "Time range: 24 h");
    assert!(words(&harness).contains("The computer was off or asleep."));
}

#[test]
fn a_narrow_window_lists_the_tabs() {
    let mut desk = Desk::new();
    desk.window.open(Page::Dashboard(Tab::Reports));
    let mut harness = desk.harness([420.0, 640.0]);
    harness.run();
    click(&mut harness, "Page");
    click(&mut harness, "Hardware");
    assert_eq!(
        harness.state().window.page(),
        Page::Dashboard(Tab::Hardware)
    );
}

#[test]
fn a_speed_test_needs_a_server_that_the_user_chose() {
    let mut desk = Desk::new();
    desk.window.open(Page::Settings(Section::Network));
    let mut harness = desk.harness([972.0, 1700.0]);
    harness.run();
    // Results are published, so choosing this server takes a second step.
    click(&mut harness, "Measurement Lab");
    assert!(words(&harness).contains("publishes all of that for anyone to see"));
    assert_eq!(harness.state().settings.speed_test.server, None);
    click(&mut harness, "Cancel");
    assert_eq!(harness.state().settings.speed_test.server, None);
    click(&mut harness, "Measurement Lab");
    click(&mut harness, "Agree and use it");
    let server = |harness: &Harness<'_, Desk>| harness.state().settings.speed_test.server.clone();
    assert_eq!(server(&harness), Some(SpeedTestServer::MLab));

    // An address is used only once it is complete, and not while it is typed.
    click(&mut harness, "A LibreSpeed server");
    let address = harness.get_by_label("Address of the LibreSpeed server");
    address.focus();
    address.type_text("https://speed.example.com/");
    harness.run();
    assert_eq!(server(&harness), Some(SpeedTestServer::MLab));
    click(&mut harness, "Use this server");
    let own = SpeedTestServer::LibreSpeed("https://speed.example.com/".to_owned());
    assert_eq!(server(&harness), Some(own));
    click(&mut harness, "No speed tests");
    assert_eq!(server(&harness), None);
}

#[test]
fn speed_tests_can_be_started_stopped_and_compared_with_the_plan() {
    let mut desk = Desk::new();
    desk.settings.speed_test.server = Some(SpeedTestServer::MLab);
    desk.settings.internet_plan.download = Some(100_000_000);
    desk.window.open(Page::Dashboard(Tab::Network));
    let mut harness = desk.harness([972.0, 1500.0]);
    harness.run();
    let shown = words(&harness);
    // One of the nine tests was cut short, so it does not count.
    assert!(shown.contains("from the middle of 8 tests"), "{shown}");
    assert!(shown.contains("of 100.0 Mbps"));
    click(&mut harness, "Show all 9 of the last 90 days");
    assert!(words(&harness).contains("about "));
    click(&mut harness, "Test the speed now");
    harness.state_mut().speed_test.running = Some(SpeedTestProgress {
        trigger: SpeedTestTrigger::Manual,
        phase: SpeedTestPhase::Download,
        bits_per_second: Some(48e6),
        received: 30_000_000,
        transmitted: 0,
    });
    harness.run();
    assert!(words(&harness).contains("48.0 Mbps"));
    click(&mut harness, "Stop the test");
    assert_eq!(
        harness.state().actions,
        [Action::StartSpeedTest, Action::StopSpeedTest]
    );
}

#[test]
fn every_server_that_is_contacted_is_listed_and_addresses_can_be_hidden() {
    let mut desk = Desk::new();
    desk.settings.speed_test.server = Some(SpeedTestServer::MLab);
    desk.settings.public_address.enabled = true;
    desk.window.open(Page::Settings(Section::Privacy));
    let mut harness = desk.harness([972.0, 1300.0]);
    harness.run();
    let shown = words(&harness);
    assert!(shown.contains("Speed tests contact Measurement Lab, which publishes"));
    assert!(shown.contains("api.ipify.org and api6.ipify.org"));

    let network = Page::Dashboard(Tab::Network);
    harness.state_mut().window.open(network);
    harness.run();
    assert!(words(&harness).contains("203.0.113.7"));
    harness.state_mut().settings.privacy_mode = true;
    harness.run();
    assert!(!words(&harness).contains("203.0.113.7"));
}

#[test]
fn closing_asks_before_unsaved_changes_are_lost() {
    let mut harness = open(Page::Settings(Section::Plans));
    let may_close = |harness: &mut Harness<'_, Desk>| {
        let desk = harness.state_mut();
        let may = desk.window.may_close(&desk.settings);
        harness.run();
        may
    };
    assert!(may_close(&mut harness));
    click(&mut harness, "Add a data plan");
    // Opening the form is not a change yet.
    assert!(may_close(&mut harness));
    let name = harness.get_by_label("Plan name");
    name.focus();
    name.type_text("Travel");
    harness.run();
    // Another page does not lose it, but closing would.
    harness.state_mut().window.open(Page::default());
    assert!(!may_close(&mut harness));
    assert!(words(&harness).contains("You have not saved the changes to your data plan"));
    click(&mut harness, "Cancel");
    assert!(harness.state().actions.is_empty());
    assert!(!words(&harness).contains("Close this window?"));

    assert!(!may_close(&mut harness));
    click(&mut harness, "Close without saving");
    assert_eq!(harness.state().actions, [Action::CloseAnyway]);
}

#[test]
fn another_service_for_the_public_address_is_used_only_when_complete() {
    let mut desk = Desk::new();
    desk.window.open(Page::Settings(Section::Network));
    let mut harness = desk.harness([972.0, 1700.0]);
    harness.run();
    click(&mut harness, "Choose another service");
    let service = harness.get_by_label("Service for the IPv4 address");
    service.focus();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    let service = harness.get_by_label("Service for the IPv4 address");
    service.type_text("http://ip.example.com");
    harness.run();
    let button = harness.get_by_label("Use these services");
    assert!(button.accesskit_node().is_disabled());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    let service = harness.get_by_label("Service for the IPv4 address");
    service.type_text("https://ip.example.com");
    harness.run();
    let address = |harness: &Harness<'_, Desk>| {
        let settings = &harness.state().settings.public_address;
        assert!(!settings.enabled);
        settings.v4_url.clone()
    };
    assert_eq!(address(&harness), "https://api.ipify.org");
    click(&mut harness, "Use these services");
    assert_eq!(address(&harness), "https://ip.example.com");
    assert!(words(&harness).contains("SlothBar asks ip.example.com and api6.ipify.org"));
    click(&mut harness, "Use ipify again");
    assert_eq!(address(&harness), "https://api.ipify.org");
}

/// Windows offers a choice with a "toggled" state as a switch, and one with a "selected" state as
/// an entry of a list that can be selected.
#[test]
fn tabs_and_list_entries_are_choices_and_not_switches() {
    for (page, lists) in [
        (Page::Dashboard(Tab::Timeline), 1),
        (Page::Dashboard(Tab::Hardware), 2),
        (Page::Settings(Section::General), 2),
        (Page::Settings(Section::Layout), 4),
    ] {
        let harness = open(page);
        let mut selected = Vec::new();
        let mut found = std::collections::BTreeSet::new();
        let mut nodes = vec![harness.root()];
        while let Some(node) = nodes.pop() {
            let access = node.accesskit_node();
            if matches!(access.role(), Role::Tab | Role::ListBoxOption) {
                let name = access.label();
                assert_eq!(access.toggled(), None, "{name:?}");
                let mut parent = access.parent();
                while let Some(list) = parent
                    && !matches!(list.role(), Role::TabList | Role::ListBox)
                {
                    parent = list.parent();
                }
                let list = parent.and_then(|list| list.label());
                let list = list.unwrap_or_else(|| panic!("{name:?} belongs to no list"));
                if access.is_selected().expect("says whether it is selected") {
                    selected.push(list.clone());
                }
                found.insert(list);
            }
            nodes.extend(node.children());
        }
        assert_eq!(found.len(), lists, "{page:?}: {found:?}");
        // The dashboard tabs have no active one while the settings are open.
        let expected = lists - usize::from(matches!(page, Page::Settings(_)));
        assert_eq!(selected.len(), expected, "{page:?}: {selected:?}");
    }
}

#[test]
fn a_screen_reader_can_choose_sections_and_presets() {
    let mut harness = open(Page::Dashboard(Tab::Timeline));
    for name in ["Settings", "Taskbar and widget", "Developer"] {
        harness.get_by_label(name).click_accesskit();
        harness.run();
    }
    assert_eq!(
        harness.state().window.page(),
        Page::Settings(Section::Layout)
    );
    let developer = harness.get_by_label("Developer");
    assert_eq!(developer.accesskit_node().is_selected(), Some(true));
}

#[test]
fn a_shortcut_is_the_combination_that_the_user_presses() {
    let mut desk = Desk::new();
    desk.window.open(Page::Settings(Section::Shortcuts));
    let mut harness = desk.harness([972.0, 900.0]);
    harness.run();
    let both = Modifiers::CTRL | Modifiers::ALT;
    let shortcut = |harness: &Harness<'_, Desk>, action| {
        let shortcut = harness.state().settings.shortcuts.get(action);
        shortcut.map(|shortcut| shortcut.to_string())
    };
    let (window, cpu) = (
        ShortcutAction::OpenWindow,
        ShortcutAction::OpenMetric(Metric::Cpu),
    );
    click(&mut harness, "Open SlothBar: Choose");
    assert!(harness.state().window.records_shortcut());
    // Something that other programs need is refused with the reason.
    harness.key_press_modifiers(Modifiers::CTRL, Key::S);
    harness.run();
    assert!(!harness.state().window.records_shortcut());
    assert!(words(&harness).contains("Hold at least two of Ctrl, Alt and Shift with it."));
    assert_eq!(shortcut(&harness, window), None);
    click(&mut harness, "Open SlothBar: Choose");
    // The keys that are held arrive first, and do not end the recording.
    for (held, key) in [(Modifiers::CTRL, Key::ControlLeft), (both, Key::AltLeft)] {
        harness.key_down_modifiers(held, key);
        harness.run();
    }
    harness.key_press_modifiers(both, Key::S);
    harness.run();
    assert_eq!(shortcut(&harness, window).as_deref(), Some("Ctrl+Alt+S"));

    // The same one for another action is moved only after a question.
    click(&mut harness, "CPU: Choose");
    harness.key_press_modifiers(both, Key::S);
    harness.run();
    assert_eq!(shortcut(&harness, cpu), None);
    assert!(words(&harness).contains("belongs to"));
    click(&mut harness, "Use it here");
    assert_eq!(shortcut(&harness, cpu).as_deref(), Some("Ctrl+Alt+S"));
    assert_eq!(shortcut(&harness, window), None);

    // Esc keeps the old one, and so does leaving the button.
    click(&mut harness, "CPU: Ctrl+Alt+S");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().window.records_shortcut());
    assert_eq!(shortcut(&harness, cpu).as_deref(), Some("Ctrl+Alt+S"));
    click(&mut harness, "CPU: Ctrl+Alt+S");
    click(&mut harness, "GPU: Choose");
    harness.key_press_modifiers(both, Key::F5);
    harness.run();
    let gpu = ShortcutAction::OpenMetric(Metric::Gpu);
    assert_eq!(shortcut(&harness, gpu).as_deref(), Some("Ctrl+Alt+F5"));
    click(&mut harness, "Remove the one for CPU");
    assert_eq!(shortcut(&harness, cpu), None);
}

#[test]
fn a_shortcut_that_does_not_work_says_why() {
    let mut desk = Desk::new();
    let taken = "Windows or another program already uses Ctrl+Alt+S.";
    let ctrl_alt_s = "Ctrl+Alt+S".parse().expect("valid");
    let window = ShortcutAction::OpenWindow;
    desk.settings.shortcuts.set(window, Some(ctrl_alt_s));
    desk.host.shortcuts = Ok(vec![(window, taken.to_owned())]);
    desk.window.open(Page::Settings(Section::Shortcuts));
    let mut harness = desk.harness(SIZE);
    harness.run();
    assert!(words(&harness).contains(taken));
    harness.state_mut().host.shortcuts = Err("Shortcuts are not available here.".to_owned());
    harness.run();
    let shown = words(&harness);
    assert!(shown.contains("not available here") && !shown.contains("Open SlothBar"));
}

/// Names whatever passes the right edge of a window of this width. The metrics in the preview of the
/// layout are left out, because they scroll sideways.
fn cut_off(harness: &Harness<'_, Desk>, width: f32) -> Vec<String> {
    let mut cut = Vec::new();
    let mut nodes = vec![harness.root()];
    while let Some(node) = nodes.pop() {
        let access = node.accesskit_node();
        let text = access.label().or_else(|| access.value());
        let right = access.bounding_box().map(|bounds| bounds.x1);
        if let (Some(text), Some(right)) = (text, right)
            && right > f64::from(width) + 0.5
            && !text.ends_with(", open details")
        {
            cut.push(format!("{text} ends at {right} of {width}"));
        }
        nodes.extend(node.children());
    }
    cut
}

/// A larger display scale leaves fewer points for the same window, so this covers it as well.
#[test]
fn nothing_is_cut_off_at_the_right_edge_of_a_narrow_window() {
    const WIDTHS: [f32; 8] = [400.0, 480.0, 559.0, 561.0, 640.0, 720.0, 800.0, 880.0];
    for page in PAGES {
        let mut desk = Desk::new();
        desk.settings.speed_test.server = Some(SpeedTestServer::MLab);
        desk.settings.public_address.enabled = true;
        desk.settings.usage.plans.push(plan(500_000_000_000));
        let window = ShortcutAction::OpenWindow;
        let ctrl_alt_s = "Ctrl+Alt+S".parse().expect("valid");
        desk.settings.shortcuts.set(window, Some(ctrl_alt_s));
        let taken = "Windows or another program already uses Ctrl+Alt+S.";
        desk.host.shortcuts = Ok(vec![(window, taken.to_owned())]);
        if page == Page::Settings(Section::Layout) {
            // Every metric is then in the preview of the floating widget.
            desk.host.unavailable_placements = Placement::ALL
                .into_iter()
                .filter(|place| *place != Placement::Floating)
                .map(|place| (place, String::new()))
                .collect();
        }
        desk.window.open(page);
        let mut harness = desk.harness([972.0, 900.0]);
        let parts: &[&str] = if page == Page::Dashboard(Tab::Hardware) {
            &[
                "Processor",
                "Memory",
                "Graphics",
                "Disks",
                "Battery",
                "Sensors",
            ]
        } else {
            &[""]
        };
        for part in parts {
            if !part.is_empty() {
                harness.get_by_role_and_label(Role::Tab, part).click();
            }
            for width in WIDTHS {
                harness.set_size([width, 900.0].into());
                harness.run();
                let cut = cut_off(&harness, width);
                assert!(cut.is_empty(), "{page:?} {part}: {cut:#?}");
            }
        }
    }
}

#[test]
fn tracking_of_disk_use_starts_with_one_click_and_shows_totals() {
    let mut harness = open(Page::Dashboard(Tab::Hardware));
    harness.set_size(egui::vec2(SIZE[0], 1_600.0));
    harness.get_by_role_and_label(Role::Tab, "Disks").click();
    harness.run();
    // The list of the moment needs no consent.
    assert!(
        harness
            .state()
            .window
            .questions(&Settings::default())
            .is_empty()
    );
    assert!(words(&harness).contains("Write 2.0 kB/s"));
    assert!(harness.query_by_label("Stop tracking").is_none());
    click(&mut harness, "Start tracking");
    let [Action::Change(settings)] = harness.state().actions.as_slice() else {
        panic!("{:?}", harness.state().actions);
    };
    assert!(settings.usage.record_disk_use);
    harness.state_mut().settings = (**settings).clone();
    harness.state_mut().actions.clear();

    click(&mut harness, "Disk use of programs: This month");
    assert_eq!(
        harness.state().window.questions(&Settings::default()),
        [Question::DiskUse(Cycle::Month { day: 1 })]
    );
    harness.run();
    let words = words(&harness);
    assert!(
        words.contains("Read 9.0 GB, Written 2.0 GB, Total 11.0 GB"),
        "{words}"
    );
    assert!(words.contains("Recorded for 3 h 12 min"), "{words}");
    assert!(harness.query_by_label("Start tracking").is_none());
    click(&mut harness, "Stop tracking");
    assert!(matches!(
        harness.state().actions.as_slice(),
        [Action::Change(settings)] if !settings.usage.record_disk_use
    ));
}

#[test]
fn disk_history_is_requested_only_while_expanded() {
    let mut harness = open(Page::Dashboard(Tab::Disks));
    harness.set_size(egui::vec2(SIZE[0], 1600.0));
    harness.run();
    assert!(!words(&harness).contains("EXAMPLE-SERIAL"));
    click(&mut harness, "Show health history");
    harness.run();
    assert_eq!(
        harness.state().window.questions(&Settings::default()),
        [Question::DiskHistory]
    );
    assert!(words(&harness).contains("94% life left"));
    click(&mut harness, "Hide health history");
    assert!(
        harness
            .state()
            .window
            .questions(&Settings::default())
            .is_empty()
    );
}
