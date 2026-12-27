//! The strip inside a SlothBar window, for the preview in Settings.

use egui::{Color32, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo};
use slothbar_core::layout::Metric;

use super::{Cell, Detail, Drawing, Interaction, StripRenderer, StripStyle};

/// One part of the strip, drawn exactly as on the taskbar.
///
/// Keep the value between frames. It draws again only when something changed.
#[derive(Default)]
pub struct StripView {
    renderer: StripRenderer,
    shown: Option<Shown>,
}

struct Shown {
    cells: Vec<Cell>,
    detail: Detail,
    style: StripStyle,
    drawn_with: Interaction,
    /// What the pointer and the keyboard did since, for the next frame.
    interaction: Interaction,
    drawing: Drawing,
    texture: TextureHandle,
}

impl std::fmt::Debug for StripView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("StripView").finish_non_exhaustive()
    }
}

impl StripView {
    /// Shows `cells` and returns the metric that was clicked or activated by keyboard.
    ///
    /// Use `ui.push_id` if the same metric appears in two views. Create `style` with `ui.pixels_per_point()` as its scale for the real size.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        cells: &[Cell],
        detail: Detail,
        style: &StripStyle,
        open: Option<Metric>,
    ) -> Option<Metric> {
        let mut interaction = Interaction {
            open,
            ..self
                .shown
                .as_ref()
                .map(|shown| shown.interaction)
                .unwrap_or_default()
        };
        self.draw(ui, cells, detail, style, interaction);
        let shown = self.shown.as_mut()?;
        let points = ui.pixels_per_point();
        let size = Vec2::new(shown.drawing.width as f32, shown.drawing.height as f32) / points;
        let (whole, _) = ui.allocate_exact_size(size, Sense::hover());
        let unscaled = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter()
            .image(shown.texture.id(), whole, unscaled, Color32::WHITE);

        (interaction.hovered, interaction.focused) = (None, None);
        let mut activated = None;
        for (metric, [x, y, width, height]) in &shown.drawing.targets {
            let corner = whole.min + Vec2::new(*x as f32, *y as f32) / points;
            let area =
                Rect::from_min_size(corner, Vec2::new(*width as f32, *height as f32) / points);
            let mut response =
                ui.interact(area, ui.scope_id().with(("strip", metric)), Sense::click());
            let cell = cells.iter().find(|cell| cell.item.metric == *metric);
            response.widget_info(|| {
                let name =
                    cell.map_or_else(String::new, |cell| format!("{}, open details", cell.name));
                WidgetInfo::labeled(egui::Role::Button, true, name)
            });
            if let Some(cell) = cell.filter(|cell| !cell.available) {
                response = response.on_hover_text(&cell.name);
            }
            if response.hovered() {
                interaction.hovered = Some(*metric);
            }
            if response.has_focus() {
                interaction.focused = Some(*metric);
            }
            if response.clicked() {
                activated = Some(*metric);
            }
        }
        if interaction != shown.interaction {
            shown.interaction = interaction;
            ui.request_repaint();
        }
        activated
    }

    fn draw(
        &mut self,
        ui: &Ui,
        cells: &[Cell],
        detail: Detail,
        style: &StripStyle,
        interaction: Interaction,
    ) {
        let same = self.shown.as_ref().is_some_and(|shown| {
            shown.cells == cells
                && shown.detail == detail
                && shown.style == *style
                && shown.drawn_with == interaction
        });
        if same {
            return;
        }
        let drawing = self.renderer.draw(cells, detail, style, interaction);
        let size = [drawing.width, drawing.height].map(|side| usize::try_from(side).unwrap_or(0));
        let image = ColorImage::from_rgba_premultiplied(size, &drawing.pixels);
        let texture = match self.shown.take() {
            Some(mut shown) => {
                shown.texture.set(image, TextureOptions::NEAREST);
                shown.texture
            }
            None => ui
                .ctx()
                .load_texture("strip", image, TextureOptions::NEAREST),
        };
        self.shown = Some(Shown {
            cells: cells.to_vec(),
            detail,
            style: style.clone(),
            interaction,
            drawn_with: interaction,
            drawing,
            texture,
        });
    }
}
