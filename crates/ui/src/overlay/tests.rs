//! Draws whole surfaces without a window and uses them through what assistive technology sees.

use std::sync::Arc;
use std::time::Duration;

use egui::accesskit::Node;
use egui::epaint::ClippedShape;
use egui::{
    Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportCommand, ViewportId, pos2,
    vec2,
};
use slothbar_core::activity::ActivityLog;
use slothbar_core::apps::{AppCatalog, AppDetails, AppIcon};
use slothbar_core::layout::Metric;
use slothbar_core::overlay::{AppColumn, HistoryRange, OverlayKind, OverlaySettings};
use slothbar_core::sample::ProcessKey;
use slothbar_core::settings::{Settings, SpeedTestServer};
use slothbar_core::speed::{
    SpeedTestPhase, SpeedTestProgress, SpeedTestResult, SpeedTestStatus, SpeedTestTrigger,
};
use slothbar_core::{
    Demand, ObservationSink, Payload, Reading, Snapshot, Timestamp, Topic, Update,
};
use slothbar_theme::{Density, Mode};

use super::{Action, AppSpeeds, DataUsage, Inputs, Overlays, Series};

#[path = "../../examples/sample/mod.rs"]
mod sample;

mod disk;
mod ending;
mod layout;

const METRICS: [Metric; 5] = [
    Metric::Download,
    Metric::Cpu,
    Metric::Memory,
    Metric::Gpu,
    Metric::Disk,
];
const CHROME: u32 = 8_832;

fn chrome() -> ProcessKey {
    sample::key(CHROME, 221)
}

/// A screen that shows the overlays and remembers what is on it.
struct Screen {
    ctx: egui::Context,
    demand: Demand,
    overlays: Overlays,
    settings: Settings,
    activity: Option<ActivityLog>,
    catalog: Option<Box<dyn AppCatalog>>,
    speed_test: SpeedTestStatus,
    app_speeds: AppSpeeds,
    snapshot: Snapshot,
    now: Timestamp,
    actions: Vec<Action>,
    nodes: Vec<Node>,
    /// The label of what has the keyboard focus.
    focus: Option<String>,
    mode: Mode,
    usage: DataUsage,
    /// Physical pixels per point.
    scale: f32,
    /// Which earlier moment to select after opening a surface.
    look_back: Option<Duration>,
    /// Whether to ask about a program after opening a surface.
    asking: bool,
    /// What the last frame painted.
    shapes: Vec<ClippedShape>,
    /// Whether a drag began to move the window.
    moved: bool,
}

impl Screen {
    fn new() -> Self {
        let ctx = egui::Context::default();
        slothbar_theme::install_fonts(&ctx);
        slothbar_theme::apply(&ctx, Mode::Light, Density::Compact, true);
        ctx.enable_accesskit();
        let demand = Demand::default();
        let now = sample::at(Duration::ZERO);
        Self {
            ctx,
            overlays: Overlays::new(demand.clone(), OverlaySettings::default()),
            demand,
            settings: Settings::default(),
            activity: None,
            catalog: None,
            speed_test: SpeedTestStatus::default(),
            app_speeds: AppSpeeds::default(),
            snapshot: sample::snapshot(now),
            now,
            actions: Vec::new(),
            nodes: Vec::new(),
            focus: None,
            mode: Mode::Light,
            usage: DataUsage::default(),
            scale: 1.0,
            look_back: None,
            asking: false,
            shapes: Vec::new(),
            moved: false,
        }
    }

    fn open(metric: Metric) -> Self {
        let mut screen = Self::new();
        screen.click_metric(metric);
        screen
    }

    fn inspecting(process: ProcessKey) -> Self {
        let mut screen = Self::new();
        screen.overlays.inspect(process);
        screen.frame(Vec::new());
        screen.frame(Vec::new());
        screen
    }

    fn click_metric(&mut self, metric: Metric) {
        assert!(self.overlays.activate(metric, None, self.now));
        // The second frame has settled positions.
        self.frame(Vec::new());
        self.frame(Vec::new());
    }

