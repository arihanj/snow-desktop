//! Snow Desktop for the Mac. The snow itself is the same code as in the Windows version.

#![allow(dead_code)] // the parts for windows and snowballs are not used here yet

#[path = "../../src/art.rs"]
mod art;
#[path = "../../src/settings.rs"]
mod settings;
#[path = "../../src/sim.rs"]
mod sim;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_io_surface::*;
use objc2_quartz_core::{CALayer, CATransaction};
use settings::{Amount, Settings};
use sim::{Area, Snow, Solid, Surface};
use std::cell::RefCell;
use std::time::{Instant, SystemTime};

const PAUSE: isize = 1;
const LIGHT: isize = 2;
const MEDIUM: isize = 3;
const HEAVY: isize = 4;
const WIND: isize = 5;
const CLEAR: isize = 6;
const QUIT: isize = 7;
const DOCK: isize = 1 << 40;

struct App {
    window: Retained<NSWindow>,
    layer: Retained<CALayer>,
    items: Vec<Retained<NSMenuItem>>,
    snow: Snow,
    /// shortcut: one pixel per point, so slightly soft on Retina. Four times the memory would make it sharp.
    px: Vec<u32>,
    surfaces: [Option<Retained<IOSurface>>; 2],
    screen: NSRect,
    paused: bool,
    last: Instant,
    ticks: u32,
}

impl App {
    fn step(&mut self, mtm: MainThreadMarker) {
        self.ticks += 1;
        // macOS reports the window as out of sight behind a fullscreen app, on the lock screen and during sleep.
        if self.paused || !self.window.occlusionState().contains(NSWindowOcclusionState::Visible) {
            return;
        }
        if self.ticks % 2 == 0 && NSProcessInfo::processInfo().isLowPowerModeEnabled() {
            return;
        }
        if self.ticks % 60 == 1 {
            self.follow_screen(mtm);
        }
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        let (w, h) = (self.screen.size.width as i32, self.screen.size.height as i32);
        if self.px.is_empty() {
            return;
        }
        self.snow.step(dt);
        if !self.snow.draw(&mut Surface { px: &mut self.px, w, h }).is_empty() {
            self.present(w as usize, h as usize);
        }
    }

    fn present(&mut self, w: usize, h: usize) {
        // Two in turn: macOS shows one while the next is filled, and only notices a change of the object.
        self.surfaces.swap(0, 1);
        let Some(surface) = &self.surfaces[0] else { return };
        unsafe {
            surface.lockWithOptions_seed(IOSurfaceLockOptions(0), std::ptr::null_mut());
            let (to, row) = (surface.baseAddress().as_ptr().cast::<u8>(), surface.bytesPerRow() as usize);
            for y in 0..h {
                std::ptr::copy_nonoverlapping(self.px[y * w..][..w].as_ptr().cast::<u8>(), to.add(y * row), 4 * w);
            }
            surface.unlockWithOptions_seed(IOSurfaceLockOptions(0), std::ptr::null_mut());
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true); // otherwise every frame would fade into the next
        unsafe { self.layer.setContents(Some(surface)) };
        CATransaction::commit();
    }

    /// The screen with the menu bar, and the Dock on it.
    fn follow_screen(&mut self, mtm: MainThreadMarker) {
        let Some(screen) = NSScreen::screens(mtm).iter().next() else { return };
        let frame = screen.frame();
        if frame != self.screen {
            self.screen = frame;
            let (w, h) = (frame.size.width as i32, frame.size.height as i32);
            self.px = Vec::new(); // free the old one first
            self.px = vec![0; (w * h) as usize];
            self.surfaces = [new_surface(w, h), new_surface(w, h)];
            self.window.setFrame_display(frame, true);
            self.snow.resize(w, h, 1.0);
            self.snow.forget_drawn();
        }
        let (w, h) = (frame.size.width as i32, frame.size.height as i32);
        self.snow.set_ground(h, 0, w);
        let high = (screen.visibleFrame().origin.y - frame.origin.y) as i32;
        // An automatically hidden Dock leaves a few points free.
        if high > 10 {
            let wide = ((dock_tiles() * high as f64 * 0.82) as i32 + 20).min(w - 20);
            let x0 = (w - wide) / 2;
            let area = Area { x0, y0: h - high, x1: x0 + wide, y1: h };
            self.snow.set_windows(&[Solid { id: DOCK, area, ledge: true, in_front: false }]);
        } else {
            self.snow.set_windows(&[]);
        }
    }

    fn show_choices(&self) {
        let o = self.snow.options;
        for i in &self.items {
            let on = match i.tag() {
                PAUSE => self.paused,
                LIGHT => o.amount == Amount::Light,
                MEDIUM => o.amount == Amount::Medium,
                HEAVY => o.amount == Amount::Heavy,
                WIND => o.wind,
                _ => false,
            };
            i.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        }
    }

