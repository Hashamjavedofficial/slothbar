//! Creates the windows and keeps them up to date.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::num::NonZeroU32;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::epaint::ClippedShape;
use egui::viewport::ViewportOutput;
use egui::{
    Color32, Context, FullOutput, ImmediateViewport, OrderedViewportIdMap, RawInput, Rect,
    TexturesDelta, Ui, ViewportBuilder, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo,
};
use egui_winit::accesskit_winit;
use softbuffer::Surface;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::error::{EventLoopError, OsError};
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{
    ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle,
};
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::window::{Theme, Window, WindowId};

use crate::UserEvent;
use crate::raster::{Canvas, Textures, packed};

/// Drawing more often than this would not be visible.
const FRAME: Duration = Duration::from_millis(15);
/// How long to wait for the system to confirm that the windows are gone.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// What runs in [`run`].
pub trait Program {
    /// Runs one frame. `ui` fills the main window. Without one it is never drawn. Show further
    /// windows with [`Context::show_viewport_immediate`], and end with [`ViewportCommand::Close`]
    /// for [`ViewportId::ROOT`].
    ///
    /// When the user closes the main window, the program ends after the next frame, unless that
    /// frame answers with [`ViewportCommand::CancelClose`].
    fn frame(&mut self, ui: &mut Ui);
}

/// Why [`run`] ended early.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// The system ended the connection to its windows.
    #[error(transparent)]
    EventLoop(#[from] EventLoopError),
    /// There is no main window, so the user would see nothing.
    #[error("the main window could not be created: {0}")]
    MainWindow(String),
}

/// Runs a program until it closes itself, with a main window if there is a description of one. The
/// event loop can be used again afterwards. The first window that `spare` fits takes it.
///
/// # Errors
///
/// Fails if the main window cannot be created, or if the system ends the connection to its windows.
pub fn run<P: Program>(
    event_loop: &mut EventLoop<UserEvent>,
    main_window: Option<ViewportBuilder>,
    spare: &mut Option<Spare>,
    start: impl FnOnce(&Context) -> P,
) -> Result<(), RunError> {
    let context = Context::default();
    context.set_embed_viewports(false);
    if let Ok(passes) = 2.try_into() {
        // Allows a repeated pass before anything is shown, as eframe does.
        context.options_mut(|options| options.max_passes = passes);
    }
    let proxy = Repaint(event_loop.create_proxy());
    context.set_request_repaint_callback(move |request| {
        let when = Instant::now() + request.delay.min(Duration::from_secs(86_400));
        // Without an event loop there is nothing to repaint.
        let _ = proxy.0.send_event(UserEvent::RequestRepaint {
            viewport_id: request.viewport_id,
            when,
            cumulative_pass_nr: request.current_cumulative_pass_nr,
        });
    });
    let windows = Rc::new(RefCell::new(Windows::new(spare.take())));
    let shared = Rc::downgrade(&windows);
    Context::set_immediate_viewport_renderer(move |context, viewport| {
        show(&shared, context, viewport);
    });
    let program = start(&context);
    step("the program is ready");
    let mut host = Host {
        context,
        program,
        main_window,
        windows,
        proxy: event_loop.create_proxy(),
        display: event_loop.owned_display_handle(),
        due: Some(Instant::now()),
        last: None,
        ending: None,
        failure: None,
    };
    let result = event_loop.run_app_on_demand(&mut host);
    *spare = host.windows.borrow_mut().spare.take();
    result?;
    host.failure.map_or(Ok(()), Err)
}

/// Creates a hidden window with these properties, so that [`run`] can show one sooner. On Windows
/// the first window of a process takes longer than everything else about an overlay. `None` if
/// there cannot be one.
///
/// It outlasts this run of the event loop, which `winit` promises for no system. On Windows it
/// works, because there the window only depends on the thread.
///
/// # Errors
///
/// Fails if the system ends the connection to its windows.
pub fn prepare(
    event_loop: &mut EventLoop<UserEvent>,
    builder: ViewportBuilder,
) -> Result<Option<Spare>, EventLoopError> {
    let mut preparation = Preparation {
        proxy: event_loop.create_proxy(),
        builder: builder.with_visible(false),
        spare: None,
    };
    event_loop.run_app_on_demand(&mut preparation)?;
    Ok(preparation.spare)
}

