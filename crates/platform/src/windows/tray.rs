//! The notification area icon and its menu.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HBITMAP,
};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_RESPECT_QUIET_TIME, NIIF_USER,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NIN_BALLOONUSERCLICK,
    NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
    Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, FindWindowW,
    GetSystemMetrics, HICON, HMENU, ICONINFO, MF_DISABLED, MF_SEPARATOR, MF_STRING, SM_CXSMICON,
    SM_MENUDROPALIGNMENT, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetForegroundWindow,
    TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    WM_CONTEXTMENU, WM_NULL, WM_USER,
};
use windows::core::{PCWSTR, w};

use super::thread::{Command, ShellThread, TIMER_TRAY, TRAY, post, set_timer, with_state};
use super::util::{copy, wide};
use crate::ShellError;
use crate::geometry::Rect;
use crate::tray::{Tray, TrayCommand, TrayEvent, TrayImage, TrayMenuItem, TrayState, Wake};

/// The icon was activated by keyboard. The `windows` crate has no name for it.
const NIN_KEYSELECT: u32 = WM_USER + 1;
const ICON_ID: u32 = 1;
/// How long to wait before asking a missing or busy taskbar again.
const RETRY: Duration = Duration::from_millis(500);
/// The same after `QUICK_RETRIES`, for a computer that runs without Explorer.
const SLOW_RETRY: Duration = Duration::from_secs(2);
const QUICK_RETRIES: u32 = 30;
/// How long the taskbar may take to answer. The strip waits meanwhile, and while Explorer starts
/// it can be busy for seconds.
const ANSWER_LIMIT: Duration = Duration::from_millis(100);
/// The same for a notification, which is not sent again.
const NOTIFY_ANSWER_LIMIT: Duration = Duration::from_secs(1);
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(5);

/// What the application side and the shell thread share.
pub(super) struct TrayShared {
    events: Mutex<Vec<TrayEvent>>,
    available: AtomicBool,
    wake: Wake,
}

impl TrayShared {
    fn push(&self, event: TrayEvent) {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event);
        (self.wake)();
    }
}

struct WindowsTray {
    thread: Arc<ShellThread>,
    shared: Arc<TrayShared>,
    shown: TrayState,
}

pub(super) fn create(state: &TrayState, wake: Wake) -> Result<Box<dyn Tray>, ShellError> {
    let thread = ShellThread::shared()?;
    let shared = Arc::new(TrayShared {
        events: Mutex::default(),
        available: AtomicBool::new(false),
        wake,
    });
    thread.send(Command::AddTray(state.clone(), Arc::clone(&shared)));
    Ok(Box::new(WindowsTray {
        thread,
        shared,
        shown: state.clone(),
    }))
}

impl Tray for WindowsTray {
    fn set(&mut self, state: &TrayState) -> Result<(), ShellError> {
        if *state != self.shown {
            self.shown = state.clone();
            self.thread.send(Command::SetTray(state.clone()));
        }
        Ok(())
    }

    fn poll(&mut self) -> Vec<TrayEvent> {
        std::mem::take(
            &mut self
                .shared
                .events
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    fn available(&self) -> bool {
        self.shared.available.load(Ordering::Acquire)
    }
}

/// Shows a notification through the icon, which Windows requires for programs without a package.
pub(super) fn notify(title: &str, body: &str) -> Result<(), ShellError> {
    let failed = |reason: &str| ShellError::System(reason.to_owned());
    let thread = super::thread::running().ok_or_else(|| failed("there is no tray icon"))?;
    let (accepted, answer) = sync_channel(1);
    thread.send(Command::Notify {
        title: title.to_owned(),
        body: body.to_owned(),
        accepted,
    });
    match answer.recv_timeout(NOTIFY_TIMEOUT) {
        Ok(true) => Ok(()),
        Ok(false) => Err(failed("the taskbar did not accept the notification")),
        Err(_) => Err(failed("the taskbar did not answer")),
    }
}

impl Drop for WindowsTray {
    fn drop(&mut self) {
        self.thread.send(Command::RemoveTray);
    }
}

/// The icon, owned by the shell thread.
pub(super) struct TrayHost {
    window: HWND,
    shown: TrayState,
    icon: Option<Icon>,
    shared: Arc<TrayShared>,
    retries: u32,
}

impl TrayHost {
    pub(super) fn new(window: HWND, shown: TrayState, shared: Arc<TrayShared>) -> Self {
        let mut host = Self {
            window,
            icon: best(&shown.icons).and_then(Icon::new),
            shown,
            shared,
            retries: 0,
        };
        host.add();
        host
    }

    pub(super) fn set(&mut self, state: TrayState) {
        if state.icons != self.shown.icons {
            self.icon = best(&state.icons).and_then(Icon::new);
        }
        self.shown = state;
        if self.shared.available.load(Ordering::Acquire) {
            self.update();
        }
    }

    /// Shows the current state on the icon that is there.
    fn update(&mut self) {
        if taskbar() == Shell::Busy {
            self.retry_later();
            return;
        }
        let data = self.data();
        // SAFETY: `data` has its size set and refers to an icon that is still alive.
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) }.as_bool() {
            self.retries = 0;
        } else {
            // Explorer has stopped, or lost the icon.
            self.set_available(false);
            self.retry_later();
        }
    }

