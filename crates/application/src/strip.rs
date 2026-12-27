//! Connects the strip on the taskbar to the engine and the settings.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use slothbar_core::history::History;
use slothbar_core::layout::{Layout, Metric, Placement};
use slothbar_core::settings::Settings;
use slothbar_core::{Clock, Demand, DemandGuard, Engine, EngineView, Topic};
use slothbar_platform::ShellError;
use slothbar_platform::geometry::{Edge, Rect};
use slothbar_platform::surface::{
    self, Arrangement, Look, Picture, Pointing, ShellTheme, Strip, StripContent, StripEvent, Target,
};
use slothbar_platform::tray::Wake;
use slothbar_theme::{Mode, Palette};
use slothbar_widgets::compact::{
    BarSide, Cell, Detail, Group, HistorySource, Interaction, StripRenderer, StripStyle, Throttle,
    cells, groups,
};

use crate::tray::{Anchor, Request};

/// What the strip needs from the rest of the application.
#[derive(Default)]
struct Inputs {
    settings: Settings,
    open: Option<Metric>,
    paused: bool,
}

/// The strip and what it reported.
pub struct TaskbarStrip {
    strip: Box<dyn Strip>,
    inputs: Arc<Mutex<Inputs>>,
    refresh: Wake,
    displaced: Option<bool>,
    moved: Option<[i32; 2]>,
}

impl TaskbarStrip {
    /// Puts the strip on the desktop. It asks for the measurements it shows by itself.
    pub fn new(
        engine: &Engine,
        clock: Arc<dyn Clock>,
        settings: &Settings,
        wake: Wake,
    ) -> Result<Self, ShellError> {
        let inputs = Arc::new(Mutex::new(Inputs {
            settings: settings.clone(),
            ..Inputs::default()
        }));
        let content = Content {
            view: engine.view(),
            demand: engine.demand(),
            clock,
            inputs: Arc::clone(&inputs),
            layout: Layout::default(),
            open: None,
            cells: Vec::new(),
            groups: Vec::new(),
            throttle: Throttle::default(),
            renderer: StripRenderer::new(),
            revision: 0,
            guards: Vec::new(),
        };
        let strip = surface::create(Box::new(content), wake)?;
        Ok(Self {
            refresh: strip.refresher(),
            strip,
            inputs,
            displaced: None,
            moved: None,
        })
    }

    /// Asks the strip to show the latest measurements. It can be called from any thread.
    pub fn refresher(&self) -> Wake {
        Arc::clone(&self.refresh)
    }

    /// Shows a changed layout, theme or unit at once. Unchanged settings cost nothing.
    pub fn set_settings(&self, settings: &Settings) {
        if lock(&self.inputs).settings != *settings {
            self.change(|inputs| inputs.settings = settings.clone());
        }
    }

    /// Marks the metric whose overlay is open.
    pub fn set_open(&self, metric: Option<Metric>) {
        if lock(&self.inputs).open != metric {
            self.change(|inputs| inputs.open = metric);
        }
    }

    /// Says whether measuring is paused, so that old values do not look current.
    pub fn set_paused(&self, paused: bool) {
        self.change(|inputs| inputs.paused = paused);
    }

    /// Gives the focus back to the program that had it when a metric was clicked.
    pub fn return_focus(&self) {
        self.strip.return_focus();
    }

    fn change(&self, change: impl FnOnce(&mut Inputs)) {
        change(&mut lock(&self.inputs));
        (self.refresh)();
    }

    /// What the user asked for since the last call.
    pub fn poll(&mut self) -> Vec<Request> {
        let mut requests = Vec::new();
        for event in self.strip.poll() {
            match event {
                StripEvent::Activated {
                    metric,
                    anchor,
                    edge,
                    monitor,
                } => requests.push(Request::Overlay(
                    metric,
                    Some(Anchor {
                        area: anchor,
                        edge,
                        work_area: monitor.work_area,
                        scale: monitor.scale,
                    }),
                )),
                StripEvent::Approached => requests.push(Request::Prepare),
                StripEvent::Moved(position) => self.moved = Some(position),
                StripEvent::Displaced(placements) => {
                    self.displaced = Some(!placements.is_empty());
                }
            }
        }
        requests
    }

    /// The place to which the user dragged the floating widget, once per drag.
    pub fn take_moved(&mut self) -> Option<[i32; 2]> {
        self.moved.take()
    }

    /// Whether some metrics are not where the user put them, once per change.
    pub fn take_displaced(&mut self) -> Option<bool> {
        self.displaced.take()
    }
}

/// Tells the user why metrics are not where they put them.
pub const DISPLACED: &str =
    "The taskbar has no free space for some readings, so they are in a floating widget.";

fn lock(inputs: &Mutex<Inputs>) -> MutexGuard<'_, Inputs> {
    inputs.lock().unwrap_or_else(PoisonError::into_inner)
}