    fn frame(&mut self, events: Vec<Event>) {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0))),
            time: Some(self.now.monotonic.as_secs_f64()),
            events,
            ..RawInput::default()
        };
        if let Some(viewport) = input.viewports.get_mut(&ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(self.scale);
        }
        self.now.monotonic += Duration::from_millis(16);
        let history = |series: &Series| {
            (-600..0)
                .map(|second| {
                    let mut at = sample::at(Duration::ZERO);
                    at.monotonic -= Duration::from_secs(-second as u64);
                    let middle = match series {
                        Series::Metric(Metric::Download | Metric::Upload) => 1_000_000.0,
                        Series::Metric(Metric::Disk) => 20_000_000.0,
                        _ => 30.0,
                    };
                    (at, sample::wave(second as f64, middle, middle / 5.0, 0.0))
                })
                .collect()
        };
        let inputs = Inputs {
            snapshot: &self.snapshot,
            now: self.now,
            settings: &self.settings,
            mode: self.mode,
            density: Density::Compact,
            history: &history,
            activity: self.activity.as_ref(),
            catalog: self.catalog.as_deref(),
            usage: &self.usage,
            speed_test: &self.speed_test,
            app_speeds: self.app_speeds,
            may_end: &|_, name| name != "explorer.exe",
        };
        let (overlays, actions) = (&mut self.overlays, &mut self.actions);
        let mut output = self.ctx.run_ui(input, |ui| {
            actions.extend(overlays.show(ui.ctx(), &inputs));
        });
        self.moved |= output
            .viewport_output
            .values()
            .any(|viewport| viewport.commands.contains(&ViewportCommand::StartDrag));
        // Nothing here has a texture to update.
        output.textures_delta.clear();
        self.shapes = output.shapes;
        if let Some(update) = output.platform_output.accesskit_update {
            let focus = update.nodes.iter().find(|(id, _)| *id == update.focus);
            self.focus = focus.and_then(|(_, node)| node.label().map(str::to_owned));
            self.nodes = update.nodes.into_iter().map(|(_, node)| node).collect();
        }
    }

    /// Takes a new sample `seconds` later, changed by `change`.
    fn advance(&mut self, seconds: u64, change: impl FnOnce(&mut Snapshot)) {
        self.now.monotonic += Duration::from_secs(seconds);
        self.now.unix_millis += seconds.cast_signed() * 1000;
        self.snapshot = sample::snapshot(self.now);
        change(&mut self.snapshot);
        self.frame(Vec::new());
    }

    fn labels(&self) -> Vec<String> {
        let text = |node: &Node| node.label().or(node.value()).map(str::to_owned);
        self.nodes.iter().filter_map(text).collect()
    }

    fn shows(&self, part: &str) -> bool {
        self.labels().iter().any(|label| label.contains(part))
    }

    #[track_caller]
    fn place(&self, part: &str) -> Rect {
        let named = |found: &dyn Fn(&str) -> bool| {
            let node = self
                .nodes
                .iter()
                .find(|node| node.label().is_some_and(found) && node.bounds().is_some());
            node.and_then(Node::bounds)
        };
        let bounds = named(&|label| label == part).or_else(|| named(&|label| label.contains(part)));
        let Some(bounds) = bounds else {
            panic!("\"{part}\" is not among {:#?}", self.labels());
        };
        Rect::from_min_max(
            pos2(bounds.x0 as f32, bounds.y0 as f32),
            pos2(bounds.x1 as f32, bounds.y1 as f32),
        )
    }

    #[track_caller]
    fn click(&mut self, part: &str) {
        self.click_at(self.place(part).center());
    }

    fn click_at(&mut self, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![Event::PointerGone]);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
    }

    /// Records the sample computer from `seconds` ago until now, as the engine would.
    fn record_past(&mut self, seconds: u64, change: impl Fn(u64, &mut Snapshot)) {
        let log = ActivityLog::default();
        let mut recorder = log.recorder();
        for ago in (0..=seconds).rev().step_by(2) {
            let mut at = sample::at(Duration::ZERO);
            at.monotonic -= Duration::from_secs(ago);
            let mut snapshot = sample::snapshot(at);
            change(ago, &mut snapshot);
            let table = snapshot.processes.reading.value().cloned();
            let update = Update {
                topic: Topic::Processes,
                at,
                took: Duration::ZERO,
                result: Ok(Payload::Processes(table.unwrap_or_default())),
            };
            assert!(recorder.observe(&update).is_ok());
        }
        self.activity = Some(log);
        self.settings.application_history = true;
    }
}

/// Removes every process that `gone` matches from the snapshot.
fn remove(snapshot: &mut Snapshot, gone: impl Fn(&str) -> bool) {
    let slot = &mut snapshot.slots.processes;
    if let Some((at, table)) = slot.last_good.take() {
        let mut table = (*table).clone();
        table.processes.retain(|process| !gone(&process.name));
        let table = Arc::new(table);
        slot.reading = Reading::Available(Arc::clone(&table));
        slot.last_good = Some((at, table));
    }
}

#[test]
fn every_overlay_opens_with_a_reading_and_an_application_list() {
    for (metric, title, reading) in [
        (Metric::Download, "Network", "Download 38.4 Mbps"),
        (Metric::Cpu, "CPU, Example 16-thread CPU", "CPU 24 %"),
        (Metric::Memory, "RAM, 16 GiB installed", "RAM 59 %"),
        (Metric::Gpu, "GPU, Example Graphics 4060", "GPU 21 %"),
        (Metric::Disk, "Disk, Example SSD 1 TB", "Read 12.4 MB/s"),
    ] {
        let screen = Screen::open(metric);
        for part in [
            title,
            reading,
            "Applications, ",
            "Search",
            "Updated ",
            "Pin",
            "Close",
        ] {
            assert!(
                screen.shows(part),
                "{metric:?} does not show \"{part}\": {:#?}",
                screen.labels()
            );
        }
    }
}

#[test]
fn opening_and_closing_over_and_over_leaves_no_demand_behind() {
    let mut screen = Screen::new();
    for round in 0..40 {
        let metric = METRICS[round % METRICS.len()];
        screen.click_metric(metric);
        assert!(screen.demand.consumers(Topic::Processes) > 0);
        if round % 3 == 0 {
            screen.overlays.inspect(chrome());
            screen.frame(Vec::new());
        }
        screen.overlays.close_all();
        screen.frame(Vec::new());
        for topic in Topic::ALL.iter().copied() {
            assert_eq!(screen.demand.consumers(topic), 0, "{topic:?} after {round}");
        }
    }
    assert!(screen.overlays.apps.all.is_empty());
}

