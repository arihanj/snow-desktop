#![windows_subsystem = "windows"]

mod art;
mod autostart;
mod settings;
mod sim;

use settings::{Amount, Settings};
use sim::{Area, SOLIDS, Snow, Solid, Surface};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, PCWSTR, PWSTR, Result, w};

const MSG_TRAY: u32 = WM_APP;
const MSG_RELAYOUT: u32 = WM_APP + 1;
const MSG_SUSPEND: u32 = WM_APP + 2;
const MSG_RESUME: u32 = WM_APP + 3;
const MSG_TRAY_LOST: u32 = WM_APP + 4;
const MSG_MENU: u32 = WM_APP + 5;
const MSG_PRESS: u32 = WM_APP + 6;
const MSG_RELEASE: u32 = WM_APP + 7;
const MSG_SMASH: u32 = WM_APP + 8;
const MSG_SCROLLED: u32 = WM_APP + 9;
const MSG_LOCK: u32 = WM_APP + 10;
const MSG_UNLOCK: u32 = WM_APP + 11;
const MSG_SAVER: u32 = WM_APP + 12;
const MSG_BATTERY: u32 = WM_APP + 13;
/// The bits for the left and right button in a mouse message.
const MK_BUTTONS: usize = 1 | 2;
/// Enter or Space on the tray icon; the windows crate only has NIN_SELECT.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const CMD_PAUSE: usize = 1;
const CMD_QUIT: usize = 2;
const CMD_WIND: usize = 3;
const CMD_SNOWMEN: usize = 4;
const CMD_CLEAR: usize = 5;
const CMD_AUTOSTART: usize = 6;
const CMD_LIGHT: usize = 7;
const CMD_MEDIUM: usize = 8;
const CMD_HEAVY: usize = 9;
const TIMER_FRAME: usize = 1;
const TIMER_TRAY: usize = 2;
const TIMER_HIDDEN: usize = 3;
/// Windows rounds this up to two ticks of its 15.6 ms clock, about 32 frames a second.
/// Asking for 31 or 33 often slips to three ticks, which looks uneven.
const FRAME_MS: u32 = 24;
/// The same for four ticks, about 15 frames a second, to save the battery.
const SAVER_FRAME_MS: u32 = 55;
/// GUID_ENERGY_SAVER_STATUS, which the windows crate does not have yet.
const ENERGY_SAVER: GUID = GUID::from_u128(0x550E8400_E29B_41D4_A716_446655440000);
/// GUID_ACDC_POWER_SOURCE: 0 = plugged in.
const POWER_SOURCE: GUID = GUID::from_u128(0x5D3E9A59_E9D5_4B00_A6BD_FF34FF516548);
const NON_RUDE: PCWSTR = w!("NonRudeHWND");

thread_local! {
    // Only borrowed while handling posted messages. Windows may deliver sent messages in the
    // middle of our own API calls, so those handlers just post and return.
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static WINDOWS_CHANGED: Cell<bool> = const { Cell::new(false) };
    /// The user is dragging a window. Console windows do not report where they are meanwhile.
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
}

fn with_app(f: impl FnOnce(&mut App)) {
    APP.with_borrow_mut(|a| {
        if let Some(a) = a {
            f(a)
        }
    });
}

/// The one full-screen pixel buffer.
struct Canvas {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

impl Canvas {
    fn new(w: i32, h: i32) -> Result<Self> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let (bmp, bits) = match dib(w, h) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let old = SelectObject(dc, bmp.into());
            Ok(Canvas { dc, bmp, old, bits, w, h })
        }
    }

    fn surface(&mut self) -> Surface<'_> {
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) };
        Surface { px, w: self.w, h: self.h }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// A zeroed top-down 32-bit bitmap.
fn dib(w: i32, h: i32) -> Result<(HBITMAP, *mut u32)> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
    Ok((bmp, bits.cast()))
}

