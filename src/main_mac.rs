//! macOS entry point: menu bar icon, global hotkeys, cursor hiding, and the 120 Hz glide loop.

use crate::fx::{self, Effects, Scene, Tag, TagInput};
use crate::glide::{Glide, Input, Shake, breath, feel};
use crate::overlay::{Eye, Overlay, primary_height_pt, primary_scale};
use crate::settings::{get, is, set};
use crate::shape::*;
use crate::{mic, sense, settings};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSCursor, NSEvent, NSEventMask, NSEventType,
    NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
    NSWorkspace,
};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSData, NSObject, NSRunLoop, NSString, NSTimer};
use std::cell::RefCell;
use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const TOGGLE: isize = 1;
const QUIT: isize = 2;
const SETTINGS: isize = 3;
const FOCUS_ITEM: isize = 4;
const CONTRAST_ITEM: isize = 5;
const PANEL_ITEM: isize = 6;
const FEEL_BASE: isize = 10;
const MATERIAL_BASE: isize = 20;
const PERCENT_BASE: isize = 1000;
const SIZES: [u32; 5] = [75, 100, 150, 200, 300];

static WHEEL: AtomicI32 = AtomicI32::new(0);
static CLICKED_MASK: AtomicI32 = AtomicI32::new(0);
static QUIT_REQ: AtomicBool = AtomicBool::new(false);
static FOCUS_END: AtomicU64 = AtomicU64::new(0);
static FOCUS_LEN: AtomicU64 = AtomicU64::new(1);

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSMainConnectionID() -> i32;
    fn CGSSetConnectionProperty(cid: i32, target_cid: i32, key: *const c_void, val: *const c_void) -> i32;
    fn CGSCurrentCursorSeed() -> i32;
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
    fn CGMainDisplayID() -> u32;
    fn CGCursorIsVisible() -> bool;
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    fn CFStringCreateWithCString(alloc: *const c_void, c_str: *const i8, encoding: u32) -> *const c_void;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
        num_types: u32,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        hot_key_code: u32,
        hot_key_modifiers: u32,
        hot_key_id: EventHotKeyID,
        target: *mut c_void,
        options: u32,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        buffer_size: u32,
        actual_size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMCopyAssertionsByProcess(assertions: *mut *const c_void) -> i32;
}

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

pub fn sock_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Library").join("Application Support").join("Glide").join("glide.sock")
}

fn panel(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        _ = std::process::Command::new(exe.with_file_name("GlidePanel")).args(args).spawn();
    }
}

fn focus(seconds: u64) {
    let end = if seconds == 0 { 0 } else { now_ms() + seconds * 1000 };
    FOCUS_LEN.store(seconds.max(1) * 1000, Relaxed);
    FOCUS_END.store(end, Relaxed);
}

fn flip_focus() {
    let minutes = if FOCUS_END.load(Relaxed) == 0 { get(settings::FOCUS) } else { 0 };
    focus(minutes as u64 * 60);
}

extern "C" fn hotkey_handler(_: *mut c_void, event: *mut c_void, _: *mut c_void) -> i32 {
    let mut hk_id = EventHotKeyID { signature: 0, id: 0 };
    // kEventParamDirectObject = '----', typeEventHotKeyID = 'hkid'
    let param = u32::from_be_bytes(*b"----");
    let kind = u32::from_be_bytes(*b"hkid");
    unsafe {
        GetEventParameter(
            event,
            param,
            kind,
            null_mut(),
            size_of::<EventHotKeyID>() as u32,
            null_mut(),
            &mut hk_id as *mut _ as *mut c_void,
        );
    }
    match hk_id.id {
        1 => set(settings::ON, !is(settings::ON) as u32),
        2 => set(settings::SIZE, get(settings::SIZE) + 25),
        3 => set(settings::SIZE, get(settings::SIZE).saturating_sub(25).max(50)),
        4 => flip_focus(),
        5 => mic::flip(),
        _ => {}
    }
    0
}

