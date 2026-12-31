//! Updates: checks GitHub releases for a newer version of Glide Mac.

use std::process::Command;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/KEX001/glidemac/releases";

pub struct News {
    pub version: String,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Option<Vec<u32>> = version.split('.').map(|p| p.parse().ok()).collect();
    parts?.try_into().ok()
}

fn read(text: &str) -> Option<News> {
    let version = text.lines().next()?;
    let [a, b, c] = numbers(version.trim())?;
    ([a, b, c] > numbers(VERSION)?).then_some(News {
        version: format!("{a}.{b}.{c}"),
    })
}

fn fetch(url: &str, seconds: &str) -> Option<Vec<u8>> {
    let safe = [
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-filesize",
        "100000000",
        "--max-time",
        seconds,
        url,
    ];
    let out = Command::new("/usr/bin/curl").args(safe).output().ok()?;
    out.status.success().then_some(out.stdout)
}

pub fn check() -> Option<News> {
    read(&String::from_utf8(fetch(&format!("{RELEASES}/latest/download/latest.txt"), "20")?).ok()?)
}

pub fn install() -> Option<()> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_versions_are_accepted() {
        assert_eq!(read("9.8.7\nsig").unwrap().version, "9.8.7");
        for bad in [VERSION, "", "9.8", "<!doctype html>\n<html>", "9.8.7.6"] {
            assert!(read(bad).is_none(), "{bad}");
        }
        assert!(numbers("1.10.0") > numbers("1.9.9"));
    }
}
