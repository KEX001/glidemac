//! The small glass panel in the menu bar and the Settings window for Glide Mac.

#[allow(dead_code)]
mod settings;
mod update;

use settings::{KEYS, get, is};
use std::borrow::Cow;
use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::macos::WindowBuilderExtMacOS;
use tao::window::{ResizeDirection, Window, WindowBuilder};
use wry::http::Response;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

const ROOM: (f32, f32) = (404.0, 480.0);
const STAY: Duration = Duration::from_secs(180);

fn glide_sock_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Library").join("Application Support").join("Glide").join("glide.sock")
}

fn panel_sock_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Library").join("Application Support").join("Glide").join("panel.sock")
}

fn engine_running() -> bool {
    UnixStream::connect(glide_sock_path()).is_ok()
}

fn tell_cmd(cmd: &str) {
    if let Ok(mut s) = UnixStream::connect(glide_sock_path()) {
        _ = writeln!(s, "{cmd}");
    }
}

fn start_engine() {
    if let Ok(exe) = std::env::current_exe() {
        _ = std::process::Command::new(exe.with_file_name("Glide")).arg("--quiet").spawn();
    }
}

fn launch_agent_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library").join("LaunchAgents").join("com.glide.cursor.plist"))
}

fn starts_at_login() -> bool {
    launch_agent_path().is_some_and(|p| p.exists())
}

fn set_start_at_login(on: bool) {
    let Some(plist) = launch_agent_path() else { return };
    if !on {
        _ = std::fs::remove_file(plist);
    } else if let Ok(exe) = std::env::current_exe() {
        let glide = exe.with_file_name("Glide");
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n<dict>\n\
             <key>Label</key><string>com.glide.cursor</string>\n\
             <key>ProgramArguments</key><array><string>{}</string><string>--quiet</string></array>\n\
             <key>RunAtLoad</key><true/>\n\
             </dict>\n</plist>\n",
            glide.display()
        );
        _ = plist.parent().map(std::fs::create_dir_all);
        _ = std::fs::write(plist, content);
    }
}

fn focus_left_ms() -> u64 {
    let Ok(mut s) = UnixStream::connect(glide_sock_path()) else {
        return 0;
    };
    _ = s.set_read_timeout(Some(Duration::from_millis(100)));
    if writeln!(s, "focus_left").is_err() {
        return 0;
    }
    let mut line = String::new();
    let _ = BufReader::new(s).read_line(&mut line);
    line.trim().parse().unwrap_or(0)
}

fn state() -> String {
    settings::load();
    let left = focus_left_ms();
    let mut out = format!("{{\"running\":{},\"startup\":{},\"left\":{left}", engine_running() as u8, starts_at_login() as u8);
    for (i, key) in KEYS.iter().enumerate() {
        out += &format!(",\"{}\":{}", key.0, get(i));
    }
    out + &format!(",\"dark\":{},\"version\":\"{}\"}}", dark() as u8, update::VERSION)
}

fn obey(command: &str) {
    let words: Vec<&str> = command.split(' ').collect();
    let number = |n: usize| words.get(n).and_then(|v| v.parse::<u32>().ok());
    match (words[0], number(1), number(2)) {
        ("set", _, Some(value)) => {
            let Some(key) = KEYS.iter().position(|k| Some(&k.0) == words.get(1)) else { return };
            settings::set(key, value);
            if key == settings::ON && is(settings::ON) && !engine_running() {
                start_engine();
            }
            tell_cmd("reload");
        }
        ("focus", Some(seconds), _) => tell_cmd(&format!("focus {seconds}")),
        ("startup", Some(on), _) => set_start_at_login(on != 0),
        _ => {}
    }
}

fn place(window: &Window) -> Vec<u8> {
    let monitor = window.current_monitor().or_else(|| window.primary_monitor());
    let (x_pt, y_pt, w_pt, h_pt) = if let Some(m) = monitor {
        let scale = m.scale_factor();
        let pos = m.position();
        let size = m.size();
        let mx = pos.x as f64 / scale;
        let my = pos.y as f64 / scale;
        let mw = size.width as f64 / scale;
        let mh = size.height as f64 / scale;
        let w = (ROOM.0 as f64).min(mw).max(1.0);
        let h = (ROOM.1 as f64).min(mh).max(1.0);
        let x = mx + mw - w - 8.0;
        let y = my + 32.0;
        (x, y, w, h)
    } else {
        (900.0, 32.0, ROOM.0 as f64, ROOM.1 as f64)
    };
    window.set_outer_position(LogicalPosition::new(x_pt, y_pt));
    window.set_inner_size(LogicalSize::new(w_pt, h_pt));
    photograph(x_pt, y_pt, w_pt, h_pt)
}

