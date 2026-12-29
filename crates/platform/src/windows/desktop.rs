//! Finds displays, taskbars and what is on them. Read only: nothing here changes the shell.

use std::sync::{Mutex, MutexGuard, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, DISPLAY_DEVICEW,
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, GetSysColor, HDC, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromRect, SYS_COLOR_INDEX,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, HCF_HIGHCONTRASTON, HIGHCONTRASTW, IUIAutomation, IUIAutomation2,
    TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId,
    UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_CustomControlTypeId,
    UIA_GroupControlTypeId, UIA_ListControlTypeId, UIA_PaneControlTypeId, UIA_ProcessIdPropertyId,
    UIA_ToolBarControlTypeId, UIA_WindowControlTypeId,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, FindWindowExW, FindWindowW, GetClassNameW, GetForegroundWindow,
    GetWindowRect, IsWindowVisible, IsZoomed, MONITORINFOF_PRIMARY, SPI_GETHIGHCONTRAST,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, Interface, PCWSTR, w};

use super::util::{PhysicalPixels, from_wide, system};
use crate::geometry::{Edge, Rect};
use crate::surface::ShellTheme;
use crate::{Monitor, ShellError, Taskbar, strip};

/// Longest wait for Explorer to describe its taskbar, in milliseconds.
const AUTOMATION_TIMEOUT: u32 = 1000;

/// A taskbar and its window.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FoundTaskbar {
    /// The window, as a number because it is only compared and asked for its position.
    pub(super) window: isize,
    pub(super) taskbar: Taskbar,
    /// Whether the regions in use are known. Without them, nothing may be placed on the taskbar.
    pub(super) mapped: bool,
}

/// Everything the strip needs to know about the desktop.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Desktop {
    pub(super) monitors: Vec<Monitor>,
    /// The primary taskbar comes first.
    pub(super) taskbars: Vec<FoundTaskbar>,
    pub(super) theme: ShellTheme,
}

/// The latest description, shared with the settings screen.
static LATEST: Mutex<Option<Desktop>> = Mutex::new(None);

pub(super) fn latest() -> MutexGuard<'static, Option<Desktop>> {
    LATEST.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks Explorer what is on its taskbars. Create it on a thread that may wait, after
/// initializing COM there.
pub(super) struct Surveyor {
    automation: Option<IUIAutomation>,
}

impl Surveyor {
    pub(super) fn new() -> Self {
        // SAFETY: COM is initialized on this thread, and the interface matches the class.
        let automation: Option<IUIAutomation> =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                .map_err(|error| tracing::warn!(%error, "no UI Automation"))
                .ok();
        if let Some(limited) = automation
            .as_ref()
            .and_then(|automation| automation.cast::<IUIAutomation2>().ok())
        {
            // SAFETY: plain setters on a live interface. A failure leaves the longer default.
            unsafe {
                let _ = limited.SetConnectionTimeout(AUTOMATION_TIMEOUT);
                let _ = limited.SetTransactionTimeout(AUTOMATION_TIMEOUT);
            }
        }
        Self { automation }
    }

    /// Describes the desktop and remembers the result.
    pub(super) fn survey(&self) -> Desktop {
        remember(|window, bounds, monitor| {
            let mut found = blank(window, bounds, monitor, auto_hides());
            // The notification area is a real window on every version. Everything else on the
            // Windows 11 taskbar is drawn inside one window and known only to UI Automation.
            let tray = child(window, w!("TrayNotifyWnd")).and_then(window_rect);
            match self.elements(window) {
                Ok(elements) => {
                    assign(&mut found.taskbar, &elements, tray);
                    found.mapped = !elements.is_empty();
                }
                Err(error) => tracing::warn!(%error, "the taskbar did not answer"),
            }
            found
        })
    }