fn register_hotkeys() {
    unsafe {
        // kEventClassKeyboard = 'keyb', kEventHotKeyPressed = 5
        let spec = EventTypeSpec {
            event_class: u32::from_be_bytes(*b"keyb"),
            event_kind: 5,
        };
        let target = GetApplicationEventTarget();
        InstallEventHandler(target, hotkey_handler, 1, &spec, null_mut(), null_mut());
        // controlKey = 0x1000, optionKey = 0x0800
        let mods = 0x1000 | 0x0800;
        let sig = u32::from_be_bytes(*b"GLID");
        let keys = [(1, 5u32), (2, 24), (3, 27), (4, 3), (5, 46)]; // G, =, -, F, M
        for (id, code) in keys {
            let mut r = null_mut();
            RegisterEventHotKey(code, mods, EventHotKeyID { signature: sig, id }, target, 0, &mut r);
        }
    }
}

fn start_ipc() {
    let path = sock_path();
    _ = path.parent().map(std::fs::create_dir_all);
    _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            if reader.read_line(&mut line).is_ok() {
                let cmd = line.trim();
                if cmd == "reload" {
                    _ = settings::load();
                } else if let Some(rest) = cmd.strip_prefix("focus ") {
                    if let Some(secs) = rest.parse::<u64>().ok() {
                        focus(secs.min(180 * 60));
                    }
                } else if cmd == "focus_left" {
                    let left = FOCUS_END.load(Relaxed).saturating_sub(now_ms());
                    let mut s = reader.into_inner();
                    _ = writeln!(s, "{left}");
                } else if cmd == "quit" {
                    QUIT_REQ.store(true, Relaxed);
                }
            }
        }
    });
}

fn enable_background_cursor_hiding() {
    unsafe {
        let cid = CGSMainConnectionID();
        let key = CFStringCreateWithCString(null(), c"SetsCursorInBackground".as_ptr(), 0x0800_0100);
        if !key.is_null() {
            CGSSetConnectionProperty(cid, cid, key, kCFBooleanTrue);
            CFRelease(key);
        }
    }
}

fn show_cursor_safe() {
    unsafe {
        CGDisplayShowCursor(CGMainDisplayID());
    }
}

extern "C" fn on_signal(_: i32) {
    show_cursor_safe();
    std::process::exit(0);
}

fn mouse_pos_pt() -> (f64, f64) {
    unsafe {
        let ev = CGEventCreate(null());
        if ev.is_null() {
            return (0.0, 0.0);
        }
        let p = CGEventGetLocation(ev);
        CFRelease(ev);
        (p.x, p.y)
    }
}

fn detect_cursor_shape(last_seed: &mut i32, last_shape: &mut Option<usize>) -> Option<usize> {
    let seed = unsafe { CGSCurrentCursorSeed() };
    if seed == *last_seed {
        return *last_shape;
    }
    *last_seed = seed;
    let cur = NSCursor::currentSystemCursor();
    let Some(cur) = cur else {
        *last_shape = Some(ARROW);
        return *last_shape;
    };
    let hot = cur.hotSpot();
    let sz = cur.image().size();
    let (hx, hy, w, h) = (hot.x.round() as i32, hot.y.round() as i32, sz.width.round() as i32, sz.height.round() as i32);

    // Match macOS standard system cursors by (hotSpot, size) fingerprint
    let shape = match (w, h, hx, hy) {
        // Text I-beam: tall & narrow, hotspot near center
        (14..=24, 24..=36, 6..=12, 10..=20) => TEXT,
        // Pointing hand: ~32x32, hotspot around (11..14, 7..10)
        (28..=36, 28..=36, 10..=15, 6..=11) => HAND,
        // Open / closed hand: hotspot near center (14..18, 12..18)
        (28..=36, 28..=36, 14..=19, 12..=19) => OPEN,
        // Resize horizontal / vertical
        (20..=36, 16..=26, _, _) if (hx - w / 2).abs() <= 3 && (hy - h / 2).abs() <= 3 => RESIZE_WE,
        (16..=26, 20..=36, _, _) if (hx - w / 2).abs() <= 3 && (hy - h / 2).abs() <= 3 => RESIZE_NS,
        // Crosshair
        (20..=32, 20..=32, _, _) if (hx - w / 2).abs() <= 2 && (hy - h / 2).abs() <= 2 => CROSS,
        // Default arrow (or anything else -> ARROW so it always glides smoothly)
        _ => ARROW,
    };
    *last_shape = Some(shape);
    *last_shape
}

fn animations_off() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

