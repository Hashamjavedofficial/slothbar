//! The application table: sorting, search, groups and keyboard selection.

use std::cmp::Ordering;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use egui::text_edit::TextEditState;
use egui::{
    Align2, Key, Rect, Role, ScrollArea, Sense, Stroke, TextEdit, TextureHandle, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use slothbar_core::Reading;
use slothbar_core::applications::{Application, Member, Usage};
use slothbar_core::apps::AppCatalog;
use slothbar_core::ending::MayEnd;
use slothbar_core::overlay::AppColumn;
use slothbar_core::sample::{GpuEngineKind, ProcessKey, ProcessRole};
use slothbar_core::units::UnitFormat;
use slothbar_theme::tokens::{icon as icon_size, radius, space, stroke, text};
use slothbar_theme::{Icon, data_font, data_strong, focus_ring, icon};

use super::graph::{keep_arrow_keys, typed_text};
use super::paint::{Canvas, letter_tile, memory_text};
use crate::value::disk_rate;

const HEADER_HEIGHT: f32 = 24.0;
const SEARCH_HEIGHT: f32 = 26.0;
const END_BUTTON: f32 = 22.0;

/// Applications that are known by name in the operating system's catalog.
#[derive(Default)]
pub(crate) struct Names {
    known: HashMap<ProcessKey, Known>,
}

struct Known {
    display_name: Option<String>,
    icon: Option<TextureHandle>,
}

impl Names {
    /// The name to show for a process, and its icon. Asks the catalog once per process.
    fn get(
        &mut self,
        ctx: &egui::Context,
        catalog: Option<&dyn AppCatalog>,
        key: ProcessKey,
    ) -> Option<&Known> {
        if let Entry::Vacant(place) = self.known.entry(key) {
            let details = catalog?.details(key)?;
            let texture = details.icon.value().and_then(|image| {
                let size = [image.width as usize, image.height as usize];
                // A size that does not match its pixels would panic below.
                (size[0] * size[1] * 4 == image.rgba.len() && !image.rgba.is_empty()).then(|| {
                    ctx.load_texture(
                        "application-icon",
                        egui::ColorImage::from_rgba_unmultiplied(size, &image.rgba),
                        egui::TextureOptions::LINEAR,
                    )
                })
            });
            place.insert(Known {
                display_name: details.display_name.value().map(|name| name.to_string()),
                icon: texture,
            });
        }
        self.known.get(&key)
    }

    /// The best name known so far, without asking for one.
    pub fn name(&self, app: &Application) -> String {
        self.known
            .get(&app.root)
            .and_then(|known| known.display_name.clone())
            .unwrap_or_else(|| plain_name(&app.name).to_owned())
    }

    /// Draws the application's icon, or a tile with its first letter.
    pub fn draw_icon(
        &mut self,
        canvas: &Canvas<'_>,
        catalog: Option<&dyn AppCatalog>,
        app: &Application,
        rect: Rect,
    ) {
        let texture = self
            .get(canvas.ui.ctx(), catalog, app.root)
            .and_then(|known| known.icon.as_ref())
            .map(TextureHandle::id);
        match texture {
            Some(texture) => {
                canvas.ui.painter().image(
                    texture,
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            None => letter_tile(canvas.ui, rect, &self.name(app), canvas.p),
        }
    }

    /// Frees every icon.
    pub fn clear(&mut self) {
        self.known.clear();
    }

    /// Forgets processes that are not in `apps`.
    pub fn retain(&mut self, apps: &[Application]) {
        // Rebuilding the set on every sample would cost more than keeping a few extra names.
        if self.known.len() > 2 * apps.len() + 64 {
            let live: HashSet<_> = apps.iter().map(|app| app.root).collect();
            self.known.retain(|key, _| live.contains(key));
        }
    }
}

/// An executable's name without the Windows suffix.
pub(crate) fn plain_name(name: &str) -> &str {
    match name.len().checked_sub(4) {
        Some(at) if at > 0 && name.is_char_boundary(at) => {
            let (stem, suffix) = name.split_at(at);
            if suffix.eq_ignore_ascii_case(".exe") {
                stem
            } else {
                name
            }
        }
        _ => name,
    }
}

pub(crate) const fn role_name(role: ProcessRole) -> &'static str {
    match role {
        ProcessRole::Main => "Main process",
        ProcessRole::Renderer => "Renderer",
        ProcessRole::Gpu => "GPU process",
        ProcessRole::Extension => "Extension",
        ProcessRole::Utility => "Utility",
        ProcessRole::LanguageServer => "Language server",
        ProcessRole::CrashHandler => "Crash handler",
    }
}

pub(crate) const fn engine_name(engine: GpuEngineKind) -> &'static str {
    match engine {
        GpuEngineKind::ThreeD => "3D",
        GpuEngineKind::Compute => "Compute",
        GpuEngineKind::VideoEncode => "Encode",
        GpuEngineKind::VideoDecode => "Decode",
        GpuEngineKind::Copy => "Copy",
        GpuEngineKind::Other => "Other",
    }
}

/// A column as one table shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Column {
    pub kind: AppColumn,
    /// Shown only if the table is at least this wide.
    pub min_table_width: u16,
}

impl Column {
    pub const fn always(kind: AppColumn) -> Self {
        Self {
            kind,
            min_table_width: 0,
        }
    }

    pub const fn from_width(kind: AppColumn, min_table_width: u16) -> Self {
        Self {
            kind,
            min_table_width,
        }
    }
}

const fn title(column: AppColumn) -> &'static str {
    match column {
        AppColumn::Name => "Application",
        AppColumn::Cpu => "CPU %",
        AppColumn::Memory | AppColumn::DedicatedMemory => "Memory",
        AppColumn::MemoryShare => "Of total",
        AppColumn::Threads => "Threads",
        AppColumn::Children => "Children",
        AppColumn::Gpu => "GPU %",
        AppColumn::Engine => "Engine",
        AppColumn::SharedMemory => "Shared",
        AppColumn::Download => "↓ Rate",
        AppColumn::Upload => "↑ Rate",
        AppColumn::Transferred => "Total",
        AppColumn::Connections => "Conn.",
        AppColumn::DiskRead => "Read",
        AppColumn::DiskWrite => "Write",
        AppColumn::DiskBoth => "Both",
        AppColumn::DiskTotal => "Total",
        AppColumn::Pid => "PID",
    }
}