struct App {
    /// Never shown. Owns the tray icon and receives every message.
    ctl: HWND,
    snow_wnd: HWND,
    /// Small, invisible, and only shown right under the mouse while that is over snow that can be grabbed.
    /// It takes the click, so everything else on the screen stays click-through.
    grab_wnd: HWND,
    /// Its centre and how far it reaches from there.
    grab_at: Option<(POINT, i32)>,
    /// Where the mouse wheel was turned. The grab window stays away until the mouse moves on.
    scrolled_at: Option<POINT>,
    menu_open: bool,
    icon: HICON,
    canvas: Option<Canvas>,
    /// The taskbar, and the screen edge it is on.
    taskbar: Option<HWND>,
    taskbar_edge: u32,
    /// Requests to be told about window changes, with the process each is limited to (0 = all).
    hooks: Vec<(u32, HWINEVENTHOOK)>,
    /// Visible windows, front to back, and the processes they belong to.
    solids: Vec<Solid>,
    processes: Vec<u32>,
    /// Look at the windows once more then, because some changes are reported before they are finished.
    rescan_at: Option<Instant>,
    snow: Box<Snow>,
    screen: RECT,
    dpi: u32,
    paused: bool,
    asleep: bool,
    locked: bool,
    /// Hidden because a fullscreen app, a game or a slide show is on the screen.
    fullscreen: bool,
    /// Can be on while plugged in too. Slower snow is only worth it on battery.
    energy_saver: bool,
    on_battery: bool,
    last_frame: Instant,
    /// Send whole frames until then, because Windows may have dropped the window's contents.
    resend_until: Instant,
    frames: isize,
}

impl App {
    fn new(ctl: HWND, snow_wnd: HWND, grab_wnd: HWND) -> Result<Self> {
        let now = Instant::now();
        let seed = std::time::UNIX_EPOCH.elapsed().map_or(1, |d| d.subsec_nanos());
        let mut snow = Box::new(Snow::new(seed));
        snow.options = Settings::load();
        Ok(App {
            ctl,
            snow_wnd,
            grab_wnd,
            grab_at: None,
            scrolled_at: None,
            menu_open: false,
            icon: make_icon()?,
            canvas: None,
            taskbar: None,
            taskbar_edge: ABE_BOTTOM,
            hooks: Vec::new(),
            solids: Vec::with_capacity(SOLIDS),
            processes: Vec::with_capacity(SOLIDS),
            rescan_at: None,
            snow,
            screen: RECT::default(),
            dpi: 0,
            paused: false,
            asleep: false,
            locked: false,
            fullscreen: false,
            energy_saver: false,
            on_battery: false,
            last_frame: now,
            resend_until: now,
            frames: 0,
        })
    }

    /// Starts or stops everything to match the current state. While stopped there is no frame timer,
    /// no window and no pixel buffer.
    fn sync(&mut self) {
        let wanted = !self.paused && !self.asleep && !self.locked;
        if wanted && self.canvas.is_none() {
            self.fullscreen = fullscreen_app();
        }
        let run = wanted && !self.fullscreen;
        if run && self.canvas.is_some() {
            return;
        }
        unsafe {
            // Hidden behind a fullscreen app, look once a second whether it is gone.
            if wanted && !run {
                SetTimer(Some(self.ctl), TIMER_HIDDEN, 1000, None);
            } else {
                let _ = KillTimer(Some(self.ctl), TIMER_HIDDEN);
            }
            if run {
                self.layout();
                if self.canvas.is_none() {
                    self.paused = true;
                    return;
                }
                self.watch();
                self.last_frame = Instant::now();
                self.frame();
                if self.canvas.is_none() {
                    return; // a fullscreen app came up this very moment
                }
                let _ = ShowWindow(self.snow_wnd, SW_SHOWNOACTIVATE);
                self.set_pace();
            } else {
                let _ = KillTimer(Some(self.ctl), TIMER_FRAME);
                let _ = ShowWindow(self.snow_wnd, SW_HIDE);
                let _ = ShowWindow(self.grab_wnd, SW_HIDE);
                self.grab_at = None;
                let _ = ReleaseCapture();
                self.snow.release();
                self.unhook(|_| true);
                self.canvas = None;
            }
        }
    }

    fn set_pace(&self) {
        let ms = if self.energy_saver && self.on_battery { SAVER_FRAME_MS } else { FRAME_MS };
        unsafe { SetTimer(Some(self.ctl), TIMER_FRAME, ms, None) };
    }