/// A hidden window that waits for its use. See [`prepare`].
pub struct Spare {
    builder: ViewportBuilder,
    window: Window,
}

impl Spare {
    /// Whether it only differs in what can be changed later.
    fn fits(&self, wanted: &ViewportBuilder) -> bool {
        let changed = ViewportBuilder {
            title: wanted.title.clone(),
            position: wanted.position,
            inner_size: wanted.inner_size,
            min_inner_size: wanted.min_inner_size,
            ..self.builder.clone()
        };
        changed == *wanted
    }

    fn become_window(self, context: &Context, wanted: &ViewportBuilder) -> Window {
        if let Some(title) = &wanted.title {
            self.window.set_title(title);
        }
        egui_winit::apply_viewport_builder_to_window(context, &self.window, wanted);
        self.window
    }
}

struct Preparation {
    proxy: EventLoopProxy<UserEvent>,
    builder: ViewportBuilder,
    spare: Option<Spare>,
}

impl ApplicationHandler<UserEvent> for Preparation {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let context = Context::default();
        match create_window(&context, event_loop, &self.builder) {
            Ok(window) => {
                // Loads what connects screen readers. The real connection needs the program.
                let id = ViewportId::ROOT;
                egui_winit::State::new(context, id, event_loop, None, None, None).init_accesskit(
                    event_loop,
                    &window,
                    self.proxy.clone(),
                );
                self.spare = Some(Spare {
                    builder: self.builder.clone(),
                    window,
                });
            }
            Err(error) => tracing::warn!(%error, "no window to prepare with"),
        }
        event_loop.exit();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

/// Logs that a step of opening a window is done. The times of the log show how long each took.
fn step(done: &str) {
    tracing::trace!(target: "slothbar::timing", "{done}");
}

struct Repaint(EventLoopProxy<UserEvent>);

struct Host<P> {
    context: Context,
    program: P,
    main_window: Option<ViewportBuilder>,
    windows: Rc<RefCell<Windows>>,
    proxy: EventLoopProxy<UserEvent>,
    display: OwnedDisplayHandle,
    /// When the next frame is wanted.
    due: Option<Instant>,
    /// When the last frame ended.
    last: Option<Instant>,
    ending: Option<Ending>,
    failure: Option<RunError>,
}

/// The windows that the system has not confirmed as gone.
struct Ending {
    left: HashSet<WindowId>,
    until: Instant,
}

struct Windows {
    open: BTreeMap<ViewportId, Viewport>,
    textures: Textures,
    theme: Option<Theme>,
    /// The scale for what is laid out before its window exists.
    scale: f32,
    started: Instant,
    closing: bool,
    /// Whether windows cannot be transparent.
    opaque: bool,
    /// Counts the changes to `textures`.
    images: u64,
    spare: Option<Spare>,
}

/// A window, or the wish for one.
struct Viewport {
    builder: ViewportBuilder,
    info: ViewportInfo,
    commands: Vec<ViewportCommand>,
    frame: Option<Frame>,
    /// The latest attempt to create or draw the window failed. Every frame tries again, but only
    /// the first failure is logged.
    failed: bool,
}

/// The fields are dropped in this order, and the window has to go last.
struct Frame {
    surface: Surface<OwnedDisplayHandle, Arc<Window>>,
    input: egui_winit::State,
    window: Arc<Window>,
    shown: bool,
    /// What the window shows, unless the system may have lost it.
    picture: Option<Picture>,
}

/// Everything that decides how a window looks.
#[derive(Clone, PartialEq)]
struct Picture {
    shapes: Vec<ClippedShape>,
    pixels_per_point: f32,
    size: PhysicalSize<u32>,
    /// What shows through transparent pixels, if the system ignores transparency.
    backdrop: Color32,
    /// The state of the images, as [`Windows::images`] counts it.
    images: u64,
}

impl Windows {
    fn new(spare: Option<Spare>) -> Self {
        Self {
            open: BTreeMap::new(),
            textures: Textures::default(),
            theme: None,
            scale: 1.0,
            started: Instant::now(),
            closing: false,
            opaque: false,
            images: 0,
            spare,
        }
    }

    fn find(&mut self, window: WindowId) -> Option<&mut Viewport> {
        self.open.values_mut().find(|viewport| {
            viewport
                .frame
                .as_ref()
                .is_some_and(|frame| frame.window.id() == window)
        })
    }