#[test]
fn opening_and_closing_over_and_over_does_not_fill_the_memory_of_egui() {
    let mut screen = Screen::new();
    let open_everything = |screen: &mut Screen| {
        for metric in METRICS {
            screen.click_metric(metric);
            screen.overlays.pin_all();
        }
        // Two inspectors at once.
        for _ in 0..2 {
            screen.overlays.inspect(chrome());
            screen.overlays.pin_all();
            screen.frame(Vec::new());
        }
        let ids = screen.overlays.windows.iter().map(|window| window.id);
        assert_eq!(ids.collect::<std::collections::HashSet<_>>().len(), 7);
        screen.overlays.close_all();
        screen.frame(Vec::new());
        screen.ctx.data(|data| data.len())
    };
    open_everything(&mut screen);
    let after_two = open_everything(&mut screen);
    let after_many = (0..20).map(|_| open_everything(&mut screen)).last();
    assert_eq!(after_many, Some(after_two));
}

#[test]
fn an_overlay_opens_again_without_its_old_search_and_scroll_position() {
    let mut screen = Screen::open(Metric::Cpu);
    let first_row = "Code, CPU percent";
    assert!(screen.shows(first_row), "{:#?}", screen.labels());
    let list = screen.place(first_row).center();
    screen.frame(vec![Event::PointerMoved(list)]);
    screen.frame(vec![Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }]);
    for _ in 0..60 {
        screen.frame(Vec::new());
    }
    assert!(!screen.shows(first_row), "{:#?}", screen.labels());
    screen.overlays.close_all();
    screen.frame(Vec::new());
    screen.click_metric(Metric::Cpu);
    assert!(screen.shows(first_row), "{:#?}", screen.labels());

    screen.click("Search applications");
    screen.frame(vec![Event::Text("chro".to_owned())]);
    // Undo keeps a text once it has stayed the same for a while.
    screen.now.monotonic += Duration::from_secs(5);
    screen.frame(Vec::new());
    screen.overlays.close_all();
    screen.frame(Vec::new());

    screen.click_metric(Metric::Cpu);
    screen.click("Search applications");
    screen.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(screen.overlays.windows[0].table.search, "");
}

#[test]
fn a_new_overlay_replaces_the_unpinned_one_and_keeps_pinned_ones() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.click_metric(Metric::Memory);
    assert_eq!(screen.overlays.open_metric(), Some(Metric::Memory));
    assert_eq!(screen.overlays.windows.len(), 1);

    screen.press(Key::P, Modifiers::COMMAND);
    assert!(screen.overlays.windows[0].pinned);
    screen.click_metric(Metric::Gpu);
    assert_eq!(screen.overlays.windows.len(), 2);
    // Clicking the metric of a pinned overlay brings it forward and does not close it.
    screen.click_metric(Metric::Memory);
    assert_eq!(screen.overlays.windows.len(), 2);
}

#[test]
fn losing_the_focus_closes_only_what_is_not_pinned() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.overlays.pin_all();
    screen.click_metric(Metric::Gpu);
    for window in &mut screen.overlays.windows {
        window.was_focused = true;
    }
    // The inspector, or any other surface of SlothBar, has the focus.
    screen.overlays.windows[0].focused = true;
    screen.overlays.dismiss_unfocused(screen.now, false);
    assert!(screen.overlays.windows.iter().all(|window| !window.closing));

    screen.overlays.windows[0].focused = false;
    // Desktops move the focus around while a window opens.
    screen.overlays.dismiss_unfocused(screen.now, false);
    assert!(screen.overlays.windows.iter().all(|window| !window.closing));
    screen.now.monotonic += Duration::from_secs(1);
    screen.overlays.dismiss_unfocused(screen.now, false);
    screen.frame(Vec::new());
    assert_eq!(screen.overlays.open_metric(), Some(Metric::Cpu));

    // The click that took the focus was on the same metric, so the overlay stays closed.
    assert!(screen.overlays.activate(Metric::Gpu, None, screen.now));
    assert_eq!(screen.overlays.windows.len(), 1);
    // A later click opens it again.
    screen.now.monotonic += Duration::from_secs(1);
    screen.click_metric(Metric::Gpu);
    assert_eq!(screen.overlays.windows.len(), 2);
}

#[test]
fn an_overlay_without_the_focus_asks_again_and_then_stays() {
    let mut screen = Screen::open(Metric::Gpu);
    screen.overlays.windows[0].focus_requested = false;
    screen.overlays.dismiss_unfocused(screen.now, false);
    assert!(screen.overlays.windows[0].focus_requested);

    // It never had the focus, so nothing shows that the user has turned to something else.
    screen.now.monotonic += Duration::from_secs(1);
    screen.overlays.windows[0].focus_requested = false;
    screen.overlays.dismiss_unfocused(screen.now, false);
    let window = &screen.overlays.windows[0];
    assert!(!window.focus_requested && !window.closing);
}

#[test]
fn the_inspector_opens_beside_its_overlay_and_on_the_screen() {
    let screen = |left, right| Some(egui::Rangef::new(left, right));
    let at = |left, monitor| super::beside(egui::Rangef::new(left, left + 420.0), 555.0, monitor);
    assert_eq!(at(1400.0, screen(0.0, 1920.0)), 1400.0 - 8.0 - 555.0);
    assert_eq!(at(100.0, screen(0.0, 1920.0)), 528.0);
    // A second display to the right of the first.
    assert_eq!(at(2000.0, screen(1920.0, 3840.0)), 2428.0);
    // No room on either side.
    assert_eq!(at(300.0, screen(0.0, 1000.0)), 0.0);
    assert_eq!(at(200.0, screen(0.0, 1000.0)), 445.0);
}