    /// Fits the window and buffer to the primary monitor.
    fn layout(&mut self) {
        unsafe {
            let Some((mon, s)) = primary_monitor() else { return };
            let (mut dpi, mut dpi_y) = (96, 96);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            let changed = s != self.screen || dpi != self.dpi;
            if !changed && self.canvas.is_some() {
                return;
            }
            // One pixel short of the monitor, so Explorer does not take us for a fullscreen app.
            let (w, h) = (s.right - s.left, s.bottom - s.top - 1);
            self.canvas = None; // free the old buffer before making the new one
            self.canvas = Canvas::new(w, h).ok();
            let _ = SetWindowPos(self.snow_wnd, None, s.left, s.top, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
            if changed {
                self.snow.resize(w, h, dpi as f32 / 96.0);
                (self.screen, self.dpi) = (s, dpi);
            }
            self.snow.forget_drawn();
            self.resend_until = Instant::now() + Duration::from_secs(1);
        }
    }

    fn unhook(&mut self, unwanted: impl Fn(u32) -> bool) {
        self.hooks.retain(|(process, hook)| {
            let stays = !unwanted(*process);
            if !stays {
                let _ = unsafe { UnhookWinEvent(*hook) };
            }
            stays
        });
    }

    fn hook(&mut self, first: u32, last: u32, process: u32) {
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let hook = unsafe { SetWinEventHook(first, last, None, Some(window_changed), process, 0, flags) };
        self.hooks.push((process, hook));
    }

    /// Finds the taskbar and asks Windows to report when windows open, close or change order.
    fn watch(&mut self) {
        unsafe {
            let mut bar = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
            self.taskbar_edge = if SHAppBarMessage(ABM_GETTASKBARPOS, &mut bar) != 0 { bar.uEdge } else { ABE_BOTTOM };
            self.taskbar = FindWindowW(w!("Shell_TrayWnd"), None).ok();
        }
        if self.hooks.is_empty() {
            self.hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0);
            self.hook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MINIMIZEEND, 0);
            self.hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER, 0);
            self.hook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, 0);
        }
        WINDOWS_CHANGED.set(true);
    }

    /// The snow lies on the taskbar, or on the bottom of the screen while the taskbar is hidden.
    fn follow_taskbar(&mut self) {
        let Some(canvas) = &self.canvas else { return };
        let (w, h) = (canvas.w, canvas.h);
        let (mut y, mut left, mut right) = (h, 0, w);
        let mut r = RECT::default();
        if self.taskbar.is_some_and(|t| unsafe { GetWindowRect(t, &mut r) }.is_ok()) {
            let top = r.top - self.screen.top;
            match self.taskbar_edge {
                // The edge is out of date for a moment while the user moves the taskbar elsewhere.
                ABE_BOTTOM if top > h / 2 => y = top.min(h),
                ABE_LEFT => left = (r.right - self.screen.left).clamp(0, w / 2),
                ABE_RIGHT => right = (r.left - self.screen.left).clamp(w / 2, w),
                _ => {}
            }
        }
        self.snow.set_ground(y, left, right);
    }

    /// Tells the snow where the visible windows are, and follows moves of the programs they belong to.
    /// Limited to those programs, because Windows also reports every mouse move as a location change.
    fn scan_windows(&mut self) {
        self.solids.clear();
        self.processes.clear();
        let mut in_front = true;
        let mut scan = Scan { app: self, in_front: &mut in_front };
        let _ = unsafe { EnumWindows(Some(scan_window), LPARAM(&raw mut scan as isize)) };
        self.snow.set_windows(&self.solids);
        let wanted = std::mem::take(&mut self.processes);
        self.unhook(|p| p != 0 && !wanted.contains(&p));
        for p in &wanted {
            if !self.hooks.iter().any(|(process, _)| process == p) {
                self.hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, *p);
            }
        }
        self.processes = wanted;
    }

    /// Puts the grab window under the mouse while that is over loose snow, a snowball or a snowman.
    fn follow_mouse(&mut self) {
        let mut p = POINT::default();
        let known = unsafe { GetCursorPos(&mut p) }.is_ok();
        let (x, y) = self.to_snow(p.x, p.y);
        if known {
            self.snow.hand = (x, y);
        } else {
            // The lock screen or a request for admin rights is in front. The button may be let go there.
            self.snow.release();
            let _ = unsafe { ReleaseCapture() };
        }
        // It gets the rest of a click wherever the mouse goes.
        let clicked = unsafe { GetCapture() } == self.grab_wnd;
        if self.scrolled_at.is_some_and(|q| (p.x - q.x).abs().max((p.y - q.y).abs()) > 10) {
            self.scrolled_at = None;
        }
        // Stay out of the way while the user drags something else across the snow.
        let busy = || [VK_LBUTTON, VK_RBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
        let wanted = clicked || known && !self.menu_open && self.scrolled_at.is_none() && self.snow.can_grab(x, y) && !busy();
        // As large as fits on the snow around the mouse, so that a moving mouse stays on it.
        let fits = |reach: &i32| {
            let r = *reach as f32;
            !clicked && [(-r, -r), (r, -r), (-r, r), (r, r)].iter().all(|(dx, dy)| self.snow.can_grab(x + dx, y + dy))
        };
        let at = wanted.then(|| (p, [24, 12, 6].map(|r| r * self.dpi as i32 / 96).into_iter().find(fits).unwrap_or(3)));
        if at == self.grab_at {
            return;
        }
        self.grab_at = at;
        unsafe {
            if let Some((p, reach)) = at {
                let (size, flags) = (2 * reach + 1, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                let _ = SetWindowPos(self.grab_wnd, Some(HWND_TOPMOST), p.x - reach, p.y - reach, size, size, flags);
            } else {
                let _ = ShowWindow(self.grab_wnd, SW_HIDE);
            }
        }
    }
    fn to_snow(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.screen.left) as f32 + 0.5, (y - self.screen.top) as f32 + 0.5)
    }
    fn frame(&mut self) {
        if self.canvas.is_none() {
            return;
        }
        let now = Instant::now();
        let changed = WINDOWS_CHANGED.take() || DRAGGING.get();
        if changed || self.rescan_at.is_some_and(|t| now >= t) {
            self.rescan_at = changed.then(|| now + Duration::from_millis(300));
            self.follow_taskbar();
            self.scan_windows();
            if fullscreen_app() {
                self.fullscreen = true;
                return self.sync();
            }
        }
        self.follow_mouse();
        let Some(canvas) = &mut self.canvas else { return };
        let dt = (now - self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.snow.step(dt);
        let dirty = self.snow.draw(&mut canvas.surface());
        let full = now < self.resend_until;
        if !full && dirty.is_empty() {
            return;
        }
        if present(self.snow_wnd, canvas, self.screen, (!full).then_some(dirty)) {
            self.frames += 1;
        } else {
            self.resend_until = now + Duration::from_secs(1);
        }
        // Lets tools/measure.ps1 read the real frame rate from outside.
        unsafe { SetWindowLongPtrW(self.ctl, GWLP_USERDATA, self.frames) };
    }

    fn tray(&self, action: NOTIFY_ICON_MESSAGE) {
        let mut n = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.ctl,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: MSG_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        for (d, s) in n.szTip.iter_mut().zip("Snow Desktop".encode_utf16()) {
            *d = s;
        }
        n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        unsafe {
            let _ = Shell_NotifyIconW(action, &n);
            if action == NIM_ADD {
                // Explorer can be too busy to answer. Without the icon there is no way to quit,
                // so keep trying. This also succeeds when the icon already exists.
                if Shell_NotifyIconW(NIM_SETVERSION, &n).as_bool() {
                    let _ = KillTimer(Some(self.ctl), TIMER_TRAY);
                } else {
                    SetTimer(Some(self.ctl), TIMER_TRAY, 3000, None);
                }
            }
        }
    }
}