const fn spoken_title(column: AppColumn) -> &'static str {
    match column {
        AppColumn::Name => "Application",
        AppColumn::Cpu => "CPU percent",
        AppColumn::Memory => "Memory",
        AppColumn::DedicatedMemory => "Dedicated video memory",
        AppColumn::MemoryShare => "Percent of total memory",
        AppColumn::Threads => "Threads",
        AppColumn::Children => "Child processes",
        AppColumn::Gpu => "GPU percent",
        AppColumn::Engine => "Busiest engine",
        AppColumn::SharedMemory => "Shared video memory",
        AppColumn::Download => "Download rate",
        AppColumn::Upload => "Upload rate",
        AppColumn::Transferred => "Total transferred",
        AppColumn::Connections => "Open connections",
        AppColumn::DiskRead => "Disk reading rate",
        AppColumn::DiskWrite => "Disk writing rate",
        AppColumn::DiskBoth => "Reading and writing together",
        AppColumn::DiskTotal => "Read and written since it started",
        AppColumn::Pid => "Process ID",
    }
}

const fn width(column: AppColumn) -> f32 {
    match column {
        AppColumn::Name => 0.0,
        AppColumn::Cpu | AppColumn::Gpu => 46.0,
        AppColumn::Threads | AppColumn::Engine | AppColumn::Children => 50.0,
        AppColumn::MemoryShare => 48.0,
        AppColumn::Connections => 38.0,
        AppColumn::Pid => 48.0,
        AppColumn::Memory
        | AppColumn::DedicatedMemory
        | AppColumn::SharedMemory
        | AppColumn::Transferred
        | AppColumn::DiskTotal => 60.0,
        AppColumn::Download
        | AppColumn::Upload
        | AppColumn::DiskRead
        | AppColumn::DiskWrite
        | AppColumn::DiskBoth => 66.0,
    }
}

/// The least width for a name with its icon.
const MIN_NAME_WIDTH: f32 = 84.0;

/// Where a column of the table is.
#[derive(Clone, Copy, Debug)]
struct Edge {
    column: AppColumn,
    right: f32,
    width: f32,
}

/// The width of a column with room for the longest value in the user's units.
fn column_width(canvas: &Canvas<'_>, column: AppColumn, units: UnitFormat) -> f32 {
    const LONGEST: f64 = 1023.5;
    const KIB: f64 = 1024.0;
    let longest = match column {
        AppColumn::Memory | AppColumn::DedicatedMemory | AppColumn::SharedMemory => {
            memory_text(units, (LONGEST * KIB * KIB * KIB) as u64)
        }
        AppColumn::Transferred | AppColumn::DiskTotal => units.bytes(888_800_000),
        AppColumn::DiskRead | AppColumn::DiskWrite | AppColumn::DiskBoth => {
            disk_rate(888_800_000.0, units)
        }
        AppColumn::Download | AppColumn::Upload => units.rate(888_800_000.0 / 8.0),
        _ => return width(column),
    };
    let needed = canvas.width_of(&longest, data_strong(text::TABLE)) + space::SM;
    width(column).max(needed)
}

/// Values that do not belong to a single application.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Totals {
    pub units: UnitFormat,
    /// Memory visible to the operating system, for the share column.
    pub memory: Option<u64>,
}

/// One application or process, as a row needs it.
#[derive(Clone, Copy)]
struct Item<'a> {
    usage: &'a Usage,
    pid: u32,
    children: Option<usize>,
}

impl Item<'_> {
    /// The value to sort by, or `None` if it was not measured.
    fn value(&self, column: AppColumn) -> Option<f64> {
        let gpu = self.usage.gpu.value();
        let network = self.usage.network.value();
        match column {
            AppColumn::Name => None,
            AppColumn::Cpu => self.usage.cpu.value().map(|value| f64::from(*value)),
            AppColumn::Memory | AppColumn::MemoryShare => Some(self.usage.memory as f64),
            AppColumn::Threads => self.usage.threads.value().map(|value| f64::from(*value)),
            AppColumn::Children => self.children.map(|count| count as f64),
            AppColumn::Gpu => gpu?.percent.value().map(|value| f64::from(*value)),
            AppColumn::Engine => gpu?.engine.map(|engine| engine as u8 as f64),
            AppColumn::DedicatedMemory => gpu?.dedicated.value().map(|value| *value as f64),
            AppColumn::SharedMemory => gpu?.shared.value().map(|value| *value as f64),
            AppColumn::Download => network?.rate.value().map(|rate| rate.received),
            AppColumn::Upload => network?.rate.value().map(|rate| rate.transmitted),
            AppColumn::Transferred => {
                let network = network?;
                Some(*network.received.value()? as f64 + *network.transmitted.value()? as f64)
            }
            AppColumn::Connections => network?.connections.value().map(|value| f64::from(*value)),
            AppColumn::DiskRead => self.usage.disk_read.value().copied(),
            AppColumn::DiskWrite => self.usage.disk_write.value().copied(),
            AppColumn::DiskBoth => {
                Some(self.usage.disk_read.value()? + self.usage.disk_write.value()?)
            }
            AppColumn::DiskTotal => {
                let usage = self.usage;
                Some(
                    *usage.disk_read_total.value()? as f64
                        + *usage.disk_write_total.value()? as f64,
                )
            }
            AppColumn::Pid => Some(f64::from(self.pid)),
        }
    }

    fn text(&self, column: AppColumn, totals: Totals) -> Option<String> {
        let units = totals.units;
        if column == AppColumn::Engine {
            let engine = self.usage.gpu.value()?.engine?;
            return Some(engine_name(engine).to_owned());
        }
        let value = self.value(column)?;
        // A zero is written without a decimal, so that it stands out from a small value.
        let decimal = |value: f64| {
            if value == 0.0 {
                "0".to_owned()
            } else {
                format!("{value:.1}")
            }
        };
        Some(match column {
            AppColumn::Name | AppColumn::Engine => return None,
            AppColumn::Cpu | AppColumn::Gpu => decimal(value),
            AppColumn::MemoryShare => {
                let total = totals.memory.filter(|total| *total > 0)?;
                format!("{}%", decimal(value / total as f64 * 100.0))
            }
            AppColumn::Memory | AppColumn::DedicatedMemory | AppColumn::SharedMemory => {
                memory_text(units, value as u64)
            }
            AppColumn::Transferred | AppColumn::DiskTotal => units.bytes(value as u64),
            AppColumn::Download
            | AppColumn::Upload
            | AppColumn::DiskRead
            | AppColumn::DiskWrite
            | AppColumn::DiskBoth
                if value == 0.0 =>
            {
                "0".to_owned()
            }
            AppColumn::DiskRead | AppColumn::DiskWrite | AppColumn::DiskBoth => {
                disk_rate(value, units)
            }
            AppColumn::Download | AppColumn::Upload => units.rate(value),
            AppColumn::Threads | AppColumn::Children | AppColumn::Connections | AppColumn::Pid => {
                format!("{value:.0}")
            }
        })
    }
}