#[test]
fn download_and_upload_share_an_overlay_and_choose_its_order() {
    let mut screen = Screen::open(Metric::Download);
    assert_eq!(screen.overlays.windows[0].table.sort, AppColumn::Download);
    screen.click_metric(Metric::Upload);
    assert_eq!(screen.overlays.open_metric(), Some(Metric::Upload));
    screen.click_metric(Metric::Upload);
    assert!(!screen.overlays.is_open());
}

#[test]
fn escape_goes_back_one_step_at_a_time() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.overlays.windows[0].table.search = "code".to_owned();
    screen.click("History");
    assert!(screen.overlays.windows[0].cursor.is_some());

    screen.press(Key::Escape, Modifiers::NONE);
    assert!(screen.overlays.windows[0].table.search.is_empty());
    assert!(screen.overlays.windows[0].cursor.is_some());
    screen.press(Key::Escape, Modifiers::NONE);
    assert!(screen.overlays.windows[0].cursor.is_none());
    assert!(!screen.actions.contains(&Action::ReturnFocus));
    screen.press(Key::Escape, Modifiers::NONE);
    assert!(!screen.overlays.is_open());
    assert!(screen.actions.contains(&Action::ReturnFocus));
}

#[test]
fn escape_closes_an_open_menu_and_keeps_its_overlay() {
    let mut screen = Screen::open(Metric::Download);
    screen.click("More actions");
    assert!(screen.shows("Usage history"), "{:#?}", screen.labels());
    screen.press(Key::Escape, Modifiers::NONE);
    assert!(!screen.shows("Usage history"));
    assert_eq!(screen.overlays.open_metric(), Some(Metric::Download));
}

#[test]
fn only_a_drag_from_the_title_itself_moves_the_window() {
    let drag = |from: &dyn Fn(&Screen) -> Pos2| {
        let mut screen = Screen::open(Metric::Cpu);
        let pos = from(&screen);
        screen.frame(vec![Event::PointerMoved(pos)]);
        screen.frame(vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }]);
        let pressed = screen.moved;
        for step in 1..=4 {
            screen.frame(vec![Event::PointerMoved(
                pos + vec2(0.0, 5.0 * step as f32),
            )]);
        }
        (pressed, screen.moved)
    };
    let pin = |screen: &Screen| screen.place("Pin").center();
    assert_eq!(drag(&pin), (false, false));
    assert_eq!(
        drag(&|screen| pin(screen) - vec2(120.0, 0.0)),
        (false, true)
    );
}

#[test]
fn fast_typing_right_after_opening_loses_nothing() {
    let mut screen = Screen::open(Metric::Cpu);
    for letter in ["x", "v", "f", "b"] {
        screen.frame(vec![Event::Text(letter.to_owned())]);
    }
    screen.frame(Vec::new());
    assert_eq!(screen.overlays.windows[0].table.search, "xvfb");
}

#[test]
fn escape_in_the_inspector_goes_back_to_the_overlay_it_came_from() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.overlays.inspect(chrome());
    screen.frame(Vec::new());
    // Here both share one keyboard. On a desktop only the inspector receives the key.
    let mut windows = screen.overlays.windows.iter_mut();
    let inspector = windows
        .find(|window| window.kind == OverlayKind::Inspector)
        .expect("the inspector is open");
    inspector.dismiss(&mut screen.actions);
    screen.frame(Vec::new());

    assert_eq!(screen.overlays.windows.len(), 1);
    assert_eq!(screen.overlays.open_metric(), Some(Metric::Cpu));
    // An overlay without the focus closes, so giving it to the taskbar closes both.
    assert!(!screen.actions.contains(&Action::ReturnFocus));
}

#[test]
fn the_arrow_keys_reach_the_applications_right_after_opening() {
    for metric in METRICS {
        let mut screen = Screen::open(metric);
        screen.press(Key::ArrowDown, Modifiers::NONE);
        screen.press(Key::ArrowDown, Modifiers::NONE);
        let selected = screen.shows("row 1 of") || screen.shows("row 2 of");
        assert!(selected, "{metric:?}: {:#?}", screen.labels());
    }
}

#[test]
fn the_close_button_and_choices_work_and_are_remembered() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.click("15 min");
    screen.click("Memory");
    screen.click("Close");
    assert!(!screen.overlays.is_open());
    let saved = screen.actions.iter().find_map(|action| match action {
        Action::SavePreferences(preferences) => Some(preferences.view(OverlayKind::Cpu)),
        _ => None,
    });
    assert!(
        saved.is_some_and(|view| view.range == HistoryRange::FifteenMinutes
            && view.sort == AppColumn::Memory
            && view.descending
            && view.size.is_none()),
        "{saved:?}"
    );
}

#[test]
fn searching_and_the_keyboard_reach_the_inspector() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.click("Search applications");
    screen.frame(vec![Event::Text("chro".to_owned())]);
    screen.frame(Vec::new());
    assert!(
        screen.shows("Applications, 1 rows"),
        "{:#?}",
        screen.labels()
    );
    screen.press(Key::ArrowDown, Modifiers::NONE);
    screen.press(Key::ArrowDown, Modifiers::NONE);
    assert!(screen.shows("row 1 of 1: chrome"), "{:#?}", screen.labels());
    screen.press(Key::Enter, Modifiers::NONE);
    screen.frame(Vec::new());
    assert!(screen.shows("chrome, 5 child processes, up 3 h 41 min"));
}