fn photograph(x: f64, y: f64, w: f64, h: f64) -> Vec<u8> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCreateImage(
            bounds: objc2_core_foundation::CGRect,
            opt: u32,
            wid: u32,
            img_opt: u32,
        ) -> *mut c_void;
        fn CGImageGetWidth(img: *const c_void) -> usize;
        fn CGImageGetHeight(img: *const c_void) -> usize;
        fn CGImageGetBytesPerRow(img: *const c_void) -> usize;
        fn CGImageGetDataProvider(img: *const c_void) -> *const c_void;
        fn CGDataProviderCopyData(p: *const c_void) -> *const c_void;
        fn CFDataGetBytePtr(d: *const c_void) -> *const u8;
        fn CFDataGetLength(d: *const c_void) -> isize;
        fn CFRelease(cf: *const c_void);
        fn CGImageRelease(img: *mut c_void);
    }
    let rect = objc2_core_foundation::CGRect::new(
        objc2_core_foundation::CGPoint::new(x, y),
        objc2_core_foundation::CGSize::new(w, h),
    );
    let img = unsafe { CGWindowListCreateImage(rect, 1, 0, 1) };
    if img.is_null() {
        return vec![];
    }
    unsafe {
        let iw = CGImageGetWidth(img) as i32;
        let ih = CGImageGetHeight(img) as i32;
        let bpr = CGImageGetBytesPerRow(img);
        let data = CGDataProviderCopyData(CGImageGetDataProvider(img));
        let ptr = CFDataGetBytePtr(data);
        let len = CFDataGetLength(data) as usize;
        let mut file = Vec::new();
        if !ptr.is_null() && iw > 0 && ih > 0 && bpr >= iw as usize * 4 && len >= bpr * ih as usize {
            let size = (iw * ih * 4) as usize;
            file.reserve(54 + size);
            file.extend(b"BM");
            for v in [54 + size as u32, 0, 54, 40, iw as u32, ih as u32, 1 | 32 << 16, 0, size as u32, 0, 0, 0, 0] {
                file.extend(v.to_le_bytes());
            }
            let src = std::slice::from_raw_parts(ptr, len);
            for row in (0..ih as usize).rev() {
                let r = &src[row * bpr..row * bpr + iw as usize * 4];
                for p in r.chunks_exact(4) {
                    file.extend([p[0], p[1], p[2], 255]);
                }
            }
        }
        CFRelease(data);
        CGImageRelease(img);
        file
    }
}

fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/" => ("text/html; charset=utf-8", include_bytes!("../ui/panel.html")),
        "/Onest.ttf" => ("font/ttf", include_bytes!("../assets/Onest.ttf")),
        "/window" => ("text/html; charset=utf-8", include_bytes!("../ui/panel.html")),
        "/icon.png" => ("image/png", include_bytes!("../ui/icon.png")),
        "/big-glass.png" => ("image/png", include_bytes!("../ui/big-glass.png")),
        "/big-metal.png" => ("image/png", include_bytes!("../ui/big-metal.png")),
        "/big-ink.png" => ("image/png", include_bytes!("../ui/big-ink.png")),
        "/big-clay.png" => ("image/png", include_bytes!("../ui/big-clay.png")),
        "/big-contrast.svg" => ("image/svg+xml", include_bytes!("../ui/big-contrast.svg")),
        _ => return None,
    })
}

fn dark() -> bool {
    match get(settings::LOOK) {
        1 => false,
        2 => true,
        _ => std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
            .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "Dark"),
    }
}

fn ground() -> (u8, u8, u8, u8) {
    if dark() { (0x00, 0x00, 0x00, 255) } else { (0xFF, 0xFF, 0xFF, 255) }
}

type Mail = EventLoopProxy<String>;
type Picture = Arc<Mutex<Vec<u8>>>;

