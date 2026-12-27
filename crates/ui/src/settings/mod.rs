//! Settings: a list of sections on the left and one form on the right.
//!
//! Everything except the layout applies at once, because it is easy to see and to undo.

pub mod layout;
mod measuring;
mod network;
mod profiles;

use egui::{Frame, Margin, Panel, RichText, ScrollArea, Sense, Ui, Vec2};
use slothbar_core::settings::{DensityChoice, Settings, ThemeChoice};
use slothbar_core::units::{RateUnit, TemperatureUnit, UnitBase};
use slothbar_core::{Reading, Topic};
use slothbar_theme::tokens::{space, text};
use slothbar_theme::ui_medium;

use crate::controls::{
    button, caption, choice, explain, explanation, field, heading, list_entry, option_row, rule,
    segmented,
};
use crate::window::Section;
use crate::{Action, View};

/// Project page.
pub(crate) const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// What the settings pages remember while the window is open.
#[derive(Debug, Default)]
pub struct SettingsPages {
    editor: layout::Editor,
    profiles: profiles::State,
    new_target: String,
}

impl SettingsPages {
    /// Shows what a chosen file would change, and asks before using it.
    pub fn propose_import(&mut self, imported: Settings) {
        self.profiles.import = Some(Box::new(imported));
    }

    /// Whether the layout editor holds changes that were not applied.
    #[must_use]
    pub fn has_draft(&self, settings: &Settings) -> bool {
        self.editor.is_changed(settings)
    }

    /// Topics that a section needs for its live content.
    #[must_use]
    pub fn topics(&self, section: Section, settings: &Settings) -> Vec<Topic> {
        match section {
            Section::Network => vec![Topic::Network],
            Section::Layout => self.editor.topics(settings),
            _ => Vec::new(),
        }
    }
}

/// Draws the settings. `current` changes when the user picks another section.
pub fn show(
    ui: &mut Ui,
    view: &View<'_>,
    pages: &mut SettingsPages,
    current: &mut Section,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let palette = view.palette;
    if ui.available_width() < 560.0 {
        let frame = Frame::new()
            .fill(palette.window)
            .inner_margin(Margin::symmetric(space::LG as i8, space::SM as i8));
        Panel::top("settings section")
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                let options = Section::ALL.map(|section| (section, section.name().to_owned()));
                choice(ui, palette, "Section", &options, current);
            });
    } else {
        Panel::left("settings sections")
            .exact_size(170.0)
            .resizable(false)
            .frame(Frame::new().fill(palette.window))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(space::MD);
                for section in Section::ALL {
                    if list_entry(ui, palette, section.name(), section == *current).clicked() {
                        *current = section;
                    }
                }
            });
    }

    let frame = Frame::new().fill(palette.panel);
    egui::CentralPanel::no_frame().frame(frame).show(ui, |ui| {
        if *current == Section::Layout {
            actions.extend(layout::show(ui, view, &mut pages.editor));
            return;
        }
        let area = ScrollArea::vertical().id_salt(*current).auto_shrink(false);
        area.show(ui, |ui| {
            let margin = Margin::same(space::XL as i8);
            Frame::new().inner_margin(margin).show(ui, |ui| {
                ui.set_max_width(620.0);
                heading(ui, palette, current.name());
                ui.add_space(space::MD);
                page(ui, view, pages, *current, &mut actions);
            });
        });
    });
    let import = profiles::import_dialog(ui, view, &mut pages.profiles, &mut pages.editor);
    actions.extend(import);
    actions
}

fn page(
    ui: &mut Ui,
    view: &View<'_>,
    pages: &mut SettingsPages,
    section: Section,
    actions: &mut Vec<Action>,
) {
    let mut settings = view.settings.clone();
    match section {
        Section::General => general(ui, view, &mut settings, actions),
        Section::Measuring => measuring::show(ui, view, &mut settings.sampling),
        Section::Network => network::show(ui, view, &mut pages.new_target, &mut settings),
        Section::Privacy => privacy(ui, view, &mut settings, actions),
        Section::Profiles => {
            profiles::show(ui, view, &mut pages.profiles, &mut settings, actions);
        }
        Section::About => about(ui, view),
        Section::Layout => {}
    }
    if settings != *view.settings {
        actions.push(Action::Change(Box::new(settings)));
    }
}

/// Starts a new group within a page.
fn section(ui: &mut Ui, view: &View<'_>, title: &str) {
    ui.add_space(space::MD);
    rule(ui, view.palette);
    ui.add_space(space::MD);
    ui.label(RichText::new(title).font(ui_medium(text::BODY)));
    ui.add_space(space::SM);
}