/// Knows the browser by its product name, and nothing else.
struct Catalog;

impl AppCatalog for Catalog {
    fn details(&self, process: ProcessKey) -> Option<Arc<AppDetails>> {
        (process == chrome()).then(|| {
            Arc::new(AppDetails {
                display_name: Reading::Available("Example Browser".into()),
                icon: Reading::Available(Arc::new(AppIcon {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                })),
            })
        })
    }
}

#[test]
fn product_names_are_shown_and_found() {
    let mut screen = Screen::new();
    screen.catalog = Some(Box::new(Catalog));
    screen.click_metric(Metric::Cpu);
    assert!(screen.shows("Example Browser, CPU percent"));
    // A program without details keeps the name of its file.
    assert!(screen.shows("Code, CPU percent"));

    // Closing forgets names, so the search itself has to ask for them.
    screen.overlays.close_all();
    screen.frame(Vec::new());
    assert!(screen.overlays.activate(Metric::Cpu, None, screen.now));
    screen.overlays.windows[0].table.search = "example br".to_owned();
    screen.frame(Vec::new());
    screen.frame(Vec::new());
    assert!(
        screen.shows("Applications, 1 rows"),
        "{:#?}",
        screen.labels()
    );
}

#[test]
fn the_same_application_opens_from_every_overlay() {
    for metric in METRICS {
        let mut screen = Screen::open(metric);
        // At its name, away from the button that closes it.
        let row = screen.place("chrome, ");
        screen.click_at(row.left_center() + vec2(60.0, 0.0));
        screen.frame(Vec::new());
        assert!(
            screen.shows("chrome, 5 child processes, up 3 h 41 min"),
            "{metric:?}: {:#?}",
            screen.labels()
        );
        for lane in [
            "CPU 7",
            "GPU 5",
            "Memory 2",
            "VRAM ",
            "Disk read ",
            "Upload 1",
        ] {
            assert!(screen.shows(lane), "{lane}: {:#?}", screen.labels());
        }
    }
}

#[test]
fn processor_use_that_no_application_explains_is_mentioned() {
    fn set_total(snapshot: &mut Snapshot, more_than_listed: f32) {
        let table = snapshot.processes.reading.value().cloned();
        let listed: f32 = table
            .iter()
            .flat_map(|table| &table.processes)
            .filter_map(|process| process.cpu.value())
            .sum();
        let slot = &mut snapshot.slots.cpu;
        if let Some((at, cpu)) = slot.last_good.take() {
            let mut cpu = (*cpu).clone();
            cpu.utilization = Reading::Available(listed + more_than_listed);
            let cpu = Arc::new(cpu);
            slot.reading = Reading::Available(Arc::clone(&cpu));
            slot.last_good = Some((at, cpu));
        }
    }
    let mut screen = Screen::open(Metric::Cpu);
    screen.advance(1, |snapshot| set_total(snapshot, 27.0));
    assert!(screen.shows("27% is not listed"), "{:#?}", screen.labels());
    // The two are not measured at the same instant.
    screen.advance(1, |snapshot| set_total(snapshot, 3.0));
    assert!(!screen.shows("not listed"));
    assert!(screen.shows("share of all 16 threads"));
}

#[test]
fn facts_of_now_are_not_shown_beside_an_earlier_reading() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.record_past(300, |_, _| {});
    screen.frame(Vec::new());
    assert!(screen.shows("Clock: "), "{:#?}", screen.labels());
    screen
        .overlays
        .select(screen.now.monotonic - Duration::from_secs(125));
    screen.frame(Vec::new());
    assert!(!screen.shows("Clock: "), "{:#?}", screen.labels());
}

#[test]
fn a_narrow_network_overlay_leaves_out_related_facts_together() {
    let mut screen = Screen::new();
    let place = Rect::from_min_size(Pos2::ZERO, vec2(340.0, 560.0));
    screen
        .overlays
        .activate(Metric::Download, Some(place.into()), screen.now);
    screen.frame(Vec::new());
    screen.frame(Vec::new());
    for (one, other) in [("Today ↓", "Today ↑"), ("Ping", "Loss")] {
        assert_eq!(screen.shows(one), screen.shows(other), "{one}");
    }
    assert!(screen.shows("Ping"));
    assert!(screen.shows("Local IP 192.0.2.14"));
}

#[test]
fn a_program_that_has_ended_keeps_its_last_memory_reading() {
    let mut screen = Screen::inspecting(chrome());
    screen.advance(2, |_| {});
    // Linux still lists it, without memory, until its parent has noticed.
    screen.advance(2, |snapshot| {
        let slot = &mut snapshot.slots.processes;
        let Some((at, table)) = slot.last_good.take() else {
            return;
        };
        let mut table = (*table).clone();
        for process in &mut table.processes {
            process.memory = 0;
            process.private_memory = Reading::unsupported();
        }
        let table = Arc::new(table);
        slot.reading = Reading::Available(Arc::clone(&table));
        slot.last_good = Some((at, table));
    });
    assert!(screen.shows("Memory Closed"), "{:#?}", screen.labels());
}

