//! Microphone mute/live status on macOS via CoreAudio.

use crate::settings;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::time::Duration;

pub const MUTED: u8 = 1;
pub const LIVE: u8 = 2;

static STATE: AtomicU8 = AtomicU8::new(0);
static FLIP: AtomicBool = AtomicBool::new(false);

pub fn state() -> u8 {
    STATE.load(Relaxed)
}

pub fn flip() {
    FLIP.store(true, Relaxed);
}

#[repr(C)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object_id: u32,
        address: *const AudioObjectPropertyAddress,
        qualifier_data_size: u32,
        qualifier_data: *const c_void,
        data_size: *mut u32,
        out_data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        object_id: u32,
        address: *const AudioObjectPropertyAddress,
        qualifier_data_size: u32,
        qualifier_data: *const c_void,
        data_size: u32,
        in_data: *const c_void,
    ) -> i32;
}

const SYSTEM_OBJ: u32 = 1;
const DEFAULT_INPUT: u32 = u32::from_be_bytes(*b"dIn ");
const SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
const SCOPE_INPUT: u32 = u32::from_be_bytes(*b"inpt");
const PROP_MUTE: u32 = u32::from_be_bytes(*b"mute");
const PROP_RUNNING_SOMEWHERE: u32 = u32::from_be_bytes(*b"gone");

fn get_u32(obj: u32, selector: u32, scope: u32) -> Option<u32> {
    let addr = AudioObjectPropertyAddress {
        selector,
        scope,
        element: 0,
    };
    let mut val: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let err = unsafe {
        AudioObjectGetPropertyData(obj, &addr, 0, std::ptr::null(), &mut size, &mut val as *mut u32 as *mut c_void)
    };
    (err == 0).then_some(val)
}

fn set_u32(obj: u32, selector: u32, scope: u32, mut val: u32) -> bool {
    let addr = AudioObjectPropertyAddress {
        selector,
        scope,
        element: 0,
    };
    let err = unsafe {
        AudioObjectSetPropertyData(obj, &addr, 0, std::ptr::null(), size_of::<u32>() as u32, &mut val as *mut u32 as *const c_void)
    };
    err == 0
}

fn switch(flip: bool) -> Option<(bool, bool)> {
    let dev = get_u32(SYSTEM_OBJ, DEFAULT_INPUT, SCOPE_GLOBAL)?;
    if dev == 0 {
        return None;
    }
    let running = get_u32(dev, PROP_RUNNING_SOMEWHERE, SCOPE_GLOBAL).unwrap_or(0) != 0;
    let mut muted = get_u32(dev, PROP_MUTE, SCOPE_INPUT)
        .or_else(|| get_u32(dev, PROP_MUTE, SCOPE_GLOBAL))
        .unwrap_or(0)
        != 0;
    if flip {
        muted = !muted;
        if !set_u32(dev, PROP_MUTE, SCOPE_INPUT, muted as u32) {
            _ = set_u32(dev, PROP_MUTE, SCOPE_GLOBAL, muted as u32);
        }
    }
    Some((muted, running))
}

pub fn watch() {
    std::thread::spawn(|| {
        let (mut before, mut news, mut n) = (None, false, 0u32);
        loop {
            std::thread::sleep(Duration::from_millis(80));
            let flip = FLIP.swap(false, Relaxed);
            n += 1;
            if !flip && (n % 6 != 0 || !settings::is(settings::MIC)) {
                continue;
            }
            let now = switch(flip);
            if let Some((muted, running)) = now {
                if Some(muted) != before {
                    news = muted && before == Some(false);
                    before = Some(muted);
                }
                let s = if (muted && running) || news {
                    MUTED
                } else if running {
                    LIVE
                } else {
                    0
                };
                STATE.store(s, Relaxed);
            } else {
                STATE.store(0, Relaxed);
            }
        }
    });
}