fn general(ui: &mut Ui, view: &View<'_>, settings: &mut Settings, actions: &mut Vec<Action>) {
    let palette = view.palette;
    match &view.host.autostart {
        Reading::Available(current) => {
            let mut on = *current;
            if option_row(ui, palette, "Start SlothBar when I sign in", "", &mut on).changed() {
                actions.push(Action::SetAutostart(on));
            }
        }
        Reading::Unavailable(reason) => {
            explain(ui, palette, &explanation("Starting at sign-in", reason));
            ui.add_space(space::LG);
        }
    }
    field(ui, palette, "Theme", |ui| {
        let themes = [
            (ThemeChoice::System, "Like the system"),
            (ThemeChoice::Light, "Light"),
            (ThemeChoice::Dark, "Dark"),
            (ThemeChoice::HighContrast, "High contrast"),
        ];
        segmented(ui, palette, "Theme", &themes, &mut settings.theme);
    });
    field(ui, palette, "Row height", |ui| {
        let densities = [
            (DensityChoice::Compact, "Compact"),
            (DensityChoice::Comfortable, "Comfortable"),
        ];
        segmented(ui, palette, "Row height", &densities, &mut settings.density);
    });
    option_row(
        ui,
        palette,
        "Reduce motion",
        "Turns off fades and other transitions.",
        &mut settings.reduced_motion,
    );
    section(ui, view, "Units");
    let units = &mut settings.units;
    field(ui, palette, "Network speed", |ui| {
        let rates = [
            (RateUnit::Bits, "Bits, Mbps"),
            (RateUnit::Bytes, "Bytes, MB/s"),
        ];
        segmented(ui, palette, "Network speed", &rates, &mut units.rate);
    });
    field(ui, palette, "Sizes", |ui| {
        let bases = [
            (UnitBase::Decimal, "Steps of 1000"),
            (UnitBase::Binary, "Steps of 1024"),
        ];
        segmented(ui, palette, "Sizes", &bases, &mut units.base);
    });
    ui.label(caption("Memory always uses steps of 1024.", palette));
    ui.add_space(space::SM);
    field(ui, palette, "Decimal places", |ui| {
        let places = [(0, "0"), (1, "1"), (2, "2"), (3, "3")];
        segmented(ui, palette, "Decimal places", &places, &mut units.precision);
    });
    field(ui, palette, "Temperature", |ui| {
        let scales = [
            (TemperatureUnit::Celsius, "°C"),
            (TemperatureUnit::Fahrenheit, "°F"),
        ];
        segmented(ui, palette, "Temperature", &scales, &mut units.temperature);
    });
}

fn privacy(ui: &mut Ui, view: &View<'_>, settings: &mut Settings, actions: &mut Vec<Action>) {
    let palette = view.palette;
    option_row(
        ui,
        palette,
        "Privacy mode",
        "Hides addresses, Wi-Fi names and connection partners, for screenshots and shared screens.",
        &mut settings.privacy_mode,
    );
    option_row(
        ui,
        palette,
        "Keep track of applications in the background",
        "Shows what was running at any moment of the last hour. Without it, that is known only for the time a list of applications was open. Kept in memory, and gone when SlothBar quits.",
        &mut settings.application_history,
    );
    ui.horizontal(|ui| {
        let recorded = !view.activity.is_empty();
        ui.add_enabled_ui(recorded, |ui| {
            if button(ui, palette, "Forget applications now").clicked() {
                actions.push(Action::ClearApplicationHistory);
            }
        });
        if !recorded {
            ui.label(caption("Nothing is recorded", palette));
        }
    });
    section(ui, view, "Saved on this computer");
    if let Some(folder) = &view.host.data_folder {
        ui.label("Settings and network totals are in:");
        let shown = if settings.privacy_mode {
            "Hidden by privacy mode"
        } else {
            folder
        };
        ui.add(egui::Label::new(RichText::new(shown).monospace()).wrap());
    } else {
        ui.label("Nothing is saved, because no folder for it is available.");
    }
    section(ui, view, "Servers that SlothBar contacts");
    let contacted = if settings.quality.enabled {
        format!(
            "Internet quality checks contact {}, and look up {}. Nothing else is contacted.",
            network::server_names(&settings.quality.targets),
            settings.quality.dns_name
        )
    } else {
        "None. There is no account, no tracking and no automatic update check.".to_owned()
    };
    ui.add(egui::Label::new(contacted).wrap());
}

fn about(ui: &mut Ui, view: &View<'_>) {
    let palette = view.palette;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(88.0), Sense::hover());
    slothbar_theme::logo(ui.painter(), rect, palette, true);
    ui.label(RichText::new("SlothBar").font(ui_medium(text::READING)));
    ui.label("Everything at a glance.");
    ui.label(caption(format!("Version {}", view.host.version), palette));
    ui.add_space(space::LG);
    ui.label("Free and open source, under the Apache License 2.0.");
    ui.hyperlink_to("Source code and help", REPOSITORY);
    ui.hyperlink_to("Report a problem", format!("{REPOSITORY}/issues"));
    section(ui, view, "Updates");
    ui.label("SlothBar does not look for updates by itself.");
    ui.hyperlink_to(
        "See the released versions",
        format!("{REPOSITORY}/releases"),
    );
}