    /// Remembers where the taskbars are, without asking Explorer what is on them. While it
    /// starts, an answer can take seconds. Returns whether there was a new taskbar; otherwise
    /// nothing changes.
    pub(super) fn glimpse(&self) -> bool {
        let known: Vec<FoundTaskbar> = match &*latest() {
            Some(desktop) => desktop.taskbars.clone(),
            None => return false,
        };
        let same = |window: HWND| known.iter().find(|known| known.window == window.0 as isize);
        if taskbar_windows()
            .into_iter()
            .all(|window| same(window).is_some())
        {
            return false;
        }
        let auto_hide = known.iter().any(|known| known.taskbar.auto_hide);
        remember(|window, bounds, monitor| {
            same(window)
                .filter(|known| known.taskbar.bounds == bounds)
                .cloned()
                .unwrap_or_else(|| blank(window, bounds, monitor, auto_hide))
        });
        true
    }

    fn elements(&self, window: HWND) -> windows::core::Result<Vec<Element>> {
        let Some(automation) = &self.automation else {
            return Ok(Vec::new());
        };
        // SAFETY: every interface comes from the call before it and stays alive. Reading cached
        // properties does not call Explorer again, so one round trip covers the whole taskbar.
        unsafe {
            let cache = automation.CreateCacheRequest()?;
            for property in [
                UIA_BoundingRectanglePropertyId,
                UIA_ControlTypePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_ClassNamePropertyId,
                UIA_ProcessIdPropertyId,
            ] {
                cache.AddProperty(property)?;
            }
            let root = automation.ElementFromHandle(window)?;
            let condition = automation.ControlViewCondition()?;
            let found = root.FindAllBuildCache(TreeScope_Descendants, &condition, &cache)?;
            let mut elements = Vec::new();
            for index in 0..found.Length()? {
                let element = found.GetElement(index)?;
                // The strip belongs to the taskbar, so it can be listed there. It must not make
                // room for itself.
                if element.CachedProcessId()?.cast_unsigned() == std::process::id() {
                    continue;
                }
                let kind = element.CachedControlType()?;
                let container = [
                    UIA_PaneControlTypeId,
                    UIA_WindowControlTypeId,
                    UIA_ListControlTypeId,
                    UIA_GroupControlTypeId,
                    UIA_ToolBarControlTypeId,
                    UIA_CustomControlTypeId,
                ]
                .contains(&kind);
                if !container {
                    elements.push(Element {
                        bounds: rect(element.CachedBoundingRectangle()?),
                        id: element.CachedAutomationId()?.to_string(),
                        class: element.CachedClassName()?.to_string(),
                    });
                }
            }
            Ok(elements)
        }
    }
}

/// Stores a description of the desktop, with every taskbar as `describe` sees it.
fn remember(describe: impl Fn(HWND, Rect, &Monitor) -> FoundTaskbar) -> Desktop {
    let _pixels = PhysicalPixels::on_this_thread();
    let mut monitors = monitors();
    let taskbars: Vec<_> = taskbar_windows()
        .into_iter()
        .filter_map(|window| {
            let bounds = window_rect(window)?;
            Some(describe(window, bounds, monitor_of(bounds, &monitors)?))
        })
        .collect();
    for FoundTaskbar { taskbar, .. } in &taskbars {
        // Windows reserves no space for a taskbar that hides itself.
        if let Some(monitor) = monitors
            .iter_mut()
            .find(|known| known.id == taskbar.monitor)
        {
            monitor.work_area = monitor.work_area.beside(taskbar.bounds, taskbar.edge);
        }
    }
    let desktop = Desktop {
        monitors,
        taskbars,
        theme: theme(),
    };
    *latest() = Some(desktop.clone());
    desktop
}

/// A taskbar before anything is known about its contents.
fn blank(window: HWND, bounds: Rect, monitor: &Monitor, auto_hide: bool) -> FoundTaskbar {
    FoundTaskbar {
        window: window.0 as isize,
        taskbar: Taskbar {
            monitor: monitor.id.clone(),
            edge: edge_of(bounds, monitor.bounds),
            bounds,
            occupied: Vec::new(),
            apps: None,
            notifications: None,
            auto_hide,
        },
        mapped: false,
    }
}