fn app_item(app: &Application) -> Item<'_> {
    Item {
        usage: &app.usage,
        pid: app.root.pid,
        children: Some(app.child_count()),
    }
}

/// Moves the keyboard focus to the table.
pub(crate) fn focus_table(ui: &egui::Ui) {
    let id = ui.scope_id().with("application-table");
    ui.memory_mut(|memory| memory.request_focus(id));
}

/// Which row is meant, independent of its position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RowId {
    pub app: ProcessKey,
    /// A process of the application, or `None` for the application itself.
    pub member: Option<ProcessKey>,
}

/// A visible row, as indexes into the application list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    app: usize,
    member: Option<usize>,
}

/// What the user did in the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TableOutput {
    /// The application to inspect.
    pub open: Option<ProcessKey>,
    /// The application or process to close, after a question.
    pub end: Option<RowId>,
    pub sort_changed: bool,
}

/// State that outlives a sample. Rows are identified by process, never by position.
pub(crate) struct TableState {
    pub sort: AppColumn,
    pub descending: bool,
    pub search: String,
    pub selected: Option<RowId>,
    expanded: HashSet<ProcessKey>,
    /// The order of applications in the last frame, kept while the pointer is over the table.
    order: Vec<ProcessKey>,
    pointer_inside: bool,
    scroll_to_selected: bool,
    focus_search: bool,
    /// egui still remembers the previous table with this identity until these are done.
    reset_search: bool,
    reset_scroll: bool,
}

impl TableState {
    pub fn new(sort: AppColumn, descending: bool) -> Self {
        Self {
            sort,
            descending,
            search: String::new(),
            selected: None,
            expanded: HashSet::new(),
            order: Vec::new(),
            pointer_inside: false,
            scroll_to_selected: false,
            focus_search: false,
            reset_search: true,
            reset_scroll: true,
        }
    }

    /// Sorts by `column`, or reverses the order if it is already sorted by it.
    pub fn click_header(&mut self, column: AppColumn) {
        if self.sort == column {
            self.descending = !self.descending;
        } else {
            self.sort_by(column);
        }
        self.order.clear();
    }

    /// Sorts by `column` in its natural order: names from A to Z, and everything else from the
    /// largest value.
    pub fn sort_by(&mut self, column: AppColumn) {
        self.sort = column;
        self.descending = !matches!(column, AppColumn::Name | AppColumn::Pid);
        self.order.clear();
    }