#[test]
fn a_selected_row_stays_with_its_application() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.press(Key::ArrowDown, Modifiers::NONE);
    let window = &mut screen.overlays.windows[0];
    window.table.selected = Some(super::table::RowId {
        app: chrome(),
        member: None,
    });
    for _ in 0..5 {
        // The editor closes, so every row below it moves.
        screen.advance(2, |snapshot| remove(snapshot, |name| name == "Code.exe"));
        let selected = screen.overlays.windows[0].table.selected;
        assert_eq!(selected.map(|row| row.app), Some(chrome()));
    }
    assert!(screen.shows("of 11: chrome"), "{:#?}", screen.labels());
}

#[test]
fn a_past_moment_is_never_explained_with_current_applications() {
    for log in [None, Some(ActivityLog::default())] {
        let mut screen = Screen::open(Metric::Cpu);
        screen.activity = log;
        screen.click("History");
        assert!(screen.shows("No application history for this time"));
        assert!(!screen.shows("chrome"), "{:#?}", screen.labels());
        screen.click("History settings");
        assert!(screen.actions.contains(&Action::OpenHistorySettings));
        screen.click("Back to now");
        assert!(screen.shows("chrome"));
    }
}

#[test]
fn a_past_moment_lists_applications_that_have_closed_since() {
    let mut screen = Screen::new();
    // The browser closed 30 seconds ago.
    screen.record_past(300, |ago, snapshot| {
        if ago < 30 {
            remove(snapshot, |name| name == "chrome.exe");
        }
    });
    let gone = |snapshot: &mut Snapshot| remove(snapshot, |name| name == "chrome.exe");
    gone(&mut screen.snapshot);
    screen.click_metric(Metric::Cpu);
    assert!(!screen.shows("chrome"));

    screen
        .overlays
        .select(screen.now.monotonic - Duration::from_secs(125));
    screen.frame(Vec::new());
    screen.frame(Vec::new());
    assert!(screen.shows("chrome, "), "{:#?}", screen.labels());

    screen.click("chrome, ");
    screen.frame(Vec::new());
    assert!(screen.shows("Closed 3"), "{:#?}", screen.labels());
    assert!(screen.shows("Ran for 3 h"), "{:#?}", screen.labels());
}

#[test]
fn a_restarted_application_is_offered_and_never_swapped_in() {
    let mut screen = Screen::inspecting(chrome());
    screen.advance(2, |_| {});
    let restarted = ProcessKey {
        pid: 20_000,
        start: chrome().start + 13_262,
    };
    for _ in 0..2 {
        screen.advance(2, |snapshot| {
            remove(snapshot, |name| name == "chrome.exe");
            let slot = &mut snapshot.slots.processes;
            let Some((at, table)) = slot.last_good.take() else {
                return;
            };
            let mut table = (*table).clone();
            let mut process = table.processes[0].clone();
            (process.key, process.name) = (restarted, "chrome.exe".into());
            table.processes.push(process);
            let table = Arc::new(table);
            slot.reading = Reading::Available(Arc::clone(&table));
            slot.last_good = Some((at, table));
        });
    }
    assert!(screen.shows("Closed "), "{:#?}", screen.labels());
    assert!(screen.shows("Its processes have closed"));
    screen.click("Show the running one");
    screen.frame(Vec::new());
    assert!(screen.shows("chrome, 1 process"), "{:#?}", screen.labels());
    assert!(!screen.shows("Closed "));
}

#[test]
fn the_inspector_moves_every_graph_with_one_cursor() {
    let mut screen = Screen::new();
    screen.record_past(300, |_, _| {});
    screen.overlays.inspect(chrome());
    screen.frame(Vec::new());
    screen.frame(Vec::new());
    screen
        .overlays
        .select(screen.now.monotonic - Duration::from_secs(125));
    screen.frame(Vec::new());
    let before = screen.overlays.windows[0].cursor;
    // Values of the spike, and of memory, which was recorded without shared pages.
    assert!(
        screen.shows("Time, 2 min 5 s ago"),
        "{:#?}",
        screen.labels()
    );
    assert!(!screen.shows("CPU Not measured"));
    assert!(!screen.shows("Memory Not measured"));

    let area = screen.place("Time, ");
    screen.click_at(area.center());
    let clicked = screen.overlays.windows[0].cursor;
    assert_ne!(clicked, before);
    screen.press(Key::ArrowLeft, Modifiers::NONE);
    let moved = screen.overlays.windows[0].cursor;
    assert_eq!(
        clicked.zip(moved).map(|(from, to)| (from - to).as_secs()),
        Some(1)
    );
}

#[test]
fn missing_permissions_are_explained_and_hide_no_other_value() {
    let mut screen = Screen::new();
    screen.snapshot = sample::limited(screen.now);
    screen.click_metric(Metric::Download);
    assert!(screen.shows("Download 38.4 Mbps"));
    assert!(screen.shows("Use per application needs a permission"));
    assert!(
        screen.shows("administrators only"),
        "{:#?}",
        screen.labels()
    );

    let mut screen = Screen::new();
    screen.snapshot = sample::limited(screen.now);
    screen.click_metric(Metric::Gpu);
    assert!(
        screen.shows("does not report how busy it is"),
        "{:#?}",
        screen.labels()
    );
    assert!(!screen.shows("GPU 0"));
}