fn video_playing() -> bool {
    unsafe {
        let mut dict: *const c_void = null();
        if IOPMCopyAssertionsByProcess(&mut dict) == 0 && !dict.is_null() {
            CFRelease(dict);
        }
    }
    false
}

struct LoopState {
    mtm: MainThreadMarker,
    fx_window: Overlay,
    tag_window: Overlay,
    cursor: Overlay,
    dot_window: Overlay,
    eye: Eye,
    artist: Artist,
    g: Glide,
    tag: Tag,
    effects: Effects,
    shake: Shake,
    news: sense::News,
    parts: Vec<(Option<bool>, String)>,
    start: Instant,
    last: f64,
    checked: f64,
    calm: bool,
    hidden: bool,
    dark: bool,
    waiting: Option<f64>,
    tick_until: f64,
    dragged: (f64, f64),
    scrolled: f64,
    seen: Option<(i32, i32, usize, bool, u64, u32, usize, bool, u32, Vec<(Option<bool>, String)>, u32)>,
    ask_at: f64,
    snip: sense::Snip,
    kept: sense::Kept,
    stirred: (f64, (i32, i32)),
    swell: f64,
    fade: f64,
    video: bool,
    last_seed: i32,
    last_shape: Option<usize>,
    last_hide: f64,
    status_item: Retained<NSStatusItem>,
}

thread_local! {
    static LOOP_STATE: RefCell<Option<LoopState>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GlideAppDelegate"]
    struct AppDelegate;

    impl AppDelegate {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: *mut NSTimer) {
            if QUIT_REQ.load(Relaxed) {
                show_cursor_safe();
                _ = std::fs::remove_file(sock_path());
                NSApplication::sharedApplication(self.mtm()).terminate(None);
                return;
            }
            LOOP_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    step_frame(st);
                }
            });
        }

        #[unsafe(method(statusClicked:))]
        fn status_clicked(&self, _sender: *mut AnyObject) {
            let app = NSApplication::sharedApplication(self.mtm());
            let right = app.currentEvent().is_some_and(|e| {
                matches!(e.r#type(), NSEventType::RightMouseUp | NSEventType::RightMouseDown)
                    || e.modifierFlags().contains(objc2_app_kit::NSEventModifierFlags::Control)
            });
            if right {
                let menu = build_menu(self.mtm(), self);
                LOOP_STATE.with(|cell| {
                    if let Some(st) = cell.borrow().as_ref() {
                        st.status_item.popUpStatusItemMenu(&menu);
                    }
                });
            } else {
                panel(&[]);
            }
        }

        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            match tag {
                SETTINGS => panel(&["--window"]),
                PANEL_ITEM => panel(&[]),
                TOGGLE => set(settings::ON, !is(settings::ON) as u32),
                FOCUS_ITEM => flip_focus(),
                CONTRAST_ITEM => set(settings::CONTRAST, !is(settings::CONTRAST) as u32),
                QUIT => QUIT_REQ.store(true, Relaxed),
                p if p >= PERCENT_BASE => set(settings::SIZE, (p - PERCENT_BASE) as u32),
                p if p >= MATERIAL_BASE => set(settings::MATERIAL, (p - MATERIAL_BASE) as u32),
                p if p >= FEEL_BASE => set(settings::FEEL, (p - FEEL_BASE) as u32),
                _ => {}
            }
        }
    }
);

