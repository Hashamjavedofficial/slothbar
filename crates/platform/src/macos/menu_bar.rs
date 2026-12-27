//! Menu bar items: the icon, and one item per metric.
//!
//! Every item is a standard button, so it works with the keyboard and with VoiceOver.

use std::cell::RefCell;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSBitmapImageRep, NSButton, NSCellImagePosition,
    NSDeviceRGBColorSpace, NSEventMask, NSEventModifierFlags, NSEventType, NSFont,
    NSFontWeightRegular, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusBarButton, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSAppleEventManager, NSPoint, NSSize, NSString, ns_string};
use slothbar_core::layout::Metric;

use super::displays::{primary_height, to_pixels};
use crate::ShellError;
use crate::geometry::Rect;
use crate::tray::{
    Tray, TrayCommand, TrayEvent, TrayFeatures, TrayImage, TrayMenuItem, TrayMetric, TrayState,
    Wake,
};

/// The icon's size in points. Apple's own menu bar icons are about this large.
const ICON_POINTS: f64 = 18.0;
/// The tag of the icon's button. Metric buttons count up from one.
const ICON_TAG: isize = 0;
/// 'aevt' and 'rapp': the user opened the application again while it was running.
const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
const REOPEN: u32 = u32::from_be_bytes(*b"rapp");