#[test]
fn the_speeds_of_applications_are_explained_before_the_system_asks() {
    let mut screen = Screen::open(Metric::Download);
    screen.advance(1, |snapshot| {
        *snapshot =
            sample::without_app_speeds(snapshot.slots.processes.attempted_at.expect("was sampled"));
    });
    assert!(screen.shows("Use per application needs a permission"));
    assert!(!screen.shows("Show speeds"), "not every system offers it");

    screen.app_speeds = AppSpeeds::Offered;
    screen.frame(Vec::new());
    assert!(screen.shows("Windows asks for administrator rights"));
    assert!(!screen.actions.contains(&Action::ShowAppSpeeds));
    screen.click("Show speeds");
    assert_eq!(
        screen
            .actions
            .iter()
            .filter(|action| **action == Action::ShowAppSpeeds)
            .count(),
        1
    );
    screen.app_speeds = AppSpeeds::Asking;
    screen.frame(Vec::new());
    assert!(screen.shows("Waiting for your answer to the Windows prompt"));
    assert!(!screen.shows("Show speeds"));

    screen.app_speeds = AppSpeeds::Measured;
    screen.advance(1, |_| {});
    assert!(!screen.shows("permission") && !screen.shows("Waiting"));
    screen.click("More actions");
    screen.frame(Vec::new());
    screen.click("Stop measuring applications");
    assert!(screen.actions.contains(&Action::HideAppSpeeds));
}

#[test]
fn speeds_that_stopped_say_why_and_can_be_asked_for_again() {
    let mut screen = Screen::open(Metric::Download);
    screen.app_speeds = AppSpeeds::Stopped;
    screen.advance(1, |snapshot| {
        *snapshot =
            sample::without_app_speeds(snapshot.slots.processes.attempted_at.expect("was sampled"));
        let slot = &mut snapshot.slots.process_network;
        if let Reading::Available(table) = &mut slot.reading {
            let reason = slothbar_core::Unavailable::new(slothbar_core::UnavailableKind::Error)
                .with_detail("The helper ended")
                .with_recovery("Choose to show speeds again");
            for entry in &mut Arc::make_mut(table).entries {
                entry.rate = reason.clone().into();
            }
        }
    });
    assert!(screen.shows("Use per application stopped"));
    assert!(screen.shows("The helper ended. Choose to show speeds again."));
    screen.click("Show speeds");
    assert!(screen.actions.contains(&Action::ShowAppSpeeds));
}

#[test]
fn speeds_can_be_asked_for_while_nothing_has_a_connection() {
    let mut screen = Screen::open(Metric::Download);
    screen.app_speeds = AppSpeeds::Offered;
    screen.advance(1, |snapshot| {
        *snapshot =
            sample::without_app_speeds(snapshot.slots.processes.attempted_at.expect("was sampled"));
        let slot = &mut snapshot.slots.process_network;
        if let Reading::Available(table) = &mut slot.reading {
            Arc::make_mut(table).entries.clear();
        }
    });
    assert!(screen.shows("Use per application is off"));
    assert!(screen.shows("Show speeds"));
}

#[test]
fn a_closed_menu_gives_the_keyboard_focus_back_to_its_button() {
    let mut screen = Screen::open(Metric::Download);
    screen.app_speeds = AppSpeeds::Offered;
    screen.advance(1, |snapshot| {
        *snapshot =
            sample::without_app_speeds(snapshot.slots.processes.attempted_at.expect("was sampled"));
    });
    for button in ["More actions"] {
        for _ in 0..40 {
            if screen.focus.as_deref() == Some(button) {
                break;
            }
            screen.press(Key::Tab, Modifiers::NONE);
        }
        assert_eq!(screen.focus.as_deref(), Some(button));
        screen.press(Key::Enter, Modifiers::NONE);
        screen.press(Key::Tab, Modifiers::NONE);
        assert_ne!(screen.focus.as_deref(), Some(button), "is in the menu");
        screen.press(Key::Escape, Modifiers::NONE);
        screen.frame(Vec::new());
        assert_eq!(screen.focus.as_deref(), Some(button));
        assert!(screen.overlays.is_open());
    }

    // A menu that was opened with the pointer leaves no focus behind.
    let mut screen = Screen::open(Metric::Download);
    screen.click("More actions");
    screen.press(Key::Escape, Modifiers::NONE);
    screen.frame(Vec::new());
    assert_ne!(screen.focus.as_deref(), Some("More actions"));
}

#[test]
fn a_question_of_the_system_does_not_close_the_overlay() {
    let mut screen = Screen::open(Metric::Download);
    screen.overlays.windows[0].was_focused = true;
    screen.overlays.windows[0].shown_since = Some(screen.now);
    // The user reads the prompt for a while.
    for _ in 0..3 {
        screen.now.monotonic += Duration::from_secs(20);
        screen.overlays.dismiss_unfocused(screen.now, true);
    }
    assert!(!screen.overlays.windows[0].closing);

    screen.now.monotonic += Duration::from_secs(1);
    screen.overlays.windows[0].focus_requested = false;
    screen.overlays.dismiss_unfocused(screen.now, false);
    let window = &screen.overlays.windows[0];
    assert!(window.focus_requested && !window.closing);

    // Afterwards a click somewhere else closes it again.
    screen.now.monotonic += Duration::from_secs(1);
    screen.overlays.dismiss_unfocused(screen.now, false);
    assert!(screen.overlays.windows[0].closing);
}