    /// Adds what every viewport is told about the others.
    fn complete(&self, input: &mut RawInput) {
        input.time = Some(self.started.elapsed().as_secs_f64());
        input.viewports = self
            .open
            .iter()
            .map(|(id, viewport)| (*id, viewport.info.clone()))
            .collect();
    }

    fn system_theme(&self) -> Option<egui::Theme> {
        self.theme.map(|theme| match theme {
            Theme::Light => egui::Theme::Light,
            Theme::Dark => egui::Theme::Dark,
        })
    }

    /// The input for a frame that has no main window.
    fn root_input(&self) -> RawInput {
        let mut input = RawInput {
            viewport_id: ViewportId::ROOT,
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::splat(1.0),
            )),
            system_theme: self.system_theme(),
            ..RawInput::default()
        };
        self.complete(&mut input);
        let root = ViewportInfo {
            native_pixels_per_point: Some(self.scale),
            ..ViewportInfo::default()
        };
        input.viewports.insert(ViewportId::ROOT, root);
        input
    }

    /// The input for a frame of a window.
    fn input(&mut self, context: &Context, id: ViewportId, builder: ViewportBuilder) -> RawInput {
        let viewport = self.open.entry(id).or_insert_with(|| Viewport {
            builder: builder.clone(),
            info: ViewportInfo::default(),
            commands: Vec::new(),
            frame: None,
            failed: false,
        });
        let (changes, recreate) = viewport.builder.patch(builder);
        viewport.commands.extend(changes);
        if recreate {
            viewport.frame = None;
        }
        let mut input = if let Some(frame) = &mut viewport.frame {
            egui_winit::update_viewport_info(&mut viewport.info, context, &frame.window, false);
            // The first frame is drawn before the window can be seen.
            frame.input.take_egui_input(&frame.window)
        } else {
            let size = viewport
                .builder
                .inner_size
                .unwrap_or(egui::Vec2::splat(1.0));
            viewport.info.native_pixels_per_point = Some(self.scale);
            RawInput {
                viewport_id: id,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                system_theme: self.system_theme(),
                ..RawInput::default()
            }
        };
        self.complete(&mut input);
        input
    }

    /// Shows what a frame produced.
    fn finish(&mut self, context: &Context, id: ViewportId, output: FullOutput) {
        let FullOutput {
            platform_output,
            mut textures_delta,
            shapes,
            pixels_per_point,
            viewport_output,
        } = output;
        self.images += u64::from(!textures_delta.set.is_empty());
        self.textures.update(&mut textures_delta);
        if let Some(viewport) = self.open.get_mut(&id) {
            if id == ViewportId::ROOT && viewport.info.close_requested() {
                let commands = viewport_output.get(&id).map(|output| &output.commands);
                self.closing |=
                    !commands.is_some_and(|all| all.contains(&ViewportCommand::CancelClose));
            }
            viewport.info.events.clear();
            if let Some(frame) = &mut viewport.frame {
                let picture = Picture {
                    shapes,
                    pixels_per_point,
                    size: frame.window.inner_size(),
                    backdrop: if self.opaque || id == ViewportId::ROOT {
                        context.global_style().visuals.panel_fill
                    } else {
                        Color32::TRANSPARENT
                    },
                    images: self.images,
                };
                frame.show();
                let drawn = frame.draw(context, picture, &self.textures);
                let failed_before = std::mem::replace(&mut viewport.failed, drawn.is_err());
                if let (Err(error), false) = (drawn, failed_before) {
                    tracing::warn!(%error, "a window could not be drawn");
                }
                frame
                    .input
                    .handle_platform_output(&frame.window, platform_output);
            }
        }
        self.after(context, textures_delta, viewport_output);
    }

    /// Frees images, and does what the frame asked for.
    fn after(
        &mut self,
        context: &Context,
        mut textures: TexturesDelta,
        output: OrderedViewportIdMap<ViewportOutput>,
    ) {
        self.textures.free(&mut textures);
        for (id, output) in output {
            if id == ViewportId::ROOT {
                self.closing |= output.commands.contains(&ViewportCommand::Close);
            }
            if let Some(viewport) = self.open.get_mut(&id) {
                viewport.commands.extend(output.commands);
                viewport.obey(context);
            }
        }
    }
}

