//! The strip: small layered windows above free parts of the taskbar, or a floating widget.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeId, TreeInfo,
    TreeUpdate,
};
use accesskit_windows::{Adapter, QueuedEvents};
use slothbar_core::layout::{Metric, Placement};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, HDC, SelectObject,
};
use windows::Win32::System::Threading::AttachThreadInput;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB,
    VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, EVENT_OBJECT_CREATE,
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_REORDER,
    EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, GA_ROOT, GW_HWNDPREV, GW_OWNER, GWL_EXSTYLE,
    GWLP_HWNDPARENT, GetAncestor, GetForegroundWindow, GetWindow, GetWindowLongW,
    GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IsWindow, LoadCursorW,
    MA_NOACTIVATE, OBJID_WINDOW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    ULW_ALPHA, UpdateLayeredWindow, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP,
    WM_CAPTURECHANGED, WM_CONTEXTMENU, WM_DPICHANGED, WM_GETOBJECT, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP,
    WM_SETFOCUS, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WindowFromPoint,
};
use windows::core::w;

use super::desktop::{self, Desktop, FoundTaskbar, Surveyor};
use super::recovery::Recovery;
use super::thread::{
    Command, MENU, SURVEYED, ShellThread, TIMER_RAISE, TIMER_REFRESH, TIMER_SURVEY, module, post,
    register, set_timer, with_state,
};
use super::tray::{Bitmap, bitmap_info};
use super::util::Com;
use crate::geometry::{Edge, Rect};
use crate::strip::{SegmentRequest, plan};
use crate::surface::{Arrangement, Look, Pointing, Strip, StripContent, StripEvent, Target};
use crate::tray::Wake;
use crate::{Monitor, ShellError, ShellEvent};

/// Assistive technology asked for an action: the target's index in `wparam`, and in `lparam`
/// whether to focus instead of activating.
const ACTION: u32 = WM_APP + 16;
/// Keyboard focus may have changed.
const FOCUS: u32 = WM_APP + 17;

/// Several measurements finish together, so one update covers them.
const REFRESH_DELAY: Duration = Duration::from_millis(50);
/// Lets a burst of changes on the taskbar settle before looking at it again.
const SURVEY_DELAY: Duration = Duration::from_millis(250);
/// Looks at the taskbar this often even if nothing reported a change.
const SURVEY_INTERVAL: Duration = Duration::from_secs(5);
/// After another window became active, the taskbar can come forward a little later, without an
/// event. Task View does that. So the strip looks again this often, for this long.
const RAISE_DELAY: Duration = Duration::from_millis(15);
const RAISE_PERIOD: Duration = Duration::from_millis(1500);
/// Space between groups, and around them, in points.
const MARGIN: f32 = 4.0;
/// Space between the floating widget and the corner of the work area, in points.
const FLOATING_MARGIN: f32 = 12.0;
/// A pointer movement this long, in points, is a drag and not a click.
const DRAG_DISTANCE: f32 = 4.0;

/// What the application side and the shell thread share.
pub(super) struct StripShared {
    events: Mutex<VecDeque<StripEvent>>,
    refresh_pending: AtomicBool,
    wake: Wake,
}

impl StripShared {
    fn push(&self, event: StripEvent) {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(event);
        (self.wake)();
    }
}

struct WindowsStrip {
    thread: Arc<ShellThread>,
    shared: Arc<StripShared>,
}

pub(super) fn create(
    content: Box<dyn StripContent>,
    wake: Wake,
) -> Result<Box<dyn Strip>, ShellError> {
    let thread = ShellThread::shared()?;
    let shared = Arc::new(StripShared {
        events: Mutex::default(),
        refresh_pending: AtomicBool::new(false),
        wake,
    });
    thread.send(Command::AddStrip(content, Arc::clone(&shared)));
    Ok(Box::new(WindowsStrip { thread, shared }))
}

impl Strip for WindowsStrip {
    fn refresher(&self) -> Wake {
        // The caller may keep the function longer than the strip.
        let (thread, shared) = (Arc::downgrade(&self.thread), Arc::clone(&self.shared));
        Arc::new(move || {
            // The shell thread clears the flag before it reads the content, so nothing is missed.
            if !shared.refresh_pending.swap(true, Ordering::AcqRel)
                && let Some(thread) = thread.upgrade()
            {
                thread.send(Command::RefreshStrip);
            }
        })
    }

    fn poll(&mut self) -> Vec<StripEvent> {
        self.shared
            .events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect()
    }

    fn return_focus(&self) {
        self.thread.send(Command::ReturnFocus);
    }
}

impl Drop for WindowsStrip {
    fn drop(&mut self) {
        self.thread.send(Command::RemoveStrip);
    }
}

/// Where a surface should be and what it should show.
struct Wanted {
    groups: Vec<usize>,
    level: usize,
    look: Look,
    /// For a taskbar, its exact bounds. For the floating widget only the corner, if the user
    /// chose one.
    place: Place,
    monitor: Monitor,
    visible: bool,
}

#[derive(Clone, Copy)]
enum Place {
    Taskbar {
        bounds: Rect,
        window: isize,
    },
    Floating {
        corner: Option<(i32, i32)>,
        on_top: bool,
    },
}

impl Place {
    const fn is_floating(self) -> bool {
        matches!(self, Self::Floating { .. })
    }

    /// Whether it stays in front of other windows. The strip always does, or the taskbar would
    /// cover it.
    const fn is_on_top(self) -> bool {
        !matches!(self, Self::Floating { on_top: false, .. })
    }

    /// The taskbar that a window here belongs to. Windows lifts its taskbar above every ordinary
    /// window while Start, Search or a flyout is open, and takes along only what belongs to it.
    fn owner(self) -> Option<HWND> {
        match self {
            Self::Taskbar { window, .. } => Some(HWND(window as *mut _)),
            Self::Floating { .. } => None,
        }
    }
}

fn register_class() {
    register(&WNDCLASSW {
        style: CS_DBLCLKS,
        lpfnWndProc: Some(procedure),
        hInstance: module(),
        // SAFETY: a system cursor needs no module and is never destroyed.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: w!("SlothBarStrip"),
        ..WNDCLASSW::default()
    });
}

/// One window with one picture.
struct Surface {
    window: HWND,
    wanted: Wanted,
    bounds: Rect,
    targets: Vec<Target>,
    /// What the current picture was drawn from.
    drawn: Option<(u64, Vec<usize>, usize, Look, Pointing)>,
    pointing: Pointing,
    pressed: Option<Metric>,
    drag: Option<Drag>,
    shown: bool,
    /// Whether the window is in front of others now.
    on_top: bool,
    /// Whether the window belongs to its taskbar.
    attached: bool,
    adapter: Adapter,
}

struct Drag {
    from: POINT,
    corner: (i32, i32),
    moving: bool,
}