/// Called between our own messages. Only leaves a note for the next frame.
extern "system" fn window_changed(_: HWINEVENTHOOK, event: u32, _: HWND, object: i32, child: i32, _: u32, _: u32) {
    // A new front-to-back order is reported for the desktop's contents, everything else for the window itself.
    if child == 0 && (object == OBJID_WINDOW.0 || event == EVENT_OBJECT_REORDER) {
        WINDOWS_CHANGED.set(true);
        match event {
            EVENT_SYSTEM_MOVESIZESTART => DRAGGING.set(true),
            EVENT_SYSTEM_MOVESIZEEND | EVENT_SYSTEM_FOREGROUND => DRAGGING.set(false),
            _ => {}
        }
    }
}

fn is_cloaked(h: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) };
    cloaked != 0
}

/// On the screen now, not minimised and not on another virtual desktop.
fn is_shown(h: HWND) -> bool {
    unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && !is_cloaked(h) }
}

fn primary_monitor() -> Option<(HMONITOR, RECT)> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let mon = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(mon, &mut info).as_bool().then_some((mon, info.rcMonitor))
    }
}

/// Tool windows and those that never get the focus are not what people call an app window.
const ODD: u32 = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0;

/// The style of a window that can be seen, and whether it draws its own shape like we do, or None.
/// Some apps make their menus that way.
fn look(h: HWND) -> Option<(u32, bool)> {
    unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        if !is_shown(h) || ex.contains(WS_EX_TRANSPARENT) {
            return None;
        }
        let mut own_shape = false;
        if ex.contains(WS_EX_LAYERED) {
            let (mut alpha, mut flags) = (0, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
            own_shape = GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut flags)).is_err();
            if flags.contains(LWA_ALPHA) && alpha == 0 {
                return None; // completely see-through
            }
        }
        Some((ex.0, own_shape))
    }
}