impl Viewport {
    /// Carries out commands once there is a window for them.
    fn obey(&mut self, context: &Context) {
        if let Some(frame) = self.frame.as_ref().filter(|frame| frame.shown) {
            let mut requests = Vec::new();
            egui_winit::process_viewport_commands(
                context,
                &mut self.info,
                std::mem::take(&mut self.commands),
                &frame.window,
                &mut requests,
            );
        }
    }
}

impl Frame {
    /// The window stays invisible until its first frame is ready.
    fn show(&mut self) {
        if !std::mem::replace(&mut self.shown, true) {
            step("the window is about to be shown");
            self.window.set_visible(true);
            step("the window is visible");
        }
    }

    /// Draws a picture, unless the window shows it already. Most movements of the pointer change
    /// nothing, and drawing a large window takes longer than everything else in a frame.
    fn draw(
        &mut self,
        context: &Context,
        picture: Picture,
        textures: &Textures,
    ) -> Result<(), softbuffer::SoftBufferError> {
        if self.picture.as_ref() == Some(&picture) {
            return Ok(());
        }
        self.picture = None;
        let PhysicalSize { width, height } = picture.size;
        // A minimized window has no size.
        let (Some(columns), Some(rows)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
            return Ok(());
        };
        self.surface.resize(columns, rows)?;
        let mut pixels = self.surface.buffer_mut()?;
        pixels.fill(packed(picture.backdrop));
        let primitives = context.tessellate(picture.shapes.clone(), picture.pixels_per_point);
        let mut canvas = Canvas {
            pixels: &mut pixels,
            width: width as usize,
            height: height as usize,
        };
        canvas.draw(&primitives, textures, picture.pixels_per_point);
        self.window.pre_present_notify();
        pixels.present()?;
        self.picture = Some(picture);
        Ok(())
    }
}

/// Runs and shows one window inside a frame of the program.
fn show(windows: &Weak<RefCell<Windows>>, context: &Context, viewport: ImmediateViewport<'_>) {
    let ImmediateViewport {
        ids,
        builder,
        mut viewport_ui_cb,
    } = viewport;
    let id = ids.this;
    let windows = windows.upgrade();
    let input = windows.as_ref().map_or_else(RawInput::default, |windows| {
        windows.borrow_mut().input(context, id, builder)
    });
    // It can show further windows, so nothing may be borrowed here.
    let output = context.run_ui(input, |ui| viewport_ui_cb(ui));
    if let Some(windows) = windows {
        windows.borrow_mut().finish(context, id, output);
    }
}

