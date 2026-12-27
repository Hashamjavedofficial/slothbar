//! The tray icon over the `org.kde.StatusNotifierItem` interface.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use futures_lite::{StreamExt, future};
use zbus::fdo::DBusProxy;
use zbus::object_server::SignalEmitter;
use zbus::{
    Connection, MatchRule, Message, MessageStream, ObjectPath, Variant, block_on, connection, fdo,
    message,
};

use super::menu::{self, Menu};
use crate::ShellError;
use crate::geometry::Rect;
use crate::tray::{Tray, TrayEvent, TrayFeatures, TrayImage, TrayState, Wake, same_structure};

const PATH: &str = "/StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
/// Pause before connecting again after the session bus closed the connection.
const RECONNECT_DELAY: Duration = Duration::from_secs(1);

/// An image in the protocol's format: width, height and ARGB bytes.
type Pixmap = (i32, i32, Vec<u8>);

/// What the D-Bus thread and the application share.
pub struct Shared {
    state: Mutex<TrayState>,
    events: Mutex<Vec<TrayEvent>>,
    revision: AtomicU32,
    available: AtomicBool,
    wake: Wake,
    /// The bus to use instead of the session's.
    address: Option<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub fn state(&self) -> MutexGuard<'_, TrayState> {
        lock(&self.state)
    }

    pub fn revision(&self) -> u32 {
        self.revision.load(Ordering::Acquire)
    }

    pub fn report(&self, event: TrayEvent) {
        lock(&self.events).push(event);
        (self.wake)();
    }

    fn set_available(&self, available: bool) {
        if self.available.swap(available, Ordering::AcqRel) != available {
            self.report(TrayEvent::AvailabilityChanged { available });
        }
    }
}

/// The tray icon. A thread keeps it registered while the panel and the session bus come and go.
pub struct StatusNotifier {
    shared: Arc<Shared>,
    /// Tells the worker to announce the new state. Closing it ends the worker.
    changed: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl StatusNotifier {
    pub fn new(state: &TrayState, wake: Wake) -> Result<Self, ShellError> {
        Self::on_bus(state, wake, None)
    }

    fn on_bus(state: &TrayState, wake: Wake, address: Option<String>) -> Result<Self, ShellError> {
        let shared = Arc::new(Shared {
            state: Mutex::new(state.clone()),
            events: Mutex::default(),
            revision: AtomicU32::new(1),
            available: AtomicBool::new(false),
            wake,
            address,
        });
        // One waiting signal is enough, because the worker always reads the latest state.
        let (changed, changes) = async_channel::bounded(1);
        let (sender, first) = sync_channel(1);
        let worker = thread::Builder::new()
            .name("tray".to_owned())
            .spawn({
                let shared = Arc::clone(&shared);
                move || run(&shared, &changes, &sender)
            })
            .map_err(system)?;
        let tray = Self {
            shared,
            changed,
            worker: Some(worker),
        };
        // A computer without a session bus gets an error at once.
        first.recv().map_err(system)?.map_err(system)?;
        Ok(tray)
    }
}

fn system(error: impl std::fmt::Display) -> ShellError {
    ShellError::System(error.to_string())
}

impl Tray for StatusNotifier {
    fn set(&mut self, state: &TrayState) -> Result<(), ShellError> {
        let before = std::mem::replace(&mut *self.shared.state(), state.clone());
        if before == *state {
            return Ok(());
        }
        if !same_structure(&before.menu, &state.menu) {
            self.shared.revision.fetch_add(1, Ordering::AcqRel);
        }
        // The worker talks to the bus, so the interface never waits for it. A full queue means
        // that the worker has yet to look.
        let _ = self.changed.try_send(());
        Ok(())
    }

    fn poll(&mut self) -> Vec<TrayEvent> {
        std::mem::take(&mut *lock(&self.shared.events))
    }

    fn available(&self) -> bool {
        self.shared.available.load(Ordering::Acquire)
    }

    fn features(&self) -> TrayFeatures {
        // Only GNOME's AppIndicator extension and Unity draw the label. No panel announces it.
        let text = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| {
            desktops
                .split(':')
                .any(|desktop| matches!(desktop, "GNOME" | "Unity"))
        });
        TrayFeatures {
            text,
            metrics: false,
        }
    }
}

