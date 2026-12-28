//! Moving to the trash, putting back, and what may never go. The trash itself differs per system: see `os`.
use crate::os::{self, under};
pub use crate::os::{contents, empty, home, space};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

pub struct Trashed {
    pub from: PathBuf,
    /// Where it is now. Empty when the system didn't say.
    pub file: PathBuf,
    /// The system's own note about it, to be removed when it goes back.
    pub info: Option<PathBuf>,
}

/// What has to stay, looked up once. After that a question costs no look at the disk, so the window can ask on every frame.
pub struct Guard {
    home: PathBuf,
    kept: Vec<PathBuf>,
    keep: Vec<Keep>,
    drives: Vec<Drive>,
    /// None when the system would not say; then nothing may go.
    mounts: Option<Vec<PathBuf>>,
}

struct Drive {
    root: PathBuf,
    linux: bool,
    mac: bool,
    windows: bool,
}

impl Guard {
    pub fn now() -> Self {
        let drives = os::drives().into_iter().map(|(_, root)| {
            let has = |p: &str| root.join(p).exists();
            Drive {
                linux: has("etc/os-release") || has("usr/lib/os-release"),
                mac: has("System/Library"),
                windows: has("Windows/System32"),
                root,
            }
        });
        Guard { home: home(), kept: os::kept(), keep: keep_list(), drives: drives.collect(), mounts: os::mount_points() }
    }

    /// Why this may not be thrown away.
    pub fn protected(&self, path: &Path) -> Option<&'static str> {
        if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
            return Some("its place is not clear");
        }
        let Some(mounts) = &self.mounts else { return Some("it could not be checked") };
        let needed = |k: &PathBuf| under(k, path);
        if needed(&self.home)
            || path.parent().is_none()
            || self.kept.iter().any(needed)
            || self.keep.iter().any(|k| needed(&k.path))
        {
            return Some("your other files depend on it");
        }
        // Moving a folder would take a drive that is connected inside it along.
        if mounts.iter().any(needed) {
            return Some("another drive is connected there");
        }
        if os::in_trash(path) {
            return Some("it is the trash itself");
        }
        let in_home = under(path, &self.home);
        let drive = self.drives.iter().find(|d| under(path, &d.root));
        if let Some(why) = os::system(path, in_home, drive.is_some()) {
            return Some(why);
        }
        // The home folder can be anywhere on the system's drive; what is in it is yours.
        (!in_home && drive.is_some_and(|d| d.installed(path))).then_some("it belongs to an installed system")
    }

    /// Your own words about this place, from keep.txt.
    pub fn warning(&self, path: &Path) -> Option<&String> {
        self.keep.iter().filter(|k| under(path, &k.path)).find_map(|k| k.warning.as_ref())
    }
}

/// What running programs have open, looked up once and shared by a batch of questions.
pub struct Busy {
    pub guard: Guard,
    open: Vec<(PathBuf, String)>,
    seen: HashMap<(PathBuf, bool), Vec<String>>,
    at: Instant,
}

impl Busy {
    pub fn now() -> Self {
        let mut open = os::open_files();
        open.sort();
        open.dedup();
        Busy { guard: Guard::now(), open, seen: HashMap::new(), at: Instant::now() }
    }

    /// For the tests: the tools a cache waits for do not count. Cargo runs the tests, and whatever else is
    /// open on this PC must not change their answer.
    #[cfg(test)]
    pub fn without_tools() -> Self {
        const TOOLS: [&str; 11] =
            ["cargo", "rustc", "rust-analyzer", "clippy-driver", "npm", "pip", "yarn", "go", "pytest", "mypy", "ruff"];
        let mut b = Self::now();
        b.open.retain(|o| !TOOLS.iter().any(|n| o.1.starts_with(n)));
        b
    }

    /// Looks again when the answers are getting old.
    pub fn refresh(&mut self) {
        if self.at.elapsed() > Duration::from_millis(500) {
            *self = Self::now();
        }
    }

    /// Programs that have something open in here. `sure` also answers when it can't be found out for all files.
    pub fn users(&mut self, path: &Path, sure: bool) -> Vec<String> {
        let open = &self.open;
        self.seen.entry((path.into(), sure)).or_insert_with(|| os::users(path, open, sure)).clone()
    }

