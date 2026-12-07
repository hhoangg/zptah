//! The AppKit implementation of the dock window layer. It reaches the
//! `NSWindow` through the raw handle, like `traffic_lights::floating_panel`.
pub use super::super::edge_watch::{AtomicEdgeWatch, EdgeSensor, EdgeZone, Transition};
use super::super::fullscreen::{self, ScreenWindow};
use super::super::placement::Rect;
use super::super::screen_frame::{
    GlobalRect, ScreenEntry, global_frame, global_origin, pick_screen,
};
pub use super::{DOCK_LEVEL, DockMenuItem, DockWindowOptions, DockWindowPlatform, GHOST_LEVEL};
use crate::traffic_lights::ns_window;
use block2::RcBlock;
use gpui::{Bounds, Pixels, Point, Window};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSEvent, NSEventMask, NSMenu, NSMenuItem,
    NSScreen, NSWindow, NSWindowButton, NSWindowCollectionBehavior, NSWindowSharingType,
    NSWindowStyleMask, NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue, NSPoint, NSRect,
    NSSize, NSString,
};
use std::{any::Any, cell::Cell, cell::RefCell, ptr::NonNull, rc::Rc, sync::Arc};

pub(super) struct MacosDock;

/// What a menu item reports when it is chosen: its id goes to `run`.
struct MenuAction {
    key: &'static str,
    run: Rc<dyn Fn(&str)>,
}

// The same shape as the tray's menu item (`monos/status.rs`): one closure and an id.
define_class!(
    #[unsafe(super(NSMenuItem))]
    #[name="ZptahDockMenuItem"]
    #[thread_kind=MainThreadOnly]
    #[ivars=MenuAction]
    struct DockMenuEntry;
    impl DockMenuEntry{
        #[unsafe(method(runDockAction:))]
        fn run(&self,_:Option<&AnyObject>){(self.ivars().run)(self.ivars().key);}
    }
);

impl DockMenuEntry {
    fn new(
        mtm: MainThreadMarker,
        title: &str,
        key: &'static str,
        run: Rc<dyn Fn(&str)>,
    ) -> Retained<Self> {
        let this = mtm.alloc().set_ivars(MenuAction { key, run });
        let item: Retained<Self> = unsafe {
            msg_send![super(this),initWithTitle:&*NSString::from_str(title),action:Some(sel!(runDockAction:)),keyEquivalent:&*NSString::from_str("")]
        };
        // The menu retains each item for as long as it can be invoked.
        unsafe {
            item.setTarget(Some(&item));
        }
        item
    }
}

/// The screen of a window that is ordered out and so reports none.
fn main_screen() -> Option<objc2::rc::Retained<NSScreen>> {
    NSScreen::mainScreen(MainThreadMarker::new()?)
}

fn global_rect(frame: NSRect) -> GlobalRect {
    GlobalRect::new(
        frame.origin.x,
        frame.origin.y,
        frame.size.width,
        frame.size.height,
    )
}

/// The `CGDirectDisplayID` of a screen, which is a GPUI display id.
fn screen_display_id(screen: &NSScreen) -> Option<u64> {
    let key = NSString::from_str("NSScreenNumber");
    // SAFETY: `deviceDescription` is a dictionary and `NSScreenNumber` holds an
    // `NSNumber`; both are nullable and checked.
    unsafe {
        let description: Option<Retained<AnyObject>> = msg_send![screen, deviceDescription];
        let number: Option<Retained<AnyObject>> = msg_send![&*description?, objectForKey: &*key];
        let id: u32 = msg_send![&*number?, unsignedIntValue];
        Some(u64::from(id))
    }
}

