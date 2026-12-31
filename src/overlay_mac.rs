//! Click-through macOS overlay windows and screen capture behind the cursor for glass refraction.

use crate::shape::Behind;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSScreen, NSWindow, NSWindowCollectionBehavior, NSWindowSharingType,
    NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::CATransaction;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tiny_skia::{Color, PixmapMut};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGWindowListCreateImage(
        screen_bounds: CGRect,
        list_option: u32,
        window_id: u32,
        image_option: u32,
    ) -> *mut c_void;
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits_per_component: usize,
        bits_per_pixel: usize,
        bytes_per_row: usize,
        space: *const c_void,
        bitmap_info: u32,
        provider: *const c_void,
        decode: *const f64,
        should_interpolate: bool,
        intent: u32,
    ) -> *mut c_void;
    fn CGImageRelease(image: *mut c_void);
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
    fn CGDataProviderCreateWithCFData(data: *const c_void) -> *mut c_void;
    fn CGDataProviderRelease(provider: *mut c_void);
    fn CGImageGetWidth(image: *const c_void) -> usize;
    fn CGImageGetHeight(image: *const c_void) -> usize;
    fn CGImageGetBytesPerRow(image: *const c_void) -> usize;
    fn CGImageGetDataProvider(image: *const c_void) -> *const c_void;
    fn CGDataProviderCopyData(provider: *const c_void) -> *const c_void;
    fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
    fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
    fn CFDataGetLength(the_data: *const c_void) -> isize;
    fn CFRelease(cf: *const c_void);
}

pub fn primary_scale() -> f32 {
    unsafe {
        if let Some(mtm) = MainThreadMarker::new() {
            let screens = NSScreen::screens(mtm);
            if screens.count() > 0 {
                return screens.objectAtIndex(0).backingScaleFactor() as f32;
            }
        }
        2.0
    }
}

pub fn primary_height_pt(mtm: MainThreadMarker) -> f64 {
    let screens = NSScreen::screens(mtm);
    if screens.count() > 0 {
        screens.objectAtIndex(0).frame().size.height
    } else {
        900.0
    }
}

/// A click-through borderless NSWindow that sits above everything else.
pub struct Overlay {
    pub window: Retained<NSWindow>,
    pub window_id: u32,
    pub visible: bool,
    pub opacity: u8,
    pub scale: f32,
    last_size: (i32, i32),
    buf: Vec<u8>,
    mtm: MainThreadMarker,
}

impl Overlay {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setIgnoresMouseEvents(true);
        window.setCanHide(false);
        // kCGMaximumWindowLevel (2147483631): appears over menu bar, Dock, Spotlight, fullscreen apps
        window.setLevel(2_147_483_631);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        if let Some(view) = window.contentView() {
            view.setWantsLayer(true);
        }
        let window_id = window.windowNumber() as u32;
        Overlay {
            window,
            window_id,
            visible: false,
            opacity: 255,
            scale: primary_scale(),
            last_size: (0, 0),
            buf: Vec::new(),
            mtm,
        }
    }

    pub fn paint(&mut self, x: i32, y: i32, w: i32, h: i32, draw: impl FnOnce(&mut PixmapMut)) {
        if w < 1 || h < 1 {
            return;
        }
        let need = (w * h * 4) as usize;
        if self.buf.len() < need {
            self.buf.resize(need, 0);
        }
        let Some(mut pic) = PixmapMut::from_bytes(&mut self.buf[..need], w as u32, h as u32) else {
            return;
        };
        pic.fill(Color::TRANSPARENT);
        draw(&mut pic);

        unsafe {
            let space = CGColorSpaceCreateDeviceRGB();
            let cf_data = CFDataCreate(null(), self.buf.as_ptr(), need as isize);
            let provider = CGDataProviderCreateWithCFData(cf_data);
            CFRelease(cf_data);
            // kCGBitmapByteOrder32Big (4 << 12) | kCGImageAlphaPremultipliedLast (1)
            let bitmap_info = (4u32 << 12) | 1u32;
            let cg_img = CGImageCreate(
                w as usize,
                h as usize,
                8,
                32,
                (w * 4) as usize,
                space,
                bitmap_info,
                provider,
                null(),
                true,
                0,
            );
            CGDataProviderRelease(provider);
            CGColorSpaceRelease(space);

            if !cg_img.is_null() {
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                if let Some(view) = self.window.contentView()
                    && let Some(layer) = view.layer()
                {
                    let obj = &*(cg_img as *const AnyObject);
                    layer.setContents(Some(obj));
                    layer.setContentsScale(self.scale as f64);
                    layer.setOpacity(self.opacity as f32 / 255.0);
                }
                let s = self.scale as f64;
                let ph = primary_height_pt(self.mtm);
                let origin = NSPoint::new(x as f64 / s, ph - (y + h) as f64 / s);
                if self.last_size == (w, h) {
                    self.window.setFrameOrigin(origin);
                } else {
                    self.last_size = (w, h);
                    let frame = NSRect::new(origin, NSSize::new(w as f64 / s, h as f64 / s));
                    self.window.setFrame_display(frame, false);
                }
                if !self.visible {
                    self.window.orderFrontRegardless();
                    self.visible = true;
                }
                CATransaction::commit();
                CGImageRelease(cg_img);
            }
        }
    }

    pub fn hide(&mut self) {
        if self.visible {
            self.window.orderOut(None);
            self.visible = false;
        }
    }

    pub fn stay_on_top(&self) {
        if self.visible {
            self.window.orderFrontRegardless();
        }
    }

    pub fn leave_out_of_captures(&self, out: bool) -> bool {
        self.window.setSharingType(if out {
            NSWindowSharingType::None
        } else {
            NSWindowSharingType::ReadOnly
        });
        true
    }
}