    /// The first of these programs that is running.
    pub fn runs(&self, names: &[&'static str]) -> Option<&'static str> {
        names
            .iter()
            .copied()
            .find(|n| self.open.iter().any(|o| o.1 == *n || o.1.strip_prefix(n).is_some_and(|r| r.starts_with([' ', '.']))))
    }
}

/// A line in keep.txt: a folder that has to stay, and what to say about the things in it.
pub struct Keep {
    pub path: PathBuf,
    pub warning: Option<String>,
}

pub fn keep_file() -> PathBuf {
    os::own_dir(os::config_dir()).join("keep.txt")
}

/// Your own list. `/data/photos` keeps that folder and those above it; with `= text` behind it, everything
/// in it gets that text as a warning.
pub fn keep_list() -> Vec<Keep> {
    let text = fs::read_to_string(keep_file()).unwrap_or_default();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| match l.split_once(" = ") {
            Some((p, w)) => Keep { path: p.trim().into(), warning: Some(w.trim().into()) },
            None => Keep { path: l.into(), warning: None },
        })
        .collect()
}

impl Drive {
    /// Whether this belongs to a system that is installed on the drive, also when another one is running now.
    fn installed(&self, path: &Path) -> bool {
        let Ok(rest) = path.strip_prefix(&self.root) else { return true };
        let parts: Vec<String> = rest.iter().map(|c| c.to_string_lossy().to_lowercase()).collect();
        let Some(first) = parts.first().map(String::as_str) else { return false };
        let windows = [
            "windows",
            "windows.old",
            "program files",
            "program files (x86)",
            "programdata",
            "recovery",
            "boot",
            "efi",
            "perflogs",
            "msocache",
            "config.msi",
            "documents and settings",
            "windowsapps",
            "wpsystem",
            "xboxgames",
            "$recycle.bin",
            "system volume information",
            "$winreagent",
            "$windows.~bt",
            "$windows.~ws",
            "$sysreset",
            "bootmgr",
            "bootnxt",
            "pagefile.sys",
            "swapfile.sys",
            "hiberfil.sys",
            "dumpstack.log",
            "dumpstack.log.tmp",
        ];
        let linux = [
            "bin", "boot", "dev", "etc", "lib", "lib32", "lib64", "nix", "opt", "proc", "root", "run", "sbin", "snap", "srv",
            "sys", "usr", "var",
        ];
        let mac = ["system", "library", "applications", "private", "usr", "bin", "sbin", "cores", "opt"];
        windows.contains(&first)
            || self.linux && linux.contains(&first)
            || self.mac && mac.contains(&first)
            || parts.len() <= 2 && ["users", "home"].contains(&first) && (self.linux || self.mac || self.windows)
    }
}

/// Whether a folder above it was replaced by a link since the scan, so this would now be another file.
fn moved(root: &Path, path: &Path) -> bool {
    let (Some(parent), Ok(real)) = (path.parent(), root.canonicalize()) else { return true };
    let Ok(rest) = parent.strip_prefix(root) else { return true };
    parent.canonicalize().ok() != Some(if rest.as_os_str().is_empty() { real } else { real.join(rest) })
}

/// `root` is the drive (or home folder) it is on. The error is written for the person at the screen.
pub fn put(root: &Path, path: &Path, busy: &mut Busy) -> Result<Trashed, String> {
    let label = path.file_name().unwrap_or_default().to_string_lossy();
    if let Some(why) = busy.guard.protected(path) {
        return Err(format!("{label} stays: {why}"));
    }
    let meta = fs::symlink_metadata(path).map_err(|_| format!("{label} was already gone"))?;
    if moved(root, path) {
        return Err(format!("{label} stays: a folder above it changed since the scan. Scan again"));
    }
    let mut progs = busy.users(path, false);
    if let Some(kind) = crate::safety::candidate(&busy.guard, path, meta.is_dir()) {
        progs.extend(busy.users(&crate::safety::scope(path, kind), false));
    }
    progs.sort();
    progs.dedup();
    if !progs.is_empty() {
        return Err(format!("{label} is in use by {}", progs.join(", ")));
    }
    os::to_trash(root, path)
}

pub fn restore(t: &Trashed) -> Result<(), String> {
    let label = t.from.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bin = os::BIN;
    if fs::symlink_metadata(&t.from).is_ok() {
        return Err(format!("{label} is still in the {bin}: something new has its old place"));
    }
    if t.file.as_os_str().is_empty() {
        return Err(format!("{label} is still in the {bin}: put it back from there"));
    }
    fs::rename(&t.file, &t.from).map_err(|e| format!("{label} is still in the {bin}: {e}"))?;
    if let Some(info) = &t.info {
        let _ = fs::remove_file(info);
    }
    Ok(())
}