/// Something visible on a taskbar.
#[derive(Clone, Debug)]
struct Element {
    bounds: Rect,
    id: String,
    class: String,
}

/// Sorts the elements into application icons, notification area and the rest.
fn assign(taskbar: &mut Taskbar, elements: &[Element], tray: Option<Rect>) {
    let tray = tray.filter(|tray| tray.overlaps(taskbar.bounds) && *tray != taskbar.bounds);
    let mut apps: Option<Rect> = None;
    let mut notifications = tray;
    for element in elements {
        let bounds = element.bounds;
        if bounds.width <= 0 || bounds.height <= 0 || !bounds.overlaps(taskbar.bounds) {
            continue;
        }
        // Something as long as the taskbar is a background, not a control.
        let horizontal = matches!(taskbar.edge, Edge::Top | Edge::Bottom);
        let covers_all = if horizontal {
            bounds.width * 10 >= taskbar.bounds.width * 9
        } else {
            bounds.height * 10 >= taskbar.bounds.height * 9
        };
        if covers_all {
            continue;
        }
        let in_tray = element.class.starts_with("SystemTray.")
            || element.id.contains("SystemTray")
            || element.id.contains("NotifyItemIcon")
            || tray.is_some_and(|tray| tray.overlaps(bounds));
        if in_tray {
            notifications = Some(notifications.map_or(bounds, |known| known.union(bounds)));
        } else if element.id == "WidgetsButton" {
            // It sits apart from the icons when they are centered.
            taskbar.occupied.push(bounds);
        } else {
            apps = Some(apps.map_or(bounds, |known| known.union(bounds)));
            taskbar.occupied.push(bounds);
        }
    }
    taskbar.apps = apps;
    taskbar.notifications = notifications;
}

/// The primary taskbar first, then those of other displays.
fn taskbar_windows() -> Vec<HWND> {
    let mut windows = Vec::new();
    // SAFETY: the class names are valid strings, and `None` is allowed everywhere else.
    unsafe {
        if let Ok(primary) = FindWindowW(w!("Shell_TrayWnd"), None) {
            windows.push(primary);
        }
        let mut previous = None;
        while let Ok(next) = FindWindowExW(None, previous, w!("Shell_SecondaryTrayWnd"), None) {
            windows.push(next);
            previous = Some(next);
        }
    }
    // SAFETY: a window that has closed in the meantime is reported as not visible.
    windows.retain(|window| unsafe { IsWindowVisible(*window) }.as_bool());
    windows
}

fn child(window: HWND, class: PCWSTR) -> Option<HWND> {
    // SAFETY: `class` is a valid string and the parent may be any window.
    unsafe { FindWindowExW(Some(window), None, class, None) }.ok()
}

pub(super) fn window_rect(window: HWND) -> Option<Rect> {
    let mut bounds = RECT::default();
    // SAFETY: `bounds` is writable. A closed window makes the call fail.
    unsafe { GetWindowRect(window, &raw mut bounds) }.ok()?;
    Some(rect(bounds))
}

const fn rect(rect: RECT) -> Rect {
    Rect::new(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    )
}

const fn native(rect: Rect) -> RECT {
    RECT {
        left: rect.x,
        top: rect.y,
        right: rect.right(),
        bottom: rect.bottom(),
    }
}

fn monitor_of(bounds: Rect, monitors: &[Monitor]) -> Option<&Monitor> {
    // A taskbar that hides itself lies mostly outside its display, so overlap is not enough.
    let bounds = native(bounds);
    // SAFETY: the rectangle is valid for the duration of the call.
    let handle = unsafe { MonitorFromRect(&raw const bounds, MONITOR_DEFAULTTONEAREST) };
    let target = monitor_info(handle)?;
    monitors
        .iter()
        .find(|monitor| monitor.bounds == rect(target.monitorInfo.rcMonitor))
}