impl Drop for StatusNotifier {
    fn drop(&mut self) {
        self.changed.close();
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

/// Tells the panel what changed.
async fn announce(
    connection: &Connection,
    before: &TrayState,
    after: &TrayState,
    revision: u32,
) -> zbus::Result<()> {
    let item = SignalEmitter::new(connection, PATH)?;
    if before.icons != after.icons {
        Item::new_icon(&item).await?;
    }
    if before.tooltip != after.tooltip {
        Item::new_tool_tip(&item).await?;
    }
    if before.text != after.text {
        let text = after.text.as_deref().unwrap_or_default();
        Item::x_ayatana_new_label(&item, text, text).await?;
    }
    let menu = SignalEmitter::new(connection, menu::PATH)?;
    if !same_structure(&before.menu, &after.menu) {
        Menu::layout_updated(&menu, revision, 0).await?;
    } else if before.menu != after.menu {
        let updated = menu::changed(&before.menu, &after.menu)?;
        Menu::items_properties_updated(&menu, updated, Vec::new()).await?;
    }
    Ok(())
}

/// Opens a connection that serves the icon and its menu.
async fn connect(shared: &Arc<Shared>) -> zbus::Result<Connection> {
    let builder = match &shared.address {
        None => connection::Builder::session(),
        Some(address) => connection::Builder::address(address.as_str()),
    };
    builder
        .serve_at(PATH, Item(Arc::clone(shared)))
        .serve_at(menu::PATH, Menu(Arc::clone(shared)))
        .name(item_name())
        .build()
        .await
}

/// The bus name that the protocol asks for.
fn item_name() -> String {
    format!("org.kde.StatusNotifierItem-{}-1", std::process::id())
}

/// Keeps the icon registered over one connection after another until `changes` is closed. Sends
/// the result of the first attempt to connect.
fn run(shared: &Arc<Shared>, changes: &Receiver<()>, first: &SyncSender<zbus::Result<()>>) {
    let mut first = Some(first);
    while !changes.is_closed() {
        block_on(async {
            let announced = shared.state().clone();
            let connected = connect(shared).await;
            if let Some(first) = first.take() {
                let _ = first.send(connected.as_ref().map(|_| ()).map_err(Clone::clone));
            }
            let Ok(connection) = connected else { return };
            if let Err(error) = follow(shared, changes, &connection, announced).await {
                tracing::warn!(%error, "tray connection");
            }
            // The bus keeps the old name until the socket closes.
            let _ = connection.close().await;
        });
        shared.set_available(false);
        let retry_at = Instant::now() + RECONNECT_DELAY;
        while !changes.is_closed() && Instant::now() < retry_at {
            thread::park_timeout(retry_at - Instant::now());
        }
    }
}

enum Next {
    Message(Option<zbus::Result<Message>>),
    Changed,
    Stop,
}

/// Registers the icon, and again whenever a panel appears, and passes on changes. Returns once
/// the connection or `changes` is closed.
async fn follow(
    shared: &Shared,
    changes: &Receiver<()>,
    connection: &Connection,
    mut announced: TrayState,
) -> zbus::Result<()> {
    let bus = DBusProxy::new(connection).await?;
    // Listen before registering, so that no change is missed.
    let mut messages = MessageStream::from(connection);
    let signal = || MatchRule::builder().msg_type(message::Type::Signal);
    bus.add_match_rule(
        signal()
            .sender("org.freedesktop.DBus")
            .member("NameOwnerChanged")
            .add_arg(WATCHER)
            .build()?,
    )
    .await?;
    bus.add_match_rule(signal().interface(WATCHER).build()?)
        .await?;

    shared.set_available(register(connection).await);
    loop {
        let next = future::or(
            async {
                match changes.recv().await {
                    Ok(()) => Next::Changed,
                    Err(_) => Next::Stop,
                }
            },
            async { Next::Message(messages.next().await) },
        );
        let message = match next.await {
            Next::Stop | Next::Message(None) => return Ok(()),
            Next::Changed => {
                let (latest, revision) = (shared.state().clone(), shared.revision());
                announce(connection, &announced, &latest, revision).await?;
                announced = latest;
                continue;
            }
            // An error ends the connection. The caller opens a new one.
            Next::Message(Some(message)) => message?,
        };
        if message.message_type() != message::Type::Signal {
            continue;
        }
        let header = message.header();
        match header.member().map(|member| member.as_str()) {
            Some("NameOwnerChanged") => {
                let (name, _, owner): (String, String, String) = message.body().deserialize()?;
                if name == WATCHER {
                    shared.set_available(!owner.is_empty() && register(connection).await);
                }
            }
            Some("StatusNotifierHostRegistered" | "StatusNotifierHostUnregistered") => {
                shared.set_available(host_present(connection).await);
            }
            _ => {}
        }
    }
}

/// Tells the desktop about the icon. Returns whether a panel shows it.
async fn register(connection: &Connection) -> bool {
    let registered = connection
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &item_name(),
        )
        .await;
    match registered {
        Ok(_) => host_present(connection).await,
        Err(error) => {
            tracing::debug!(%error, "no tray on this desktop yet");
            false
        }
    }
}

async fn host_present(connection: &Connection) -> bool {
    connection
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(WATCHER, "IsStatusNotifierHostRegistered"),
        )
        .await
        .and_then(|reply| reply.body().deserialize::<Variant<'_>>()?.downcast())
        .unwrap_or(false)
}

/// Whether a panel can show tray icons now.
pub fn present() -> bool {
    block_on(async {
        match Connection::session().await {
            Ok(connection) => host_present(&connection).await,
            Err(_) => false,
        }
    })
}

fn pixmap(image: &TrayImage) -> Option<Pixmap> {
    let argb = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[3], pixel[0], pixel[1], pixel[2]])
        .collect();
    Some((
        i32::try_from(image.width()).ok()?,
        i32::try_from(image.height()).ok()?,
        argb,
    ))
}

