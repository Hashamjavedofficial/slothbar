//! The thread that owns every shell window, and its message loop.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use slothbar_core::shortcut::Shortcuts;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, KillTimer, MSG, MSGFLT_ALLOW, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PBT_APMRESUMEAUTOMATIC, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, QS_ALLINPUT,
    RegisterClassW, RegisterWindowMessageW, SetTimer, TranslateMessage, WINDOW_STYLE, WM_APP,
    WM_DISPLAYCHANGE, WM_ENDSESSION, WM_HOTKEY, WM_POWERBROADCAST, WM_QUIT, WM_SETTINGCHANGE,
    WM_THEMECHANGED, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::shortcut::{ShortcutHost, ShortcutShared};
use super::strip::{StripHost, StripShared};
use super::tray::{TrayHost, TrayShared};
use super::util::system;
use crate::surface::StripContent;
use crate::tray::TrayState;
use crate::{ShellError, ShellEvent};

/// There are commands to run.
const COMMANDS: u32 = WM_APP;
/// The tray icon reports something.
pub(super) const TRAY: u32 = WM_APP + 1;
/// Show the tray menu at the pointer.
pub(super) const MENU: u32 = WM_APP + 2;
/// A new description of the desktop is ready.
pub(super) const SURVEYED: u32 = WM_APP + 3;
/// The desktop may have changed, for the reason in `wparam`.
pub(super) const CHANGED: u32 = WM_APP + 4;

const REASON_SHELL: usize = 0;
const REASON_LAYOUT: usize = 1;
const REASON_THEME: usize = 2;
const REASON_RESUME: usize = 3;

/// Timers of the controller window.
pub(super) const TIMER_REFRESH: usize = 1;
pub(super) const TIMER_SURVEY: usize = 2;
pub(super) const TIMER_TRAY: usize = 3;
pub(super) const TIMER_RAISE: usize = 4;

/// How long the rest of the application may take to save its data when the session ends.
const SESSION_END_LIMIT: Duration = Duration::from_secs(4);
/// The session is ending, so this thread keeps Windows waiting while the application saves.
static SESSION_ENDING: AtomicBool = AtomicBool::new(false);

pub(super) enum Command {
    AddTray(TrayState, Arc<TrayShared>),
    SetTray(TrayState),
    RemoveTray,
    Notify {
        title: String,
        body: String,
        accepted: SyncSender<bool>,
    },
    AddStrip(Box<dyn StripContent>, Arc<StripShared>),
    RefreshStrip,
    RemoveStrip,
    ReturnFocus,
    SetShortcuts(Shortcuts, Arc<ShortcutShared>),
    RemoveShortcuts,
    Stop,
}

/// The running thread. It stops when the last tray or strip that uses it is dropped.
pub(super) struct ShellThread {
    controller: isize,
    commands: Arc<Mutex<VecDeque<Command>>>,
    thread: Option<JoinHandle<()>>,
}

/// Time between two looks at whether the thread has stopped.
const STOP_CHECK: Duration = Duration::from_millis(5);