    fn compare(&self, a: (&Item<'_>, &str), b: (&Item<'_>, &str)) -> Ordering {
        let by_name = || a.1.to_lowercase().cmp(&b.1.to_lowercase());
        let direction = |order: Ordering| {
            if self.descending {
                order.reverse()
            } else {
                order
            }
        };
        if self.sort == AppColumn::Name {
            return direction(by_name());
        }
        // Missing values come last in both directions, so they never look smallest or largest.
        match (a.0.value(self.sort), b.0.value(self.sort)) {
            (Some(a), Some(b)) => direction(a.total_cmp(&b)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then_with(|| b.0.usage.memory.cmp(&a.0.usage.memory))
        .then_with(by_name)
        .then_with(|| a.0.pid.cmp(&b.0.pid))
    }

    /// The rows to show: applications that match the search, in order, with the processes of
    /// expanded ones beneath them.
    fn rows(&mut self, apps: &[Application], names: &Names) -> Vec<Row> {
        let labels: Vec<String> = apps.iter().map(|app| names.name(app)).collect();
        let search = self.search.trim().to_lowercase();
        let mut shown: Vec<usize> = (0..apps.len())
            .filter(|index| {
                search.is_empty()
                    || labels[*index].to_lowercase().contains(&search)
                    || apps[*index].name.to_lowercase().contains(&search)
                    || apps[*index]
                        .members
                        .iter()
                        .any(|member| member.key.pid.to_string() == search)
            })
            .collect();
        shown.sort_by(|a, b| {
            self.compare(
                (&app_item(&apps[*a]), &labels[*a]),
                (&app_item(&apps[*b]), &labels[*b]),
            )
        });
        if self.pointer_inside && !self.order.is_empty() {
            // The sort is stable, so applications that were not listed yet stay in value order
            // after the others.
            let places: HashMap<_, _> = self
                .order
                .iter()
                .enumerate()
                .map(|(place, key)| (*key, place))
                .collect();
            shown.sort_by_key(|index| {
                places
                    .get(&apps[*index].root)
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        self.order = shown.iter().map(|index| apps[*index].root).collect();

        let mut rows = Vec::with_capacity(shown.len());
        for index in shown {
            let app = &apps[index];
            rows.push(Row {
                app: index,
                member: None,
            });
            if app.child_count() > 0 && self.expanded.contains(&app.root) {
                let mut members: Vec<usize> = (0..app.members.len()).collect();
                let item = |index: usize| Item {
                    usage: &app.members[index].usage,
                    pid: app.members[index].key.pid,
                    children: None,
                };
                members.sort_by(|a, b| {
                    self.compare(
                        (&item(*a), &app.members[*a].name),
                        (&item(*b), &app.members[*b].name),
                    )
                });
                rows.extend(members.into_iter().map(|member| Row {
                    app: index,
                    member: Some(member),
                }));
            }
        }
        rows
    }

    fn id(apps: &[Application], row: Row) -> RowId {
        let app = &apps[row.app];
        RowId {
            app: app.root,
            member: row.member.map(|index| app.members[index].key),
        }
    }

    /// Expands or collapses a group. The selection moves to the group if its row disappears.
    fn toggle(&mut self, app: ProcessKey) {
        if !self.expanded.remove(&app) {
            self.expanded.insert(app);
        } else if let Some(selected) = &mut self.selected
            && selected.app == app
        {
            selected.member = None;
        }
    }

    /// Handles a key. Returns an application to open.
    fn press(&mut self, key: Key, rows: &[RowId], page: usize) -> Option<ProcessKey> {
        let current = self
            .selected
            .and_then(|selected| rows.iter().position(|row| *row == selected));
        let last = rows.len().checked_sub(1)?;
        let next = match key {
            Key::ArrowDown => current.map_or(0, |index| (index + 1).min(last)),
            Key::ArrowUp => current.map_or(0, |index| index.saturating_sub(1)),
            Key::PageDown => current.map_or(0, |index| (index + page).min(last)),
            Key::PageUp => current.map_or(0, |index| index.saturating_sub(page)),
            Key::Home => 0,
            Key::End => last,
            Key::Enter => {
                return self
                    .selected
                    .filter(|_| current.is_some())
                    .map(|row| row.app);
            }
            Key::ArrowRight => {
                if let Some(selected) = self.selected {
                    self.expanded.insert(selected.app);
                }
                return None;
            }
            Key::ArrowLeft => {
                if let Some(selected) = &mut self.selected {
                    let app = selected.app;
                    selected.member = None;
                    self.expanded.remove(&app);
                    self.scroll_to_selected = true;
                }
                return None;
            }
            _ => return None,
        };
        self.selected = Some(rows[next]);
        self.scroll_to_selected = true;
        None
    }
}

/// Everything a table needs besides its state.
pub(crate) struct TableView<'a> {
    pub apps: &'a [Application],
    pub columns: &'a [Column],
    pub totals: Totals,
    pub names: &'a mut Names,
    pub catalog: Option<&'a dyn AppCatalog>,
    pub row_height: f32,
    /// A line after the last application, such as traffic of unknown origin.
    pub last_row: Option<(&'a str, Vec<(AppColumn, String)>)>,
    /// Applications whose memory has kept growing, with an explanation.
    pub growth: &'a dyn Fn(ProcessKey) -> Option<String>,
    pub empty: &'a str,
    /// The rows are processes of one application: they have no icons, no search and nothing
    /// to open.
    pub processes: bool,
    /// Whether a process can be offered for closing.
    pub may_end: MayEnd<'a>,
}

impl TableView<'_> {
    fn may_end(&self, row: Row) -> bool {
        let app = &self.apps[row.app];
        match row.member {
            None => (self.may_end)(app.root, &app.name),
            Some(index) => (self.may_end)(app.members[index].key, &app.members[index].name),
        }
    }
}

/// Draws the search box, the header and the rows from `canvas.y` down to `bottom`.
pub(crate) fn table(
    canvas: &mut Canvas<'_>,
    bottom: f32,
    state: &mut TableState,
    mut view: TableView<'_>,
) -> TableOutput {
    let mut output = TableOutput::default();
    if !view.processes {
        search_box(canvas, state);
    }

    // Column limits are window widths, which include the border.
    let table_width = canvas.rect.width() + 2.0 * stroke::HAIRLINE;
    let mut columns: Vec<(Column, f32)> = view
        .columns
        .iter()
        .filter(|column| table_width >= f32::from(column.min_table_width))
        .map(|column| {
            (
                *column,
                column_width(canvas, column.kind, view.totals.units),
            )
        })
        .collect();
    let room = canvas.right() - canvas.left() - MIN_NAME_WIDTH;
    // More decimals need wider columns, so there may be room for fewer of them.
    while columns.iter().map(|(_, width)| width).sum::<f32>() > room
        && let Some(index) = columns
            .iter()
            .rposition(|(column, _)| column.min_table_width > 0)
    {
        columns.remove(index);
    }
    // Right edges, from the last column to the first.
    let mut edges = Vec::with_capacity(columns.len());
    let mut x = canvas.right();
    for (column, width) in columns.iter().rev() {
        edges.push(Edge {
            column: column.kind,
            right: x,
            width: *width,
        });
        x -= width;
    }
    edges.reverse();
    let name_right = x - space::XS;
    output.sort_changed = header(canvas, state, &edges, name_right, view.processes);

    let body = Rect::from_min_max(
        pos2(canvas.rect.left(), canvas.y),
        pos2(canvas.rect.right(), bottom.max(canvas.y)),
    );
    canvas.y = body.bottom();
    if !state.search.trim().is_empty() {
        // Names are looked up for rows on screen, but a search has to know all of them.
        for app in view.apps {
            view.names.get(canvas.ui.ctx(), view.catalog, app.root);
        }
    }
    let rows = state.rows(view.apps, view.names);
    let ids: Vec<RowId> = rows
        .iter()
        .map(|row| TableState::id(view.apps, *row))
        .collect();

    // The whole table is one stop for the Tab key, and arrow keys move within it.
    let table_id = canvas.ui.scope_id().with("application-table");
    let focus = canvas
        .ui
        .interact(body, table_id, Sense::focusable_noninteractive());
    let by_key = reaches_table(canvas.ui);
    if by_key {
        focus.request_focus();
        // Otherwise the same key would move the focus on.
        canvas
            .ui
            .memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
    }
    if focus.has_focus() {
        keep_arrow_keys(canvas.ui, table_id, true);
        if state
            .selected
            .is_none_or(|selected| !ids.contains(&selected))
            && focus.gained_focus()
            && !by_key
        {
            state.selected = ids.first().copied();
        }
        let page = ((body.height() / view.row_height) as usize).max(1);
        let pressed: Vec<Key> = canvas.ui.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                })
                .collect()
        });
        for key in pressed {
            let open = state.press(key, &ids, page).filter(|_| !view.processes);
            output.open = open.or(output.open);
            if key == Key::Delete {
                let selected = ids.iter().position(|id| Some(*id) == state.selected);
                output.end = selected
                    .filter(|index| view.may_end(rows[*index]))
                    .map(|index| ids[index]);
            }
        }
        let typed = typed_text(canvas.ui);
        if !typed.trim().is_empty() && !view.processes {
            state.search.push_str(&typed);
            state.focus_search = true;
        }
    }
    let spoken = state
        .selected
        .and_then(|selected| ids.iter().position(|id| *id == selected))
        .map_or_else(
            || format!("Applications, {} rows", rows.len()),
            |index| {
                format!(
                    "Applications, row {} of {}: {}",
                    index + 1,
                    rows.len(),
                    row_text(&view, rows[index], &edges)
                )
            },
        );
    focus.widget_info(|| WidgetInfo::labeled(Role::Table, true, &spoken));

    if rows.is_empty() && view.last_row.is_none() {
        let message = if state.search.trim().is_empty() {
            view.empty.to_owned()
        } else {
            format!("No application matches \"{}\"", state.search.trim())
        };
        let area = canvas.clipped(
            pos2(canvas.left(), body.top() + space::XXL),
            canvas.right() - canvas.left(),
            &message,
            data_font(text::TABLE),
            canvas.p.text_secondary,
        );
        canvas.describe(area, "empty", &message);
        return output;
    }