struct Item(Arc<Shared>);

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &'static str {
        "SystemServices"
    }

    #[zbus(property)]
    fn id(&self) -> &'static str {
        "slothbar"
    }

    #[zbus(property)]
    fn title(&self) -> &'static str {
        "SlothBar"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        self.0.state().icons.iter().filter_map(pixmap).collect()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> &'static str {
        ""
    }

    /// Icon name, icon, title and text.
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        let state = self.0.state();
        let (title, text) = state
            .tooltip
            .split_once('\n')
            .unwrap_or((&state.tooltip, ""));
        (String::new(), Vec::new(), title.to_owned(), text.to_owned())
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(menu::PATH)
    }

    #[zbus(property, name = "XAyatanaLabel")]
    fn x_ayatana_label(&self) -> String {
        self.0.state().text.clone().unwrap_or_default()
    }

    #[zbus(property, name = "XAyatanaLabelGuide")]
    fn x_ayatana_label_guide(&self) -> String {
        self.0.state().text.clone().unwrap_or_default()
    }

    #[zbus(property, name = "XAyatanaOrderingIndex")]
    fn x_ayatana_ordering_index(&self) -> u32 {
        0
    }

    fn activate(&self, x: i32, y: i32) {
        // Desktops that do not know the position send zeros.
        let anchor = (x != 0 || y != 0).then(|| Rect::new(x, y, 1, 1));
        self.0.report(TrayEvent::Activated { anchor });
    }

    fn secondary_activate(&self, x: i32, y: i32) {
        self.activate(x, y);
    }

    fn context_menu(&self, _x: i32, _y: i32) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported(
            "The menu is served at the Menu property's path".to_owned(),
        ))
    }

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal, name = "XAyatanaNewLabel")]
    async fn x_ayatana_new_label(
        emitter: &SignalEmitter<'_>,
        label: &str,
        guide: &str,
    ) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use std::process::{Child, Command, Stdio};

    use zbus::proxy::CacheProperties;
    use zbus::{OwnedVariant, Proxy};

    use super::*;
    use crate::tray::{TrayCommand, TrayMenuItem};

    /// A private bus, so that the tests need no desktop and leave a running one alone.
    struct Bus {
        daemon: Child,
        address: String,
    }

    impl Bus {
        fn start(folder: &std::path::Path) -> Self {
            let socket = folder.join("bus");
            let _ = std::fs::remove_file(&socket);
            let address = format!("unix:path={}", socket.display());
            let daemon = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--nopidfile", "--address"])
                .arg(&address)
                .stdout(Stdio::null())
                .spawn()
                .expect("dbus-daemon is needed for this test");
            eventually("the bus", || socket.exists());
            Self { daemon, address }
        }

        fn connect(&self) -> Connection {
            block_on(connection::Builder::address(self.address.as_str()).build()).expect("connects")
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    fn eventually(what: &str, mut check: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !check() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Stands in for the desktop's panel. Its thread runs its connection.
    struct Panel {
        stop: Sender<()>,
        thread: Option<JoinHandle<()>>,
        items: Arc<Mutex<Vec<String>>>,
    }

    struct Watcher(Arc<Mutex<Vec<String>>>);

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        fn register_status_notifier_item(&self, service: String) {
            // An icon that starts together with the panel may register twice. Panels ignore that.
            let mut items = lock(&self.0);
            if !items.contains(&service) {
                items.push(service);
            }
        }

        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
    }

    impl Panel {
        fn start(bus: &Bus) -> Self {
            let items = Arc::<Mutex<Vec<String>>>::default();
            let (stop, stopped) = async_channel::bounded::<()>(1);
            let (address, watcher) = (bus.address.clone(), Watcher(Arc::clone(&items)));
            let thread = thread::spawn(move || {
                block_on(async {
                    let connection = connection::Builder::address(address.as_str())
                        .serve_at(WATCHER_PATH, watcher)
                        .name(WATCHER)
                        .build()
                        .await
                        .expect("serves");
                    let _ = stopped.recv().await;
                    let _ = connection.close().await;
                });
            });
            Self {
                stop,
                thread: Some(thread),
                items,
            }
        }
    }

    impl Drop for Panel {
        fn drop(&mut self) {
            self.stop.close();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn state(rate: &str) -> TrayState {
        TrayState {
            icons: TrayImage::new(1, 1, vec![10, 20, 30, 40])
                .into_iter()
                .collect(),
            template: false,
            text: Some(rate.to_owned()),
            metrics: Vec::new(),
            tooltip: format!("SlothBar\n{rate}"),
            menu: vec![
                TrayMenuItem::Text(rate.to_owned()),
                TrayMenuItem::Separator,
                TrayMenuItem::Command {
                    command: TrayCommand::Quit,
                    label: "Quit".to_owned(),
                },
            ],
        }
    }

    #[test]
    fn a_panel_reads_the_icon_and_sends_clicks() {
        let folder = tempfile::tempdir().expect("creates a folder");
        let bus = Bus::start(folder.path());
        let mut tray =
            StatusNotifier::on_bus(&state("1 kbps"), Arc::new(|| {}), Some(bus.address.clone()))
                .expect("starts without a panel");
        assert!(!tray.available());

        let panel = Panel::start(&bus);
        eventually("the panel", || tray.available());
        assert_eq!(*lock(&panel.items), [item_name()]);
        assert_eq!(
            tray.poll(),
            [TrayEvent::AvailabilityChanged { available: true }]
        );

        let client = bus.connect();
        block_on(async {
            let name = item_name();
            let item: Proxy<'_> = zbus::proxy::Builder::new(&client)
                .destination(name.as_str())
                .path(PATH)
                .interface("org.kde.StatusNotifierItem")
                .cache_properties(CacheProperties::No)
                .build()
                .await
                .expect("finds the icon");
            let pixmaps: Vec<Pixmap> = item.get_property("IconPixmap").await.expect("reads");
            assert_eq!(pixmaps, [(1, 1, vec![40, 10, 20, 30])], "ARGB order");
            item.call_method("Activate", &(5, 7)).await.expect("clicks");

            let mut updates = item
                .receive_signal("XAyatanaNewLabel")
                .await
                .expect("listens");
            tray.set(&state("2 kbps")).expect("changes");
            updates.next().await.expect("announces the change");
            let label: String = item.get_property("XAyatanaLabel").await.expect("reads");
            assert_eq!(label, "2 kbps");

            let menu = Proxy::new(&client, name.as_str(), menu::PATH, "com.canonical.dbusmenu")
                .await
                .expect("finds the menu");
            type Node = (
                i32,
                std::collections::HashMap<String, OwnedVariant>,
                Vec<OwnedVariant>,
            );
            let (revision, (_, _, lines)): (u32, Node) = menu
                .call("GetLayout", &(0, -1, Vec::<String>::new()))
                .await
                .expect("reads the menu");
            assert_eq!((revision, lines.len()), (1, 3));
            for line in [1, 3] {
                menu.call_method("Event", &(line, "clicked", Variant::from(0), 0_u32))
                    .await
                    .expect("clicks a line");
            }
            assert!(
                menu.call_method("Event", &(9, "clicked", Variant::from(0), 0_u32))
                    .await
                    .is_err()
            );
        });
        // The line with a reading does nothing.
        assert_eq!(
            tray.poll(),
            [
                TrayEvent::Activated {
                    anchor: Some(Rect::new(5, 7, 1, 1))
                },
                TrayEvent::Command(TrayCommand::Quit),
            ]
        );

        drop(panel);
        eventually("the panel to go", || !tray.available());
    }

    #[test]
    fn the_icon_returns_after_the_bus_and_panel_restart() {
        let folder = tempfile::tempdir().expect("creates a folder");
        let bus = Bus::start(folder.path());
        let panel = Panel::start(&bus);
        let tray =
            StatusNotifier::on_bus(&state("1 kbps"), Arc::new(|| {}), Some(bus.address.clone()))
                .expect("starts");
        eventually("the panel", || tray.available());

        drop(bus);
        drop(panel);
        eventually("the loss", || !tray.available());
        let bus = Bus::start(folder.path());
        let panel = Panel::start(&bus);
        eventually("the return", || tray.available());
        assert_eq!(lock(&panel.items).len(), 1, "registered once");
    }
}