    fn retry_later(&mut self) {
        self.retries = self.retries.saturating_add(1);
        let quick = self.retries <= QUICK_RETRIES;
        set_timer(
            self.window,
            TIMER_TRAY,
            if quick { RETRY } else { SLOW_RETRY },
        );
    }

    /// Explorer has started again and knows nothing about the icon. The display scale may be new.
    pub(super) fn shell_restarted(&mut self) {
        self.icon = best(&self.shown.icons).and_then(Icon::new);
        self.retries = 0;
        // Whatever was shown before went with the old Explorer.
        self.set_available(false);
        self.add();
    }

    pub(super) fn retry(&mut self) {
        if self.shared.available.load(Ordering::Acquire) {
            self.update();
        } else {
            self.add();
        }
    }

    pub(super) fn quit(&self) {
        self.shared.push(TrayEvent::Command(TrayCommand::Quit));
    }

    pub(super) fn notify(&self, title: &str, body: &str) -> bool {
        if ask_taskbar(NOTIFY_ANSWER_LIMIT) != Shell::Answers {
            return false;
        }
        let mut data = self.data();
        data.uFlags |= NIF_INFO;
        // Windows holds it back while the user plays, presents or does not want to be disturbed.
        data.dwInfoFlags = NIIF_USER | NIIF_RESPECT_QUIET_TIME;
        copy(title, &mut data.szInfoTitle);
        copy(body, &mut data.szInfo);
        // SAFETY: `data` has its size set and refers to an icon that is still alive.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) }.as_bool()
    }

    fn add(&mut self) {
        // At sign-in the taskbar can come later than SlothBar.
        if taskbar() != Shell::Answers {
            self.set_available(false);
            self.retry_later();
            return;
        }
        let mut data = self.data();
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // Removing it first prevents a duplicate and an error if Explorer still has it.
        // SAFETY: `data` has its size set and refers to an icon that is still alive.
        let added = unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &raw const data);
            Shell_NotifyIconW(NIM_ADD, &raw const data).as_bool()
                && Shell_NotifyIconW(NIM_SETVERSION, &raw const data).as_bool()
        };
        self.set_available(added);
        if added {
            self.retries = 0;
        } else {
            self.retry_later();
        }
    }

    fn set_available(&self, available: bool) {
        if self.shared.available.swap(available, Ordering::AcqRel) != available {
            self.shared
                .push(TrayEvent::AvailabilityChanged { available });
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: ICON_ID,
            uFlags: NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY,
            ..NOTIFYICONDATAW::default()
        };
        if let Some(icon) = &self.icon {
            data.uFlags |= NIF_ICON;
            data.hIcon = icon.0;
        }
        copy(&self.shown.tooltip, &mut data.szTip);
        data
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    Answers,
    Busy,
    Missing,
}

fn taskbar() -> Shell {
    ask_taskbar(ANSWER_LIMIT)
}

/// Whether the taskbar takes messages now. `Shell_NotifyIconW` would wait for it for seconds.
fn ask_taskbar(limit: Duration) -> Shell {
    // SAFETY: the class name is a valid string, and the empty message changes nothing. The call
    // returns after the limit, and at once if the window has closed.
    unsafe {
        let Ok(window) = FindWindowW(w!("Shell_TrayWnd"), None) else {
            return Shell::Missing;
        };
        let answered = SendMessageTimeoutW(
            window,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            limit.as_millis() as u32,
            None,
        );
        if answered.0 == 0 {
            Shell::Busy
        } else {
            Shell::Answers
        }
    }
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        // Windows removes the icon of a program that is gone when the pointer crosses it.
        if taskbar() != Shell::Answers {
            return;
        }
        let data = self.data();
        // SAFETY: only the window and the identifier are used.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &raw const data);
        }
    }
}

fn anchor(window: HWND) -> Option<Rect> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: window,
        uID: ICON_ID,
        ..NOTIFYICONIDENTIFIER::default()
    };
    // SAFETY: the identifier has its size set.
    let bounds: RECT = unsafe { Shell_NotifyIconGetRect(&raw const id) }.ok()?;
    Some(Rect::new(
        bounds.left,
        bounds.top,
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
    ))
}

/// Handles what the shell reports. The event is in `lparam` and the position in `wparam`.
pub(super) fn on_callback(lparam: LPARAM, wparam: WPARAM) {
    match (lparam.0 as u32) & 0xffff {
        NIN_SELECT | NIN_KEYSELECT => {
            with_state(|state| {
                if let Some(tray) = &state.tray {
                    let anchor = anchor(tray.window);
                    tray.shared.push(TrayEvent::Activated { anchor });
                }
            });
        }
        NIN_BALLOONUSERCLICK => {
            with_state(|state| {
                if let Some(tray) = &state.tray {
                    tray.shared.push(TrayEvent::Command(TrayCommand::Open));
                }
            });
        }
        WM_CONTEXTMENU => {
            let (x, y) = super::desktop::point(LPARAM(wparam.0.cast_signed()));
            show_menu(POINT { x, y });
        }
        _ => {}
    }
}

