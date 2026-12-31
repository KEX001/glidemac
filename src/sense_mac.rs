//! What the badges report, and the click sounds on macOS.

use crate::fx::Part;
use crate::{mic, settings};
use objc2::AnyThread;
use objc2_app_kit::{NSPasteboard, NSSound, NSWorkspace};
use objc2_foundation::NSData;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub static MOUSE: AtomicU32 = AtomicU32::new(0);

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
    fn CGEventSourceFlagsState(state_id: i32) -> u64;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, property_key: *const c_void) -> *const c_void;
    static kTISPropertyInputSourceLanguages: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(the_array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(the_array: *const c_void, idx: isize) -> *const c_void;
    fn CFStringGetCString(
        the_string: *const c_void,
        buffer: *mut u8,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFRelease(cf: *const c_void);
}

// kCGEventSourceStateCombinedSessionState = 0
const COMBINED_STATE: i32 = 0;
const KEY_DOWN: u32 = 10;
const MOUSE_MOVED: u32 = 5;
const LEFT_DOWN: u32 = 1;
const RIGHT_DOWN: u32 = 3;
const SCROLL_WHEEL: u32 = 22;

const FLAG_CAPS: u64 = 0x0001_0000;
const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CTRL: u64 = 0x0004_0000;
const FLAG_ALT: u64 = 0x0008_0000;
const FLAG_CMD: u64 = 0x0010_0000;

pub struct Hands {
    key_ago: f64,
    mouse_ago: f64,
}

impl Hands {
    pub fn now() -> Self {
        unsafe {
            let key_ago = CGEventSourceSecondsSinceLastEventType(COMBINED_STATE, KEY_DOWN);
            let m = CGEventSourceSecondsSinceLastEventType(COMBINED_STATE, MOUSE_MOVED)
                .min(CGEventSourceSecondsSinceLastEventType(COMBINED_STATE, LEFT_DOWN))
                .min(CGEventSourceSecondsSinceLastEventType(COMBINED_STATE, RIGHT_DOWN))
                .min(CGEventSourceSecondsSinceLastEventType(COMBINED_STATE, SCROLL_WHEEL));
            Hands { key_ago, mouse_ago: m }
        }
    }

    fn keys(&self) -> bool {
        self.key_ago < self.mouse_ago && self.key_ago < 1.0
    }
}

#[derive(Default)]
struct Typing {
    last_key_ago: f64,
    strokes: u32,
    last: f64,
}

impl Typing {
    fn step(&mut self, hands: &Hands, shortcut: bool, now: f64) -> bool {
        if now - self.last > 1.2 {
            self.strokes = 0;
        }
        // A new key press makes key_ago jump down close to 0
        if hands.key_ago < self.last_key_ago || (hands.key_ago < 0.15 && now - self.last > 0.08) {
            if hands.keys() && !shortcut {
                (self.strokes, self.last) = (self.strokes + 1, now);
            }
        }
        self.last_key_ago = hands.key_ago;
        self.strokes >= 3
    }
}

#[derive(Default)]
pub struct Kept {
    was: Option<usize>,
    shape: Option<usize>,
    drop_at: Option<f64>,
}

impl Kept {
    pub fn step(&mut self, shape: Option<usize>, gone: bool, hands: &Hands, now: f64) -> Option<usize> {
        if !gone {
            *self = Kept { was: shape, ..Kept::default() };
            return shape;
        }
        if let Some(was) = self.was.take()
            && hands.keys()
            && hands.key_ago < 0.4
        {
            self.shape = Some(was);
        }
        if hands.mouse_ago < 0.15 && now > *self.drop_at.get_or_insert(now + 0.2) {
            self.shape = None;
        }
        self.shape
    }
}

#[derive(Default)]
pub struct Snip {
    until: f64,
}

impl Snip {
    pub fn step(&mut self, now: f64) -> bool {
        let flags = unsafe { CGEventSourceFlagsState(COMBINED_STATE) };
        if (flags & FLAG_CMD != 0) && (flags & FLAG_SHIFT != 0) {
            self.until = now + 0.6;
        }
        let tool = unsafe {
            let ws = NSWorkspace::sharedWorkspace();
            ws.frontmostApplication()
                .and_then(|app| app.bundleIdentifier())
                .is_some_and(|id| {
                    let s = id.to_string();
                    matches!(
                        s.as_str(),
                        "com.apple.screencaptureui"
                            | "com.apple.Screenshot"
                            | "com.maketheweb.cleanshotx"
                            | "cc.ffitch.shottr"
                    )
                })
        };
        tool || now < self.until
    }
}

#[derive(Default)]
pub struct News {
    clipboard: isize,
    language: String,
    copied_until: f64,
    language_until: f64,
    typing: Typing,
    pub done_until: f64,
}

impl News {
    pub fn new() -> Self {
        let cb = unsafe { NSPasteboard::generalPasteboard().changeCount() };
        News { clipboard: cb, ..News::default() }
    }

    pub fn parts(&mut self, now: f64) -> Vec<Part> {
        let clipboard = unsafe { NSPasteboard::generalPasteboard().changeCount() };
        if clipboard != self.clipboard {
            (self.clipboard, self.copied_until) = (clipboard, now + 1.5);
        }
        let language = language();
        if language != self.language && !language.is_empty() {
            if !self.language.is_empty() {
                self.language_until = now + 1.6;
            }
            self.language = language;
        }
        let flags = unsafe { CGEventSourceFlagsState(COMBINED_STATE) };
        let shortcut = (flags & (FLAG_CTRL | FLAG_ALT | FLAG_CMD)) != 0;
        let typing = self.typing.step(&Hands::now(), shortcut, now);
        let caps = (flags & FLAG_CAPS) != 0;
        let mic = match mic::state() {
            mic::MUTED if settings::is(settings::MIC) => Some(true),
            mic::LIVE if settings::get(settings::MIC) == 2 => Some(false),
            _ => None,
        };
        let all = [
            (now < self.done_until, None, "Focus done"),
            (now < self.copied_until && settings::is(settings::COPIED), None, "Copied"),
            (mic.is_some(), mic, if mic == Some(true) { "Muted" } else { "Live" }),
            (typing && settings::is(settings::TYPING), None, "Typing"),
            (caps && settings::is(settings::CAPS), None, "Caps"),
            (now < self.language_until && settings::is(settings::LANG), None, &self.language),
        ];
        all.into_iter().filter(|p| p.0).map(|p| (p.1, p.2.to_string())).collect()
    }
}

fn language() -> String {
    unsafe {
        let src = TISCopyCurrentKeyboardInputSource();
        if src.is_null() {
            return String::new();
        }
        let mut out = String::new();
        let arr = TISGetInputSourceProperty(src, kTISPropertyInputSourceLanguages);
        if !arr.is_null() && CFArrayGetCount(arr) > 0 {
            let s = CFArrayGetValueAtIndex(arr, 0);
            let mut buf = [0u8; 32];
            // kCFStringEncodingUTF8 = 0x08000100
            if !s.is_null() && CFStringGetCString(s, buf.as_mut_ptr(), 32, 0x0800_0100) {
                let end = buf.iter().position(|&b| b == 0).unwrap_or(0);
                if let Ok(text) = std::str::from_utf8(&buf[..end]) {
                    out = text.split(['-', '_']).next().unwrap_or("").to_uppercase();
                }
            }
        }
        CFRelease(src);
        out
    }
}

fn tick(material: usize) -> Vec<u8> {
    const RATE: u32 = 44100;
    let (pitch, len) = [(900.0, 0.06), (1700.0, 0.12), (520.0, 0.06), (260.0, 0.06f32), (900.0, 0.06)][material];
    let mut turn = 0.0f32;
    let samples: Vec<u8> = (0..(len * 1.2 * RATE as f32) as u32)
        .flat_map(|i| {
            let t = i as f32 / RATE as f32;
            turn += pitch * 0.55f32.powf((t / 0.05).min(1.0)) / RATE as f32;
            let wave = (turn * std::f32::consts::TAU).sin();
            let start = (t / 0.001).min(1.0);
            ((wave * start * (-t * 7.0 / len).exp() * 0.12 * 32767.0) as i16).to_le_bytes()
        })
        .collect();
    let mut wav = Vec::with_capacity(44 + samples.len());
    wav.extend(b"RIFF");
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(samples);
    wav
}

pub fn click(material: usize) {
    static SOUNDS: OnceLock<[Vec<u8>; 5]> = OnceLock::new();
    let wav = &SOUNDS.get_or_init(|| [0, 1, 2, 3, 4].map(tick))[material];
    unsafe {
        let data = NSData::with_bytes(wav);
        if let Some(sound) = NSSound::initWithData(NSSound::alloc(), &data) {
            sound.play();
        }
    }
}