pub(super) struct StripHost {
    controller: HWND,
    content: Box<dyn StripContent>,
    shared: Arc<StripShared>,
    desktop: Option<Desktop>,
    surfaces: Vec<Surface>,
    /// Hidden windows that belong to a taskbar. While Windows has lifted the taskbar, a new window
    /// cannot join it, so the next strip there takes one of these.
    spare: Vec<Surface>,
    /// Until when the strip watches closely whether the taskbar covers it.
    raise_until: Instant,
    displaced: Vec<Placement>,
    /// The corner after a drag, until the application has saved it.
    dragged_to: Option<[i32; 2]>,
    full_screen: Option<String>,
    recovery: Recovery,
    surveyed_at: Instant,
    scout: Sender<()>,
    foreground_hook: Hook,
    shell_hooks: Vec<Hook>,
    focus_before: HWND,
    /// [`StripEvent::Approached`] was sent.
    approached: bool,
    raised: Vec<QueuedEvents>,
}

impl StripHost {
    pub(super) fn new(
        controller: HWND,
        content: Box<dyn StripContent>,
        shared: Arc<StripShared>,
    ) -> std::io::Result<Self> {
        register_class();
        let (scout, requests) = channel();
        let window = controller.0 as isize;
        std::thread::Builder::new()
            .name("taskbar".to_owned())
            .spawn(move || {
                let _com = Com::initialize();
                let surveyor = Surveyor::new();
                while requests.recv().is_ok() {
                    // Several requests need only one answer.
                    while requests.try_recv().is_ok() {}
                    if surveyor.glimpse() {
                        post(HWND(window as *mut _), SURVEYED, 0);
                    }
                    surveyor.survey();
                    post(HWND(window as *mut _), SURVEYED, 0);
                }
            })?;
        let mut host = Self {
            controller,
            content,
            shared,
            desktop: None,
            surfaces: Vec::new(),
            spare: Vec::new(),
            raise_until: Instant::now(),
            displaced: Vec::new(),
            dragged_to: None,
            full_screen: None,
            recovery: Recovery::default(),
            surveyed_at: Instant::now(),
            scout,
            foreground_hook: Hook::new(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0, 0),
            shell_hooks: Vec::new(),
            focus_before: HWND::default(),
            approached: false,
            raised: Vec::new(),
        };
        if host.foreground_hook.0.is_invalid() {
            tracing::warn!("changes of the active window are noticed late");
        }
        host.survey();
        Ok(host)
    }

    pub(super) fn take_raised(&mut self) -> Vec<QueuedEvents> {
        std::mem::take(&mut self.raised)
    }

    pub(super) fn refresh_soon(&self) {
        set_timer(self.controller, TIMER_REFRESH, REFRESH_DELAY);
    }

    pub(super) fn survey_soon(&self) {
        set_timer(self.controller, TIMER_SURVEY, SURVEY_DELAY);
    }

    /// Asks the other thread to look at the taskbar.
    pub(super) fn survey(&mut self) {
        self.surveyed_at = Instant::now();
        let _ = self.scout.send(());
    }

    /// Takes the new description of the desktop.
    pub(super) fn surveyed(&mut self) {
        let Some(mut desktop) = desktop::latest().clone() else {
            return;
        };
        // If Explorer is busy, what was there a moment ago is the best guess.
        if let Some(previous) = &self.desktop {
            for found in &mut desktop.taskbars {
                let known = previous.taskbars.iter().find(|known| {
                    known.mapped
                        && known.window == found.window
                        && known.taskbar.bounds == found.taskbar.bounds
                });
                if let Some(known) = known.filter(|_| !found.mapped) {
                    *found = known.clone();
                }
            }
        }
        let again = self
            .recovery
            .observe(Instant::now(), self.desktop.as_ref(), &desktop);
        if let Some(delay) = again {
            set_timer(self.controller, TIMER_SURVEY, delay);
        }
        let windows = |desktop: &Desktop| -> Vec<isize> {
            desktop.taskbars.iter().map(|found| found.window).collect()
        };
        let same_shell = self
            .desktop
            .as_ref()
            .is_some_and(|known| windows(known) == windows(&desktop));
        self.desktop = Some(desktop);
        if !same_shell {
            self.watch_shell();
        }
        self.refresh();
    }

    /// Explorer has made new taskbars.
    pub(super) fn shell_restarted(&mut self) {
        self.recovery.restarted(Instant::now());
        self.watch_shell();
    }