fn build_menu(mtm: MainThreadMarker, target: &AppDelegate) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    let add = |m: &NSMenu, title: &str, tag: isize, checked: bool| {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(sel!(menuAction:)),
                &NSString::from_str(""),
            )
        };
        item.setTag(tag);
        unsafe { item.setTarget(Some(target)) };
        item.setState(if checked { 1 } else { 0 });
        m.addItem(&item);
    };

    add(&menu, "Quick Panel", PANEL_ITEM, false);
    add(&menu, "Settings...", SETTINGS, false);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add(&menu, "Glide cursor (Ctrl+Opt+G)", TOGGLE, is(settings::ON));
    let flabel = if FOCUS_END.load(Relaxed) == 0 {
        "Start focus time (Ctrl+Opt+F)"
    } else {
        "Stop focus time (Ctrl+Opt+F)"
    };
    add(&menu, flabel, FOCUS_ITEM, false);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    for (i, name) in ["Glass", "Metal", "Ink", "Clay"].into_iter().enumerate() {
        add(&menu, name, MATERIAL_BASE + i as isize, !is(settings::CONTRAST) && get(settings::MATERIAL) as usize == i);
    }
    add(&menu, "High contrast", CONTRAST_ITEM, is(settings::CONTRAST));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    for (i, name) in ["Crisp", "Smooth", "Liquid"].into_iter().enumerate() {
        add(&menu, name, FEEL_BASE + i as isize, get(settings::FEEL) as usize == i);
    }
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let sizes_menu = NSMenu::new(mtm);
    for p in SIZES {
        add(&sizes_menu, &format!("{p}%"), PERCENT_BASE + p as isize, get(settings::SIZE) == p);
    }
    let size_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("Size"),
            None,
            &NSString::from_str(""),
        )
    };
    size_item.setSubmenu(Some(&sizes_menu));
    menu.addItem(&size_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add(&menu, "Quit Glide Mac", QUIT, false);
    menu
}