struct TargetState {
    events: RefCell<Vec<TrayEvent>>,
    metrics: RefCell<Vec<Metric>>,
    commands: RefCell<Vec<Option<TrayCommand>>>,
    menu: RefCell<Option<Retained<NSMenu>>>,
    wake: Wake,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Target` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SlothBarMenuBarTarget"]
    #[ivars = TargetState]
    struct Target;

    impl Target {
        // SAFETY: AppKit passes the button that the action was set on.
        #[unsafe(method(itemActivated:))]
        fn item_activated(&self, sender: &NSStatusBarButton) {
            if wants_menu(self.mtm()) {
                // Keep the menu alive without holding the cell, because the menu runs its own
                // event loop and the application can replace the menu meanwhile.
                let menu = self.ivars().menu.borrow().clone();
                if let Some(menu) = menu {
                    let below = NSPoint::new(0.0, sender.bounds().size.height + 4.0);
                    menu.popUpMenuPositioningItem_atLocation_inView(None, below, Some(sender));
                }
                return;
            }
            let anchor = anchor(sender);
            let metric = usize::try_from(sender.tag() - 1)
                .ok()
                .and_then(|index| self.ivars().metrics.borrow().get(index).copied());
            self.report(match metric {
                Some(metric) => TrayEvent::MetricActivated { metric, anchor },
                None => TrayEvent::Activated { anchor },
            });
        }

        // SAFETY: AppKit passes the menu item that the action was set on.
        #[unsafe(method(commandChosen:))]
        fn command_chosen(&self, sender: &NSMenuItem) {
            let command = usize::try_from(sender.tag())
                .ok()
                .and_then(|index| self.ivars().commands.borrow().get(index).copied())
                .flatten();
            if let Some(command) = command {
                self.report(TrayEvent::Command(command));
            }
        }

        // SAFETY: The signature is that of an Apple event handler.
        #[unsafe(method(reopened:reply:))]
        fn reopened(&self, _event: &AnyObject, _reply: &AnyObject) {
            self.report(TrayEvent::Activated { anchor: None });
        }
    }
);

impl Target {
    fn new(wake: Wake, main_thread: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(TargetState {
            events: RefCell::default(),
            metrics: RefCell::default(),
            commands: RefCell::default(),
            menu: RefCell::default(),
            wake,
        });
        // SAFETY: `init` is NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn report(&self, event: TrayEvent) {
        self.ivars().events.borrow_mut().push(event);
        (self.ivars().wake)();
    }
}

/// Whether the current click asks for the menu. VoiceOver and the keyboard send no mouse event.
fn wants_menu(main_thread: MainThreadMarker) -> bool {
    NSApplication::sharedApplication(main_thread)
        .currentEvent()
        .is_some_and(|event| match event.r#type() {
            NSEventType::RightMouseUp => true,
            NSEventType::LeftMouseUp => event
                .modifierFlags()
                .contains(NSEventModifierFlags::Control),
            _ => false,
        })
}

fn anchor(button: &NSStatusBarButton) -> Option<Rect> {
    let window = button.window()?;
    Some(to_pixels(
        window.frame(),
        primary_height(button.mtm()),
        window.backingScaleFactor(),
    ))
}

/// The items in the menu bar.
pub struct MenuBar {
    icon: NSStatusItemGuard,
    metrics: Vec<NSStatusItemGuard>,
    target: Retained<Target>,
    shown: TrayState,
    available: bool,
    main_thread: MainThreadMarker,
}

/// Removes an item from the menu bar when dropped.
struct NSStatusItemGuard(Retained<NSStatusItem>);

impl Drop for NSStatusItemGuard {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.0);
    }
}

impl MenuBar {
    pub fn new(state: &TrayState, wake: Wake, main_thread: MainThreadMarker) -> Self {
        let target = Target::new(wake, main_thread);
        // SAFETY: The arguments match the documented signature, and the selector exists on
        // `target` with the expected parameters. `Drop` removes the handler before `target` goes.
        unsafe {
            let _: () = msg_send![
                &NSAppleEventManager::sharedAppleEventManager(),
                setEventHandler: &*target,
                andSelector: sel!(reopened:reply:),
                forEventClass: CORE_EVENT,
                andEventID: REOPEN,
            ];
        }
        let icon = add_item(ns_string!("SlothBar"), ICON_TAG, &target, main_thread);
        let mut menu_bar = Self {
            icon,
            metrics: Vec::new(),
            target,
            shown: state.clone(),
            available: true,
            main_thread,
        };
        menu_bar.show_icon(state);
        menu_bar.show_menu(state);
        menu_bar.show_metrics(&state.metrics);
        menu_bar
    }

    fn show_icon(&self, state: &TrayState) {
        if let Some(button) = self.icon.0.button(self.main_thread) {
            button.setImage(image(&state.icons, state.template).as_deref());
            button.setImagePosition(NSCellImagePosition::ImageOnly);
            button.setToolTip(Some(&NSString::from_str(&state.tooltip)));
            button.setAccessibilityLabel(Some(&NSString::from_str(&state.tooltip)));
        }
    }

    fn show_menu(&self, state: &TrayState) {
        let menu = NSMenu::new(self.main_thread);
        menu.setAutoenablesItems(false);
        let mut commands = Vec::new();
        for (tag, item) in (0_isize..).zip(&state.menu) {
            let (label, command) = match item {
                TrayMenuItem::Separator => {
                    menu.addItem(&NSMenuItem::separatorItem(self.main_thread));
                    commands.push(None);
                    continue;
                }
                TrayMenuItem::Text(text) => (text, None),
                TrayMenuItem::Command { command, label } => (label, Some(*command)),
            };
            // SAFETY: The selector exists on `target` and takes the sender. The menu does not
            // retain its target, which lives at least as long, because `Target` owns the menu.
            let line = unsafe {
                let line = NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(self.main_thread),
                    &NSString::from_str(label),
                    Some(sel!(commandChosen:)),
                    ns_string!(""),
                );
                line.setTarget(Some(&self.target));
                line
            };
            line.setTag(tag);
            line.setEnabled(command.is_some());
            menu.addItem(&line);
            commands.push(command);
        }
        *self.target.ivars().commands.borrow_mut() = commands;
        *self.target.ivars().menu.borrow_mut() = Some(menu);
    }

    /// Changes texts in place, so that an open menu stays open. Returns whether that was enough.
    fn update_menu(&self, items: &[TrayMenuItem]) -> bool {
        let menu = self.target.ivars().menu.borrow();
        let Some(menu) = menu.as_ref() else {
            return false;
        };
        if !crate::tray::same_structure(&self.shown.menu, items) {
            return false;
        }
        for (index, item) in (0_isize..).zip(items) {
            if let TrayMenuItem::Text(label) | TrayMenuItem::Command { label, .. } = item
                && let Some(line) = menu.itemAtIndex(index)
            {
                line.setTitle(&NSString::from_str(label));
            }
        }
        true
    }

    fn show_metrics(&mut self, metrics: &[TrayMetric]) {
        let order = |metrics: &[TrayMetric]| -> Vec<Metric> {
            metrics.iter().map(|metric| metric.metric).collect()
        };
        if self.metrics.len() != metrics.len()
            || *self.target.ivars().metrics.borrow() != order(metrics)
        {
            self.metrics.clear();
            // macOS puts a new item to the left of the earlier ones.
            let mut items: Vec<_> = (1_isize..)
                .zip(metrics)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|(tag, metric)| {
                    let name = NSString::from_str(&format!("SlothBar {:?}", metric.metric));
                    add_item(&name, tag, &self.target, self.main_thread)
                })
                .collect();
            items.reverse();
            self.metrics = items;
            *self.target.ivars().metrics.borrow_mut() = order(metrics);
        }
        for (item, metric) in self.metrics.iter().zip(metrics) {
            if let Some(button) = item.0.button(self.main_thread) {
                button.setTitle(&NSString::from_str(&metric.text));
                button.setAccessibilityLabel(Some(&NSString::from_str(&metric.spoken)));
            }
        }
    }
}

/// Adds an item that sends its clicks to `target`. macOS remembers its position under `name`.
fn add_item(
    name: &NSString,
    tag: isize,
    target: &Target,
    main_thread: MainThreadMarker,
) -> NSStatusItemGuard {
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    item.setAutosaveName(Some(name));
    if let Some(button) = item.button(main_thread) {
        let button: &NSButton = &button;
        button.setTag(tag);
        // Digits of equal width keep the menu bar from moving with every reading.
        // SAFETY: The constant is initialized by AppKit before any code runs.
        let weight = unsafe { NSFontWeightRegular };
        let size = NSFont::menuBarFontOfSize(0.0).pointSize();
        button.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(
            size, weight,
        )));
        button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
        // SAFETY: The selector exists on `target` and takes the sender. The button does not retain
        // its target. `MenuBar` declares its items before `target`, so they are dropped first.
        unsafe {
            button.setTarget(Some(target));
            button.setAction(Some(sel!(itemActivated:)));
        }
    }
    NSStatusItemGuard(item)
}

/// Converts the largest icon, which stays sharp on every display.
fn image(icons: &[TrayImage], template: bool) -> Option<Retained<NSImage>> {
    let icon = icons.iter().max_by_key(|icon| icon.width())?;
    let (width, height) = (
        isize::try_from(icon.width()).ok()?,
        isize::try_from(icon.height()).ok()?,
    );
    // SAFETY: Without planes, AppKit allocates `height` rows of `width * 4` bytes itself. The
    // other arguments describe 8-bit RGBA, which it supports.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            ptr::null_mut(),
            width,
            height,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            width * 4,
            32,
        )
    }?;
    // AppKit expects colors that are already multiplied by their opacity.
    let premultiplied: Vec<u8> = icon
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| {
            let scale = |channel: u8| (u16::from(channel) * u16::from(a) / 255) as u8;
            [scale(r), scale(g), scale(b), a]
        })
        .collect();
    let data = bitmap.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: `data` points to `height * width * 4` writable bytes, as requested above, and
    // `TrayImage` guarantees that `premultiplied` has the same length. They cannot overlap.
    unsafe { ptr::copy_nonoverlapping(premultiplied.as_ptr(), data, premultiplied.len()) };
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(ICON_POINTS, ICON_POINTS));
    image.addRepresentation(&bitmap);
    image.setTemplate(template);
    Some(image)
}

impl Tray for MenuBar {
    fn set(&mut self, state: &TrayState) -> Result<(), ShellError> {
        if *state == self.shown {
            return Ok(());
        }
        if state.icons != self.shown.icons
            || state.template != self.shown.template
            || state.tooltip != self.shown.tooltip
        {
            self.show_icon(state);
        }
        if state.menu != self.shown.menu && !self.update_menu(&state.menu) {
            self.show_menu(state);
        }
        if state.metrics != self.shown.metrics {
            self.show_metrics(&state.metrics);
        }
        self.shown = state.clone();
        Ok(())
    }

    fn poll(&mut self) -> Vec<TrayEvent> {
        let mut events = self.target.ivars().events.take();
        let available = self.available();
        if available != self.available {
            self.available = available;
            events.push(TrayEvent::AvailabilityChanged { available });
        }
        events
    }

    fn available(&self) -> bool {
        // An item that the user switched off, or that macOS has no room for, is on no display.
        self.icon.0.isVisible()
            && self
                .icon
                .0
                .button(self.main_thread)
                .and_then(|button| button.window())
                .is_some_and(|window| window.screen().is_some())
    }

    fn features(&self) -> TrayFeatures {
        TrayFeatures {
            text: false,
            metrics: true,
        }
    }
}

impl Drop for MenuBar {
    fn drop(&mut self) {
        // SAFETY: The arguments match the documented signature.
        unsafe {
            let _: () = msg_send![
                &NSAppleEventManager::sharedAppleEventManager(),
                removeEventHandlerForEventClass: CORE_EVENT,
                andEventID: REOPEN,
            ];
        }
    }
}