impl<P: Program> Host<P> {
    /// Runs a frame now, and another one right away if it asked for new windows.
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.ending.is_some() {
            return;
        }
        self.due = None;
        self.passes(event_loop);
        // Counting from the end leaves time for events, even if drawing takes long.
        self.last = Some(Instant::now());
    }

    fn passes(&mut self, event_loop: &ActiveEventLoop) {
        for _ in 0..2 {
            let input = {
                let mut windows = self.windows.borrow_mut();
                match self.main_window.clone() {
                    Some(builder) => windows.input(&self.context, ViewportId::ROOT, builder),
                    None => windows.root_input(),
                }
            };
            let output = self.context.run_ui(input, |ui| self.program.frame(ui));
            let mut windows = self.windows.borrow_mut();
            let still_open = output
                .viewport_output
                .keys()
                .copied()
                .collect::<HashSet<_>>();
            windows.finish(&self.context, ViewportId::ROOT, output);
            windows.open.retain(|id, _| still_open.contains(id));
            if windows.closing {
                drop(windows);
                self.end(event_loop);
                return;
            }
            match self.create_windows(&mut windows, event_loop) {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    self.failure = Some(error);
                    drop(windows);
                    self.end(event_loop);
                    return;
                }
            }
        }
    }

    /// Creates windows for new viewports. Returns whether there were any.
    fn create_windows(
        &self,
        windows: &mut Windows,
        event_loop: &ActiveEventLoop,
    ) -> Result<bool, RunError> {
        let theme = windows.theme;
        let mut any = false;
        let mut scale = windows.scale;
        for (id, viewport) in &mut windows.open {
            if viewport.frame.is_some() {
                continue;
            }
            match self.create_window(*id, viewport, theme, event_loop, &mut windows.spare) {
                Ok(frame) => {
                    scale = frame.window.scale_factor() as f32;
                    viewport.frame = Some(frame);
                    viewport.failed = false;
                    any = true;
                }
                Err(error) if *id == ViewportId::ROOT => {
                    return Err(RunError::MainWindow(error.to_string()));
                }
                Err(error) => {
                    if !std::mem::replace(&mut viewport.failed, true) {
                        tracing::error!(%error, "a window could not be created");
                    }
                }
            }
        }
        windows.scale = scale;
        Ok(any)
    }

    fn create_window(
        &self,
        id: ViewportId,
        viewport: &mut Viewport,
        theme: Option<Theme>,
        event_loop: &ActiveEventLoop,
        spare: &mut Option<Spare>,
    ) -> Result<Frame, Box<dyn std::error::Error>> {
        // Screen readers have to be connected before a window is visible.
        step("the content is laid out");
        let builder = viewport.builder.clone().with_visible(false);
        let window = Arc::new(match spare.take_if(|spare| spare.fits(&builder)) {
            Some(spare) => spare.become_window(&self.context, &builder),
            None => create_window(&self.context, event_loop, &builder)?,
        });
        #[cfg(windows)]
        if id == ViewportId::ROOT {
            show_icon(&window);
        }
        step("the window exists");
        let display = softbuffer::Context::new(self.display.clone())?;
        let surface = Surface::new(&display, Arc::clone(&window))?;
        let mut input = egui_winit::State::new(
            self.context.clone(),
            id,
            event_loop,
            Some(window.scale_factor() as f32),
            theme,
            None,
        );
        input.init_accesskit(event_loop, &window, self.proxy.clone());
        step("screen readers are connected");
        egui_winit::update_viewport_info(&mut viewport.info, &self.context, &window, true);
        Ok(Frame {
            surface,
            input,
            window,
            shown: false,
            picture: None,
        })
    }

    /// Runs a frame if one is due, and otherwise sleeps until then.
    fn advance(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(ending) = &self.ending {
            if ending.left.is_empty() || ending.until <= Instant::now() {
                event_loop.exit();
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(ending.until));
            }
            return;
        }
        if self.due().is_some_and(|due| due <= Instant::now()) {
            self.frame(event_loop);
        }
        event_loop.set_control_flow(match (&self.ending, self.due()) {
            (Some(ending), _) => ControlFlow::WaitUntil(ending.until),
            (None, Some(due)) => ControlFlow::WaitUntil(due),
            (None, None) => ControlFlow::Wait,
        });
    }

    fn due(&self) -> Option<Instant> {
        let earliest = self.last.map(|last| last + FRAME);
        self.due
            .map(|due| earliest.map_or(due, |earliest| due.max(earliest)))
    }

    fn request(&mut self, when: Instant) {
        self.due = Some(self.due.map_or(when, |due| due.min(when)));
    }

    /// Closes the windows. The loop goes on until the system confirms it, because some systems
    /// need the loop for that.
    fn end(&mut self, event_loop: &ActiveEventLoop) {
        let open = std::mem::take(&mut self.windows.borrow_mut().open);
        let left = open
            .values()
            .filter_map(|viewport| Some(viewport.frame.as_ref()?.window.id()))
            .collect();
        drop(open);
        self.ending = Some(Ending {
            left,
            until: Instant::now() + LAST_WORDS,
        });
        self.advance(event_loop);
    }
}