    let total_rows = rows.len() + usize::from(view.last_row.is_some());
    let selected_index = state
        .selected
        .and_then(|selected| ids.iter().position(|id| *id == selected));
    let scroll_to = std::mem::take(&mut state.scroll_to_selected)
        .then_some(selected_index)
        .flatten();
    let row_height = view.row_height;
    let (rect, p, table_focused) = (canvas.rect, canvas.p, focus.has_focus());
    let mut clicked: Option<(RowId, RowClick)> = None;
    canvas
        .ui
        .scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.spacing_mut().scroll = egui::style::ScrollStyle::floating();
            let mut area = ScrollArea::vertical()
                .id_salt("rows")
                .auto_shrink(false)
                // Otherwise it would reach over what follows if there is little room.
                .min_scrolled_height(0.0);
            if std::mem::take(&mut state.reset_scroll) {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show_viewport(ui, |ui, viewport| {
                let height = row_height * total_rows as f32;
                ui.set_height(height);
                let top = ui.max_rect().top();
                if let Some(index) = scroll_to {
                    let y = top + index as f32 * row_height;
                    ui.scroll_to_rect(
                        Rect::from_min_size(pos2(rect.left(), y), vec2(1.0, row_height)),
                        None,
                    );
                }
                let first = (viewport.top() / row_height).max(0.0) as usize;
                let end = ((viewport.bottom() / row_height).ceil() as usize).min(total_rows);
                let visible = first..end.max(first);
                for index in visible {
                    let line = Rect::from_min_size(
                        pos2(rect.left(), top + index as f32 * row_height),
                        vec2(rect.width(), row_height),
                    );
                    let row_canvas = Canvas {
                        ui: &mut *ui,
                        p,
                        rect,
                        y: line.top(),
                    };
                    let Some(row) = rows.get(index) else {
                        if let Some((name, cells)) = &view.last_row {
                            draw_last_row(&row_canvas, line, name, cells, &edges, name_right);
                        }
                        continue;
                    };
                    let selected = selected_index == Some(index);
                    let click = draw_row(
                        &row_canvas,
                        line,
                        *row,
                        &mut view,
                        state,
                        &edges,
                        name_right,
                        (selected, selected && table_focused),
                    );
                    if let Some(click) = click {
                        clicked = Some((TableState::id(view.apps, *row), click));
                    }
                }
            });
        });
    if let Some((id, click)) = clicked {
        state.selected = Some(id);
        canvas
            .ui
            .memory_mut(|memory| memory.request_focus(table_id));
        match click {
            RowClick::Toggle => state.toggle(id.app),
            RowClick::End => output.end = Some(id),
            RowClick::Menu => {}
            RowClick::Open if view.processes => {}
            RowClick::Open => output.open = Some(id.app),
        }
    }
    state.pointer_inside = canvas.ui.rect_contains_pointer(body);
    output
}

/// Whether a key was pressed that means the table, while nothing else has the focus. This is so
/// right after an overlay has opened.
fn reaches_table(ui: &egui::Ui) -> bool {
    ui.memory(|memory| memory.focused().is_none())
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.input(|input| {
            input.events.iter().any(|event| match event {
                egui::Event::Text(text) => !text.trim().is_empty(),
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    modifiers.is_none()
                        && matches!(
                            key,
                            Key::ArrowDown
                                | Key::ArrowUp
                                | Key::PageDown
                                | Key::PageUp
                                | Key::Home
                                | Key::End
                        )
                }
                _ => false,
            })
        })
}

fn search_box(canvas: &mut Canvas<'_>, state: &mut TableState) {
    let rect = Rect::from_min_max(
        pos2(canvas.left(), canvas.y),
        pos2(canvas.right(), canvas.y + SEARCH_HEIGHT),
    );
    let p = canvas.p;
    canvas.ui.painter().rect_stroke(
        rect,
        radius::CONTROL,
        Stroke::new(stroke::HAIRLINE, p.border_strong),
        egui::StrokeKind::Inside,
    );
    icon(
        canvas.ui.painter(),
        Icon::Search,
        rect.min + vec2(8.0, 6.0),
        14.0,
        p.text_tertiary,
    );
    let field = Rect::from_min_max(rect.min + vec2(28.0, 0.0), rect.max - vec2(26.0, 0.0));
    let id = canvas.ui.scope_id().with("search");
    if std::mem::take(&mut state.reset_search) {
        // Otherwise undo would bring back what was searched for before.
        TextEditState::default().store(canvas.ui.ctx(), id);
    }
    if std::mem::take(&mut state.focus_search) {
        // Before the field is drawn, so that it takes what is typed in this frame.
        canvas.ui.memory_mut(|memory| memory.request_focus(id));
        // Continue after the letters that started the search.
        let mut edit = TextEditState::load(canvas.ui.ctx(), id).unwrap_or_default();
        let end = egui::text::CCursor::new(state.search.chars().count());
        edit.cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        edit.store(canvas.ui.ctx(), id);
    }
    let response = canvas.ui.put(
        field,
        TextEdit::singleline(&mut state.search)
            .id(id)
            .hint_text(
                egui::RichText::new("Search applications")
                    .font(data_font(text::TABLE))
                    .color(p.text_tertiary),
            )
            .font(data_font(text::TABLE))
            .align(egui::Align2::LEFT_CENTER)
            .margin(egui::Margin::ZERO)
            .frame(egui::Frame::NONE)
            .desired_width(field.width()),
    );
    canvas.ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label("Search applications");
    });
    if response.has_focus() {
        focus_ring(canvas.ui.painter(), rect, p);
        if canvas.ui.input(|input| input.key_pressed(Key::ArrowDown)) {
            let table = canvas.ui.scope_id().with("application-table");
            canvas.ui.memory_mut(|memory| memory.request_focus(table));
        }
    }
    if !state.search.is_empty() {
        let clear =
            Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(24.0, 24.0));
        if canvas
            .icon_button(clear, Icon::Close, "Clear search", None)
            .clicked()
        {
            state.search.clear();
        }
    }
    canvas.y = rect.bottom() + space::XS;
}