/// The edge is the one the taskbar lies along. It does not matter how far it has slid out.
fn edge_of(taskbar: Rect, monitor: Rect) -> Edge {
    if taskbar.width >= taskbar.height {
        if taskbar.y + taskbar.height / 2 < monitor.y + monitor.height / 2 {
            Edge::Top
        } else {
            Edge::Bottom
        }
    } else if taskbar.x + taskbar.width / 2 < monitor.x + monitor.width / 2 {
        Edge::Left
    } else {
        Edge::Right
    }
}

fn auto_hides() -> bool {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..APPBARDATA::default()
    };
    // SAFETY: `data` has its size set, and this message only reads the state.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut data) };
    state & ABS_AUTOHIDE as usize != 0
}

pub(super) fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        list: LPARAM,
    ) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration on this thread.
        let list = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
        list.push(handle);
        true.into()
    }
    let _pixels = PhysicalPixels::on_this_thread();
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback matches the expected signature and runs only during this call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut handles as isize));
    }
    handles.into_iter().filter_map(monitor).collect()
}

fn monitor_info(handle: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: the size tells the system that the larger structure is present.
    unsafe { GetMonitorInfoW(handle, (&raw mut info).cast::<MONITORINFO>()) }
        .as_bool()
        .then_some(info)
}

fn monitor(handle: HMONITOR) -> Option<Monitor> {
    let info = monitor_info(handle)?;
    let (mut horizontal, mut vertical) = (96, 96);
    // SAFETY: both results are writable. On failure they keep the standard value.
    unsafe {
        let _ = GetDpiForMonitor(
            handle,
            MDT_EFFECTIVE_DPI,
            &raw mut horizontal,
            &raw mut vertical,
        );
    }
    Some(Monitor {
        id: monitor_id(&info),
        bounds: rect(info.monitorInfo.rcMonitor),
        work_area: rect(info.monitorInfo.rcWork),
        scale: horizontal as f32 / 96.0,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

/// The device path of the display itself, which survives reconnecting it. The name of the output,
/// such as `\\.\DISPLAY2`, is only a fallback because it can move to another display.
fn monitor_id(info: &MONITORINFOEXW) -> String {
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..DISPLAY_DEVICEW::default()
    };
    // SAFETY: the output name is a terminated string and `device` has its size set.
    let found = unsafe {
        EnumDisplayDevicesW(
            PCWSTR(info.szDevice.as_ptr()),
            0,
            &raw mut device,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    };
    let id = from_wide(&device.DeviceID);
    if found.as_bool() && !id.is_empty() {
        id
    } else {
        from_wide(&info.szDevice)
    }
}

pub(super) fn theme() -> ShellTheme {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..HIGHCONTRASTW::default()
    };
    // SAFETY: the structure has its size set and is writable.
    let known = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if known.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return ShellTheme::HighContrast {
            background: system_color(COLOR_WINDOW),
            text: system_color(COLOR_WINDOWTEXT),
            selection: system_color(COLOR_HIGHLIGHT),
            selection_text: system_color(COLOR_HIGHLIGHTTEXT),
        };
    }
    let mut light = 0_u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the value is a DWORD and the buffer has that size.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&raw mut size),
        )
    };
    // Windows treats a missing value as dark.
    if read.is_ok() && light != 0 {
        ShellTheme::Light
    } else {
        ShellTheme::Dark
    }
}

fn system_color(index: SYS_COLOR_INDEX) -> [u8; 3] {
    // SAFETY: the function has no requirements.
    let [red, green, blue, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    [red, green, blue]
}

/// The displays on which a full-screen window hides the taskbar.
pub(super) fn full_screen(desktop: &Desktop) -> Option<String> {
    // SAFETY: these calls accept any window, including one that has closed.
    let (window, maximized) = unsafe {
        let window = GetForegroundWindow();
        (window, IsZoomed(window).as_bool())
    };
    if window.is_invalid() || is_shell(window) {
        return None;
    }
    let bounds = window_rect(window)?;
    let monitor = desktop
        .monitors
        .iter()
        .find(|monitor| strip::covers(bounds, monitor.bounds))?;
    // With a taskbar that hides itself, an ordinary maximized window also covers the display.
    let hides_itself = desktop
        .taskbars
        .iter()
        .any(|found| found.taskbar.monitor == monitor.id && found.taskbar.auto_hide);
    (!(maximized && hides_itself)).then(|| monitor.id.clone())
}

/// The desktop background and Explorer's own full-size windows are not full-screen applications.
fn is_shell(window: HWND) -> bool {
    let mut name = [0; 64];
    // SAFETY: the buffer is writable, and the function terminates what it writes.
    let length = unsafe { GetClassNameW(window, &mut name) };
    let name = String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)]);
    matches!(
        name.as_str(),
        "#32769"
            | "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "XamlExplorerHostIslandWindow"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "Windows.UI.Core.CoreWindow"
    )
}