fn has_class(h: HWND, names: &[PCWSTR]) -> bool {
    let mut name = [0u16; 32];
    let len = unsafe { GetClassNameW(h, &mut name) } as usize;
    names.iter().any(|n| unsafe { n.as_wide() } == &name[..len])
}

/// Whether an app, a game or a slide show fills the whole primary monitor.
fn fullscreen_app() -> bool {
    /// Some(true) = it does, Some(false) = an app window that does not, None = something else.
    fn fills(h: HWND, (monitor, screen): &(HMONITOR, RECT)) -> Option<bool> {
        let (ex, own_shape) = look(h)?;
        let mut r = RECT::default();
        // Start, search and Task View are as large as the screen too.
        let shell = [w!("Progman"), w!("WorkerW"), w!("Windows.UI.Core.CoreWindow"), w!("XamlExplorerHostIslandWindow")];
        unsafe {
            if own_shape || ex & ODD != 0 || has_class(h, &shell) || GetWindowRect(h, &mut r).is_err() {
                return None;
            }
            // Chromium makes its fullscreen windows one pixel shorter while another window has the focus.
            let covers = r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom - 1;
            // The invisible frame of a window on the next monitor can reach a few pixels into this one.
            if !covers && MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) != *monitor {
                return None;
            }
            // With an auto-hide taskbar a maximised window is as large, but only a fullscreen one lacks title bar or frame.
            let framed = WS_CAPTION.0 | WS_THICKFRAME.0;
            Some(covers && !(IsZoomed(h).as_bool() && GetWindowLongPtrW(h, GWL_STYLE) as u32 & framed == framed))
        }
    }
    extern "system" fn check(h: HWND, scan: LPARAM) -> BOOL {
        let (primary, found) = unsafe { &mut *(scan.0 as *mut ((HMONITOR, RECT), bool)) };
        match fills(h, primary) {
            Some(true) => *found = true,
            // Small windows that always stay on top, such as a video in a corner, do not count.
            Some(false) => return (unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0).into(),
            None => return true.into(),
        }
        false.into()
    }
    let Some(primary) = primary_monitor() else { return false };
    let mut scan = (primary, fills(unsafe { GetForegroundWindow() }, &primary) == Some(true));
    if !scan.1 {
        // Returns an error when the callback stops early, which is the normal case here.
        let _ = unsafe { EnumWindows(Some(check), LPARAM(&raw mut scan as isize)) };
    }
    scan.1
}

struct Scan<'a> {
    app: &'a mut App,
    /// Until the snow window itself comes by.
    in_front: &'a mut bool,
}