#[derive(Clone, Copy, Default)]
struct Want {
    on: bool,
    moving: bool,
    area: (i32, i32, i32, i32),
    scale: f32,
}

struct Shared {
    want: Mutex<Want>,
    wake: Condvar,
    shot: Mutex<Arc<Behind>>,
    clean: AtomicBool,
    serial: AtomicU32,
}

pub struct Eye(Arc<Shared>);

impl Eye {
    pub fn new(lowest_window_id: u32) -> Self {
        let shared = Arc::new(Shared {
            want: Default::default(),
            wake: Condvar::new(),
            shot: Default::default(),
            clean: AtomicBool::new(false),
            serial: AtomicU32::new(0),
        });
        let s = shared.clone();
        std::thread::spawn(move || watch(&s, lowest_window_id));
        Eye(shared)
    }

    pub fn look(&self, x: i32, y: i32, w: i32, h: i32, scale: f32, moving: bool) {
        let mut g = self.0.want.lock().unwrap();
        let was = *g;
        *g = Want {
            on: true,
            moving,
            area: (x, y, w, h),
            scale,
        };
        if (moving && !was.moving) || !was.on {
            self.0.wake.notify_one();
        }
    }

    pub fn clean(&self) -> bool {
        self.0.clean.load(Relaxed)
    }

    pub fn close(&self) {
        self.0.want.lock().unwrap().on = false;
    }

    pub fn latest(&self) -> Arc<Behind> {
        self.0.shot.lock().unwrap().clone()
    }

    pub fn serial(&self) -> u32 {
        self.0.serial.load(Relaxed)
    }
}

fn watch(s: &Shared, lowest_window_id: u32) {
    let mut last = Arc::new(Behind::default());
    loop {
        let want = {
            let mut g = s.want.lock().unwrap();
            while !g.on {
                g = s.wake.wait(g).unwrap();
            }
            *g
        };
        let (x, y, w, h) = want.area;
        let can_capture = unsafe { CGPreflightScreenCaptureAccess() };
        let shot = if can_capture && w > 1 && h > 1 && want.scale > 0.0 {
            grab_below(lowest_window_id, x, y, w, h, want.scale)
        } else {
            None
        };
        s.clean.store(shot.is_some(), Relaxed);
        let shot = shot.unwrap_or_default();
        let same = (shot.x, shot.y, shot.w, shot.h) == (last.x, last.y, last.w, last.h) && shot.px == last.px;
        if !same {
            last = Arc::new(shot);
            *s.shot.lock().unwrap() = last.clone();
            s.serial.fetch_add(1, Relaxed);
        }
        let pause = if want.moving {
            Duration::from_millis(33)
        } else if same {
            Duration::from_millis(160)
        } else {
            Duration::from_millis(50)
        };
        let g = s.want.lock().unwrap();
        let _ = s.wake.wait_timeout(g, pause).unwrap();
    }
}

fn grab_below(window_id: u32, x: i32, y: i32, w: i32, h: i32, scale: f32) -> Option<Behind> {
    let s = scale as f64;
    let rect = CGRect::new(
        CGPoint::new(x as f64 / s, y as f64 / s),
        CGSize::new(w as f64 / s, h as f64 / s),
    );
    // kCGWindowListOptionOnScreenBelowWindow = 2, kCGWindowImageBoundsIgnoreFraming = 1
    let img = unsafe { CGWindowListCreateImage(rect, 2, window_id, 1) };
    if img.is_null() {
        return None;
    }
    unsafe {
        let iw = CGImageGetWidth(img) as i32;
        let ih = CGImageGetHeight(img) as i32;
        let bpr = CGImageGetBytesPerRow(img);
        let provider = CGImageGetDataProvider(img);
        let data = CGDataProviderCopyData(provider);
        let ptr = CFDataGetBytePtr(data);
        let len = CFDataGetLength(data) as usize;
        let mut px = Vec::with_capacity((iw * ih) as usize);
        if !ptr.is_null() && iw > 0 && ih > 0 && bpr >= (iw as usize) * 4 && len >= bpr * (ih as usize) {
            let bytes = std::slice::from_raw_parts(ptr, len);
            for row in 0..ih as usize {
                let r = &bytes[row * bpr..row * bpr + (iw as usize) * 4];
                for chunk in r.chunks_exact(4) {
                    // CoreGraphics returns BGRA
                    let b = chunk[0] as u32;
                    let g = chunk[1] as u32;
                    let r = chunk[2] as u32;
                    px.push((r << 16) | (g << 8) | b);
                }
            }
        }
        CFRelease(data);
        CGImageRelease(img);
        if px.len() != (iw * ih) as usize || iw < 2 || ih < 2 {
            return None;
        }
        Some(Behind { x, y, w: iw, h: ih, px })
    }
}
