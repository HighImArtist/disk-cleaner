//! Everything that differs per system. `linux.rs`, `windows.rs` and `macos.rs` offer the same functions.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

use std::path::{Path, PathBuf};

/// Whether `path` is `base` or sits in it. Windows and macOS see "Users" and "users" as the same folder.
pub fn under(path: &Path, base: &Path) -> bool {
    if cfg!(target_os = "linux") {
        return path.starts_with(base);
    }
    let mut p = path.components();
    base.components().all(|b| {
        p.next().is_some_and(|a| a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase())
    })
}

/// The first folders after the place where apps keep their things: "Google/Chrome", "discord".
#[cfg(not(target_os = "linux"))]
fn app_folder(rest: &Path) -> PathBuf {
    let shared = ["Google", "Microsoft", "BraveSoftware", "Packages"].iter().any(|v| rest.starts_with(v));
    rest.components().take(if shared { 2 } else { 1 }).collect()
}

/// Where the app looks for `keep.txt` and leaves what it scanned.
pub fn own_dir(base: PathBuf) -> PathBuf {
    base.join("disk-cleaner")
}