fn page(window: &Window, big: bool, context: &mut WebContext, mail: Mail, picture: Picture) -> wry::Result<WebView> {
    let builder = WebViewBuilder::new_with_web_context(context)
        .with_custom_protocol("glide".into(), move |_, request| {
            let path = request.uri().path();
            let (kind, body) = match file(path) {
                Some((kind, bytes)) if kind.starts_with("text/html") && !dark() => {
                    let html = String::from_utf8_lossy(bytes).replacen("data-theme=\"dark\"", "data-theme=\"light\"", 1);
                    (kind, Cow::Owned(html.into_bytes()))
                }
                Some((kind, bytes)) => (kind, Cow::Borrowed(bytes)),
                None if path == "/behind" => ("image/bmp", Cow::Owned(picture.lock().unwrap().clone())),
                None => return Response::builder().status(404).body(Cow::Borrowed(&[][..])).unwrap_or_default(),
            };
            Response::builder().header("Content-Type", kind).header("Cache-Control", "no-store").body(body).unwrap_or_default()
        })
        .with_ipc_handler(move |request| _ = mail.send_event(request.into_body()))
        .with_navigation_handler(|url| url.starts_with("http://glide.") || url.starts_with("glide:"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_hotkeys_zoom(false);
    if big {
        builder.with_background_color(ground()).with_url("glide://localhost/window").build(window)
    } else {
        builder.with_transparent(true).with_url("glide://localhost/").build(window)
    }
}

fn big_window(target: &EventLoopWindowTarget<String>) -> Option<Window> {
    let size: LogicalSize<f64> = LogicalSize::new(980.0, 640.0);
    let window = WindowBuilder::new()
        .with_title("Glide Mac")
        .with_decorations(false)
        .with_background_color(ground())
        .with_inner_size(size)
        .with_min_inner_size(LogicalSize::new(480.0, 500.0))
        .with_visible(false)
        .build(target)
        .ok()?;
    if let Some(m) = window.current_monitor().or_else(|| window.primary_monitor()) {
        let scale = m.scale_factor();
        let pos = m.position();
        let msize = m.size();
        let mw = msize.width as f64 / scale;
        let mh = msize.height as f64 / scale;
        let w = size.width.min(mw - 24.0);
        let h = size.height.min(mh - 24.0);
        window.set_inner_size(LogicalSize::new(w, h));
        window.set_outer_position(LogicalPosition::new(
            pos.x as f64 / scale + (mw - w) / 2.0,
            pos.y as f64 / scale + (mh - h) / 2.0,
        ));
    }
    Some(window)
}

fn small_window(target: &EventLoopWindowTarget<String>) -> Option<Window> {
    WindowBuilder::new()
        .with_title("Glide Mac panel")
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_always_on_top(true)
        .with_visible(false)
        .with_has_shadow(false)
        .build(target)
        .ok()
}

fn handle(window: &Window, what: &str) {
    use ResizeDirection::*;
    let side = |s| match s {
        "n" => North,
        "s" => South,
        "e" => East,
        "w" => West,
        "ne" => NorthEast,
        "nw" => NorthWest,
        "se" => SouthEast,
        _ => SouthWest,
    };
    match what {
        "min" => window.set_minimized(true),
        "max" => window.set_maximized(!window.is_maximized()),
        "close" => window.set_visible(false),
        "drag" => _ = window.drag_window(),
        _ => {
            if let Some(s) = what.strip_prefix("size ")
                && !window.is_maximized()
            {
                _ = window.drag_resize_window(side(s));
            }
        }
    }
}

fn main() {
    let flag = std::env::args().nth(1);
    if flag.as_deref() == Some("--check") {
        _ = update::check();
        return;
    }
    let first = if flag.as_deref() == Some("--window") { "window" } else { "open" };
    if let Ok(mut s) = UnixStream::connect(panel_sock_path()) {
        _ = writeln!(s, "{first}");
        return;
    }
    settings::load();
    if !engine_running() {
        start_engine();
    }

    let events = EventLoopBuilder::<String>::with_user_event().build();
    let path = panel_sock_path();
    _ = path.parent().map(std::fs::create_dir_all);
    _ = std::fs::remove_file(&path);
    if let Ok(listener) = UnixListener::bind(&path) {
        let mail = events.create_proxy();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(stream).read_line(&mut line).is_ok() {
                    let cmd = line.trim().to_string();
                    if !cmd.is_empty() {
                        _ = mail.send_event(cmd);
                    }
                }
            }
        });
    }
    let mail = events.create_proxy();
    _ = mail.send_event(first.into());

    let behind = Picture::default();
    let data = std::env::var_os("HOME").map(|d| std::path::Path::new(&d).join("Library").join("Application Support").join("Glide").join("webview"));
    let mut context = WebContext::new(data);
    let (mut small, mut big) = (None::<(WebView, Window)>, None::<(WebView, Window)>);

    let (mut open, mut focused, mut ready, mut count) = (false, false, false, 0);
    let (mut changed, mut looked, mut told) = (Instant::now(), Instant::now(), String::new());
    events.run(move |event, target, flow| {
        let (mut close, mut fresh) = (false, false);
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } = event {
            close = big.is_some() && small.as_ref().is_some_and(|s| s.1.id() == window_id);
            if !close {
                *flow = ControlFlow::Exit;
                return;
            }
        }
        if let Event::UserEvent(command) = event {
            match command.as_str() {
                "window" => {
                    if big.is_none() {
                        big = big_window(target).and_then(|w| {
                            w.set_visible(true);
                            Some((page(&w, true, &mut context, mail.clone(), behind.clone()).ok()?, w))
                        });
                    }
                    if let Some((view, window)) = &big {
                        window.set_visible(true);
                        window.set_minimized(false);
                        window.set_focus();
                        _ = view.focus();
                    }
                    (close, fresh) = (true, true);
                }
                "win ready" => fresh = true,
                "ready" | "open" => {
                    ready |= command == "ready";
                    if small.is_none() {
                        small = small_window(target).and_then(|w| Some((page(&w, false, &mut context, mail.clone(), behind.clone()).ok()?, w)));
                    }
                    if let Some((view, window)) = &small
                        && ready
                        && !open
                        && (count == 0 || changed.elapsed() > Duration::from_millis(450))
                    {
                        count += 1;
                        *behind.lock().unwrap() = place(window);
                        _ = view.evaluate_script(&format!("update({})", state()));
                        window.set_visible(true);
                        window.set_focus();
                        _ = view.focus();
                        _ = view.evaluate_script(&format!("show({count})"));
                        (open, focused, changed) = (true, false, Instant::now());
                    }
                }
                "close" => close = true,
                "check" | "update" => {
                    let (updater, install) = (mail.clone(), command == "update");
                    std::thread::spawn(move || {
                        let news = if install {
                            update::install().is_none().then(|| "failed".to_string())
                        } else {
                            update::check().map(|n| n.version)
                        };
                        if let Some(news) = news {
                            _ = updater.send_event(format!("news {news}"));
                        }
                    });
                }
                "quit" => {
                    tell_cmd("quit");
                    *flow = ControlFlow::Exit;
                    return;
                }
                command => {
                    if let Some(news) = command.strip_prefix("news ") {
                        let news: String = news.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
                        for (view, _) in small.iter().chain(&big) {
                            _ = view.evaluate_script(&format!("news('{news}')"));
                        }
                    } else if let Some(what) = command.strip_prefix("win ") {
                        big.iter().for_each(|b| handle(&b.1, what));
                        changed = Instant::now();
                    } else {
                        obey(command);
                        fresh = true;
                    }
                }
            }
        }
        let big_shown = big.as_ref().is_some_and(|b| b.1.is_visible() && !b.1.is_minimized());
        if (open || big_shown) && (fresh || looked.elapsed() > Duration::from_millis(400)) {
            looked = Instant::now();
            let now = state();
            let but_the_clock =
                now.split(',').filter(|p| !p.starts_with("\"left\":")).chain([if now.contains("\"left\":0,") { "" } else { "on" }]);
            let but_the_clock: String = but_the_clock.collect();
            if fresh || but_the_clock != told {
                told = but_the_clock;
                for (view, _) in small.iter().chain(&big) {
                    _ = view.evaluate_script(&format!("update({now})"));
                }
            }
        }
        if let Some((view, window)) = &small {
            let front = window.is_focused();
            focused |= open && front;
            if open && (close || focused && !front) {
                (open, changed) = (false, Instant::now());
                _ = view.evaluate_script("shut()");
            } else if !open && window.is_visible() && changed.elapsed() > Duration::from_millis(230) {
                window.set_visible(false);
            }
        }
        let small_shown = small.as_ref().is_some_and(|s| s.1.is_visible());
        if big.as_ref().is_some_and(|b| b.1.is_visible()) {
            changed = changed.max(looked);
        } else if !small_shown && changed.elapsed() > STAY {
            *flow = ControlFlow::Exit;
            return;
        }
        let nap = if small_shown {
            60
        } else if big_shown {
            400
        } else {
            5000
        };
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(nap));
    });
}