/// The frame of the screen a rect relative to `display` is relative to (see
/// `screen_frame`): the display's own screen, not the one `ns` is on now.
fn target_screen(ns: &NSWindow, display: Option<gpui::DisplayId>) -> Option<GlobalRect> {
    let screens: Vec<ScreenEntry> = MainThreadMarker::new()
        .map(|mtm| {
            NSScreen::screens(mtm)
                .iter()
                .filter_map(|screen| {
                    Some(ScreenEntry {
                        display: screen_display_id(&screen)?,
                        frame: global_rect(screen.frame()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    pick_screen(
        display.map(u64::from),
        &screens,
        ns.screen().map(|s| global_rect(s.frame())),
        main_screen().map(|s| global_rect(s.frame())),
    )
}

/// The hidden edge's pointer watch as a listen-only `CGEventTap` on a dedicated
/// thread. Unlike an `NSEvent` monitor it never wakes the main thread: the tap
/// callback only compares the location with the zone and calls `notify` on a
/// crossing. Quartz reports global top-left coordinates (y down).
mod edge_tap {
    use super::super::super::edge_watch::{AtomicEdgeWatch, EdgeZone, Transition};
    use block2::{Block, RcBlock};
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread::JoinHandle;

    type CFTypeRef = *const c_void;
    /// `CGEventTapCallBack`: proxy, event type, event, user info.
    type TapCallback = extern "C" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> *mut c_void;

    #[repr(C)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    const SESSION_EVENT_TAP: u32 = 1;
    const HEAD_INSERT_EVENT_TAP: u32 = 0;
    const LISTEN_ONLY: u32 = 1;
    const MOUSE_MOVED: u32 = 5;
    const LEFT_MOUSE_DRAGGED: u32 = 6;
    const RIGHT_MOUSE_DRAGGED: u32 = 7;
    const OTHER_MOUSE_DRAGGED: u32 = 27;
    const TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
    const TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventTapCreate(
            tap: u32,
            place: u32,
            options: u32,
            events_of_interest: u64,
            callback: TapCallback,
            user_info: *mut c_void,
        ) -> CFTypeRef;
        fn CGEventTapEnable(tap: CFTypeRef, enable: bool);
        fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopCommonModes: CFTypeRef;
        fn CFMachPortCreateRunLoopSource(
            allocator: CFTypeRef,
            port: CFTypeRef,
            order: isize,
        ) -> CFTypeRef;
        fn CFMachPortInvalidate(port: CFTypeRef);
        fn CFRunLoopGetCurrent() -> CFTypeRef;
        fn CFRunLoopAddSource(run_loop: CFTypeRef, source: CFTypeRef, mode: CFTypeRef);
        fn CFRunLoopRemoveSource(run_loop: CFTypeRef, source: CFTypeRef, mode: CFTypeRef);
        fn CFRunLoopRun();
        fn CFRunLoopStop(run_loop: CFTypeRef);
        fn CFRunLoopWakeUp(run_loop: CFTypeRef);
        fn CFRunLoopPerformBlock(run_loop: CFTypeRef, mode: CFTypeRef, block: *const c_void);
        fn CFRelease(value: CFTypeRef);
        fn CFRetain(value: CFTypeRef) -> CFTypeRef;
    }

    /// What the tap callback reaches through `user_info`. It is shared by the
    /// guard and the tap thread, and the guard drops its handle only after the
    /// thread is joined, so the raw pointer the callback gets never dangles.
    struct Shared {
        watch: AtomicEdgeWatch,
        notify: Arc<dyn Fn(Transition) + Send + Sync>,
        /// The tap port, so the callback can re-enable it.
        tap: AtomicPtr<c_void>,
    }

    /// Run-loop and port handles handed back to the guard. A run loop may be
    /// stopped and woken from any thread.
    struct Started(CFTypeRef);
    // SAFETY: `CFRunLoopPerformBlock`, `CFRunLoopWakeUp` and `CFRunLoopStop`
    // are documented as thread safe, and the loop is retained for the guard,
    // so it stays valid even if the thread ended on its own.
    unsafe impl Send for Started {}

    pub(super) struct EdgeTap {
        run_loop: CFTypeRef,
        thread: Option<JoinHandle<()>>,
        /// Dropped after the join, see `Shared`.
        _shared: Arc<Shared>,
    }

    // The guard is only held and dropped (from the main thread); `run_loop`
    // is not touched concurrently.
    impl EdgeTap {
        /// Starts the tap thread. `zone` is in global top-left coordinates and
        /// `x`, `y` is the pointer now in the same space. `None` when the
        /// system refuses the tap (checked synchronously).
        pub(super) fn start(
            zone: EdgeZone,
            x: f64,
            y: f64,
            notify: Arc<dyn Fn(Transition) + Send + Sync>,
        ) -> Option<Self> {
            let shared = Arc::new(Shared {
                watch: AtomicEdgeWatch::new(zone, x, y),
                notify,
                tap: AtomicPtr::new(ptr::null_mut()),
            });
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Option<Started>>(1);
            let thread_shared = shared.clone();
            let thread = std::thread::Builder::new()
                .name("agent-dock-edge".into())
                .spawn(move || run(thread_shared, ready_tx))
                .ok()?;
            match ready_rx.recv() {
                Ok(Some(Started(run_loop))) => Some(Self {
                    run_loop,
                    thread: Some(thread),
                    _shared: shared,
                }),
                _ => {
                    let _ = thread.join();
                    None
                }
            }
        }
    }

    impl Drop for EdgeTap {
        fn drop(&mut self) {
            // The thread disables the tap itself once its loop returns, so the
            // port (which it may already have released) is not touched here.
            // Queued on the thread's loop, so it runs once the loop runs even
            // when the thread has not entered `CFRunLoopRun` yet.
            let stop = RcBlock::new(|| {
                // SAFETY: runs on the tap thread, inside its run loop.
                unsafe { CFRunLoopStop(CFRunLoopGetCurrent()) };
            });
            // SAFETY: `run_loop` is retained by `run`, so it is live even when
            // the thread already ended (the block then never runs); the block
            // is copied by the call.
            unsafe {
                CFRunLoopPerformBlock(
                    self.run_loop,
                    kCFRunLoopCommonModes,
                    &*stop as *const Block<dyn Fn()> as *const c_void,
                );
                CFRunLoopWakeUp(self.run_loop);
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            // SAFETY: the retain taken in `run`, released once.
            unsafe { CFRelease(self.run_loop) };
        }
    }

    /// The tap thread: creates the tap, reports the outcome, runs the loop
    /// and releases everything when the loop stops.
    fn run(shared: Arc<Shared>, ready: mpsc::SyncSender<Option<Started>>) {
        let mask: u64 = (1 << MOUSE_MOVED)
            | (1 << LEFT_MOUSE_DRAGGED)
            | (1 << RIGHT_MOUSE_DRAGGED)
            | (1 << OTHER_MOUSE_DRAGGED);
        let user_info = Arc::as_ptr(&shared) as *mut c_void;
        // SAFETY: `callback` has the `CGEventTapCallBack` signature, and
        // `user_info` outlives the tap (see `Shared`).
        let tap = unsafe {
            CGEventTapCreate(
                SESSION_EVENT_TAP,
                HEAD_INSERT_EVENT_TAP,
                LISTEN_ONLY,
                mask,
                callback,
                user_info,
            )
        };
        if tap.is_null() {
            let _ = ready.send(None);
            return;
        }
        // SAFETY: `tap` is a live mach port; a null allocator is the default.
        let source = unsafe { CFMachPortCreateRunLoopSource(ptr::null(), tap, 0) };
        if source.is_null() {
            // SAFETY: `tap` was created above and is not shared yet.
            unsafe {
                CFMachPortInvalidate(tap);
                CFRelease(tap);
            }
            let _ = ready.send(None);
            return;
        }
        shared.tap.store(tap as *mut c_void, Ordering::SeqCst);
        // SAFETY: both are live, on this thread's loop.
        let run_loop = unsafe {
            // Retained for the guard: the loop is freed when this thread ends
            // (also when the system invalidates the port and the loop returns
            // on its own), and the guard still stops and wakes it on drop.
            let run_loop = CFRetain(CFRunLoopGetCurrent());
            CFRunLoopAddSource(run_loop, source, kCFRunLoopCommonModes);
            CGEventTapEnable(tap, true);
            run_loop
        };
        if ready.send(Some(Started(run_loop))).is_err() {
            // The starter is gone: nothing will stop this loop, so end it here.
            // SAFETY: the same objects as above.
            unsafe {
                CGEventTapEnable(tap, false);
                CFRunLoopRemoveSource(run_loop, source, kCFRunLoopCommonModes);
                CFMachPortInvalidate(tap);
                CFRelease(source);
                CFRelease(tap);
                CFRelease(run_loop);
            }
            return;
        }
        // SAFETY: returns when the guard's stop block runs, or when the system
        // invalidated the port and the loop has no source left. In that case the
        // watch is dead (the thread ends, no spinning) and the strip logic is
        // rebuilt with the next display or autohide change.
        unsafe {
            CFRunLoopRun();
            // The callback runs on this thread only, so nothing re-enables the
            // tap after this.
            shared.tap.store(ptr::null_mut(), Ordering::SeqCst);
            CGEventTapEnable(tap, false);
            CFRunLoopRemoveSource(run_loop, source, kCFRunLoopCommonModes);
            CFMachPortInvalidate(tap);
            CFRelease(source);
            CFRelease(tap);
        }
        drop(shared);
    }

    /// No allocation, no lock: a location read, a few atomics and, on a
    /// crossing only, the notify (a channel send).
    extern "C" fn callback(
        _: *mut c_void,
        kind: u32,
        event: *mut c_void,
        user_info: *mut c_void,
    ) -> *mut c_void {
        // SAFETY: `user_info` is the `Shared` the guard keeps alive until the
        // thread has stopped.
        let shared = unsafe { &*(user_info as *const Shared) };
        match kind {
            TAP_DISABLED_BY_TIMEOUT | TAP_DISABLED_BY_USER_INPUT => {
                let tap = shared.tap.load(Ordering::SeqCst);
                if !tap.is_null() {
                    // SAFETY: the port lives until the thread ends.
                    unsafe { CGEventTapEnable(tap, true) };
                }
            }
            _ => {
                // SAFETY: `event` is the live event of this callback.
                let at = unsafe { CGEventGetLocation(event) };
                if let Some(transition) = shared.watch.moved(at.x, at.y) {
                    (shared.notify)(transition);
                }
            }
        }
        // A listen-only tap ignores the return value; the event goes on unchanged.
        event
    }
}

/// The window server's list of on-screen windows, through
/// `CGWindowListCopyWindowInfo`. Geometry, layer and owner pid need no
/// permission (only titles need Screen Recording, and they are never read).
mod window_list {
    use super::ScreenWindow;
    use crate::agent_dock::placement::Rect;
    use std::ffi::c_void;

    type CFTypeRef = *const c_void;

    #[repr(C)]
    #[derive(Default)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    /// `kCGWindowListOptionOnScreenOnly`: windows of other Spaces are absent,
    /// so a Space change alone ends the full-screen state.
    const ON_SCREEN_ONLY: u32 = 1;
    /// `kCGNullWindowID`.
    const NULL_WINDOW: u32 = 0;
    /// `kCFNumberSInt32Type`.
    const SINT32: isize = 3;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
        fn CGDisplayBounds(display: u32) -> CGRect;
        fn CGMainDisplayID() -> u32;
        fn CGRectMakeWithDictionaryRepresentation(dict: CFTypeRef, rect: *mut CGRect) -> bool;
        static kCGWindowBounds: CFTypeRef;
        static kCGWindowLayer: CFTypeRef;
        static kCGWindowOwnerPID: CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFNumberGetValue(number: CFTypeRef, kind: isize, out: *mut c_void) -> u8;
        fn CFRelease(value: CFTypeRef);
    }

    /// An `i32` from a `CFNumber` entry of a window dictionary.
    ///
    /// # Safety
    /// `dict` is a live `CFDictionary` and `key` a CF string.
    unsafe fn number(dict: CFTypeRef, key: CFTypeRef) -> Option<i32> {
        // SAFETY: the caller guarantees `dict` and `key`.
        let value = unsafe { CFDictionaryGetValue(dict, key) };
        if value.is_null() {
            return None;
        }
        let mut out = 0i32;
        // SAFETY: `value` is a `CFNumber` for these keys and `out` is an `i32`.
        let ok = unsafe { CFNumberGetValue(value, SINT32, (&mut out as *mut i32).cast()) };
        (ok != 0).then_some(out)
    }

    /// The display's rect in global coordinates (origin at the top-left of
    /// the primary display), the space `kCGWindowBounds` uses. GPUI's own
    /// `bounds()` reports a zero origin, so it cannot be compared with a window.
    pub(super) fn display_rect(display: u32) -> Rect {
        // SAFETY: the call only reads the display configuration.
        let rect = unsafe { CGDisplayBounds(display) };
        Rect::new(
            rect.origin.x as f32,
            rect.origin.y as f32,
            rect.size.width as f32,
            rect.size.height as f32,
        )
    }

    /// The height of the primary display: AppKit's y axis starts at its bottom.
    pub(super) fn primary_height() -> f64 {
        // SAFETY: the calls only read the display configuration.
        unsafe { CGDisplayBounds(CGMainDisplayID()) }.size.height
    }

    /// The on-screen windows, front to back, or `None` when the call fails.
    pub(super) fn on_screen() -> Option<Vec<ScreenWindow>> {
        // SAFETY: the call has no preconditions; it returns an owned array or null.
        let list = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, NULL_WINDOW) };
        if list.is_null() {
            return None;
        }
        // SAFETY: `list` is a live `CFArray` until the `CFRelease` below; its
        // elements are `CFDictionary` values owned by it, and the three keys
        // are CoreGraphics constants.
        let windows = unsafe {
            let (bounds_key, layer_key, pid_key) =
                (kCGWindowBounds, kCGWindowLayer, kCGWindowOwnerPID);
            (0..CFArrayGetCount(list))
                .filter_map(|i| {
                    let dict = CFArrayGetValueAtIndex(list, i);
                    if dict.is_null() {
                        return None;
                    }
                    let bounds = CFDictionaryGetValue(dict, bounds_key);
                    let mut rect = CGRect::default();
                    if bounds.is_null()
                        || !CGRectMakeWithDictionaryRepresentation(bounds, &mut rect)
                    {
                        return None;
                    }
                    Some(ScreenWindow {
                        layer: number(dict, layer_key)?,
                        pid: number(dict, pid_key)?,
                        rect: Rect::new(
                            rect.origin.x as f32,
                            rect.origin.y as f32,
                            rect.size.width as f32,
                            rect.size.height as f32,
                        ),
                    })
                })
                .collect()
        };
        // SAFETY: `list` came from a "Copy" function, so this call owns it.
        unsafe { CFRelease(list) };
        Some(windows)
    }
}

/// Ends the notifications when dropped.
struct Observation {
    center: Retained<NSNotificationCenter>,
    tokens: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl Drop for Observation {
    fn drop(&mut self) {
        for token in &self.tokens {
            // SAFETY: `token` is what `addObserverForName` returned for this center.
            unsafe {
                self.center
                    .removeObserver(AsRef::<AnyObject>::as_ref(&**token))
            };
        }
    }
}

/// The two mouse monitors of the hidden edge. Dropping it removes both. Only the
/// fallback when the event tap (`edge_tap`) cannot start: every event wakes the
/// main thread run loop, which costs a few percent of CPU while the pointer moves.
///
/// The global monitor sees the pointer while another app is active, the local
/// one while this app is. Mouse events need no Accessibility permission to be
/// monitored globally (Apple's `NSEvent` documentation limits that to key
/// events), so the reveal works with no prompt. Each callback only reads
/// `NSEvent.mouseLocation` and compares it with the cached zone; it leaves
/// the sensor (and so GPUI) alone unless the pointer crossed the zone border.
struct EdgeMonitors {
    global: Retained<AnyObject>,
    local: Retained<AnyObject>,
}

impl EdgeMonitors {
    fn install(zone: EdgeZone, notify: Arc<dyn Fn(Transition) + Send + Sync>) -> Option<Self> {
        let at = NSEvent::mouseLocation();
        let sensor = Rc::new(EdgeSensor::new(
            AtomicEdgeWatch::new(zone, at.x, at.y),
            notify,
        ));
        let feed = {
            let sensor = sensor.clone();
            move || {
                let at = NSEvent::mouseLocation();
                sensor.feed(at.x, at.y);
            }
        };
        let global_feed = feed.clone();
        let global = RcBlock::new(move |_: NonNull<NSEvent>| global_feed());
        let local = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            feed();
            // The event goes on to the app unchanged.
            event.as_ptr()
        });
        let mask = NSEventMask::MouseMoved
            | NSEventMask::LeftMouseDragged
            | NSEventMask::RightMouseDragged
            | NSEventMask::OtherMouseDragged;
        let global = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &global)?;
        // SAFETY: the block returns the event it was given, a valid pointer.
        let local = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &local) };
        let Some(local) = local else {
            // SAFETY: `global` is what `addGlobalMonitor` returned.
            unsafe { NSEvent::removeMonitor(&global) };
            return None;
        };
        Some(Self { global, local })
    }
}