extern "system" fn scan_window(h: HWND, scan: LPARAM) -> BOOL {
    let scan = unsafe { &mut *(scan.0 as *mut Scan) };
    let app = &mut *scan.app;
    if h == app.snow_wnd {
        *scan.in_front = false;
    }
    unsafe {
        if app.solids.len() == SOLIDS {
            return false.into();
        }
        let Some((ex, own_shape)) = look(h) else { return true.into() };
        let mut process = 0;
        GetWindowThreadProcessId(h, Some(&mut process));
        if process == GetCurrentProcessId() || has_class(h, &[w!("Progman"), w!("WorkerW")]) {
            return true.into(); // our own, or the desktop
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_err() {
            return true.into();
        }
        let (x, y) = (app.screen.left, app.screen.top);
        let (wide, tall) = (r.right - r.left, r.bottom - r.top);
        let whole = wide > app.screen.right - x - 8 && tall > app.screen.bottom - y - 8;
        if own_shape && (whole || wide.min(tall) < 20 * app.dpi as i32 / 96) {
            return true.into(); // a see-through overlay, or the glow around another window
        }
        app.solids.push(Solid {
            id: h.0 as isize,
            area: Area { x0: r.left - x, y0: r.top - y, x1: r.right - x, y1: r.bottom - y },
            ledge: !own_shape && ex & ODD == 0 && !IsZoomed(h).as_bool(),
            in_front: *scan.in_front,
        });
        if !app.processes.contains(&process) {
            app.processes.push(process);
        }
    }
    true.into()
}

fn present(hwnd: HWND, c: &Canvas, screen: RECT, dirty: Option<Area>) -> bool {
    let pos = POINT { x: screen.left, y: screen.top };
    let size = SIZE { cx: c.w, cy: c.h };
    let origin = POINT::default();
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let rect = dirty.map(|d| RECT { left: d.x0, top: d.y0, right: d.x1, bottom: d.y1 });
    let info = UPDATELAYEREDWINDOWINFO {
        cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
        pptDst: &pos,
        psize: &size,
        hdcSrc: c.dc,
        pptSrc: &origin,
        pblend: &blend,
        dwFlags: ULW_ALPHA,
        prcDirty: rect.as_ref().map_or(std::ptr::null(), |r| r),
        ..Default::default()
    };
    unsafe { UpdateLayeredWindowIndirect(hwnd, &info).as_bool() }
}

fn make_icon() -> Result<HICON> {
    unsafe {
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
        let (color, bits) = dib(size, size)?;
        sim::draw_icon(std::slice::from_raw_parts_mut(bits, (size * size) as usize), size);
        let mask = CreateBitmap(size, size, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() });
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// The window the user was most likely working in: the topmost ordinary one, or the desktop.
fn users_window() -> HWND {
    extern "system" fn check(h: HWND, found: LPARAM) -> BOOL {
        unsafe {
            if !is_shown(h) || GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & (ODD | WS_EX_TOPMOST.0) != 0 {
                return true.into();
            }
            *(found.0 as *mut HWND) = h;
            false.into()
        }
    }
    unsafe {
        let mut found = GetShellWindow();
        // Returns an error when the callback stops early, which is the normal case here.
        let _ = EnumWindows(Some(check), LPARAM(&raw mut found as isize));
        found
    }
}

/// Runs a modal loop, so the caller must not be holding the app state.
fn show_menu(ctl: HWND, x: i32, y: i32, paused: bool, s: Settings) {
    let add = |menu, id, text, on| unsafe {
        let _ = AppendMenuW(menu, MF_STRING | if on { MF_CHECKED } else { MF_UNCHECKED }, id, text);
    };
    unsafe {
        let (Ok(menu), Ok(amounts)) = (CreatePopupMenu(), CreatePopupMenu()) else { return };
        add(menu, CMD_PAUSE, w!("&Pause"), paused);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        add(amounts, CMD_LIGHT, w!("&Light"), false);
        add(amounts, CMD_MEDIUM, w!("&Medium"), false);
        add(amounts, CMD_HEAVY, w!("&Heavy"), false);
        let now = match s.amount {
            Amount::Light => CMD_LIGHT,
            Amount::Medium => CMD_MEDIUM,
            Amount::Heavy => CMD_HEAVY,
        };
        let _ = CheckMenuRadioItem(amounts, CMD_LIGHT as u32, CMD_HEAVY as u32, now as u32, MF_BYCOMMAND.0);
        let _ = AppendMenuW(menu, MF_POPUP, amounts.0 as usize, w!("Snow &amount"));
        add(menu, CMD_WIND, w!("&Wind"), s.wind);
        add(menu, CMD_SNOWMEN, w!("&Snowballs and snowmen"), s.snowmen);
        add(menu, CMD_CLEAR, w!("&Clear all snow"), false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        add(menu, CMD_AUTOSTART, w!("Start with Win&dows"), autostart::is_on());
        add(menu, CMD_QUIT, w!("&Quit Snow Desktop"), false);
        // Without this the menu would not close when the user clicks elsewhere.
        let _ = SetForegroundWindow(ctl);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, x, y, None, ctl, None);
        if GetForegroundWindow() == ctl {
            // Left alone, Windows would pick the tray and an auto-hide taskbar would stay open.
            let _ = SetForegroundWindow(users_window());
        }
        let _ = DestroyMenu(menu);
    }
}

extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let post = |m| unsafe {
        let _ = PostMessageW(Some(hwnd), m, WPARAM(0), LPARAM(0));
    };
    match msg {
        WM_TIMER if wp.0 == TIMER_TRAY => with_app(|a| a.tray(NIM_ADD)),
        WM_TIMER if wp.0 == TIMER_HIDDEN => with_app(App::sync),
        WM_TIMER => with_app(App::frame),
        MSG_TRAY => {
            let event = lp.0 as u32 & 0xFFFF;
            if matches!(event, WM_CONTEXTMENU | NIN_SELECT | NIN_KEYSELECT) {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), MSG_MENU, wp, LPARAM(0));
                }
            }
        }
        MSG_MENU => {
            let mut now = None;
            with_app(|a| {
                // Whoever opens the menu is here, even if Windows never reported it.
                (a.asleep, a.locked) = (false, false);
                a.sync();
                a.menu_open = true;
                now = Some((a.paused, a.snow.options));
            });
            if let Some((paused, settings)) = now {
                show_menu(hwnd, wp.0 as i16 as i32, (wp.0 >> 16) as i16 as i32, paused, settings);
            }
            with_app(|a| a.menu_open = false);
        }
        MSG_PRESS | MSG_SMASH => with_app(|a| {
            let (x, y) = a.to_snow(lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
            if a.canvas.is_some() {
                if msg == MSG_PRESS { a.snow.press(x, y) } else { a.snow.smash(x, y) }
            }
        }),
        MSG_RELEASE => with_app(|a| a.snow.release()),
        MSG_SCROLLED => with_app(|a| {
            a.grab_at = None;
            a.scrolled_at = Some(POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 });
        }),
        WM_COMMAND => match wp.0 & 0xFFFF {
            CMD_PAUSE => with_app(|a| {
                a.paused = !a.paused;
                a.sync();
            }),
            CMD_QUIT => post(WM_CLOSE),
            CMD_CLEAR => with_app(|a| a.snow.clear()),
            CMD_AUTOSTART => autostart::set(!autostart::is_on()),
            command => with_app(|a| {
                let s = &mut a.snow.options;
                match command {
                    CMD_LIGHT => s.amount = Amount::Light,
                    CMD_MEDIUM => s.amount = Amount::Medium,
                    CMD_HEAVY => s.amount = Amount::Heavy,
                    CMD_WIND => s.wind = !s.wind,
                    CMD_SNOWMEN => s.snowmen = !s.snowmen,
                    _ => return,
                }
                s.save();
                if !s.snowmen {
                    a.snow.crumble_all();
                }
            }),
        },
        WM_DISPLAYCHANGE | WM_DPICHANGED => post(MSG_RELAYOUT),
        // The taskbar changed edge, size or auto-hide.
        WM_SETTINGCHANGE if wp.0 as u32 == SPI_SETWORKAREA.0 => post(MSG_RELAYOUT),
        MSG_RELAYOUT => with_app(|a| {
            if a.canvas.is_some() {
                // Perhaps a game that is just starting. Hide and look again in a second, because a new size clears the snow.
                if primary_monitor().is_some_and(|(_, screen)| screen != a.screen) {
                    a.fullscreen = true;
                    return a.sync();
                }
                a.layout();
                if a.canvas.is_none() {
                    a.paused = true;
                    a.sync();
                    return;
                }
                a.watch();
            }
        }),
        WM_POWERBROADCAST => {
            match wp.0 as u32 {
                PBT_APMSUSPEND => post(MSG_SUSPEND),
                PBT_APMRESUMEAUTOMATIC => post(MSG_RESUME),
                PBT_POWERSETTINGCHANGE => unsafe {
                    let s = &*(lp.0 as *const POWERBROADCAST_SETTING);
                    let m = if s.PowerSetting == ENERGY_SAVER { MSG_SAVER } else { MSG_BATTERY };
                    let _ = PostMessageW(Some(hwnd), m, WPARAM(s.Data[0] as usize), LPARAM(0));
                },
                _ => {}
            }
            return LRESULT(1);
        }
        MSG_SUSPEND | MSG_RESUME => with_app(|a| {
            a.asleep = msg == MSG_SUSPEND;
            a.sync();
            // The graphics system may not be ready straight after waking up.
            a.resend_until = Instant::now() + Duration::from_secs(3);
        }),
        WM_WTSSESSION_CHANGE => match wp.0 as u32 {
            WTS_SESSION_LOCK => post(MSG_LOCK),
            WTS_SESSION_UNLOCK => post(MSG_UNLOCK),
            _ => {}
        },
        MSG_LOCK | MSG_UNLOCK => with_app(|a| {
            a.locked = msg == MSG_LOCK;
            a.sync();
        }),
        MSG_SAVER | MSG_BATTERY => with_app(|a| {
            *(if msg == MSG_SAVER { &mut a.energy_saver } else { &mut a.on_battery }) = wp.0 != 0;
            if a.canvas.is_some() {
                a.set_pace();
            }
        }),
        MSG_TRAY_LOST => with_app(|a| {
            a.tray(NIM_ADD);
            if a.canvas.is_some() {
                a.watch();
            }
        }),
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ if msg != 0 && msg == TASKBAR_CREATED.get() => post(MSG_TRAY_LOST),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// The snow window never touches the app state, so Windows can call it at any time.
extern "system" fn snow_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        // Some tools close a program through its visible window. Quit properly then.
        unsafe { PostQuitMessage(0) };
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Passes the mouse on to the app. Never takes the keyboard focus.
extern "system" fn grab_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let tell = |m| {
            let ctl = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
            let _ = PostMessageW(Some(ctl), m, WPARAM(0), LPARAM(GetMessagePos() as isize));
        };
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => {
                // Keeps the whole click here, or the release would go to the app behind.
                if GetCapture() != hwnd {
                    SetCapture(hwnd);
                }
                match msg {
                    WM_LBUTTONDOWN => tell(MSG_PRESS),
                    WM_LBUTTONDBLCLK => tell(MSG_SMASH),
                    _ => {}
                }
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                if msg == WM_LBUTTONUP {
                    tell(MSG_RELEASE);
                }
                if wp.0 & MK_BUTTONS == 0 {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => tell(MSG_RELEASE),
            // The release of the button got lost, so end the click now.
            WM_MOUSEMOVE if wp.0 & MK_BUTTONS == 0 && GetCapture() == hwnd => {
                let _ = ReleaseCapture();
            }
            // Scrolling is meant for the app behind the snow. Pass this one on and get out of the way.
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL if GetCapture() != hwnd => {
                let _ = ShowWindow(hwnd, SW_HIDE);
                let behind = WindowFromPoint(POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 });
                let _ = PostMessageW(Some(behind), msg, wp, lp);
                tell(MSG_SCROLLED);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}

fn main() -> Result<()> {
    unsafe {
        // Held until the process ends, so a second copy sees it and leaves.
        let _only_one = CreateMutexW(None, false, w!("Local\\SnowDesktop.SingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));

        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        let ctl_class = w!("SnowDesktop.Control");
        let snow_class = w!("SnowDesktop.Snow");
        let grab_class = w!("SnowDesktop.Grab");
        for (name, proc) in [(ctl_class, ctl_proc as WndProc), (snow_class, snow_proc), (grab_class, grab_proc)] {
            let class = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(proc),
                hInstance: module,
                hCursor: LoadCursorW(None, IDC_HAND)?,
                hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
                lpszClassName: name,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(windows::core::Error::from_thread());
            }
        }
        let title = w!("Snow Desktop");
        let ctl = CreateWindowExW(WS_EX_TOOLWINDOW, ctl_class, title, WS_POPUP, 0, 0, 0, 0, None, None, Some(module), None)?;
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let snow_wnd = CreateWindowExW(style, snow_class, title, WS_POPUP, 0, 0, 0, 0, None, None, Some(module), None)?;
        // Must be set before the window is first shown. Otherwise Explorer sees a fullscreen app
        // and an auto-hide taskbar stops coming up.
        SetPropW(snow_wnd, NON_RUDE, Some(HANDLE(1 as _)))?;

        let style = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let grab_wnd = CreateWindowExW(style, grab_class, title, WS_POPUP, 0, 0, 0, 0, Some(ctl), None, Some(module), None)?;
        // As good as invisible, but a fully transparent window would not get the mouse.
        SetLayeredWindowAttributes(grab_wnd, COLORREF(0), 1, LWA_ALPHA)?;

        // Windows also reports the current state of both straight away.
        for setting in [&ENERGY_SAVER, &POWER_SOURCE] {
            let _ = RegisterPowerSettingNotification(HANDLE(ctl.0), setting, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
        let _ = WTSRegisterSessionNotification(ctl, 0); // 0 = only this user's session

        let mut app = App::new(ctl, snow_wnd, grab_wnd)?;
        app.tray(NIM_ADD);
        // Windows only reports later changes, and it can start us while the PC is still locked.
        let (mut info, mut bytes) = (PWSTR::null(), 0);
        if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut info, &mut bytes).is_ok() {
            let i = &*(info.0 as *const WTSINFOEXW);
            app.locked = i.Level == 1 && i.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
            WTSFreeMemory(info.0.cast());
        }
        app.sync();
        APP.set(Some(app));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(app) = APP.take() {
            app.tray(NIM_DELETE);
            let _ = RemovePropW(snow_wnd, NON_RUDE);
            let _ = DestroyWindow(snow_wnd);
            let _ = DestroyIcon(app.icon);
        }
        Ok(())
    }
}

type WndProc = extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