fn step_frame(st: &mut LoopState) {
    let now = st.start.elapsed().as_secs_f64();
    let scale = primary_scale();
    for w in [&mut st.fx_window, &mut st.tag_window, &mut st.cursor, &mut st.dot_window] {
        w.scale = scale;
    }

    let (mx_pt, my_pt) = mouse_pos_pt();
    let at_x = (mx_pt * scale as f64).round() as i32;
    let at_y = (my_pt * scale as f64).round() as i32;

    let end = FOCUS_END.load(Relaxed);
    let left = end.saturating_sub(now_ms());
    if end != 0 && left == 0 {
        focus(0);
        st.news.done_until = now + 5.0;
        st.parts = st.news.parts(now);
        if st.cursor.visible && !st.calm {
            st.effects.burst(st.tag.orb_at(scale, scale * st.g.size.x as f32), now);
        }
    }

    if now - st.checked > 0.1 {
        st.checked = now;
        st.calm = animations_off();
        st.video = is(settings::VIDEO) && video_playing();
        st.parts = st.news.parts(now);
        for w in [&st.fx_window, &st.tag_window, &st.cursor, &st.dot_window] {
            w.stay_on_top();
        }
    }

    if now > st.ask_at {
        st.ask_at = now + 24.0 * 3600.0;
        if is(settings::UPDATES) {
            panel(&["--check"]);
        }
    }

    let material = if is(settings::CONTRAST) { CONTRAST } else { get(settings::MATERIAL) as usize };
    let bend = material == GLASS && is(settings::BEND);
    let still = is(settings::SHARE);
    let out = st.snip.step(now) || still;
    for w in [&st.fx_window, &st.tag_window, &st.cursor, &st.dot_window] {
        w.leave_out_of_captures(out);
    }
    let bend = bend && st.eye.clean() && !out;

    let seed_now = unsafe { CGSCurrentCursorSeed() };
    let seed_changed = seed_now != st.last_seed;
    let raw_shape = detect_cursor_shape(&mut st.last_seed, &mut st.last_shape);
    let shape = raw_shape.filter(|_| is(settings::ON));

    let Some(shape) = shape else {
        if st.hidden {
            show_cursor_safe();
            st.hidden = false;
        }
        for w in [&mut st.fx_window, &mut st.tag_window, &mut st.cursor, &mut st.dot_window] {
            w.hide();
        }
        st.effects.clear();
        st.eye.close();
        st.waiting = None;
        return;
    };

    if shape == LOADER {
        st.waiting.get_or_insert(now);
    } else if st.waiting.take().is_some_and(|t| now - t > 0.4) {
        st.tick_until = now + 0.7;
    }
    let shape = if shape != LOADER && now < st.tick_until { TICK } else { shape };

    let chosen = get(settings::SIZE) as f64 / 100.0;
    if !st.cursor.visible {
        st.g = Glide::new(at_x as f64, at_y as f64);
        st.g.size.x = chosen;
        st.g.tone.x = st.dark as u8 as f64;
        st.tag.jump(st.g.x.x, st.g.y.x);
        st.last = now;
        (st.stirred.0, st.swell, st.fade) = (now, 0.0, 1.0);
    }

    let held = unsafe {
        CGEventSourceButtonState(0, 0) || CGEventSourceButtonState(0, 1) || CGEventSourceButtonState(0, 2)
    };
    let clicked = CLICKED_MASK.swap(0, Relaxed) != 0;
    let shaking = st.shake.step(at_x as f64, st.g.speed, now) && is(settings::SHAKE) && !st.calm;
    let size = if shaking { (chosen * 3.1).min(4.0) } else { chosen };

    let serial = st.eye.serial();
    let behind = st.eye.latest();
    let c = scale * st.g.size.x as f32;
    let (from, side) = if st.eye.clean() { (0.0, 24.0) } else { (-22.0, 14.0) };
    let spot = |v: f64| (v + (from * c) as f64) as i32;
    if let Some(b) = behind.brightness(spot(st.g.x.x), spot(st.g.y.x), (side * c) as i32 + 1) {
        st.dark = b < if st.dark { 140 } else { 115 };
    }

    let wheel = WHEEL.swap(0, Relaxed);
    if (at_x, at_y) != st.stirred.1 || held || clicked || wheel != 0 {
        (st.stirred.0, st.stirred.1) = (now, (at_x, at_y));
    }
    let still_time = now - st.stirred.0;
    let gone = st.video && still_time > 2.5 && !st.tag.visible() && shape != LOADER;
    let breath_val = if is(settings::BREATHE) && !st.calm && !gone { breath(still_time) } else { 0.0 };
    if wheel != 0 {
        st.scrolled = now;
    }
    let secs = left.div_ceil(1000) as u32;
    let state = Some((
        at_x,
        at_y,
        shape,
        held,
        size.to_bits(),
        scale.to_bits(),
        material,
        st.dark,
        secs,
        st.parts.clone(),
        if bend { serial } else { 0 },
    ));
    let scrolling = now - st.scrolled < 0.6;
    let fading = st.fade != !gone as u8 as f64;
    let moving = !(gone && st.fade == 0.0)
        && (scrolling || fading || !(state == st.seen && !clicked && st.g.at_rest() && st.tag.at_rest(st.g.x.x, st.g.y.x) && !st.effects.active()));

    if bend || material == CONTRAST {
        let ahead = (st.g.speed.min(7000.0) * 0.03) as f32 * scale + 24.0 * scale;
        let (x, y) = ((st.g.x.x as f32).min(at_x as f32), (st.g.y.x as f32).min(at_y as f32));
        let (x1, y1) = ((st.g.x.x as f32).max(at_x as f32), (st.g.y.x as f32).max(at_y as f32));
        let mut area = [x - 20.0 * c - ahead, y - 20.0 * c - ahead, x1 + 40.0 * c + ahead, y1 + 45.0 * c + ahead];
        if bend && let Some(r) = st.tag.bounds(scale, c) {
            area = [area[0].min(r.x), area[1].min(r.y), area[2].max(r.x + r.w), area[3].max(r.y + r.h)];
        }
        let area = area.map(|v| (v / 16.0).floor() as i32 * 16);
        st.eye.look(area[0], area[1], area[2] - area[0] + 16, area[3] - area[1] + 16, scale, moving);
    } else {
        st.eye.close();
    }

    let resting = st.cursor.visible && !moving;
    if !st.hidden {
        unsafe { CGDisplayHideCursor(CGMainDisplayID()) };
        st.hidden = true;
        st.last_hide = now;
    } else if seed_changed || now - st.last_hide > 0.08 {
        // Re-assert hide periodically and on cursor changes so Dock/system UI cannot keep the pointer visible
        st.last_hide = now;
        unsafe {
            CGDisplayShowCursor(CGMainDisplayID());
            CGDisplayHideCursor(CGMainDisplayID());
        }
    }
    if resting && breath_val == 0.0 && st.swell == 0.0 {
        st.last = now;
        return;
    }
    st.seen = state;

    let feel = feel(get(settings::FEEL) as usize, material, is(settings::STRETCH), get(settings::STRENGTH) as f64 / 100.0);
    let input = Input { x: at_x as f64, y: at_y as f64, clicked, held, shape, scale: scale as f64, calm: st.calm, size, dark: st.dark };
    let dt = (now - st.last).clamp(0.001, 0.05);
    st.last = now;
    st.g.step(&input, &feel, dt);
    st.swell = if still_time > 0.0 { breath_val } else { st.swell * 0.8 };
    if st.swell < 0.0005 {
        st.swell = 0.0;
    }
    st.fade = if gone { (st.fade - dt * 2.0).max(0.0) } else { (st.fade + dt * 9.0).min(1.0) };
    st.cursor.opacity = (st.fade * 255.0) as u8;
    let c = scale * st.g.size.x as f32;
    if clicked {
        if is(settings::CLICKS) && !st.calm {
            st.effects.click(at_x as f64, at_y as f64, now);
        }
        if is(settings::SOUND) {
            sense::click(material);
        }
    }
    let here = (st.g.x.x + 4.0 * c as f64, st.g.y.x + 6.0 * c as f64);
    if held && is(settings::TAIL) && !st.calm && (here.0 - st.dragged.0).hypot(here.1 - st.dragged.1) > 0.5 {
        st.effects.drag(here.0, here.1, now);
    }
    st.dragged = here;
    if wheel != 0 && is(settings::SCROLL) && !st.calm {
        st.effects.scroll(wheel);
        st.g.scrolled(&feel);
    }
    st.effects.step(now, dt, (st.g.x.x + (20.0 * c + 13.0 * scale) as f64, st.g.y.x + (9.0 * c) as f64));
    let reach = st.tag.reach() * scale + 18.0 * c;
    let ph_px = primary_height_pt(st.mtm) as f32 * scale;
    let pw_px = 1920.0 * scale; // fallback
    let scr_w = objc2_app_kit::NSScreen::screens(st.mtm)
        .firstObject()
        .map(|s| s.frame().size.width as f32 * scale)
        .unwrap_or(pw_px);
    let tag_input = TagInput {
        x: st.g.x.x,
        y: st.g.y.x,
        vx: st.g.x.v / scale as f64,
        parts: &st.parts,
        focus: (secs > 0).then(|| (left as f32 / FOCUS_LEN.load(Relaxed) as f32, secs)),
        side: st.g.x.x as f32 + reach > scr_w,
        up: st.g.y.x as f32 + 20.0 * c + 50.0 * scale > ph_px,
        calm: st.calm,
    };
    st.tag.step(&tag_input, dt);

    let behind_opt = bend.then_some(&*behind);
    let scene = |r: &fx::Rect| Scene { material, tone: st.g.tone.x as f32, u: scale, c, behind: behind_opt, corner: (r.x, r.y) };
    if !resting {
        match st.effects.bounds(scale) {
            Some(r) => st.fx_window.paint(r.x as i32, r.y as i32, r.w as i32, r.h as i32, |p| st.effects.draw(p, &scene(&r), now)),
            None => st.fx_window.hide(),
        }
        match st.tag.bounds(scale, c) {
            Some(r) => st.tag_window.paint(r.x as i32, r.y as i32, r.w as i32, r.h as i32, |p| st.tag.draw(p, &scene(&r))),
            None => st.tag_window.hide(),
        }
    }
    let room = (st.g.size.x as f32 * 4.0).ceil() / 4.0 * scale;
    let px = (SIZE * room).ceil() as i32;
    let corner = ((st.g.x.x as f32 - ORIGIN * room).floor(), (st.g.y.x as f32 - ORIGIN * room).floor());
    let look = Look { material, scale: c * (1.0 + st.swell as f32), time: now as f32, behind: behind_opt, corner };
    st.cursor.paint(corner.0 as i32, corner.1 as i32, px, px, |p| {
        st.artist.draw(p, &st.g, (st.g.x.x as f32 - corner.0, st.g.y.x as f32 - corner.1), &look)
    });

    let behind_dist = (at_x as f64 - st.g.x.x).hypot(at_y as f64 - st.g.y.x) as f32 / scale;
    let strength = if is(settings::DOT) { fx::dot_strength(behind_dist) } else { 0.0 };
    if strength > 0.0 {
        let r = 4.0 * scale * (st.g.size.x as f32).max(0.5).sqrt();
        let half = r.ceil() as i32 + 2;
        st.dot_window.opacity = (strength * 255.0) as u8;
        let middle = half as f32 + 0.5;
        st.dot_window.paint(at_x - half, at_y - half, 2 * half + 1, 2 * half + 1, |p| fx::dot(p, middle, middle, r));
    } else {
        st.dot_window.hide();
    }

    if !st.hidden || unsafe { CGCursorIsVisible() } {
        unsafe { CGDisplayHideCursor(CGMainDisplayID()) };
        st.hidden = true;
    }
}