impl Drop for EdgeMonitors {
    fn drop(&mut self) {
        // SAFETY: both are what the add methods returned, removed once.
        unsafe {
            NSEvent::removeMonitor(&self.global);
            NSEvent::removeMonitor(&self.local);
        }
    }
}

impl MacosDock {
    /// A never-key, mouse-transparent window with no shadow, ordered out: the
    /// style of the ghost frame and of the hover card.
    fn configure_overlay(&self, window: &Window, level: isize, capture_hidden: bool) {
        let Some(ns) = ns_window(window) else {
            return;
        };
        ns.setLevel(level);
        ns.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        ns.setHasShadow(false);
        // Clicks go through the window to whatever is below it, for its whole life.
        ns.setIgnoresMouseEvents(true);
        self.set_capture_hidden(window, capture_hidden);
        ns.orderOut(None);
    }
}

/// `mask` without the titled and full-size-content bits, which give a window
/// rounded corners; every other bit (such as the non-activating panel one) stays.
fn dock_style_mask(mask: NSWindowStyleMask) -> NSWindowStyleMask {
    mask & !(NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView)
}

impl DockWindowPlatform for MacosDock {
    fn supported(&self) -> bool {
        true
    }

    fn configure(&self, window: &Window, options: DockWindowOptions) {
        let Some(ns) = ns_window(window) else {
            return;
        };
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = ns.standardWindowButton(kind) {
                button.setHidden(true);
            }
        }
        // GPUI builds a titleless pop-up still with a Titled mask, and macOS
        // rounds the corners of a titled window, which clips the flare tip
        // that sits in the window's top screen-side corner. Drop Titled and
        // FullSizeContentView so the window is square; the frame and content
        // rect are then identical.
        ns.setStyleMask(dock_style_mask(ns.styleMask()));
        ns.setLevel(options.level);
        ns.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        ns.setHasShadow(false);
        self.set_capture_hidden(window, options.capture_hidden);
    }

    fn set_frame(
        &self,
        window: &Window,
        display: Option<gpui::DisplayId>,
        bounds: Bounds<Pixels>,
    ) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        // `bounds` is relative to the top-left of `display` (GPUI's window
        // bounds are); AppKit's y runs up from the bottom of the global space.
        let Some(area) = target_screen(&ns, display) else {
            return false;
        };
        let global = global_frame(
            area,
            GlobalRect::new(
                f64::from(bounds.origin.x.as_f32()),
                f64::from(bounds.origin.y.as_f32()),
                f64::from(bounds.size.width.as_f32()),
                f64::from(bounds.size.height.as_f32()),
            ),
        );
        let frame = NSRect::new(
            NSPoint::new(global.x, global.y),
            NSSize::new(global.w, global.h),
        );
        if ns.frame() != frame {
            ns.setFrame_display(frame, false);
        }
        true
    }

    fn set_capture_hidden(&self, window: &Window, hidden: bool) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        let wanted = if hidden {
            NSWindowSharingType::None
        } else {
            NSWindowSharingType::ReadOnly
        };
        ns.setSharingType(wanted);
        ns.sharingType() == wanted
    }

    fn other_app_fullscreen(&self, display: gpui::DisplayId) -> Option<bool> {
        // A GPUI display id is the `CGDirectDisplayID`.
        let display = window_list::display_rect(u64::from(display) as u32);
        let windows = window_list::on_screen()?;
        Some(fullscreen::covers_display(
            &windows,
            display,
            std::process::id() as i32,
        ))
    }

    fn observe_fullscreen(&self, notify: Box<dyn Fn() + Send + Sync>) -> Option<Box<dyn Any>> {
        // The workspace center, not the default one: both notifications are
        // posted there. A full screen starts with a Space change, and ends
        // with one or with the full-screen app being replaced by another.
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::from(notify);
        let queue = NSOperationQueue::mainQueue();
        let mut tokens = Vec::new();
        // SAFETY: both names are framework constants.
        let names = unsafe {
            [
                NSWorkspaceActiveSpaceDidChangeNotification,
                NSWorkspaceDidActivateApplicationNotification,
            ]
        };
        for name in names {
            let notify = Arc::clone(&notify);
            let block = RcBlock::new(move |_: NonNull<NSNotification>| notify());
            // SAFETY: the block only calls `notify`, which is `Send + Sync`,
            // and the main queue runs it on the main thread.
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    Some(&queue),
                    &block,
                )
            };
            tokens.push(token);
        }
        Some(Box::new(Observation { center, tokens }))
    }

    fn configure_ghost(&self, window: &Window, capture_hidden: bool) {
        self.configure_overlay(window, GHOST_LEVEL, capture_hidden);
    }

    fn set_visible(&self, window: &Window, visible: bool) {
        let Some(ns) = ns_window(window) else {
            return;
        };
        if visible {
            // In front within its level, without becoming key or activating the
            // app. The shape window's level is below the dock and the panel, so
            // this never raises it over either.
            ns.orderFrontRegardless();
        } else {
            ns.orderOut(None);
        }
    }

    fn set_alpha(&self, window: &Window, alpha: f32) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        ns.setAlphaValue(f64::from(alpha.clamp(0., 1.)));
        true
    }

    fn set_origin(
        &self,
        window: &Window,
        display: Option<gpui::DisplayId>,
        x: f32,
        y: f32,
    ) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        let Some(area) = target_screen(&ns, display) else {
            return false;
        };
        let height = ns.frame().size.height;
        let (gx, gy) = global_origin(area, f64::from(x), f64::from(y), height);
        ns.setFrameOrigin(NSPoint::new(gx, gy));
        true
    }

    fn configure_hover_card(&self, window: &Window, capture_hidden: bool) {
        self.configure_overlay(window, DOCK_LEVEL, capture_hidden);
    }

    fn show_context_menu(
        &self,
        window: &Window,
        at: Point<Pixels>,
        items: &[DockMenuItem],
        on_pick: Box<dyn FnOnce(&str)>,
    ) -> bool {
        let (Some(ns), Some(mtm)) = (ns_window(window), MainThreadMarker::new()) else {
            return false;
        };
        // `at` is in the window's top-left space; the menu wants screen
        // coordinates, which run up from the bottom of the global space.
        let frame = ns.frame();
        let location = NSPoint::new(
            frame.origin.x + f64::from(at.x.as_f32()),
            frame.origin.y + frame.size.height - f64::from(at.y.as_f32()),
        );
        let pick = Rc::new(RefCell::new(Some(on_pick)));
        let run: Rc<dyn Fn(&str)> = Rc::new(move |id| {
            if let Some(on_pick) = pick.borrow_mut().take() {
                on_pick(id);
            }
        });
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        for item in items {
            menu.addItem(&DockMenuEntry::new(mtm, item.title, item.id, run.clone()));
        }
        // The menu tracks events in a loop of its own and returns when it
        // closes. The caller is inside a GPUI update, so the loop starts from
        // the main queue, where no update is on the stack.
        let menu = Cell::new(Some(menu));
        let block = RcBlock::new(move || {
            if let Some(menu) = menu.take() {
                let _ = menu.popUpMenuPositioningItem_atLocation_inView(None, location, None);
            }
        });
        // SAFETY: the block runs on the main queue, the thread that built the
        // menu and the items it captures.
        unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
        true
    }

    fn hides_when_tucked(&self) -> bool {
        true
    }

    fn display_global(&self, display: gpui::DisplayId) -> Option<(Rect, f32)> {
        // A GPUI display id is the `CGDirectDisplayID`; its global rect has a
        // top-left origin.
        let rect = window_list::display_rect(u64::from(display) as u32);
        Some((rect, window_list::primary_height() as f32))
    }

    fn observe_screens(&self, notify: Box<dyn Fn() + Send + Sync>) -> Option<Box<dyn Any>> {
        // `NSApplicationDidChangeScreenParametersNotification` is posted for a
        // rearrangement and a primary change too, which GPUI's own display
        // observer does not report (its bounds origin is always 0).
        let center = NSNotificationCenter::defaultCenter();
        let queue = NSOperationQueue::mainQueue();
        let block = RcBlock::new(move |_: NonNull<NSNotification>| notify());
        // SAFETY: the name is a framework constant, and the block only calls
        // `notify`, which is `Send + Sync`, on the main queue.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
                Some(&queue),
                &block,
            )
        };
        Some(Box::new(Observation {
            center,
            tokens: vec![token],
        }))
    }

    fn pointer_in(&self, display: gpui::DisplayId, rect: Rect) -> Option<bool> {
        let (global, primary_h) = self.display_global(display)?;
        let zone = EdgeZone::from_display(rect, global, f64::from(primary_h));
        let at = NSEvent::mouseLocation();
        Some(zone.contains(at.x, at.y))
    }

    fn watch_edge(
        &self,
        display: gpui::DisplayId,
        zone: Rect,
        notify: Arc<dyn Fn(Transition) + Send + Sync>,
    ) -> Option<Box<dyn Any>> {
        // Converted once here, not per event.
        let (global, primary_h) = self.display_global(display)?;
        // The preferred watch: a listen-only event tap on its own thread, which
        // never wakes the main thread. It needs the system to allow the tap.
        let top_left = EdgeZone::from_display_top_left(zone, global);
        let at = NSEvent::mouseLocation();
        let pointer_y = f64::from(primary_h) - at.y;
        if let Some(tap) = edge_tap::EdgeTap::start(top_left, at.x, pointer_y, notify.clone()) {
            return Some(Box::new(tap));
        }
        // The tap was refused (no permission, or the system gave none): fall
        // back to NSEvent monitors so the reveal keeps working, at a higher
        // idle cost.
        let zone = EdgeZone::from_display(zone, global, f64::from(primary_h));
        let monitors = EdgeMonitors::install(zone, notify)?;
        Some(Box::new(monitors))
    }
}

#[cfg(test)]
mod style_mask_tests {
    use super::*;

    #[test]
    fn the_dock_style_mask_drops_titled_and_full_size_content_and_keeps_the_rest() {
        let nonactivating = NSWindowStyleMask::from_bits_retain(1 << 7);
        let mask = NSWindowStyleMask::Titled
            | NSWindowStyleMask::FullSizeContentView
            | NSWindowStyleMask::Closable
            | nonactivating;
        let out = dock_style_mask(mask);
        assert!(!out.contains(NSWindowStyleMask::Titled));
        assert!(!out.contains(NSWindowStyleMask::FullSizeContentView));
        assert!(out.contains(NSWindowStyleMask::Closable));
        assert!(out.contains(nonactivating));
    }
}