fn header(
    canvas: &mut Canvas<'_>,
    state: &mut TableState,
    edges: &[Edge],
    name_right: f32,
    processes: bool,
) -> bool {
    let p = canvas.p;
    let (top, center) = (canvas.y, canvas.y + HEADER_HEIGHT / 2.0);
    let mut changed = false;
    let name = Edge {
        column: AppColumn::Name,
        right: name_right,
        width: name_right - canvas.left() + 2.0,
    };
    for Edge {
        column,
        right,
        width,
    } in std::iter::once(name).chain(edges.iter().copied())
    {
        let left = right - width + 2.0;
        let cell = Rect::from_min_max(pos2(left, top), pos2(right, top + HEADER_HEIGHT));
        let sorted = state.sort == column;
        let direction = match (sorted, state.descending) {
            (false, _) => "",
            (true, true) => ", sorted from high to low",
            (true, false) => ", sorted from low to high",
        };
        let id = canvas.ui.scope_id().with(("header", column));
        let response = canvas.ui.interact(cell, id, Sense::click());
        response.widget_info(|| {
            // A selected state would make it a switch on Windows. The name says how it is sorted.
            let name = format!("{}{direction}", spoken_title(column));
            WidgetInfo::labeled(Role::ColumnHeader, true, name)
        });
        if response.has_focus() {
            focus_ring(canvas.ui.painter(), cell, p);
        }
        let (font, color) = if sorted {
            (data_strong(text::TABLE), p.text)
        } else if response.hovered() {
            (data_font(text::TABLE), p.text)
        } else {
            (data_font(text::TABLE), p.text_secondary)
        };
        let label = match column {
            AppColumn::DedicatedMemory => "VRAM",
            AppColumn::Name if processes => "Process",
            _ => title(column),
        };
        let label = if column == AppColumn::Name {
            canvas.text(pos2(left, center), Align2::LEFT_CENTER, label, font, color)
        } else {
            canvas.text(
                pos2(right, center),
                Align2::RIGHT_CENTER,
                label,
                font,
                color,
            )
        };
        if sorted {
            // A mark above the label, so that its position never moves.
            let x = label.center().x;
            let (tip, base) = if state.descending {
                (top + 3.5, top + 0.5)
            } else {
                (top + 0.5, top + 3.5)
            };
            canvas.ui.painter().add(egui::Shape::convex_polygon(
                vec![pos2(x - 4.0, base), pos2(x + 4.0, base), pos2(x, tip)],
                p.text,
                Stroke::NONE,
            ));
        }
        if response.on_hover_text(spoken_title(column)).clicked() {
            state.click_header(column);
            changed = true;
        }
    }
    canvas.y = top + HEADER_HEIGHT;
    canvas.rule(canvas.y, p.border);
    canvas.y += 1.0;
    changed
}

/// What a process of `app` is called: its role where that is known.
pub(crate) fn member_name<'a>(app: &Application, member: &'a Member) -> &'a str {
    match (&member.role, member.key == app.root) {
        (Reading::Available(role), _) => role_name(*role),
        (_, true) => role_name(ProcessRole::Main),
        _ => plain_name(&member.name),
    }
}

fn row_name(view: &TableView<'_>, row: Row) -> String {
    let app = &view.apps[row.app];
    match row.member {
        None if view.processes => app.name.to_string(),
        None => view.names.name(app),
        Some(index) => member_name(app, &app.members[index]).to_owned(),
    }
}

fn row_item<'a>(view: &TableView<'a>, row: Row) -> Item<'a> {
    let app = &view.apps[row.app];
    match row.member {
        None => app_item(app),
        Some(index) => Item {
            usage: &app.members[index].usage,
            pid: app.members[index].key.pid,
            children: None,
        },
    }
}

/// The row as one sentence, for assistive technology.
fn row_text(view: &TableView<'_>, row: Row, edges: &[Edge]) -> String {
    let item = row_item(view, row);
    let mut sentence = row_name(view, row);
    for Edge { column, .. } in edges {
        let value = item
            .text(*column, view.totals)
            .unwrap_or_else(|| "not reported".to_owned());
        sentence.push_str(&format!(", {} {value}", spoken_title(*column)));
    }
    sentence
}

/// What a click on a row asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowClick {
    /// Show or hide the processes of a group.
    Toggle,
    /// Inspect the application.
    Open,
    /// Ask whether to close it.
    End,
    /// Its menu opened.
    Menu,
}