#[test]
fn speeds_are_wanted_only_while_something_shows_them() {
    let mut screen = Screen::open(Metric::Cpu);
    assert!(!screen.overlays.shows_applications_network());
    screen.click_metric(Metric::Download);
    assert!(screen.overlays.shows_applications_network());
    screen.overlays.close_all();
    assert!(!screen.overlays.shows_applications_network());
}

#[test]
fn privacy_mode_hides_addresses() {
    let mut screen = Screen::open(Metric::Download);
    assert!(screen.shows("192.0.2.14"));
    screen.click("Hide addresses");
    assert!(screen.actions.contains(&Action::SetPrivacyMode(true)));
    screen.settings.privacy_mode = true;
    screen.frame(Vec::new());
    assert!(!screen.shows("192.0.2"), "{:#?}", screen.labels());
}

#[test]
fn the_public_address_is_shown_only_if_it_is_looked_up() {
    let mut screen = Screen::open(Metric::Download);
    assert!(!screen.shows("Public IP"));

    screen.settings.public_address.enabled = true;
    screen.frame(Vec::new());
    assert!(
        screen.shows("Public IP 203.0.113.7"),
        "{:#?}",
        screen.labels()
    );

    screen.settings.privacy_mode = true;
    screen.frame(Vec::new());
    assert!(screen.shows("Public IP Hidden"));
    assert!(!screen.shows("203.0.113"), "{:#?}", screen.labels());
}

#[test]
fn a_speed_test_runs_only_after_a_server_was_chosen_and_the_limit_was_shown() {
    let mut screen = Screen::open(Metric::Download);
    screen.settings.speed_test.server = Some(SpeedTestServer::MLab);
    screen.click("More actions");
    screen.frame(Vec::new());
    assert!(!screen.actions.contains(&Action::StartSpeedTest));
    screen.click("Speed test, uses up to 500 MB");
    assert!(screen.actions.contains(&Action::StartSpeedTest));

    screen.speed_test.running = Some(SpeedTestProgress {
        trigger: SpeedTestTrigger::Manual,
        phase: SpeedTestPhase::Upload,
        bits_per_second: Some(18_200_000.0),
        received: 0,
        transmitted: 0,
    });
    screen.frame(Vec::new());
    screen.frame(Vec::new());
    assert!(
        screen.shows("Speed test, Upload 18.2 Mbps"),
        "{:#?}",
        screen.labels()
    );
    screen.click("Stop");
    assert!(screen.actions.contains(&Action::StopSpeedTest));

    screen.speed_test = SpeedTestStatus {
        latest: Some(SpeedTestResult {
            finished_at: screen.now.unix_millis - 120_000,
            trigger: SpeedTestTrigger::Manual,
            server: "M-Lab".to_owned(),
            download: Reading::Available(93_400_000.0),
            upload: Reading::Available(18_200_000.0),
            latency_millis: Reading::Available(12.0),
            received: 0,
            transmitted: 0,
            limited: false,
        }),
        ..SpeedTestStatus::default()
    };
    screen.frame(Vec::new());
    assert!(
        screen.shows("Speed test, ↓ 93.4 Mbps  ↑ 18.2 Mbps  12 ms 2 min ago"),
        "{:#?}",
        screen.labels()
    );
    // An old result says little about the connection now.
    screen.advance(2 * 60 * 60, |_| {});
    assert!(!screen.shows("93.4 Mbps"));
}

#[test]
fn quick_actions_of_the_network_overlay_reach_the_application() {
    for (name, action) in [
        ("Usage history", Action::OpenUsageHistory),
        ("Choose adapter", Action::ChooseAdapter),
        ("Active connections", Action::OpenConnections),
        ("Data limit", Action::OpenQuota),
        ("Set up speed test", Action::SetUpSpeedTest),
    ] {
        let mut screen = Screen::open(Metric::Download);
        screen.click("More actions");
        screen.frame(Vec::new());
        screen.click(name);
        assert!(screen.actions.contains(&action), "{name}");
    }
}

#[test]
fn a_graphics_processor_can_be_chosen() {
    let mut screen = Screen::open(Metric::Gpu);
    screen.click("Choose graphics processor");
    screen.frame(Vec::new());
    screen.click("Example Integrated Graphics");
    screen.frame(Vec::new());
    assert!(screen.shows("GPU, Example Integrated Graphics"));
    assert!(screen.shows("GPU 2 %"));
}

#[test]
fn every_surface_draws_at_every_size() {
    let sizes = [
        vec2(340.0, 320.0),
        vec2(420.0, 440.0),
        vec2(480.0, 520.0),
        vec2(1000.0, 880.0),
    ];
    for size in sizes {
        for metric in METRICS {
            let mut screen = Screen::new();
            let place = Rect::from_min_size(Pos2::ZERO, size);
            screen
                .overlays
                .activate(metric, Some(place.into()), screen.now);
            screen.frame(Vec::new());
            screen.frame(Vec::new());
            assert!(screen.shows("Applications, "), "{metric:?} at {size:?}");
            let table = screen.place("Applications, ");
            assert!(table.height() >= 40.0, "{metric:?} at {size:?}: {table:?}");
        }
        let mut screen = Screen::new();
        screen.overlays.inspect(chrome());
        screen.overlays.windows[0].opening_size = size;
        screen.frame(Vec::new());
        screen.frame(Vec::new());
        assert!(screen.shows("Upload 1"), "{size:?}");
    }
}
