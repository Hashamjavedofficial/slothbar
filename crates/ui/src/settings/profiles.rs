//! Saved profiles, export and import.

use egui::{RichText, Ui};
use slothbar_core::settings::Settings;
use slothbar_theme::tokens::{space, text};
use slothbar_theme::ui_medium;

use super::{layout, section};
use crate::controls::{button, caption, danger_button, heading, primary_button, rule, show_focus};
use crate::{Action, View};

/// What is typed or waiting for an answer on this page.
#[derive(Debug, Default)]
pub(super) struct State {
    name: String,
    delete: Option<String>,
    pub(super) import: Option<Box<Settings>>,
}

pub(super) fn show(
    ui: &mut Ui,
    view: &View<'_>,
    state: &mut State,
    settings: &mut Settings,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    let note = "A profile keeps the theme, units, measuring and layout. It never changes privacy, history or adapters.";
    ui.add(egui::Label::new(caption(note, palette)).wrap());
    ui.add_space(space::MD);
    save(ui, view, &mut state.name, settings);
    ui.add_space(space::MD);
    if settings.profiles.is_empty() {
        ui.label(caption("No profile saved yet", palette));
    }
    let mut switch = None;
    for profile in &settings.profiles {
        let name = &profile.name;
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).font(ui_medium(text::BODY)));
            if settings.to_profile(name.clone()) == *profile {
                ui.label(caption("In use", palette));
            } else {
                let switch_to = button(ui, palette, "Use").accessible_name(format!("Use {name}"));
                if switch_to.clicked() {
                    switch = Some(profile.clone());
                }
            }
            let delete = button(ui, palette, "Delete").accessible_name(format!("Delete {name}"));
            if delete.clicked() {
                state.delete = Some(name.clone());
            }
        });
        rule(ui, palette);
    }
    if let Some(profile) = switch {
        settings.apply_profile(&profile);
    }
    if let Some(name) = state.delete.clone() {
        let question = format!("Delete the profile “{name}”?");
        let detail = "The settings in use now stay as they are.";
        let answer = confirm(ui, view, &question, detail, "Delete profile");
        if answer == Some(true) {
            settings.profiles.retain(|profile| profile.name != name);
        }
        if answer.is_some() {
            state.delete = None;
        }
    }
    section(ui, view, "Move settings to another computer");
    let note = "The file holds every setting and profile. Adapters and displays are left out, because they belong to this computer.";
    ui.add(egui::Label::new(caption(note, palette)).wrap());
    ui.add_space(space::SM);
    ui.horizontal(|ui| {
        if button(ui, palette, "Export settings").clicked() {
            actions.push(Action::ExportSettings);
        }
        if button(ui, palette, "Import settings").clicked() {
            actions.push(Action::ChooseImport);
        }
    });
}

fn save(ui: &mut Ui, view: &View<'_>, typed: &mut String, settings: &mut Settings) {
    let palette = view.palette;
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(typed)
                .hint_text("Name, such as Work")
                .desired_width(200.0),
        );
        show_focus(ui, &edit, palette);
        let _ = edit.accessible_name("Profile name");
        let name = typed.trim().to_owned();
        let known = settings
            .profiles
            .iter()
            .position(|profile| profile.name == name);
        let label = if known.is_some() {
            "Replace profile"
        } else {
            "Save profile"
        };
        let save = ui.add_enabled_ui(!name.is_empty(), |ui| button(ui, palette, label).clicked());
        if save.inner {
            let profile = settings.to_profile(name);
            match known {
                Some(index) => settings.profiles[index] = profile,
                None => settings.profiles.push(profile),
            }
            typed.clear();
        }
    });
}

/// Asks before doing something that cannot be undone. Leaving the dialog counts as "no".
pub(crate) fn confirm(
    ui: &Ui,
    view: &View<'_>,
    question: &str,
    detail: &str,
    action: &str,
) -> Option<bool> {
    let palette = view.palette;
    let modal = egui::Modal::new(egui::Id::unique("confirm")).show(ui.ctx(), |ui| {
        ui.set_max_width(360.0);
        heading(ui, palette, question);
        ui.add(egui::Label::new(RichText::new(detail).color(palette.text_secondary)).wrap());
        ui.add_space(space::LG);
        ui.horizontal(|ui| {
            let act = danger_button(ui, palette, action).clicked();
            let cancel = primary_button(ui, palette, "Cancel").clicked();
            (act || cancel).then_some(act)
        })
        .inner
    });
    let leave = modal.should_close().then_some(false);
    modal.inner.or(leave)
}

/// Asks before a chosen file replaces the settings.
pub(super) fn import_dialog(
    ui: &Ui,
    view: &View<'_>,
    state: &mut State,
    editor: &mut layout::Editor,
) -> Option<Action> {
    let imported = state.import.as_ref()?;
    let profiles = match imported.profiles.len() {
        0 => "no profiles".to_owned(),
        1 => "one profile".to_owned(),
        count => format!("{count} profiles"),
    };
    let detail = format!(
        "The file has {profiles}. It replaces your theme, units, measuring, layout and profiles. Its keyboard shortcuts are used only if you have none. Your adapters and the servers that SlothBar contacts stay as they are. Application history and internet checks are not turned on by a file."
    );
    let question = "Replace your settings with this file?";
    let answer = confirm(ui, view, question, &detail, "Replace settings")?;
    let imported = state.import.take()?;
    answer.then(|| {
        let mut settings = view.settings.clone();
        settings.import(*imported);
        *editor = layout::Editor::default();
        Action::Change(Box::new(settings))
    })
}