/// Draws one row. Returns what was clicked.
#[expect(clippy::too_many_arguments)]
fn draw_row(
    canvas: &Canvas<'_>,
    line: Rect,
    row: Row,
    view: &mut TableView<'_>,
    state: &TableState,
    edges: &[Edge],
    name_right: f32,
    (selected, focused): (bool, bool),
) -> Option<RowClick> {
    let p = canvas.p;
    let app = &view.apps[row.app];
    let key = TableState::id(view.apps, row);
    // Rows take clicks but are not stops for the Tab key.
    let response = canvas
        .ui
        .interact(line, canvas.ui.scope_id().with(("row", key)), Sense::CLICK);
    let painter = canvas.ui.painter();
    if selected {
        painter.rect_filled(line, 0.0, p.selected);
    } else if response.hovered() {
        painter.rect_filled(line, 0.0, p.hover);
    }
    if focused {
        focus_ring(painter, line.shrink2(vec2(4.0, 3.0)), p);
    }
    painter.hline(
        line.x_range(),
        line.bottom().round() - 0.5,
        Stroke::new(stroke::HAIRLINE, p.grid),
    );
    let center = line.center().y;
    let main = row.member.is_none();
    let color = if main { p.text } else { p.text_secondary };

    let mut click = response.clicked().then_some(RowClick::Open);
    if main && app.child_count() > 0 {
        let open = state.expanded.contains(&app.root);
        let hit = Rect::from_min_size(
            pos2(line.left() + 4.0, line.top()),
            vec2(26.0, line.height()),
        );
        let chevron = canvas.ui.interact(
            hit,
            canvas.ui.scope_id().with(("expand", app.root)),
            Sense::CLICK,
        );
        chevron.widget_info(|| {
            WidgetInfo::selected(
                Role::DisclosureTriangle,
                true,
                open,
                format!("Processes of {}", row_name(view, row)),
            )
        });
        if chevron.clicked() {
            click = Some(RowClick::Toggle);
        }
        icon(
            painter,
            if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            pos2(canvas.left(), center - 6.0),
            icon_size::SMALL,
            if chevron.hovered() {
                p.text
            } else {
                p.text_tertiary
            },
        );
    }
    if main && !view.processes {
        let tile = Rect::from_center_size(pos2(canvas.left() + 26.0, center), vec2(16.0, 16.0));
        view.names.draw_icon(canvas, view.catalog, app, tile);
    }

    let name = row_name(view, row);
    let may_end = view.may_end(row);
    // The pointer leaves the row itself when it reaches the button.
    let end_button = may_end && (selected || canvas.ui.rect_contains_pointer(line));
    let name_right = if end_button {
        let size = END_BUTTON.min(line.height());
        let rect = Rect::from_min_size(
            pos2(name_right - size, center - size / 2.0),
            vec2(size, size),
        );
        // One process alone cannot be asked politely.
        let verb = if main && !view.processes {
            "Close"
        } else {
            "End"
        };
        if end_program_button(canvas, rect, key, &format!("{verb} {name}")) {
            click = Some(RowClick::End);
        }
        rect.left() - space::XS
    } else {
        name_right
    };

    // Child count and growth mark go after the name, so reserve their width first.
    let count = (main
        && app.child_count() > 0
        && !edges.iter().any(|edge| edge.column == AppColumn::Children))
    .then(|| app.child_count().to_string());
    let growth = main.then(|| (view.growth)(app.root)).flatten();
    let reserved = count.as_ref().map_or(0.0, |count| {
        canvas.width_of(count, data_font(text::TABLE)) + space::SM
    }) + if growth.is_some() { 16.0 } else { 0.0 };
    let name_left = canvas.left() + if view.processes { 0.0 } else { 40.0 };
    let label = canvas.clipped(
        pos2(name_left, center),
        name_right - name_left - reserved,
        &name,
        data_font(text::TABLE),
        color,
    );
    let mut x = label.right() + space::SM;
    if let Some(count) = &count {
        let rect = canvas.text(
            pos2(x, center),
            Align2::LEFT_CENTER,
            count,
            data_font(text::TABLE),
            if selected {
                p.text_secondary
            } else {
                p.text_tertiary
            },
        );
        x = rect.right() + space::XS;
    }
    if let Some(growth) = &growth {
        let mark = Rect::from_min_size(pos2(x, center - 6.0), vec2(12.0, 12.0));
        icon(painter, Icon::Up, mark.min, 12.0, p.warning);
        canvas
            .describe(mark, ("growth", app.root), growth)
            .on_hover_text(growth);
    }

    let item = row_item(view, row);
    for Edge { column, right, .. } in edges {
        let Some(text) = item.text(*column, view.totals) else {
            continue;
        };
        let strong = main && *column == state.sort;
        canvas.text(
            pos2(*right, center),
            Align2::RIGHT_CENTER,
            text,
            if strong {
                data_strong(text::TABLE)
            } else {
                data_font(text::TABLE)
            },
            color,
        );
    }

    let sentence = row_text(view, row, edges);
    response.widget_info(|| WidgetInfo::selected(Role::Row, true, selected, &sentence));
    if response.secondary_clicked() {
        click = Some(RowClick::Menu);
    }
    if may_end || !view.processes {
        response.context_menu(|ui| {
            if !view.processes && ui.button("Show details").clicked() {
                click = Some(RowClick::Open);
            }
            let label = if main && !view.processes {
                "Close program…"
            } else {
                "End process…"
            };
            let end = ui.add_enabled(may_end, egui::Button::new(label));
            if end
                .on_disabled_hover_text("This computer needs it to work")
                .clicked()
            {
                click = Some(RowClick::End);
            }
        });
    }
    // At the right end, so that it leaves the names of the neighbors readable.
    let mut details = egui::Tooltip::for_enabled(&response);
    details.popup = details
        .popup
        .align(egui::RectAlign::BOTTOM_END)
        .align_alternatives(&[egui::RectAlign::TOP_END]);
    details.show(|ui| tooltip(ui, view, row, &name));
    click
}

/// The button that leads to the question whether to close the program of a row.
fn end_program_button(canvas: &Canvas<'_>, rect: Rect, row: RowId, label: &str) -> bool {
    let p = canvas.p;
    let id = canvas.ui.scope_id().with(("end", row));
    let response = canvas.ui.interact(rect, id, Sense::CLICK);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let color = if response.hovered() {
        canvas
            .ui
            .painter()
            .rect_filled(rect, radius::CONTROL, p.selected);
        p.text
    } else {
        p.text_tertiary
    };
    let corner = rect.center() - vec2(icon_size::SMALL, icon_size::SMALL) / 2.0;
    icon(
        canvas.ui.painter(),
        Icon::Close,
        corner,
        icon_size::SMALL,
        color,
    );
    response.on_hover_text(label).clicked()
}

/// Everything known about a row, including values that have no column or no room.
fn tooltip(ui: &mut egui::Ui, view: &TableView<'_>, row: Row, name: &str) {
    let item = row_item(view, row);
    let units = view.totals.units;
    // As low as possible, because it covers other rows.
    ui.style_mut().override_font_id = Some(data_font(text::TABLE));
    ui.spacing_mut().interact_size.y = 0.0;
    ui.spacing_mut().item_spacing.y = space::HAIR;
    ui.strong(name);
    egui::Grid::new("row-details").show(ui, |ui| {
        let mut line = |label: &str, value: Option<String>| {
            ui.weak(label);
            ui.label(value.unwrap_or_else(|| "Not reported".to_owned()));
            ui.end_row();
        };
        line("Process ID", Some(item.pid.to_string()));
        line(
            "Memory, shared pages included",
            Some(memory_text(units, item.usage.resident_memory)),
        );
        line(
            "Private memory",
            item.usage
                .private_memory
                .value()
                .map(|bytes| memory_text(units, *bytes)),
        );
        for column in view.columns {
            if !matches!(column.kind, AppColumn::Memory | AppColumn::Pid)
                && !(column.kind == AppColumn::Engine && item.usage.gpu.value().is_some())
                && !(column.kind == AppColumn::Children && item.children.is_none())
            {
                line(
                    spoken_title(column.kind),
                    item.text(column.kind, view.totals),
                );
            }
        }
    });
}