    /// Listens to changes on the taskbars. The hooks run in this process only.
    fn watch_shell(&mut self) {
        self.shell_hooks.clear();
        let Some(desktop) = &self.desktop else { return };
        let mut watched = Vec::new();
        for found in &desktop.taskbars {
            let mut process = 0;
            // SAFETY: `process` is writable. A closed window gives zero, which is skipped.
            let thread = unsafe {
                GetWindowThreadProcessId(HWND(found.window as *mut _), Some(&raw mut process))
            };
            if thread == 0 || watched.contains(&thread) {
                continue;
            }
            watched.push(thread);
            for (first, last) in [
                (EVENT_OBJECT_CREATE, EVENT_OBJECT_REORDER),
                (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            ] {
                self.shell_hooks
                    .push(Hook::new(first, last, process, thread));
            }
        }
    }

    /// Something happened to a window of the shell, or another window became active.
    fn observed(&mut self, event: u32, window: HWND) {
        match event {
            EVENT_SYSTEM_FOREGROUND => {
                self.check_full_screen();
                self.raise_until = Instant::now() + RAISE_PERIOD;
                self.stay_in_front();
                // A program that starts or closes usually changes the active window.
                self.survey_soon();
            }
            EVENT_OBJECT_LOCATIONCHANGE => {
                if self.follow(window) {
                    self.arrange();
                }
            }
            EVENT_OBJECT_REORDER => self.raise(),
            _ => self.survey_soon(),
        }
    }

    /// Moves the known regions along when a taskbar slides in or out. Returns whether it did.
    fn follow(&mut self, window: HWND) -> bool {
        let Some(desktop) = &mut self.desktop else {
            return false;
        };
        let Some(found) = desktop
            .taskbars
            .iter_mut()
            .find(|found| found.window == window.0 as isize)
        else {
            return false;
        };
        let Some(bounds) = desktop::window_rect(window) else {
            return false;
        };
        let known = found.taskbar.bounds;
        if bounds == known {
            return false;
        }
        set_timer(self.controller, TIMER_SURVEY, SURVEY_DELAY);
        if (bounds.width, bounds.height) != (known.width, known.height) {
            return false;
        }
        let (x, y) = (bounds.x - known.x, bounds.y - known.y);
        let slide = |rect: &mut Rect| {
            rect.x += x;
            rect.y += y;
        };
        let taskbar = &mut found.taskbar;
        slide(&mut taskbar.bounds);
        taskbar.occupied.iter_mut().for_each(slide);
        taskbar.apps.iter_mut().for_each(slide);
        taskbar.notifications.iter_mut().for_each(slide);
        true
    }

    fn check_full_screen(&mut self) {
        let covered = self.desktop.as_ref().and_then(desktop::full_screen);
        if covered != self.full_screen {
            self.full_screen = covered;
            super::thread::report(ShellEvent::FullScreenChanged);
            self.arrange();
        }
    }

    /// Reads the content again and shows it.
    pub(super) fn refresh(&mut self) {
        self.shared.refresh_pending.store(false, Ordering::Release);
        self.check_taskbars();
        // A game can switch to full screen without a change of the active window.
        self.full_screen = self.desktop.as_ref().and_then(desktop::full_screen);
        self.arrange();
        self.raise();
    }

    /// Notices what no event reported. This only reads rectangles unless something changed.
    fn check_taskbars(&mut self) {
        let known: Vec<_> = self.desktop.as_ref().map_or_else(Vec::new, |desktop| {
            let taskbars = desktop.taskbars.iter();
            taskbars
                .map(|found| (HWND(found.window as *mut _), found.taskbar.bounds))
                .collect()
        });
        let mut outdated = self.surveyed_at.elapsed() >= SURVEY_INTERVAL;
        for (window, bounds) in known {
            let now = desktop::window_rect(window);
            outdated |=
                now.is_none_or(|now| (now.width, now.height) != (bounds.width, bounds.height));
            self.follow(window);
        }
        if outdated {
            self.survey();
        }
    }

    /// Decides where everything goes and brings the windows in line.
    fn arrange(&mut self) {
        let Some(desktop) = self.desktop.take() else {
            return;
        };
        let arrangement = self.content.update();
        let recalled = self.recovery.recall(Instant::now(), &desktop);
        let wanted = self.wanted(recalled.as_ref().unwrap_or(&desktop), &arrangement);
        self.reconcile(wanted, &arrangement);
        self.desktop = Some(desktop);
    }

    fn wanted(&mut self, desktop: &Desktop, arrangement: &Arrangement) -> Vec<Wanted> {
        let Some(primary_monitor) = desktop
            .monitors
            .iter()
            .find(|monitor| monitor.primary)
            .or(desktop.monitors.first())
        else {
            return Vec::new();
        };
        let on = |monitor: &Monitor| {
            desktop
                .taskbars
                .iter()
                .find(|found| found.taskbar.monitor == monitor.id)
        };
        let now = Instant::now();
        let held = |monitor: &Monitor| {
            self.recovery.holds(now, &monitor.id)
                && !self.recovery.recalls(now, desktop, &monitor.id)
        };
        let primary_held = held(primary_monitor);
        let primary = on(primary_monitor).or(desktop.taskbars.first());
        let secondary_monitor = desktop
            .monitors
            .iter()
            .filter(|monitor| !monitor.primary)
            .filter(|monitor| {
                arrangement
                    .secondary_monitor
                    .as_ref()
                    .is_none_or(|chosen| *chosen == monitor.id)
            })
            .find(|monitor| held(monitor) || on(monitor).is_some());
        let secondary_held = secondary_monitor.is_some_and(held);
        let secondary = secondary_monitor.and_then(on).filter(|found| found.mapped);

        let mut wanted = Vec::new();
        let mut floating = Vec::new();
        for (found, is_held, is_secondary) in [
            (primary, primary_held, false),
            (secondary, secondary_held, true),
        ] {
            let groups: Vec<usize> = (0..arrangement.groups.len())
                .filter(|group| {
                    let elsewhere = arrangement.groups[*group] == Placement::SecondaryMonitor;
                    // Without that display, its metrics go to the primary one.
                    (elsewhere && (secondary.is_some() || secondary_held)) == is_secondary
                })
                .collect();
            if is_held {
                // The floating widget does not need a taskbar.
                floating.extend(
                    groups
                        .into_iter()
                        .filter(|group| arrangement.groups[*group] == Placement::Floating),
                );
                continue;
            }
            let monitor = found.and_then(|found| {
                desktop
                    .monitors
                    .iter()
                    .find(|monitor| monitor.id == found.taskbar.monitor)
            });
            let (Some(found), Some(monitor)) = (found.filter(|found| found.mapped), monitor) else {
                floating.extend(groups);
                continue;
            };
            let look = look(desktop, found, monitor);
            let requests: Vec<_> = groups
                .iter()
                .map(|group| SegmentRequest {
                    placement: arrangement.groups[*group],
                    lengths: self.content.lengths(*group, &look),
                })
                .collect();
            let margin = (MARGIN * monitor.scale).round() as i32;
            let plan = plan(&found.taskbar, &requests, margin);
            let rebuilds = self.recovery.rebuilds(now, desktop, &monitor.id);
            floating.extend(
                plan.floating
                    .iter()
                    .map(|request| groups[*request])
                    .filter(|group| !rebuilds || arrangement.groups[*group] == Placement::Floating),
            );
            let visible = self.full_screen.as_ref() != Some(&monitor.id)
                && slid_out(found.taskbar.bounds, monitor.bounds);
            for placed in plan.placed {
                wanted.push(Wanted {
                    groups: vec![groups[placed.request]],
                    level: placed.level,
                    look,
                    place: Place::Taskbar {
                        bounds: placed.rect,
                        window: found.window,
                    },
                    monitor: monitor.clone(),
                    visible,
                });
            }
        }

        let displaced: Vec<_> = floating
            .iter()
            .map(|group| arrangement.groups[*group])
            .filter(|placement| *placement != Placement::Floating)
            .collect();
        let rebuilding = desktop
            .monitors
            .iter()
            .any(|monitor| self.recovery.rebuilds(now, desktop, &monitor.id));
        if displaced != self.displaced && !primary_held && !secondary_held && !rebuilding {
            self.displaced.clone_from(&displaced);
            self.shared.push(StripEvent::Displaced(displaced.clone()));
        }
        if !floating.is_empty() {
            floating.sort_unstable();
            let corner = self.dragged_to.or(arrangement.floating.position);
            if self.dragged_to == arrangement.floating.position {
                self.dragged_to = None;
            }
            let points = primary_monitor.scale;
            let corner = corner.map(|corner| {
                let [x, y] = corner.map(|value| (value as f32 * points).round() as i32);
                (x, y)
            });
            let monitor = corner
                .and_then(|(x, y)| {
                    let corner = Rect::new(x, y, 1, 1);
                    desktop
                        .monitors
                        .iter()
                        .find(|monitor| monitor.bounds.overlaps(corner))
                })
                .unwrap_or(primary_monitor);
            let only_displaced = displaced.len() == floating.len();
            wanted.push(Wanted {
                groups: floating,
                level: 0,
                look: Look {
                    scale: monitor.scale,
                    theme: desktop.theme,
                    edge: None,
                    thickness: 0,
                },
                place: Place::Floating {
                    corner,
                    on_top: arrangement.floating.always_on_top || only_displaced,
                },
                monitor: monitor.clone(),
                // Metrics that the user put here stay visible over a game. Those that only lost
                // their place on the taskbar do not appear over it.
                visible: !(only_displaced && self.full_screen.as_ref() == Some(&monitor.id)),
            });
        }
        wanted
    }

    fn reconcile(&mut self, wanted: Vec<Wanted>, arrangement: &Arrangement) {
        let mut old = std::mem::take(&mut self.surfaces);
        self.spare.retain(|surface| exists(surface.window));
        for wanted in wanted {
            // The next survey finds the taskbar that follows one that is gone.
            if wanted.place.owner().is_some_and(|taskbar| !exists(taskbar)) {
                continue;
            }
            let same = old.iter().position(|surface| surface.can_become(&wanted));
            let surface = match same {
                Some(index) => {
                    let mut surface = old.swap_remove(index);
                    surface.wanted = wanted;
                    Some(surface)
                }
                None => {
                    let spare = self
                        .spare
                        .iter()
                        .position(|surface| surface.can_replace(&wanted));
                    match spare {
                        Some(index) => Some(self.spare.swap_remove(index).reused(wanted)),
                        None => Surface::new(wanted)
                            .map_err(|error| tracing::warn!(%error, "no strip window"))
                            .ok(),
                    }
                }
            };
            if let Some(mut surface) = surface {
                surface.draw(&mut *self.content, arrangement.revision, &mut self.raised);
                self.surfaces.push(surface);
            }
        }
        for mut surface in old {
            if surface.attached && exists(surface.window) {
                surface.show(false);
                self.spare.push(surface);
            }
        }
        // Whatever else was left closes its window here, so a change never leaves duplicates.
    }

    /// Looks again and again for a while whether the taskbar covers the strip.
    pub(super) fn stay_in_front(&mut self) {
        self.raise();
        if Instant::now() < self.raise_until {
            set_timer(self.controller, TIMER_RAISE, RAISE_DELAY);
        }
    }

    /// Keeps the strip above the taskbar, which comes forward when the user clicks it or opens
    /// Task View.
    fn raise(&mut self) {
        for surface in &mut self.surfaces {
            surface.attach();
            if surface.shown && surface.is_covered() {
                surface.set_order(HWND_TOPMOST);
            }
        }
    }

    pub(super) fn return_focus(&self) {
        // SAFETY: a window that has closed is detected first, and the call fails without effect if
        // SlothBar is not in front.
        unsafe {
            if exists(self.focus_before) {
                let _ = SetForegroundWindow(self.focus_before);
            }
        }
    }

    /// Remembers which program to go back to.
    fn note_focus(&mut self) {
        // SAFETY: the function has no requirements.
        let active = unsafe { GetForegroundWindow() };
        if !is_own_overlay(active) {
            self.focus_before = active;
        }
    }

    /// Moves the keyboard to the first metric, or back if it is on the strip already. Returns
    /// whether there was a metric to move to.
    pub(super) fn focus_by_shortcut(&mut self) -> bool {
        self.note_focus();
        // SAFETY: the function has no requirements.
        let active = unsafe { GetForegroundWindow() };
        if self.surfaces.iter().any(|surface| surface.window == active) {
            self.return_focus();
            return true;
        }
        let first = self
            .surfaces
            .iter()
            .filter(|surface| surface.shown)
            .find_map(|surface| Some((surface.window, surface.targets.first()?.metric)));
        if let Some((window, metric)) = first {
            self.focus(window, metric);
        }
        first.is_some()
    }

    /// Does the same as a click on a metric. Returns whether it is on the desktop.
    pub(super) fn open_by_shortcut(&mut self, metric: Metric) -> bool {
        self.note_focus();
        let window = self
            .surfaces
            .iter()
            .filter(|surface| surface.shown)
            .find(|surface| surface.targets.iter().any(|target| target.metric == metric))
            .map(|surface| surface.window);
        if let Some(window) = window {
            self.activate(window, metric);
        }
        window.is_some()
    }

    fn activate(&mut self, window: HWND, metric: Metric) {
        tracing::trace!(target: "slothbar::timing", "a metric was chosen on the strip");
        self.note_focus();
        let Some(surface) = self
            .surfaces
            .iter()
            .find(|surface| surface.window == window)
        else {
            return;
        };
        let Some(target) = surface
            .targets
            .iter()
            .find(|target| target.metric == metric)
        else {
            return;
        };
        let monitor = surface.wanted.monitor.clone();
        let edge = surface.wanted.look.edge.unwrap_or_else(|| {
            let middle = surface.bounds.y + surface.bounds.height / 2;
            if middle < monitor.bounds.y + monitor.bounds.height / 2 {
                Edge::Top
            } else {
                Edge::Bottom
            }
        });
        self.shared.push(StripEvent::Activated {
            metric,
            // The widget stays above overlays, so one that started at the metric could be partly
            // covered by the rest of the widget.
            anchor: if surface.wanted.place.is_floating() {
                surface.bounds
            } else {
                Rect {
                    x: surface.bounds.x + target.area.x,
                    y: surface.bounds.y + target.area.y,
                    ..target.area
                }
            },
            edge,
            monitor,
        });
    }

    /// Changes one surface, redraws it if needed, and returns what `change` returned.
    fn change<R>(&mut self, window: HWND, change: impl FnOnce(&mut Surface) -> R) -> Option<R> {
        let surface = self
            .surfaces
            .iter_mut()
            .find(|surface| surface.window == window)?;
        let result = change(surface);
        if let Some(revision) = surface.drawn.as_ref().map(|drawn| drawn.0) {
            surface.draw(&mut *self.content, revision, &mut self.raised);
        }
        Some(result)
    }

    /// Moves keyboard focus by one metric, across surfaces.
    fn move_focus(&mut self, window: HWND, forward: bool) {
        let stops: Vec<(HWND, Metric)> = self
            .surfaces
            .iter()
            .filter(|surface| surface.shown)
            .flat_map(|surface| {
                surface
                    .targets
                    .iter()
                    .map(|target| (surface.window, target.metric))
            })
            .collect();
        let focused = self
            .surfaces
            .iter()
            .find(|surface| surface.window == window)
            .and_then(|surface| surface.pointing.focused);
        let at = stops
            .iter()
            .position(|(owner, metric)| *owner == window && Some(*metric) == focused);
        let next = match at {
            Some(at) if forward => (at + 1) % stops.len(),
            Some(at) => (at + stops.len() - 1) % stops.len(),
            None => 0,
        };
        if let Some((owner, metric)) = stops.get(next) {
            self.focus(*owner, *metric);
        }
    }

    fn focus(&mut self, window: HWND, metric: Metric) {
        for surface in &mut self.surfaces {
            surface.pointing.focused = (surface.window == window).then_some(metric);
        }
        // SAFETY: the window belongs to this thread. The focus message arrives through the queue.
        unsafe {
            let _ = SetForegroundWindow(window);
        }
        self.redraw();
    }

    fn redraw(&mut self) {
        for surface in &mut self.surfaces {
            if let Some(revision) = surface.drawn.as_ref().map(|drawn| drawn.0) {
                surface.draw(&mut *self.content, revision, &mut self.raised);
            }
        }
    }

    fn key(&mut self, window: HWND, key: VIRTUAL_KEY) {
        // SAFETY: the function has no requirements.
        let shift = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
        match key {
            VK_LEFT | VK_UP => self.move_focus(window, false),
            VK_RIGHT | VK_DOWN => self.move_focus(window, true),
            VK_TAB => self.move_focus(window, !shift),
            VK_RETURN | VK_SPACE => {
                let focused = self.change(window, |surface| surface.pointing.focused);
                if let Some(metric) = focused.flatten() {
                    self.activate(window, metric);
                }
            }
            VK_ESCAPE => self.return_focus(),
            _ => {}
        }
    }
}

fn look(desktop: &Desktop, found: &FoundTaskbar, monitor: &Monitor) -> Look {
    let edge = found.taskbar.edge;
    let bounds = found.taskbar.bounds;
    Look {
        scale: monitor.scale,
        theme: desktop.theme,
        edge: Some(edge),
        thickness: if matches!(edge, Edge::Top | Edge::Bottom) {
            bounds.height
        } else {
            bounds.width
        },
    }
}

/// Whether at least half of a taskbar that hides itself is on its display.
fn slid_out(taskbar: Rect, monitor: Rect) -> bool {
    let overlap = |start: i32, end: i32, low: i32, high: i32| end.min(high) - start.max(low);
    let width = overlap(taskbar.x, taskbar.right(), monitor.x, monitor.right());
    let height = overlap(taskbar.y, taskbar.bottom(), monitor.y, monitor.bottom());
    width * 2 >= taskbar.width && height * 2 >= taskbar.height
}

/// Whether a window is the strip or an overlay, which closes when another one opens. SlothBar's
/// main window does not stay on top, so the focus can go back to it.
fn is_own_overlay(window: HWND) -> bool {
    let mut process = 0;
    // SAFETY: `process` is writable. A closed window leaves it zero and has no style.
    let style = unsafe {
        GetWindowThreadProcessId(window, Some(&raw mut process));
        GetWindowLongW(window, GWL_EXSTYLE)
    };
    process == std::process::id() && style.cast_unsigned() & WS_EX_TOPMOST.0 != 0
}

fn exists(window: HWND) -> bool {
    // SAFETY: the function accepts any value.
    unsafe { IsWindow(Some(window)) }.as_bool()
}

/// Whether `first` is in front of `second`.
fn is_above(first: HWND, second: HWND) -> bool {
    let mut window = second;
    // The limit only guards against windows that change places during the walk.
    for _ in 0..1000 {
        // SAFETY: the function accepts any window and fails at the front of the list.
        match unsafe { GetWindow(window, GW_HWNDPREV) } {
            Ok(previous) if previous == first => return true,
            Ok(previous) if !previous.is_invalid() => window = previous,
            _ => return false,
        }
    }
    false
}

impl Surface {
    fn new(wanted: Wanted) -> windows::core::Result<Self> {
        // SAFETY: the class is registered, and the window is created on the thread that runs its
        // messages. It never takes the focus by itself and never appears in the task switcher.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                w!("SlothBarStrip"),
                w!("SlothBar"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module()),
                None,
            )
        }?;
        let adapter = Adapter::new(window, false, Actions(window.0 as isize));
        let mut surface = Self {
            window,
            wanted,
            bounds: Rect::new(0, 0, 0, 0),
            targets: Vec::new(),
            drawn: None,
            pointing: Pointing::default(),
            pressed: None,
            drag: None,
            shown: false,
            on_top: true,
            attached: false,
            adapter,
        };
        surface.attach();
        Ok(surface)
    }

    /// Makes the taskbar the owner of this window. Windows ignores that without an error while it
    /// has lifted the taskbar, for example when SlothBar is started from Start, so this is tried
    /// again until it worked.
    fn attach(&mut self) {
        let Some(taskbar) = self.wanted.place.owner().filter(|_| !self.attached) else {
            return;
        };
        // SAFETY: the window belongs to this thread, and a taskbar that is gone makes the calls
        // fail without effect.
        unsafe {
            SetWindowLongPtrW(self.window, GWLP_HWNDPARENT, taskbar.0 as isize);
            // Asked only now: a window that was lifted later reports no owner although it has one.
            if GetWindow(self.window, GW_OWNER).ok() != Some(taskbar) {
                return;
            }
            // An owner in another program joins the input of both threads. Then a click on Start
            // would wait for SlothBar if it was busy.
            let (own, explorer) = (
                GetWindowThreadProcessId(self.window, None),
                GetWindowThreadProcessId(taskbar, None),
            );
            if own != explorer {
                let separated = AttachThreadInput(own, explorer, false).as_bool();
                tracing::debug!(separated, "the strip belongs to the taskbar");
            }
        }
        self.attached = true;
        self.set_order(HWND_TOPMOST);
    }

    /// Whether this window can show `wanted`. It stays with its taskbar, and Windows closes both
    /// together, for example when Explorer ends.
    fn can_become(&self, wanted: &Wanted) -> bool {
        self.wanted.place.owner() == wanted.place.owner()
            && (wanted.place.is_floating() || self.wanted.groups == wanted.groups)
            && exists(self.window)
    }

    /// Whether this unused window can show `wanted` in place of a new one.
    fn can_replace(&self, wanted: &Wanted) -> bool {
        self.attached && self.wanted.place.owner() == wanted.place.owner() && exists(self.window)
    }

    /// The same window for other metrics, without anything left from before.
    fn reused(mut self, wanted: Wanted) -> Self {
        self.wanted = wanted;
        self.targets.clear();
        self.drawn = None;
        self.pointing = Pointing::default();
        self.pressed = None;
        self.drag = None;
        self
    }

    /// Brings the window in line with `wanted`, drawing only if the picture would differ.
    fn draw(
        &mut self,
        content: &mut dyn StripContent,
        revision: u64,
        raised: &mut Vec<QueuedEvents>,
    ) {
        if !self.wanted.visible {
            self.show(false);
            return;
        }
        let key = (
            revision,
            self.wanted.groups.clone(),
            self.wanted.level,
            self.wanted.look,
            self.pointing,
        );
        if self.drawn.as_ref() == Some(&key) {
            let bounds = self.position(self.bounds.width, self.bounds.height);
            if bounds != self.bounds {
                self.bounds = bounds;
                // SAFETY: the window belongs to this thread.
                let moved = unsafe {
                    SetWindowPos(
                        self.window,
                        None,
                        bounds.x,
                        bounds.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                };
                if let Err(error) = moved {
                    tracing::debug!(%error, "the strip did not move");
                }
            }
        } else {
            let picture = content.draw(
                &self.wanted.groups,
                self.wanted.level,
                &self.wanted.look,
                self.pointing,
            );
            if picture.width <= 0 || picture.height <= 0 {
                self.show(false);
                return;
            }
            let bounds = self.position(picture.width, picture.height);
            if let Err(error) = present(self.window, bounds, &picture.pixels) {
                tracing::debug!(%error, "the strip was not drawn");
                return;
            }
            self.bounds = bounds;
            self.targets = picture.targets;
            self.drawn = Some(key);
            let (targets, focused) = (&self.targets, self.pointing.focused);
            raised.extend(self.adapter.update_if_active(|| tree(targets, focused)));
        }
        self.show(true);
        if self.on_top != self.wanted.place.is_on_top() {
            self.put_in_order();
        }
    }

    fn position(&self, width: i32, height: i32) -> Rect {
        match self.wanted.place {
            Place::Taskbar { bounds, .. } => bounds,
            Place::Floating { corner, .. } => {
                if let Some(drag) = self.drag.as_ref().filter(|drag| drag.moving) {
                    return Rect::new(drag.corner.0, drag.corner.1, width, height);
                }
                let monitor = &self.wanted.monitor;
                let margin = (FLOATING_MARGIN * monitor.scale).round() as i32;
                let area = monitor.work_area;
                let (x, y) = corner.unwrap_or((
                    area.right() - width - margin,
                    area.bottom() - height - margin,
                ));
                // A display may have gone or shrunk since the user chose this place.
                Rect::new(x, y, width, height).moved_into(area)
            }
        }
    }

    fn show(&mut self, shown: bool) {
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        if shown {
            self.put_in_order();
        }
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = ShowWindow(self.window, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    /// Whether the taskbar is in front of this window.
    fn is_covered(&self) -> bool {
        let Some(taskbar) = self.wanted.place.owner() else {
            return false;
        };
        let middle = POINT {
            x: self.bounds.x + self.bounds.width / 2,
            y: self.bounds.y + self.bounds.height / 2,
        };
        // While Windows has lifted the taskbar, the order of the windows cannot be read, so what
        // is visible in the middle of the strip counts too.
        // SAFETY: both functions accept any point and any window.
        let visible = unsafe { GetAncestor(WindowFromPoint(middle), GA_ROOT) };
        visible == taskbar || is_above(taskbar, self.window)
    }

    fn put_in_order(&mut self) {
        self.on_top = self.wanted.place.is_on_top();
        self.set_order(if self.on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        });
    }

    fn set_order(&self, order: HWND) {
        // SAFETY: the window belongs to this thread.
        let result = unsafe {
            SetWindowPos(
                self.window,
                Some(order),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
        if let Err(error) = result {
            tracing::debug!(%error, "the strip did not come forward");
        }
    }

    fn metric_at(&self, (x, y): (i32, i32)) -> Option<Metric> {
        let point = Rect::new(x, y, 1, 1);
        self.targets
            .iter()
            .find(|target| target.area.overlaps(point))
            .map(|target| target.metric)
    }

    fn pointer_moved(&mut self, at: (i32, i32)) {
        if let Some(drag) = &mut self.drag {
            let now = desktop::cursor();
            let (x, y) = (now.x - drag.from.x, now.y - drag.from.y);
            let threshold = (DRAG_DISTANCE * self.wanted.look.scale) as i32;
            if drag.moving || x.abs() > threshold || y.abs() > threshold {
                if !drag.moving {
                    drag.moving = true;
                    self.pressed = None;
                    drag.corner = (self.bounds.x, self.bounds.y);
                }
                drag.corner.0 += x;
                drag.corner.1 += y;
                drag.from = now;
            }
            return;
        }
        if self.pointing.hovered.is_none() {
            let mut request = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.window,
                dwHoverTime: 0,
            };
            // SAFETY: the structure has its size set.
            unsafe {
                let _ = TrackMouseEvent(&raw mut request);
            }
        }
        self.pointing.hovered = self.metric_at(at);
    }

    fn pressed(&mut self, at: (i32, i32)) {
        self.pressed = self.metric_at(at);
        if self.wanted.place.is_floating() {
            self.drag = Some(Drag {
                from: desktop::cursor(),
                corner: (self.bounds.x, self.bounds.y),
                moving: false,
            });
            // SAFETY: the window belongs to this thread.
            unsafe { SetCapture(self.window) };
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread, and nothing refers to it afterwards.
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}

/// Sets a window's picture, position and size in one step.
fn present(window: HWND, bounds: Rect, rgba: &[u8]) -> windows::core::Result<()> {
    struct Context(HDC);
    impl Drop for Context {
        fn drop(&mut self) {
            // SAFETY: the original bitmap is selected again by then.
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }

    let info = bitmap_info(bounds.width, bounds.height);
    let mut bits = std::ptr::null_mut();
    let count = usize::try_from(bounds.width * bounds.height).unwrap_or(0);
    let (source, _) = rgba.as_chunks::<4>();
    if source.len() != count {
        return Err(windows::core::Error::empty());
    }
    let size = SIZE {
        cx: bounds.width,
        cy: bounds.height,
    };
    let position = POINT {
        x: bounds.x,
        y: bounds.y,
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..BLENDFUNCTION::default()
    };
    // SAFETY: the bitmap holds `count` pixels of 4 bytes, which was just checked. Every object is
    // released in reverse order, after the original bitmap is selected again.
    unsafe {
        let context = Context(CreateCompatibleDC(None));
        let bitmap = Bitmap(CreateDIBSection(
            Some(context.0),
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )?);
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), count);
        for (to, [red, green, blue, alpha]) in pixels.iter_mut().zip(source) {
            *to = [*blue, *green, *red, *alpha];
        }
        let original = SelectObject(context.0, bitmap.0.into());
        let result = UpdateLayeredWindow(
            window,
            None,
            Some(&raw const position),
            Some(&raw const size),
            Some(context.0),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&raw const blend),
            ULW_ALPHA,
        );
        SelectObject(context.0, original);
        result
    }
}

/// A listener for events in other processes. Windows delivers them to this thread's queue, and no
/// code enters the other process.
struct Hook(HWINEVENTHOOK);

impl Hook {
    fn new(first: u32, last: u32, process: u32, thread: u32) -> Self {
        // SAFETY: the callback is a static function, and an out-of-context hook needs no module.
        Self(unsafe {
            SetWinEventHook(
                first,
                last,
                None,
                Some(on_event),
                process,
                thread,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        })
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the hook was set on this thread.
            unsafe {
                let _ = UnhookWinEvent(self.0);
            }
        }
    }
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    // Parts of windows, such as the pointer or a scroll bar, do not matter.
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF.cast_signed() {
        return;
    }
    if !matches!(
        event,
        EVENT_SYSTEM_FOREGROUND
            | EVENT_OBJECT_CREATE
            | EVENT_OBJECT_DESTROY
            | EVENT_OBJECT_SHOW
            | EVENT_OBJECT_HIDE
            | EVENT_OBJECT_REORDER
            | EVENT_OBJECT_LOCATIONCHANGE
    ) {
        return;
    }
    with_state(|state| {
        if let Some(strip) = &mut state.strip {
            strip.observed(event, window);
        }
    });
}

/// The strip as assistive technology sees it: a toolbar with one button per metric.
fn tree(targets: &[Target], focused: Option<Metric>) -> TreeUpdate {
    const ROOT: NodeId = NodeId(0);
    let id = |index: usize| NodeId(index as u64 + 1);
    let mut root = Node::new(Role::Toolbar);
    root.set_label("SlothBar");
    root.set_children((0..targets.len()).map(id).collect::<Vec<_>>());
    let mut nodes = vec![(ROOT, root)];
    for (index, target) in targets.iter().enumerate() {
        let mut button = Node::new(Role::Button);
        button.set_label(target.name.as_str());
        button.set_bounds(accesskit::Rect {
            x0: target.area.x.into(),
            y0: target.area.y.into(),
            x1: target.area.right().into(),
            y1: target.area.bottom().into(),
        });
        button.add_action(Action::Click);
        button.add_action(Action::Focus);
        nodes.push((id(index), button));
    }
    let focus = targets
        .iter()
        .position(|target| Some(target.metric) == focused)
        .map_or(ROOT, id);
    TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(ROOT)),
        tree_id: TreeId::ROOT,
        focus,
    }
}