pub fn mac_main() {
    let args: Vec<String> = std::env::args().collect();
    let quiet = args.iter().any(|a| a == "--quiet");

    // Single-instance check via Unix socket
    if UnixStream::connect(sock_path()).is_ok() {
        panel(&["--window"]);
        return;
    }

    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as usize);
        libc::signal(libc::SIGTERM, on_signal as *const () as usize);
    }

    let mtm = MainThreadMarker::new().expect("must run on main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let first_time = !settings::load();
    set(settings::ON, 1);
    if first_time && !quiet {
        panel(&["--window"]);
    }

    enable_background_cursor_hiding();
    register_hotkeys();
    start_ipc();
    mic::watch();

    // Global monitor for scroll wheel & mouse clicks
    let mask = NSEventMask::ScrollWheel
        | NSEventMask::LeftMouseDown
        | NSEventMask::RightMouseDown
        | NSEventMask::OtherMouseDown;
    let block = block2::RcBlock::new(|ev: std::ptr::NonNull<NSEvent>| {
        let ev = unsafe { ev.as_ref() };
        match ev.r#type() {
            NSEventType::ScrollWheel => {
                let dy = unsafe { ev.scrollingDeltaY() };
                WHEEL.fetch_add((dy * 12.0) as i32, Relaxed);
            }
            NSEventType::LeftMouseDown | NSEventType::RightMouseDown | NSEventType::OtherMouseDown => {
                CLICKED_MASK.fetch_or(1, Relaxed);
            }
            _ => {}
        }
    });
    unsafe { NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &block) };

    let fx_window = Overlay::new(mtm);
    let tag_window = Overlay::new(mtm);
    let cursor = Overlay::new(mtm);
    let dot_window = Overlay::new(mtm);
    let eye = Eye::new(cursor.window_id);

    // Status bar icon
    let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(btn) = status_item.button(mtm) {
        let png = include_bytes!("../ui/icon.png");
        let data = NSData::with_bytes(png);
        if let Some(img) = NSImage::initWithData(NSImage::alloc(), &data) {
            img.setSize(objc2_foundation::NSSize::new(18.0, 18.0));
            btn.setImage(Some(&img));
        } else {
            btn.setTitle(&NSString::from_str("G"));
        }
        unsafe { btn.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp) };
    }

    let loop_state = LoopState {
        mtm,
        fx_window,
        tag_window,
        cursor,
        dot_window,
        eye,
        artist: Artist::new(),
        g: Glide::new(0.0, 0.0),
        tag: Tag::new(0.0, 0.0),
        effects: Effects::default(),
        shake: Shake::default(),
        news: sense::News::new(),
        parts: vec![],
        start: Instant::now(),
        last: 0.0,
        checked: -1.0,
        calm: false,
        hidden: false,
        dark: false,
        waiting: None,
        tick_until: 0.0,
        dragged: (0.0, 0.0),
        scrolled: -1.0,
        seen: None,
        ask_at: 60.0,
        snip: sense::Snip::default(),
        kept: sense::Kept::default(),
        stirred: (0.0, (0, 0)),
        swell: 0.0,
        fade: 1.0,
        video: false,
        last_seed: -1,
        last_shape: None,
        last_hide: 0.0,
        status_item: status_item.clone(),
    };

    let delegate: Retained<AppDelegate> = unsafe {
        let obj = AppDelegate::alloc(mtm);
        msg_send![obj, init]
    };
    LOOP_STATE.with(|cell| *cell.borrow_mut() = Some(loop_state));

    if let Some(btn) = status_item.button(mtm) {
        unsafe {
            btn.setTarget(Some(&delegate));
            btn.setAction(Some(sel!(statusClicked:)));
        }
    }

    unsafe {
        let timer = NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            0.008,
            &delegate,
            sel!(tick:),
            None,
            true,
        );
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, objc2_foundation::NSRunLoopCommonModes);
    }

    app.run();
    show_cursor_safe();
    _ = std::fs::remove_file(sock_path());
}