static SHARED: Mutex<Weak<ShellThread>> = Mutex::new(Weak::new());
static EVENTS: Mutex<Vec<ShellEvent>> = Mutex::new(Vec::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn take_events() -> Vec<ShellEvent> {
    std::mem::take(&mut lock(&EVENTS))
}

pub(super) fn report(event: ShellEvent) {
    let mut events = lock(&EVENTS);
    // Only whether something happened matters, and nobody may be reading.
    if !events.contains(&event) {
        events.push(event);
    }
}

impl ShellThread {
    /// The running thread, or a new one.
    pub(super) fn shared() -> Result<Arc<Self>, ShellError> {
        let mut shared = lock(&SHARED);
        if let Some(thread) = shared.upgrade() {
            return Ok(thread);
        }
        let thread = Arc::new(Self::start()?);
        *shared = Arc::downgrade(&thread);
        Ok(thread)
    }

    fn start() -> Result<Self, ShellError> {
        let commands = Arc::new(Mutex::new(VecDeque::new()));
        let (ready, started) = sync_channel(1);
        let queue = Arc::clone(&commands);
        let thread = std::thread::Builder::new()
            .name("shell".to_owned())
            .spawn(move || match create_controller() {
                Ok(controller) => {
                    STATE.set(Some(State {
                        controller,
                        commands: queue,
                        tray: None,
                        strip: None,
                        shortcuts: None,
                    }));
                    let _ = ready.send(Ok(controller.0 as isize));
                    run();
                    STATE.set(None);
                    // SAFETY: the window belongs to this thread.
                    unsafe {
                        let _ = DestroyWindow(controller);
                    }
                }
                Err(error) => {
                    let _ = ready.send(Err(system(error)));
                }
            })
            .map_err(system)?;
        let controller = started
            .recv()
            .map_err(|_| system("the shell thread stopped"))??;
        Ok(Self {
            controller,
            commands,
            thread: Some(thread),
        })
    }

    pub(super) fn send(&self, command: Command) {
        lock(&self.commands).push_back(command);
        post(HWND(self.controller as *mut _), COMMANDS, 0);
    }
}

/// The running thread, if a tray or strip uses it.
pub(super) fn running() -> Option<Arc<ShellThread>> {
    lock(&SHARED).upgrade()
}

impl Drop for ShellThread {
    fn drop(&mut self) {
        self.send(Command::Stop);
        let Some(thread) = self.thread.take() else {
            return;
        };
        // When the session ends, the thread goes on until the process does. Waiting for it would
        // leave no time to save anything. The session can also end during this wait.
        while !SESSION_ENDING.load(Ordering::Acquire) {
            if thread.is_finished() {
                let _ = thread.join();
                return;
            }
            std::thread::sleep(STOP_CHECK);
        }
    }
}

pub(super) struct State {
    pub(super) controller: HWND,
    commands: Arc<Mutex<VecDeque<Command>>>,
    pub(super) tray: Option<TrayHost>,
    pub(super) strip: Option<StripHost>,
    pub(super) shortcuts: Option<ShortcutHost>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Runs `action` on this thread's state. Returns `None` on another thread, before the state
/// exists, or while a caller further up the stack is using it.
pub(super) fn with_state<R>(action: impl FnOnce(&mut State) -> R) -> Option<R> {
    let (result, raised) = STATE.with(|state| {
        let mut state = state.try_borrow_mut().ok()?;
        let state = state.as_mut()?;
        let result = action(state);
        let raised = state.strip.as_mut().map(StripHost::take_raised);
        Some((result, raised))
    })?;
    // Telling assistive technology can call back into our windows, so nothing is borrowed here.
    for events in raised.into_iter().flatten() {
        events.raise();
    }
    Some(result)
}

/// Posts a message, which never waits.
pub(super) fn post(window: HWND, message: u32, value: usize) {
    // SAFETY: posting to a window that is gone fails without effect.
    let result = unsafe { PostMessageW(Some(window), message, WPARAM(value), LPARAM(0)) };
    if let Err(error) = result {
        tracing::debug!(%error, message, "a message was not posted");
    }
}

pub(super) fn set_timer(window: HWND, timer: usize, delay: Duration) {
    // SAFETY: the window belongs to this thread, and the timer posts a message instead of calling
    // a function.
    unsafe { SetTimer(Some(window), timer, delay.as_millis() as u32, None) };
}

pub(super) fn module() -> HINSTANCE {
    // SAFETY: the handle of the executable stays valid for the life of the process.
    unsafe { GetModuleHandleW(None) }.map_or_else(|_| HINSTANCE::default(), HINSTANCE::from)
}

fn taskbar_created() -> u32 {
    // SAFETY: the name is a valid string. The same name always gives the same number.
    unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
}

fn create_controller() -> windows::core::Result<HWND> {
    // SAFETY: standard window creation. The class name and procedure outlive every window, and
    // registering the class again after a restart of this thread fails without effect.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = WNDCLASSW {
            lpfnWndProc: Some(controller_procedure),
            hInstance: module(),
            lpszClassName: w!("SlothBarController"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&raw const class);
        // A message-only window would not receive broadcasts such as `TaskbarCreated`.
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("SlothBar"),
            WS_POPUP | WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module()),
            None,
        )?;
        // If SlothBar runs as administrator, Windows would otherwise drop Explorer's messages.
        for message in [taskbar_created(), TRAY] {
            let _ = ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None);
        }
        Ok(window)
    }
}

fn run() {
    let mut message = MSG::default();
    // SAFETY: `message` is writable. The result is 0 for `WM_QUIT` and -1 for an error.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        dispatch(&message);
    }
}

pub(super) fn dispatch(message: &MSG) {
    // SAFETY: the message comes from the queue of this thread.
    unsafe {
        let _ = TranslateMessage(message);
        DispatchMessageW(message);
    }
}

unsafe extern "system" fn controller_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        COMMANDS => run_commands(),
        TRAY => super::tray::on_callback(lparam, wparam),
        MENU => super::tray::show_menu(super::desktop::cursor()),
        SURVEYED => {
            with_state(|state| {
                if let Some(strip) = &mut state.strip {
                    strip.surveyed();
                }
            });
        }
        CHANGED => on_change(wparam.0),
        WM_HOTKEY => super::shortcut::pressed(wparam.0),
        WM_TIMER => on_timer(window, wparam.0),
        WM_DISPLAYCHANGE => post(window, CHANGED, REASON_LAYOUT),
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            post(window, CHANGED, REASON_THEME);
        }
        WM_POWERBROADCAST => {
            if wparam.0 == PBT_APMRESUMEAUTOMATIC as usize {
                post(window, CHANGED, REASON_RESUME);
            }
            return LRESULT(1);
        }
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                end_session();
            }
        }
        _ if message == taskbar_created() => post(window, CHANGED, REASON_SHELL),
        // SAFETY: these are the arguments this procedure was called with.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn on_change(reason: usize) {
    report(match reason {
        REASON_SHELL => ShellEvent::ShellRestarted,
        REASON_THEME => ShellEvent::ThemeChanged,
        REASON_RESUME => ShellEvent::Resumed,
        _ => ShellEvent::LayoutChanged,
    });
    with_state(|state| {
        if reason == REASON_SHELL
            && let Some(tray) = &mut state.tray
        {
            tray.shell_restarted();
        }
        if let Some(strip) = &mut state.strip {
            if reason == REASON_SHELL {
                strip.shell_restarted();
            }
            strip.survey_soon();
        }
    });
}