    fn choose(&mut self, tag: isize) {
        match tag {
            PAUSE => {
                self.paused = !self.paused;
                if self.paused { self.window.orderOut(None) } else { self.window.orderFrontRegardless() }
            }
            LIGHT => self.snow.options.amount = Amount::Light,
            MEDIUM => self.snow.options.amount = Amount::Medium,
            HEAVY => self.snow.options.amount = Amount::Heavy,
            WIND => self.snow.options.wind = !self.snow.options.wind,
            CLEAR => self.snow.clear(),
            _ => {}
        }
        if (LIGHT..=WIND).contains(&tag) {
            self.snow.options.save();
        }
        self.show_choices();
    }
}

/// Picture memory shared with the part of macOS that draws the screen, so nothing is copied or converted there.
fn new_surface(w: i32, h: i32) -> Option<Retained<IOSurface>> {
    let number = |n: i32| NSNumber::new_i32(n);
    let (w, h, bytes, bgra) = (number(w), number(h), number(4), number(i32::from_be_bytes(*b"BGRA")));
    let values: [&AnyObject; 4] = [&w, &h, &bytes, &bgra];
    let keys = unsafe {
        [IOSurfacePropertyKeyWidth, IOSurfacePropertyKeyHeight, IOSurfacePropertyKeyBytesPerElement, IOSurfacePropertyKeyPixelFormat]
    };
    IOSurface::initWithProperties(IOSurface::alloc(), &NSDictionary::from_slices(&keys, &values))
}

/// About how many icons the Dock shows.
/// shortcut: an estimate. The exact size of the Dock needs the Accessibility permission.
fn dock_tiles() -> f64 {
    let Some(dock) = NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&NSString::from_str("com.apple.dock"))) else {
        return 10.0;
    };
    let count = |key: &str| dock.arrayForKey(&NSString::from_str(key)).map_or(0, |a| a.count());
    let pinned = count("persistent-apps") + count("persistent-others");
    let running = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .count();
    // Finder and the bin are always there. Roughly half of the running apps are pinned as well.
    (pinned + running / 2 + 2) as f64
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<App>]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    impl Controller {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            self.ivars().borrow_mut().step(self.mtm());
        }

        #[unsafe(method(choose:))]
        fn choose(&self, item: &NSMenuItem) {
            if item.tag() == QUIT {
                return NSApplication::sharedApplication(self.mtm()).terminate(None);
            }
            self.ivars().borrow_mut().choose(item.tag());
        }
    }
);

fn main() {
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let empty = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            empty,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(false);
    window.setIgnoresMouseEvents(true);
    window.setLevel(NSStatusWindowLevel);
    // Not marked for fullscreen spaces, so fullscreen apps stay free of snow.
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    let view = NSView::initWithFrame(NSView::alloc(mtm), empty);
    let layer = CALayer::new();
    view.setLayer(Some(&layer));
    view.setWantsLayer(true);
    window.setContentView(Some(&view));

    let seed = SystemTime::UNIX_EPOCH.elapsed().map_or(1, |t| t.subsec_nanos());
    let mut snow = Snow::new(seed);
    snow.options = Settings::load();
    let state = App {
        window: window.clone(),
        layer,
        items: Vec::new(),
        snow,
        px: Vec::new(),
        surfaces: [None, None],
        screen: empty,
        paused: false,
        last: Instant::now(),
        ticks: 0,
    };
    let this = Controller::alloc(mtm).set_ivars(RefCell::new(state));
    let controller: Retained<Controller> = unsafe { msg_send![super(this), init] };

    let mut items = Vec::new();
    let mut add = |menu: &NSMenu, title: &str, tag: isize| {
        let item = NSMenuItem::new(mtm);
        item.setTitle(&NSString::from_str(title));
        item.setTag(tag);
        unsafe {
            item.setTarget(Some(&controller));
            item.setAction(Some(sel!(choose:)));
        }
        menu.addItem(&item);
        items.push(item);
    };
    let (menu, amounts) = (NSMenu::new(mtm), NSMenu::new(mtm));
    add(&menu, "Pause", PAUSE);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add(&amounts, "Light", LIGHT);
    add(&amounts, "Medium", MEDIUM);
    add(&amounts, "Heavy", HEAVY);
    let amount = NSMenuItem::new(mtm);
    amount.setTitle(&NSString::from_str("Snow amount"));
    amount.setSubmenu(Some(&amounts));
    menu.addItem(&amount);
    add(&menu, "Wind", WIND);
    add(&menu, "Clear all snow", CLEAR);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add(&menu, "Quit Snow Desktop", QUIT);
    let status = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = status.button(mtm) {
        button.setTitle(&NSString::from_str("\u{2744}\u{FE0E}"));
    }
    status.setMenu(Some(&menu));

    {
        let mut a = controller.ivars().borrow_mut();
        a.items = items;
        a.show_choices();
        a.follow_screen(mtm);
    }
    window.orderFrontRegardless();

    // Without this, macOS slows down the timer of an app that has no window in front.
    let _awake: Retained<ProtocolObject<dyn NSObjectProtocol>> = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &NSString::from_str("Snow is falling"),
    );
    let timer = unsafe {
        NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(1.0 / 30.0, &controller, sel!(tick:), None, true)
    };
    // Also while a menu is open.
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    app.run();
}