struct ViewHistory<'a>(&'a EngineView);

impl HistorySource for ViewHistory<'_> {
    fn with_series(&self, metric: Metric, read: &mut dyn FnMut(Option<&History<f64>>)) {
        self.0.with_history(|history| read(history.series(metric)));
    }
}

/// What the strip says and how it looks. It lives on the strip's own thread.
struct Content {
    view: EngineView,
    demand: Demand,
    clock: Arc<dyn Clock>,
    inputs: Arc<Mutex<Inputs>>,
    layout: Layout,
    open: Option<Metric>,
    cells: Vec<Cell>,
    groups: Vec<Group>,
    throttle: Throttle,
    renderer: StripRenderer,
    revision: u64,
    // Held so that the metrics on the strip stay measured.
    guards: Vec<DemandGuard>,
}

impl Content {
    /// Measures what the layout shows and nothing else.
    fn measure(&mut self) {
        let mut topics: Vec<Topic> = self
            .cells
            .iter()
            .filter_map(|cell| slothbar_widgets::topic(cell.item.metric))
            .collect();
        topics.sort_unstable();
        topics.dedup();
        if !topics.iter().eq(self
            .guards
            .iter()
            .map(DemandGuard::topic)
            .collect::<Vec<_>>()
            .iter())
        {
            // The new guards come first, so that a topic in both sets does not stop in between.
            let guards = topics
                .into_iter()
                .map(|topic| self.demand.request(topic))
                .collect();
            self.guards = guards;
        }
    }

    fn style(&self, look: &Look) -> StripStyle {
        let palette = palette(look.theme);
        match look.edge {
            None => StripStyle::floating(&self.layout, palette, look.scale),
            Some(edge) => StripStyle::new(
                &self.layout,
                palette,
                look.scale,
                look.thickness,
                match edge {
                    Edge::Bottom => BarSide::Top,
                    Edge::Top => BarSide::Bottom,
                    Edge::Left => BarSide::Right,
                    Edge::Right => BarSide::Left,
                },
            ),
        }
    }
}

impl StripContent for Content {
    fn update(&mut self) -> Arrangement {
        let now = self.clock.now();
        let snapshot = self.view.snapshot();
        let (mut shown, groups) = {
            let inputs = lock(&self.inputs);
            let mut layout = inputs.settings.layout.clone();
            // The first launch asks what to show, so nothing appears before it is completed.
            let onboarded = inputs.settings.onboarded;
            let floating = layout.floating.visible;
            for item in &mut layout.items {
                if !onboarded || (!floating && item.placement == Placement::Floating) {
                    item.placement = Placement::Hidden;
                }
            }
            let mut shown = cells(
                &layout,
                &snapshot,
                &ViewHistory(&self.view),
                now,
                &inputs.settings,
            );
            if inputs.paused {
                shown.iter_mut().for_each(Cell::pause);
            }
            let groups = groups(&layout);
            if layout != self.layout || inputs.open != self.open {
                self.layout = layout;
                self.open = inputs.open;
                self.revision += 1;
            }
            (shown, groups)
        };
        self.throttle.apply(&mut shown, now);
        if shown != self.cells || groups != self.groups {
            self.cells = shown;
            self.groups = groups;
            self.revision += 1;
        }
        self.measure();
        Arrangement {
            revision: self.revision,
            groups: self.groups.iter().map(|group| group.placement).collect(),
            secondary_monitor: self.layout.secondary_monitor.clone(),
            floating: self.layout.floating.clone(),
        }
    }

    fn lengths(&mut self, group: usize, look: &Look) -> Vec<i32> {
        let style = self.style(look);
        let Some(group) = self.groups.get(group) else {
            return Vec::new();
        };
        let cells = &self.cells[group.cells.clone()];
        Detail::ALL
            .map(|detail| self.renderer.length(cells, detail, &style))
            .into()
    }

    fn draw(&mut self, groups: &[usize], level: usize, look: &Look, pointing: Pointing) -> Picture {
        let style = self.style(look);
        let cells: Vec<Cell> = groups
            .iter()
            .filter_map(|group| self.groups.get(*group))
            .flat_map(|group| self.cells[group.cells.clone()].iter().cloned())
            .collect();
        let detail = Detail::ALL.get(level).copied().unwrap_or(Detail::Tight);
        let interaction = Interaction {
            hovered: pointing.hovered,
            focused: pointing.focused,
            open: self.open,
        };
        let drawing = self.renderer.draw(&cells, detail, &style, interaction);
        let name = |metric| {
            cells
                .iter()
                .find(|cell| cell.item.metric == metric)
                .map_or_else(String::new, |cell| format!("{}, open details", cell.name))
        };
        Picture {
            width: drawing.width,
            height: drawing.height,
            pixels: drawing.pixels,
            targets: drawing
                .targets
                .into_iter()
                .map(|(metric, [x, y, width, height])| Target {
                    metric,
                    area: Rect::new(x, y, width, height),
                    name: name(metric),
                })
                .collect(),
        }
    }
}