pub(super) fn cursor() -> POINT {
    let mut point = POINT::default();
    // SAFETY: `point` is writable. On failure it stays at the origin.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&raw mut point);
    }
    point
}

/// The displays and taskbars for callers outside the strip.
pub(super) fn current() -> Result<Desktop, ShellError> {
    if let Some(desktop) = latest().clone() {
        return Ok(desktop);
    }
    std::thread::spawn(|| {
        let _com = super::util::Com::initialize();
        Surveyor::new().survey()
    })
    .join()
    .map_err(|_| system("the taskbar could not be examined"))
}

/// Splits a pointer message into coordinates relative to the window.
pub(super) const fn point(lparam: LPARAM) -> (i32, i32) {
    let value = lparam.0 as u32;
    ((value & 0xffff) as i16 as i32, (value >> 16) as i16 as i32)
}

pub(super) const fn low_word(wparam: WPARAM) -> u16 {
    (wparam.0 & 0xffff) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(id: &str, class: &str, x: i32, width: i32) -> Element {
        Element {
            bounds: Rect::new(x, 1032, width, 48),
            id: id.to_owned(),
            class: class.to_owned(),
        }
    }

    fn empty() -> Taskbar {
        Taskbar {
            monitor: "1".to_owned(),
            edge: Edge::Bottom,
            bounds: Rect::new(0, 1032, 1920, 48),
            occupied: Vec::new(),
            apps: None,
            notifications: None,
            auto_hide: false,
        }
    }

    #[test]
    fn a_centered_windows_11_taskbar_is_sorted_into_regions() {
        let mut taskbar = empty();
        let elements = [
            element(
                "TaskbarFrame",
                "Taskbar.TaskbarFrameAutomationPeer",
                0,
                1920,
            ),
            element("WidgetsButton", "ToggleButton", 8, 150),
            element("StartButton", "ToggleButton", 700, 44),
            element("Appid: a", "Taskbar.TaskListButtonAutomationPeer", 744, 44),
            element("Appid: b", "Taskbar.TaskListButtonAutomationPeer", 788, 44),
            element("SystemTrayIcon", "SystemTray.NormalButton", 1700, 32),
            element("SystemTrayIcon", "SystemTray.OmniButton", 1732, 180),
            element("Hidden", "Button", 0, 0),
        ];
        assign(&mut taskbar, &elements, None);
        assert_eq!(taskbar.apps, Some(Rect::new(700, 1032, 132, 48)));
        assert_eq!(taskbar.notifications, Some(Rect::new(1700, 1032, 212, 48)));
        assert_eq!(taskbar.occupied.len(), 4);
    }

    #[test]
    fn the_edge_is_known_even_when_the_taskbar_is_hidden() {
        let monitor = Rect::new(0, 0, 1920, 1080);
        assert_eq!(edge_of(Rect::new(0, 1078, 1920, 48), monitor), Edge::Bottom);
        assert_eq!(edge_of(Rect::new(0, -46, 1920, 48), monitor), Edge::Top);
        assert_eq!(edge_of(Rect::new(-58, 0, 60, 1080), monitor), Edge::Left);
        assert_eq!(edge_of(Rect::new(1918, 0, 60, 1080), monitor), Edge::Right);
    }
}