/// Shows the menu and waits for a choice. Messages keep running meanwhile.
pub(super) fn show_menu(at: POINT) {
    let prepared = with_state(|state| {
        let tray = state.tray.as_ref()?;
        let menu = Menu::new(&tray.shown.menu)?;
        Some((tray.window, menu, tray.shown.menu.clone()))
    });
    let Some((window, menu, items)) = prepared.flatten() else {
        return;
    };
    // SAFETY: the window belongs to this thread. Without the foreground, a click elsewhere would
    // not close the menu, and the empty message afterwards makes sure the menu can open again.
    let chosen = unsafe {
        let _ = SetForegroundWindow(window);
        let side = if GetSystemMetrics(SM_MENUDROPALIGNMENT) == 0 {
            TPM_LEFTALIGN
        } else {
            TPM_RIGHTALIGN
        };
        let flags = side | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY;
        TrackPopupMenuEx(menu.0, flags.0, at.x, at.y, window, None).0
    };
    post(window, WM_NULL, 0);
    let command = usize::try_from(chosen)
        .ok()
        .and_then(|chosen| items.into_iter().nth(chosen.checked_sub(1)?));
    with_state(|state| {
        let Some(tray) = &state.tray else { return };
        if let Some(TrayMenuItem::Command { command, .. }) = command {
            tray.shared.push(match command {
                // Its overlay opens beside the icon, or where the menu was.
                TrayCommand::Overlay(metric) => TrayEvent::MetricActivated {
                    metric,
                    anchor: anchor(tray.window).or(Some(Rect::new(at.x, at.y, 1, 1))),
                },
                command => TrayEvent::Command(command),
            });
        } else {
            // Nothing was chosen, so keyboard focus goes back to where it was.
            let data = tray.data();
            // SAFETY: only the window and the identifier are used.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_SETFOCUS, &raw const data);
            }
        }
    });
}

struct Menu(HMENU);

impl Menu {
    /// Each line's identifier is its position plus one, because zero means that nothing was
    /// chosen.
    fn new(items: &[TrayMenuItem]) -> Option<Self> {
        // SAFETY: creates an empty menu, which `Drop` destroys.
        let menu = Self(unsafe { CreatePopupMenu() }.ok()?);
        for (index, item) in items.iter().enumerate() {
            let (flags, label) = match item {
                TrayMenuItem::Command { label, .. } => (MF_STRING, label.as_str()),
                TrayMenuItem::Text(text) => (MF_STRING | MF_DISABLED, text.as_str()),
                TrayMenuItem::Separator => (MF_SEPARATOR, ""),
            };
            // A single "&" would underline the next letter.
            let label = wide(label.replace('&', "&&"));
            // SAFETY: the label is terminated and copied by the call.
            unsafe { AppendMenuW(menu.0, flags, index + 1, PCWSTR(label.as_ptr())) }.ok()?;
        }
        Some(menu)
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: the menu is closed and nothing else owns it.
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

struct Icon(HICON);

impl Icon {
    fn new(image: &TrayImage) -> Option<Self> {
        let (width, height) = (
            i32::try_from(image.width()).ok()?,
            i32::try_from(image.height()).ok()?,
        );
        let info = bitmap_info(width, height);
        let mut bits = std::ptr::null_mut();
        // SAFETY: the bitmap has 4 bytes per pixel and the image has exactly that many bytes. Both
        // bitmaps are copied into the icon and then deleted.
        unsafe {
            let color = Bitmap(
                CreateDIBSection(
                    None,
                    &raw const info,
                    DIB_RGB_COLORS,
                    &raw mut bits,
                    None,
                    0,
                )
                .ok()?,
            );
            let pixels =
                std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), image.rgba().len() / 4);
            for (to, [red, green, blue, alpha]) in pixels.iter_mut().zip(image.rgba().as_chunks().0)
            {
                *to = [*blue, *green, *red, *alpha];
            }
            // The alpha above decides what is visible, but a mask must exist.
            let mask = Bitmap(CreateBitmap(width, height, 1, 1, None));
            let icon = ICONINFO {
                fIcon: true.into(),
                hbmMask: mask.0,
                hbmColor: color.0,
                ..ICONINFO::default()
            };
            CreateIconIndirect(&raw const icon).ok().map(Self)
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the shell has its own copy.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}

pub(super) struct Bitmap(pub(super) HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: the bitmap is no longer selected anywhere.
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

/// A picture with 32 bits per pixel and the top row first.
pub(super) fn bitmap_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    }
}

/// The smallest image that is at least as large as the shell wants, or the largest there is.
fn best(images: &[TrayImage]) -> Option<&TrayImage> {
    // SAFETY: neither function has requirements.
    let wanted = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    let wanted = u32::try_from(wanted).unwrap_or(16);
    images
        .iter()
        .filter(|image| image.width() >= wanted)
        .min_by_key(|image| image.width())
        .or_else(|| images.iter().max_by_key(|image| image.width()))
}