/// The taskbar decides the colors, because it can differ from the theme of applications.
fn palette(theme: ShellTheme) -> Palette {
    match theme {
        ShellTheme::Light => *Mode::Light.palette(),
        ShellTheme::Dark => *Mode::Dark.palette(),
        ShellTheme::HighContrast {
            background,
            text,
            selection,
            selection_text: _,
        } => {
            let color = |[red, green, blue]: [u8; 3]| egui::Color32::from_rgb(red, green, blue);
            let (background, text) = (color(background), color(text));
            Palette {
                window: background,
                panel: background,
                hover: background,
                selected: background,
                border_strong: text,
                focus: color(selection),
                text,
                text_secondary: text,
                text_tertiary: text,
                accent: text,
                // Only the shapes tell metrics apart, because the user's colors come first.
                cpu: text,
                gpu: text,
                ram: text,
                down: text,
                up: text,
                disk: text,
                ..*Mode::HighContrast.palette()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::ManualClock;

    use super::*;

    /// Inputs after the first launch.
    fn inputs() -> Inputs {
        let mut inputs = Inputs::default();
        inputs.settings.onboarded = true;
        inputs
    }

    fn content(inputs: &Arc<Mutex<Inputs>>, engine: &Engine) -> Content {
        Content {
            view: engine.view(),
            demand: engine.demand(),
            clock: Arc::new(ManualClock::new(0)),
            inputs: Arc::clone(inputs),
            layout: Layout::default(),
            open: None,
            cells: Vec::new(),
            groups: Vec::new(),
            throttle: Throttle::default(),
            renderer: StripRenderer::new(),
            revision: 0,
            guards: Vec::new(),
        }
    }

    #[test]
    fn only_shown_metrics_are_measured_and_an_equal_update_changes_nothing() {
        let engine = Engine::builder().start().expect("starts");
        let inputs = Arc::new(Mutex::new(inputs()));
        let mut content = content(&inputs, &engine);
        let first = content.update();
        assert_eq!(
            first.groups,
            [Placement::FarLeft, Placement::NearNotifications]
        );
        assert_eq!(engine.demand().consumers(Topic::Cpu), 1);
        assert_eq!(engine.demand().consumers(Topic::DiskActivity), 0);
        assert_eq!(content.update().revision, first.revision);

        lock(&inputs).settings.layout.items[0].placement = Placement::Hidden;
        assert!(content.update().revision > first.revision);
        assert_eq!(engine.demand().consumers(Topic::Cpu), 0);
        assert_eq!(engine.demand().consumers(Topic::Memory), 1);
        drop(content);
        assert_eq!(engine.demand().consumers(Topic::Memory), 0);
    }

    #[test]
    fn the_floating_widget_can_be_hidden_and_nothing_shows_before_the_first_launch() {
        let engine = Engine::builder().start().expect("starts");
        let inputs = Arc::new(Mutex::new(inputs()));
        let mut content = content(&inputs, &engine);
        lock(&inputs).settings.layout.items[0].placement = Placement::Floating;
        assert!(content.update().groups.contains(&Placement::Floating));
        lock(&inputs).settings.layout.floating.visible = false;
        let shown = content.update().groups;
        assert!(!shown.contains(&Placement::Floating) && !shown.is_empty());
        lock(&inputs).settings.onboarded = false;
        assert_eq!(content.update().groups, []);
        assert_eq!(engine.demand().consumers(Topic::Network), 0);
    }

    #[test]
    fn pausing_never_leaves_a_value_that_looks_current() {
        let engine = Engine::builder().start().expect("starts");
        let inputs = Arc::new(Mutex::new(Inputs {
            paused: true,
            ..inputs()
        }));
        let mut content = content(&inputs, &engine);
        content.update();
        assert!(content.cells.iter().all(|cell| !cell.available));
        assert_eq!(content.cells[0].name, "Processor use: paused");
    }

    #[test]
    fn pictures_name_every_target() {
        let engine = Engine::builder().start().expect("starts");
        let inputs = Arc::new(Mutex::new(inputs()));
        let mut content = content(&inputs, &engine);
        content.update();
        for edge in [None, Some(Edge::Bottom), Some(Edge::Left)] {
            let look = Look {
                scale: 1.5,
                theme: ShellTheme::Dark,
                edge,
                thickness: 72,
            };
            let picture = content.draw(&[0, 1], 0, &look, Pointing::default());
            assert_eq!(picture.targets.len(), 5);
            assert!(
                picture
                    .targets
                    .iter()
                    .all(|target| target.name.ends_with(", open details"))
            );
            assert_eq!(
                picture.pixels.len(),
                (picture.width * picture.height * 4) as usize
            );
        }
    }
}
