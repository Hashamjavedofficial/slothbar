//! First launch.

use egui::{Frame, Margin, RichText, ScrollArea, Sense, Ui, vec2};
use slothbar_core::layout::Placement;
use slothbar_core::settings::Settings;
use slothbar_core::{Reading, Topic};
use slothbar_theme::tokens::{space, text};
use slothbar_theme::ui_medium;

use crate::controls::{bar, caption, option_row, primary_button, rule};
use crate::{Action, View};

const LOGO: f32 = 132.0;

/// The choices made so far. Nothing applies before the user confirms.
#[derive(Debug, Default)]
pub struct Onboarding {
    autostart: Option<bool>,
    history: bool,
    quality: bool,
}

/// Draws the page. Returns the actions once the user is done.
pub fn show(ui: &mut Ui, view: &View<'_>, state: &mut Onboarding) -> Option<Vec<Action>> {
    let palette = view.palette;
    let mut done = None;
    ui.add_space(space::XL);
    bar(ui, palette.accent);
    ScrollArea::vertical().show(ui, |ui| {
        Frame::new()
            .inner_margin(Margin::same(space::XXL as i8))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(640.0));
                introduction(ui, view);
                ui.add_space(space::LG);
                rule(ui, palette);
                ui.add_space(space::LG);
                choices(ui, view, state);
                rule(ui, palette);
                ui.add_space(space::LG);
                let start = primary_button(ui, palette, "Start monitoring");
                ui.label(caption(
                    "Nothing leaves this computer unless you turn it on.",
                    palette,
                ));
                if start.clicked() {
                    done = Some(finish(view.settings, state));
                }
            });
    });
    done
}

fn introduction(ui: &mut Ui, view: &View<'_>) {
    let palette = view.palette;
    let on_taskbar = [
        Placement::FarLeft,
        Placement::LeftOfApps,
        Placement::NearNotifications,
    ]
    .into_iter()
    .any(|placement| view.host.placement_problem(placement).is_none());
    let floats = view.host.placement_problem(Placement::Floating).is_none();
    let (title, detail) = if on_taskbar {
        (
            "Click any number in the taskbar to see what is behind it",
            "CPU, GPU and RAM sit on the left. Download and upload sit next to the clock.",
        )
    } else if floats {
        (
            "Click any number to see what is behind it",
            "This desktop has no room for them in its panel, so they are in a small widget. Drag it anywhere.",
        )
    } else {
        (
            "Click any graph to see what was behind it",
            "This window shows CPU, GPU, RAM, network and disk on one time axis.",
        )
    };
    ui.horizontal(|ui| {
        if ui.available_width() > 420.0 {
            let (rect, _) = ui.allocate_exact_size(vec2(LOGO, LOGO), Sense::hover());
            slothbar_theme::logo(ui.painter(), rect, palette, true);
            ui.add_space(space::XL);
        }
        ui.vertical(|ui| {
            ui.add_space(space::XL);
            ui.add(
                egui::Label::new(
                    RichText::new(title)
                        .font(ui_medium(text::READING))
                        .color(palette.text),
                )
                .wrap(),
            );
            ui.add(egui::Label::new(RichText::new(detail).color(palette.text_secondary)).wrap());
        });
    });
}

fn choices(ui: &mut Ui, view: &View<'_>, state: &mut Onboarding) {
    let palette = view.palette;
    if let Reading::Available(current) = view.host.autostart {
        let mut on = state.autostart.unwrap_or(current);
        let note = "You can change this in Settings.";
        if option_row(ui, palette, "Start SlothBar when I sign in", note, &mut on).changed() {
            state.autostart = Some(on);
        }
    }
    option_row(
        ui,
        palette,
        "Record applications in the background",
        &format!(
            "Lets you see later what caused a spike. The busiest applications of each minute are saved on this computer for {} days, and never sent anywhere.",
            view.settings.usage.retention.limited().application_days
        ),
        &mut state.history,
    );
    if view.host.topics.contains(&Topic::Quality) {
        option_row(
            ui,
            palette,
            "Check internet quality",
            &format!(
                "Regularly sends a small probe to {}. You can choose others in Settings.",
                crate::dashboard::network::server_names(&view.settings.quality.targets)
            ),
            &mut state.quality,
        );
    }
}

fn finish(settings: &Settings, state: &Onboarding) -> Vec<Action> {
    let mut settings = settings.clone();
    settings.onboarded = true;
    settings.application_history = state.history;
    settings.quality.enabled = state.quality;
    let mut actions = vec![Action::Change(Box::new(settings))];
    actions.extend(state.autostart.map(Action::SetAutostart));
    actions
}