struct InitialTree(Vec<Target>, Option<Metric>);

impl ActivationHandler for InitialTree {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(tree(&self.0, self.1))
    }
}

/// Passes requests from assistive technology to the window's own thread.
struct Actions(isize);

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        let focus = match request.action {
            Action::Click => false,
            Action::Focus => true,
            _ => return,
        };
        let Some(index) = request.target_node.0.checked_sub(1) else {
            return;
        };
        let value = (index as usize) << 1 | usize::from(focus);
        post(HWND(self.0 as *mut _), ACTION, value);
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let with_strip = |action: &mut dyn FnMut(&mut StripHost)| {
        with_state(|state| {
            if let Some(strip) = &mut state.strip {
                action(strip);
            }
        });
    };
    match message {
        WM_GETOBJECT => {
            let answer = with_state(|state| {
                let strip = state.strip.as_mut()?;
                let surface = strip
                    .surfaces
                    .iter_mut()
                    .find(|surface| surface.window == window)?;
                let mut initial = InitialTree(surface.targets.clone(), surface.pointing.focused);
                surface
                    .adapter
                    .handle_wm_getobject(wparam, lparam, &mut initial)
            });
            // Converting the answer calls Windows, which can call back into this procedure.
            if let Some(answer) = answer.flatten() {
                return answer.into();
            }
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE.cast_signed() as isize),
        WM_MOUSEMOVE => {
            let at = desktop::point(lparam);
            with_strip(&mut |strip| {
                let on_metric = strip.change(window, |surface| {
                    surface.pointer_moved(at);
                    surface.pointing.hovered.is_some()
                });
                if on_metric == Some(true) && !std::mem::replace(&mut strip.approached, true) {
                    strip.shared.push(StripEvent::Approached);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_strip(&mut |strip| {
                strip.change(window, |surface| surface.pointing.hovered = None);
            });
            return LRESULT(0);
        }
        // The second press of a double click counts as a press like any other.
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let at = desktop::point(lparam);
            with_strip(&mut |strip| {
                strip.change(window, |surface| surface.pressed(at));
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let at = desktop::point(lparam);
            with_strip(&mut |strip| strip.released(window, at));
            // SAFETY: releases only what this thread captured. It sends a message to this
            // procedure, so no state is borrowed here.
            unsafe {
                let _ = ReleaseCapture();
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            with_strip(&mut |strip| {
                strip.change(window, |surface| surface.drag = None);
            });
            return LRESULT(0);
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            with_strip(&mut |strip| post(strip.controller, MENU, 0));
            return LRESULT(0);
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            post(window, FOCUS, 0);
            return LRESULT(0);
        }
        FOCUS => {
            // SAFETY: the function has no requirements.
            let focused = unsafe { GetFocus() } == window;
            with_strip(&mut |strip| strip.focus_changed(window, focused));
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(desktop::low_word(wparam));
            with_strip(&mut |strip| strip.key(window, key));
            return LRESULT(0);
        }
        ACTION => {
            let (index, focus) = (wparam.0 >> 1, wparam.0 & 1 == 1);
            with_strip(&mut |strip| {
                let metric = strip
                    .surfaces
                    .iter()
                    .find(|surface| surface.window == window)
                    .and_then(|surface| surface.targets.get(index))
                    .map(|target| target.metric);
                match metric {
                    Some(metric) if focus => strip.focus(window, metric),
                    Some(metric) => strip.activate(window, metric),
                    None => {}
                }
            });
            return LRESULT(0);
        }
        // The next survey finds the new scale. Letting Windows resize the window first would show
        // a stretched picture.
        WM_DPICHANGED => {
            with_strip(&mut |strip| strip.survey_soon());
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: these are the arguments this procedure was called with.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

impl StripHost {
    fn released(&mut self, window: HWND, at: (i32, i32)) {
        let points = self
            .desktop
            .as_ref()
            .and_then(|desktop| desktop.monitors.iter().find(|monitor| monitor.primary))
            .map_or(1.0, |monitor| monitor.scale);
        let mut clicked = None;
        let mut moved = None;
        self.change(window, |surface| {
            let dragged = surface.drag.take().filter(|drag| drag.moving);
            if let Some(drag) = dragged {
                let corner = [drag.corner.0, drag.corner.1];
                moved = Some(corner.map(|value| (value as f32 / points).round() as i32));
                surface.wanted.place = Place::Floating {
                    corner: Some(drag.corner),
                    on_top: true,
                };
            } else {
                let pressed = surface.pressed.take();
                clicked = surface
                    .metric_at(at)
                    .filter(|metric| Some(*metric) == pressed);
            }
        });
        if let Some(corner) = moved {
            self.dragged_to = Some(corner);
            self.shared.push(StripEvent::Moved(corner));
        }
        if let Some(metric) = clicked {
            self.activate(window, metric);
        }
    }

    fn focus_changed(&mut self, window: HWND, focused: bool) {
        let raised = self.change(window, |surface| {
            if !focused {
                surface.pointing.focused = None;
            } else if surface.pointing.focused.is_none() {
                surface.pointing.focused = surface.targets.first().map(|target| target.metric);
            }
            surface.adapter.update_window_focus_state(focused)
        });
        self.raised.extend(raised.flatten());
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SWP_SHOWWINDOW};

    use super::*;
    use crate::surface::{Picture, ShellTheme};

    struct Dot;

    impl StripContent for Dot {
        fn update(&mut self) -> Arrangement {
            Arrangement::default()
        }

        fn lengths(&mut self, _: usize, _: &Look) -> Vec<i32> {
            vec![1]
        }

        fn draw(&mut self, _: &[usize], _: usize, _: &Look, _: Pointing) -> Picture {
            Picture {
                width: 1,
                height: 1,
                pixels: vec![0; 4],
                targets: Vec::new(),
            }
        }
    }

    /// Fills the place of one strip.
    struct Filled;

    impl StripContent for Filled {
        fn update(&mut self) -> Arrangement {
            Arrangement::default()
        }

        fn lengths(&mut self, _: usize, _: &Look) -> Vec<i32> {
            vec![100]
        }

        fn draw(&mut self, _: &[usize], _: usize, _: &Look, _: Pointing) -> Picture {
            Picture {
                width: 100,
                height: 48,
                pixels: vec![255; 100 * 48 * 4],
                targets: Vec::new(),
            }
        }
    }

    fn wanted(place: Place) -> Wanted {
        let area = Rect::new(0, 0, 800, 600);
        Wanted {
            groups: vec![0],
            level: 0,
            look: Look {
                scale: 1.0,
                theme: ShellTheme::Dark,
                edge: None,
                thickness: 0,
            },
            place,
            monitor: Monitor {
                id: "display".to_owned(),
                bounds: area,
                work_area: area,
                scale: 1.0,
                primary: true,
            },
            visible: true,
        }
    }

    /// A window that stands in for a taskbar.
    fn taskbar() -> HWND {
        // SAFETY: the class belongs to Windows, and the window stays on this thread.
        unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST,
                // Unlike a label, it is found under the pointer.
                w!("Button"),
                w!("taskbar"),
                WS_POPUP,
                0,
                0,
                800,
                48,
                None,
                None,
                None,
                None,
            )
        }
        .expect("a window")
    }

    // Windows lifts its taskbar above every other window while Start is open. Only windows that
    // belong to the taskbar go with it.
    #[test]
    fn a_strip_belongs_to_its_taskbar_and_is_replaced_with_it() {
        register_class();
        let (first, second) = (taskbar(), taskbar());
        let on = |taskbar: HWND| {
            wanted(Place::Taskbar {
                bounds: Rect::new(0, 0, 100, 48),
                window: taskbar.0 as isize,
            })
        };
        let floating = || {
            wanted(Place::Floating {
                corner: None,
                on_top: true,
            })
        };
        let owner = |surface: &Surface| {
            // SAFETY: the window is open.
            unsafe { GetWindow(surface.window, GW_OWNER) }.unwrap_or_default()
        };
        let strip = Surface::new(on(first)).expect("a window");
        assert_eq!(owner(&strip), first);
        assert!(strip.attached);
        assert!(strip.can_become(&on(first)));
        assert!(!strip.can_become(&on(second)));
        assert!(!strip.can_become(&floating()));
        let widget = Surface::new(floating()).expect("a window");
        assert!(owner(&widget).is_invalid());
        assert!(widget.can_become(&floating()));
        // SAFETY: both windows belong to this thread.
        unsafe {
            DestroyWindow(first).expect("the taskbar closes");
            DestroyWindow(second).expect("the taskbar closes");
        }
        assert!(!strip.can_become(&on(first)));
        assert!(widget.can_become(&floating()));
    }

    #[test]
    fn a_strip_notices_that_the_taskbar_covers_it() {
        register_class();
        let taskbar = taskbar();
        let mut strip = Surface::new(wanted(Place::Taskbar {
            bounds: Rect::new(300, 200, 100, 48),
            window: taskbar.0 as isize,
        }))
        .expect("a window");
        // SAFETY: the window belongs to this thread.
        unsafe {
            SetWindowPos(
                taskbar,
                Some(HWND_TOPMOST),
                200,
                200,
                800,
                48,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
        .expect("the taskbar is shown");
        strip.draw(&mut Filled, 0, &mut Vec::new());
        assert!(!strip.is_covered());
        // Without its window, only the taskbar is left there.
        strip.show(false);
        assert!(strip.is_covered());
        strip.show(true);
        assert!(!strip.is_covered());
        // SAFETY: the window belongs to this thread.
        unsafe { DestroyWindow(taskbar) }.expect("the taskbar closes");
    }

    // While Windows has lifted the taskbar, a new window cannot join it and would stay covered.
    #[test]
    fn metrics_that_return_use_a_window_that_already_belongs_to_the_taskbar() {
        register_class();
        let taskbar = taskbar();
        let mut host = StripHost {
            controller: HWND::default(),
            content: Box::new(Filled),
            shared: Arc::new(StripShared {
                events: Mutex::default(),
                refresh_pending: AtomicBool::new(false),
                wake: Arc::new(|| {}),
            }),
            desktop: None,
            surfaces: Vec::new(),
            spare: Vec::new(),
            raise_until: Instant::now(),
            displaced: Vec::new(),
            dragged_to: None,
            full_screen: None,
            recovery: Recovery::default(),
            surveyed_at: Instant::now(),
            scout: channel().0,
            foreground_hook: Hook(HWINEVENTHOOK::default()),
            shell_hooks: Vec::new(),
            focus_before: HWND::default(),
            approached: false,
            raised: Vec::new(),
        };
        let strip = |group: usize| Wanted {
            groups: vec![group],
            ..wanted(Place::Taskbar {
                bounds: Rect::new(100 * group as i32, 0, 100, 48),
                window: taskbar.0 as isize,
            })
        };
        let visible = |window: HWND| {
            // SAFETY: the function accepts any window.
            unsafe { IsWindowVisible(window) }.as_bool()
        };
        let arrangement = Arrangement::default();
        host.reconcile(vec![strip(0), strip(1)], &arrangement);
        let windows = [host.surfaces[0].window, host.surfaces[1].window];
        host.surfaces[1].pointing.hovered = Some(Metric::Cpu);
        // There is no room for the second group for a moment.
        host.reconcile(vec![strip(0)], &arrangement);
        assert_eq!(host.surfaces.len(), 1);
        assert!(visible(windows[0]) && !visible(windows[1]));
        host.reconcile(vec![strip(0), strip(2)], &arrangement);
        assert_eq!(host.surfaces[1].window, windows[1]);
        assert_eq!(host.surfaces[1].wanted.groups, [2]);
        assert_eq!(host.surfaces[1].pointing, Pointing::default());
        assert!(host.spare.is_empty());
        assert!(visible(windows[0]) && visible(windows[1]));
        // SAFETY: the window belongs to this thread.
        unsafe { DestroyWindow(taskbar) }.expect("the taskbar closes");
        host.reconcile(Vec::new(), &arrangement);
        assert!(host.surfaces.is_empty() && host.spare.is_empty());
    }

    #[test]
    fn a_visible_widget_follows_the_setting_to_stay_on_top() {
        register_class();
        let place = |on_top| Place::Floating {
            corner: Some((0, 0)),
            on_top,
        };
        let mut surface = Surface::new(wanted(place(true))).expect("a window");
        for on_top in [true, false, true] {
            surface.wanted.place = place(on_top);
            surface.draw(&mut Dot, 0, &mut Vec::new());
            // SAFETY: the window is open.
            let style = unsafe { GetWindowLongW(surface.window, GWL_EXSTYLE) }.cast_unsigned();
            assert_eq!(style & WS_EX_TOPMOST.0 != 0, on_top);
        }
    }
}