impl<P: Program> ApplicationHandler<UserEvent> for Host<P> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        {
            let mut windows = self.windows.borrow_mut();
            windows.theme = event_loop.system_theme();
            windows.opaque = is_wayland(event_loop);
            let monitor = event_loop.primary_monitor();
            windows.scale = monitor.map_or(1.0, |monitor| monitor.scale_factor() as f32);
        }
        self.advance(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.advance(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.advance(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::RequestRepaint { when, .. } => self.request(when),
            UserEvent::AccessKitActionRequest(event) => self.accessibility(event),
        }
        // While the user moves a window, Windows delivers events but nothing else.
        self.advance(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(ending) = &mut self.ending {
            if event == WindowEvent::Destroyed {
                ending.left.remove(&id);
            }
            self.advance(event_loop);
            return;
        }
        if let WindowEvent::ThemeChanged(theme) = event {
            self.windows.borrow_mut().theme = Some(theme);
        }
        let mut windows = self.windows.borrow_mut();
        let Some(viewport) = windows.find(id) else {
            return;
        };
        let mut repaint = match event {
            WindowEvent::CloseRequested => {
                viewport.info.events.push(ViewportEvent::Close);
                true
            }
            WindowEvent::RedrawRequested => {
                if let Some(frame) = &mut viewport.frame {
                    frame.picture = None;
                }
                true
            }
            _ => false,
        };
        if let Some(frame) = &mut viewport.frame {
            repaint |= frame.input.on_window_event(&frame.window, &event).repaint;
        }
        drop(windows);
        match event {
            // Windows waits for the new content, and shows garbage without it.
            WindowEvent::Resized(size) if cfg!(windows) && size.width > 0 && size.height > 0 => {
                self.frame(event_loop);
            }
            _ if repaint => self.request(Instant::now()),
            _ => {}
        }
    }
}

impl<P> Host<P> {
    fn accessibility(&mut self, event: accesskit_winit::Event) {
        match event.window_event {
            accesskit_winit::WindowEvent::InitialTreeRequested => self.context.enable_accesskit(),
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                let mut windows = self.windows.borrow_mut();
                let frame = windows.find(event.window_id);
                if let Some(frame) = frame.and_then(|viewport| viewport.frame.as_mut()) {
                    frame.input.on_accesskit_action_request(request);
                }
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                self.context.disable_accesskit();
                return;
            }
        }
        let now = Instant::now();
        self.due = Some(self.due.map_or(now, |due| due.min(now)));
    }
}

/// `softbuffer` does not pass transparency on to Wayland, so rounded corners would be black.
#[cfg(target_os = "linux")]
fn is_wayland(event_loop: &ActiveEventLoop) -> bool {
    winit::platform::wayland::ActiveEventLoopExtWayland::is_wayland(event_loop)
}

#[cfg(not(target_os = "linux"))]
const fn is_wayland(_: &ActiveEventLoop) -> bool {
    false
}

fn create_window(
    context: &Context,
    event_loop: &ActiveEventLoop,
    builder: &ViewportBuilder,
) -> Result<Window, OsError> {
    let window = egui_winit::create_window(context, event_loop, builder)?;
    #[cfg(windows)]
    if builder.decorations == Some(false) {
        use winit::platform::windows::WindowExtWindows;

        // `egui_winit` asks for a shadow. For that, `winit` moves the content down by one row,
        // which hides its last row and shows a piece of the title bar with its red close button
        // above the first one.
        window.set_undecorated_shadow(false);
    }
    Ok(window)
}

/// Gives a window the icon of the program file. Windows shows a generic one otherwise.
#[cfg(windows)]
fn show_icon(window: &Window) {
    use winit::platform::windows::{IconExtWindows, WindowExtWindows};
    use winit::window::Icon;

    // The first icon of the file, in the sizes for the title bar and the taskbar. A program that
    // was built without one keeps the generic icon.
    if let Ok(icon) = Icon::from_resource(1, None) {
        window.set_window_icon(Some(icon.clone()));
        window.set_taskbar_icon(Some(icon));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use winit::platform::windows::EventLoopBuilderExtWindows;

    #[derive(Default)]
    struct Measured(Option<Window>);

    impl ApplicationHandler<UserEvent> for Measured {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            let builder = ViewportBuilder::default()
                .with_visible(false)
                .with_decorations(false)
                .with_transparent(true)
                .with_inner_size([300.0, 200.0]);
            self.0 = create_window(&Context::default(), event_loop, &builder).ok();
            event_loop.exit();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }

    #[test]
    fn nothing_of_the_system_shows_around_a_window_without_decorations() {
        let mut event_loop = EventLoop::with_user_event()
            .with_any_thread(true)
            .build()
            .expect("an event loop");
        let mut measured = Measured::default();
        event_loop.run_app_on_demand(&mut measured).expect("a run");
        let window = measured.0.expect("a window");
        assert_eq!(
            window.inner_position().expect("a position"),
            window.outer_position().expect("a position")
        );
        assert_eq!(window.inner_size(), window.outer_size());
    }
}
