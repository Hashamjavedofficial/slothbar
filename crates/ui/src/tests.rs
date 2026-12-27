//! Tests that use the window as a user would, through what a screen reader sees.

use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use slothbar_core::layout::{Metric, Placement};
use slothbar_core::reading::{Unavailable, UnavailableKind};
use slothbar_core::sampling::SamplingMode;
use slothbar_core::settings::{InterfaceSelection, Settings, ThemeChoice};
use slothbar_core::units::RateUnit;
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

const PAGES: [Page; 13] = [
    Page::Onboarding,
    Page::Compact,
    Page::Dashboard(Tab::Timeline),
    Page::Dashboard(Tab::Network),
    Page::Dashboard(Tab::Hardware),
    Page::Dashboard(Tab::Applications),
    Page::Settings(Section::General),
    Page::Settings(Section::Layout),
    Page::Settings(Section::Measuring),
    Page::Settings(Section::Network),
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
    assert_eq!(custom.accesskit_node().toggled(), Some(Toggled::True));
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
    assert_eq!(harness.state().window.questions().len(), 2);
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