fn on_timer(window: HWND, timer: usize) {
    // Every timer here runs once.
    // SAFETY: the window belongs to this thread.
    unsafe {
        let _ = KillTimer(Some(window), timer);
    }
    with_state(|state| match (timer, &mut state.tray, &mut state.strip) {
        (TIMER_TRAY, Some(tray), _) => tray.retry(),
        (TIMER_REFRESH, _, Some(strip)) => strip.refresh(),
        (TIMER_SURVEY, _, Some(strip)) => strip.survey(),
        (TIMER_RAISE, _, Some(strip)) => strip.stay_in_front(),
        _ => {}
    });
}

fn run_commands() {
    loop {
        let Some(command) = with_state(|state| lock(&state.commands).pop_front()).flatten() else {
            return;
        };
        with_state(|state| match command {
            Command::AddTray(shown, shared) => {
                state.tray = Some(TrayHost::new(state.controller, shown, shared));
            }
            Command::SetTray(shown) => {
                if let Some(tray) = &mut state.tray {
                    tray.set(shown);
                }
            }
            Command::RemoveTray => state.tray = None,
            Command::Notify {
                title,
                body,
                accepted,
            } => {
                let shown = state
                    .tray
                    .as_ref()
                    .is_some_and(|tray| tray.notify(&title, &body));
                // The sender may have stopped waiting.
                let _ = accepted.try_send(shown);
            }
            Command::AddStrip(content, shared) => {
                state.strip = StripHost::new(state.controller, content, shared)
                    .map_err(|error| tracing::warn!(%error, "no strip"))
                    .ok();
            }
            Command::RefreshStrip => {
                if let Some(strip) = &mut state.strip {
                    strip.refresh_soon();
                }
            }
            Command::RemoveStrip => state.strip = None,
            Command::ReturnFocus => {
                if let Some(strip) = &state.strip {
                    strip.return_focus();
                }
            }
            Command::SetShortcuts(shortcuts, shared) => {
                // The old ones go first, or Windows would refuse the ones that stay.
                state.shortcuts = None;
                state.shortcuts = Some(ShortcutHost::new(state.controller, &shortcuts, shared));
            }
            Command::RemoveShortcuts => state.shortcuts = None,
            Command::Stop => {
                state.tray = None;
                state.strip = None;
                state.shortcuts = None;
                // SAFETY: ends the message loop of this thread.
                unsafe { PostQuitMessage(0) };
            }
        });
    }
}

/// Asks the application to quit and gives it time to save. Windows ends the process as soon as
/// this returns.
fn end_session() {
    SESSION_ENDING.store(true, Ordering::Release);
    with_state(|state| {
        if let Some(tray) = &state.tray {
            tray.quit();
        }
    });
    let deadline = Instant::now() + SESSION_END_LIMIT;
    let mut message = MSG::default();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        // SAFETY: waits for a message to this thread, and `message` is writable.
        unsafe {
            MsgWaitForMultipleObjectsEx(
                None,
                left.as_millis() as u32,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    // The strip and the tray icon are gone. The application is saving, and the end
                    // of its process ends this wait.
                    PostQuitMessage(0);
                    std::thread::sleep(left);
                    return;
                }
                dispatch(&message);
            }
        }
    }
}

/// Registers a window class. Doing so again has no effect.
pub(super) fn register(class: &WNDCLASSW) -> PCWSTR {
    // SAFETY: the caller passes static strings and a procedure that is never unloaded.
    unsafe { RegisterClassW(class) };
    class.lpszClassName
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::SendNotifyMessageW;

    use super::*;

    #[test]
    fn the_end_of_the_session_does_not_hold_up_saving() {
        let thread = ShellThread::start().expect("a shell thread");
        let window = HWND(thread.controller as *mut _);
        // SAFETY: the window is open, and this does not wait for an answer.
        unsafe { SendNotifyMessageW(window, WM_ENDSESSION, WPARAM(1), LPARAM(0)) }
            .expect("the message is sent");
        let started = Instant::now();
        drop(thread);
        assert!(started.elapsed() < SESSION_END_LIMIT / 4);
    }
}