fn draw_last_row(
    canvas: &Canvas<'_>,
    line: Rect,
    name: &str,
    cells: &[(AppColumn, String)],
    edges: &[Edge],
    name_right: f32,
) {
    let p = canvas.p;
    let center = line.center().y;
    let tile = Rect::from_center_size(pos2(canvas.left() + 26.0, center), vec2(16.0, 16.0));
    letter_tile(canvas.ui, tile, "?", p);
    let left = canvas.left() + 40.0;
    canvas.clipped(
        pos2(left, center),
        name_right - left,
        name,
        data_font(text::TABLE),
        p.text_secondary,
    );
    let mut sentence = name.to_owned();
    for (column, text) in cells {
        if let Some(Edge { right, .. }) = edges.iter().find(|edge| edge.column == *column) {
            canvas.text(
                pos2(*right, center),
                Align2::RIGHT_CENTER,
                text,
                data_font(text::TABLE),
                p.text_secondary,
            );
        }
        sentence.push_str(&format!(", {} {text}", spoken_title(*column)));
    }
    canvas.describe(line, "last-row", &sentence);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use slothbar_core::applications::Member;

    use super::*;

    fn key(pid: u32) -> ProcessKey {
        ProcessKey { pid, start: 1 }
    }

    fn usage(cpu: Option<f32>, memory: u64) -> Usage {
        Usage {
            cpu: Reading::from_option(cpu),
            memory,
            resident_memory: memory,
            private_memory: Reading::unsupported(),
            threads: Reading::unsupported(),
            disk_read: Reading::unsupported(),
            disk_write: Reading::unsupported(),
            disk_read_total: Reading::unsupported(),
            disk_write_total: Reading::unsupported(),
            gpu: Reading::unsupported(),
            network: Reading::unsupported(),
        }
    }

    fn app(pid: u32, name: &str, cpu: Option<f32>, children: u32) -> Application {
        let name: Arc<str> = name.into();
        Application {
            root: key(pid),
            started_at: None,
            name: Arc::clone(&name),
            usage: usage(cpu, 100),
            members: (0..=children)
                .map(|child| Member {
                    key: key(pid + child),
                    started_at: None,
                    name: Arc::clone(&name),
                    role: Reading::unsupported(),
                    usage: usage(Some(child as f32), 10),
                })
                .collect(),
        }
    }

    fn listed(state: &mut TableState, apps: &[Application]) -> Vec<u32> {
        state
            .rows(apps, &Names::default())
            .into_iter()
            .map(|row| TableState::id(apps, row))
            .map(|id| id.member.unwrap_or(id.app).pid)
            .collect()
    }

    fn cpu_table() -> TableState {
        TableState::new(AppColumn::Cpu, true)
    }

    #[test]
    fn missing_values_come_last_in_both_directions() {
        let apps = [
            app(10, "a", Some(1.0), 0),
            app(20, "b", None, 0),
            app(30, "c", Some(9.0), 0),
        ];
        let mut state = cpu_table();
        assert_eq!(listed(&mut state, &apps), [30, 10, 20]);
        state.click_header(AppColumn::Cpu);
        assert_eq!(listed(&mut state, &apps), [10, 30, 20]);
    }

    #[test]
    fn rows_hold_still_under_the_pointer_and_new_ones_go_last() {
        let mut state = cpu_table();
        let before = [app(10, "a", Some(9.0), 0), app(20, "b", Some(5.0), 0)];
        assert_eq!(listed(&mut state, &before), [10, 20]);
        state.pointer_inside = true;
        let after = [
            app(10, "a", Some(1.0), 0),
            app(20, "b", Some(5.0), 0),
            app(30, "c", Some(99.0), 0),
        ];
        assert_eq!(listed(&mut state, &after), [10, 20, 30]);
        state.pointer_inside = false;
        assert_eq!(listed(&mut state, &after), [30, 20, 10]);
    }

    #[test]
    fn selection_follows_the_application_when_rows_reorder() {
        let mut state = cpu_table();
        let before = [app(10, "a", Some(9.0), 0), app(20, "b", Some(5.0), 0)];
        let ids = |state: &mut TableState, apps: &[Application]| -> Vec<RowId> {
            let rows = state.rows(apps, &Names::default());
            rows.into_iter()
                .map(|row| TableState::id(apps, row))
                .collect()
        };
        let rows = ids(&mut state, &before);
        state.press(Key::ArrowDown, &rows, 5);
        assert_eq!(state.selected.map(|row| row.app.pid), Some(10));

        let after = [app(10, "a", Some(1.0), 0), app(20, "b", Some(5.0), 0)];
        let rows = ids(&mut state, &after);
        assert_eq!(state.press(Key::Enter, &rows, 5), Some(key(10)));
        // The next row down is counted from the new position.
        state.press(Key::ArrowUp, &rows, 5);
        assert_eq!(state.selected.map(|row| row.app.pid), Some(20));

        // Enter does nothing for an application that has exited.
        assert_eq!(state.press(Key::Enter, &rows[1..], 5), None);
    }

    #[test]
    fn groups_expand_and_a_hidden_selection_moves_to_the_group() {
        let apps = [app(10, "a", Some(9.0), 2), app(20, "b", Some(5.0), 0)];
        let mut state = cpu_table();
        state.toggle(key(10));
        assert_eq!(listed(&mut state, &apps), [10, 12, 11, 10, 20]);
        state.selected = Some(RowId {
            app: key(10),
            member: Some(key(12)),
        });
        state.toggle(key(10));
        assert_eq!(listed(&mut state, &apps), [10, 20]);
        assert_eq!(state.selected.and_then(|row| row.member), None);
    }

    #[test]
    fn search_finds_names_and_exact_process_ids() {
        let apps = [app(10, "Chrome.exe", None, 2), app(20, "code", None, 0)];
        let mut state = cpu_table();
        for (search, found) in [
            ("chr", vec![10]),
            ("12", vec![10]),
            ("1", vec![]),
            ("CO", vec![20]),
        ] {
            state.search = search.to_owned();
            assert_eq!(listed(&mut state, &apps), found, "{search}");
        }
    }

    #[test]
    fn missing_cells_are_blank_and_zero_is_written() {
        let totals = Totals {
            units: UnitFormat::default(),
            memory: Some(1000),
        };
        let zero = usage(Some(0.0), 106);
        let item = Item {
            usage: &zero,
            pid: 1,
            children: None,
        };
        assert_eq!(item.text(AppColumn::Cpu, totals).as_deref(), Some("0"));
        assert_eq!(item.text(AppColumn::Threads, totals), None);
        assert_eq!(item.text(AppColumn::Download, totals), None);
        assert_eq!(
            item.text(AppColumn::MemoryShare, totals).as_deref(),
            Some("10.6%")
        );
    }

    #[test]
    fn only_the_windows_suffix_is_removed() {
        assert_eq!(plain_name("chrome.EXE"), "chrome");
        assert_eq!(plain_name("node.js"), "node.js");
        assert_eq!(plain_name(".exe"), ".exe");
        assert_eq!(plain_name("é.é"), "é.é");
    }
}
