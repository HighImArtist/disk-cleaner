//! Linux: the trash of the freedesktop standard, the same one the file manager uses.
use super::{home, is_mount, weigh};
use crate::safety::Tool;
use crate::trash::Trashed;
use std::collections::{BTreeSet, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

pub const BIN: &str = "trash";
/// Where apps keep their things, in the home folder.
pub const APPS: &[&str] = &[".config", ".cache", ".var/app", "snap"];
pub const DOWNLOADS: &[(&str, Tool)] = &[
    (".npm/_cacache", Tool::Npm),
    (".cargo/registry/cache", Tool::Crates),
    (".cargo/registry/src", Tool::CrateCode),
    (".cache/uv", Tool::Uv),
    (".cache/pip", Tool::Pip),
    (".cache/yarn", Tool::Yarn),
    (".cache/go-build", Tool::Go),
];
pub const SETTINGS: &[&str] = &[".config", ".local", ".var", "snap"];
pub const CACHES: &[&str] = &[".cache"];

fn uid() -> u32 {
    fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX)
}

fn env_or(name: &str, or: &str) -> PathBuf {
    std::env::var_os(name).map_or_else(|| home().join(or), PathBuf::from)
}

pub fn cache_dir() -> PathBuf {
    env_or("XDG_CACHE_HOME", ".cache")
}

pub fn config_dir() -> PathBuf {
    env_or("XDG_CONFIG_HOME", ".config")
}

/// "/mnt/e" becomes "mnt-e".
pub fn cache_name(root: &Path) -> OsString {
    OsString::from_vec(root.as_os_str().as_bytes().iter().skip(1).map(|&b| if b == b'/' { b'-' } else { b }).collect())
}

/// Drives someone mounted to keep files on. Not the system's own, and no network or read-only ones.
pub fn drives() -> Vec<(String, PathBuf)> {
    mounted(&String::from_utf8_lossy(&fs::read("/proc/self/mountinfo").unwrap_or_default()))
}

pub fn mounted(info: &str) -> Vec<(String, PathBuf)> {
    let system = [
        "/boot", "/efi", "/usr", "/var", "/etc", "/opt", "/srv", "/root", "/nix", "/snap", "/tmp", "/home", "/sys", "/proc",
        "/dev", "/run",
    ];
    let mut seen = HashSet::new();
    let mut out: Vec<(String, PathBuf)> = vec![];
    for line in info.lines() {
        // 36 35 8:17 / /mnt/e rw,relatime shared:1 - ext4 /dev/sdb1 rw
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let (left, right): (Vec<_>, Vec<_>) = (left.split(' ').collect(), right.split(' ').collect());
        if left.len() < 6 || right.len() < 2 || !right[1].starts_with("/dev/") || !left[5].split(',').any(|o| o == "rw") {
            continue;
        }
        let at = PathBuf::from(unescape(left[4].as_bytes()));
        let own = system.iter().any(|s| at.starts_with(s)) && !at.starts_with("/run/media");
        if own || at == Path::new("/") || !seen.insert(left[2].to_owned()) {
            continue;
        }
        let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
        out.push((if name.len() == 1 { format!("{}:", name.to_uppercase()) } else { name }, at));
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// The list writes a space as \040.
fn unescape(b: &[u8]) -> OsString {
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let digits = if b[i] == b'\\' { b.get(i + 1..i + 4) } else { None };
        let code = digits.and_then(|d| u8::from_str_radix(std::str::from_utf8(d).ok()?, 8).ok());
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 4 } else { 1 };
    }
    OsString::from_vec(out)
}

/// Folders that stay, with everything above them. What is in them may go.
pub fn kept() -> Vec<PathBuf> {
    [".config", ".local", ".local/share", ".ssh", ".claude", "snap", ".var"].iter().map(|p| home().join(p)).collect()
}

pub fn system(_: &Path, in_home: bool, on_drive: bool) -> Option<&'static str> {
    (!in_home && !on_drive).then_some("it belongs to the system")
}

pub fn is_trash(name: &OsStr) -> bool {
    name.as_bytes().starts_with(b".Trash-") || name == "lost+found"
}

pub fn in_trash(path: &Path) -> bool {
    path.starts_with(home().join(".local/share/Trash")) || path.iter().any(is_trash)
}

/// True for a spinning disk. Unknown counts as an SSD.
pub fn spinning(root: &Path) -> bool {
    let Ok(m) = fs::metadata(root) else { return false };
    let (major, minor) = (rustix::fs::major(m.dev()), rustix::fs::minor(m.dev()));
    let base = format!("/sys/dev/block/{major}:{minor}");
    [format!("{base}/queue/rotational"), format!("{base}/../queue/rotational")]
        .iter()
        .find_map(|p| fs::read_to_string(p).ok())
        .is_some_and(|s| s.trim() == "1")
}

/// The folder an app keeps its profile in, for a cache at `rest` in the home folder.
pub fn profile(rest: &Path) -> PathBuf {
    let mut parts = rest.components();
    let (a, b) = (parts.next(), parts.next());
    let third = if rest.starts_with(".var/app") { parts.next() } else { None };
    // Brave and Chrome keep the profile in .config and part of the cache in .cache.
    let base = if rest.starts_with(".cache") { OsStr::new(".config") } else { a.map_or(OsStr::new(""), |c| c.as_os_str()) };
    let mut p = home().join(base);
    p.extend(b);
    p.extend(third);
    p
}

/// Every file and folder that running programs have open, loaded or were started with, and the program's name.
pub fn open_files() -> Vec<(PathBuf, String)> {
    let mut out = vec![];
    let me = std::process::id().to_string();
    for p in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let id = p.file_name();
        if !id.as_bytes().iter().all(u8::is_ascii_digit) {
            continue;
        }
        let base = p.path();
        // The kernel's own threads have no command line and open nothing.
        let args = fs::read(base.join("cmdline")).unwrap_or_default();
        if args.is_empty() {
            continue;
        }
        let name = fs::read_to_string(base.join("comm")).unwrap_or_default().trim().to_owned();
        let fds = fs::read_dir(base.join("fd")).into_iter().flatten().flatten().map(|f| f.path());
        for link in [base.join("cwd"), base.join("exe")].into_iter().chain(fds) {
            if let Ok(t) = fs::read_link(link)
                && t.is_absolute()
            {
                out.push((t, name.clone()));
            }
        }
        if id.as_bytes() == me.as_bytes() {
            continue;
        }
        // Libraries stay loaded after their file is closed.
        let maps = fs::read(base.join("maps")).unwrap_or_default();
        out.extend(loaded(&maps).map(|m| (m, name.clone())));
        // "/a/b" and "--profile=/a/b"
        for arg in args.split(|&b| b == 0) {
            let arg =
                arg.iter().position(|&b| b == b'=').map_or(arg, |i| if arg.starts_with(b"-") { &arg[i + 1..] } else { arg });
            if arg.starts_with(b"/") {
                out.push((OsStr::from_bytes(arg).into(), name.clone()));
            }
        }
        // A Flatpak or Snap sees its own folder under another name, so one that runs counts as using it.
        let group = fs::read_to_string(base.join("cgroup")).unwrap_or_default();
        out.extend(boxed(&group).map(|b| (b, name.clone())));
    }
    out
}

/// The files in a program's list of loaded ones, without those of the system.
fn loaded(maps: &[u8]) -> impl Iterator<Item = PathBuf> {
    let mut last: &[u8] = b"";
    maps.split(|&b| b == b'\n').filter_map(move |l| {
        let at = l.iter().position(|&b| b == b'/')?;
        let path = &l[at..];
        let system = [&b"/usr/"[..], b"/lib", b"/snap/", b"/dev/", b"/memfd:", b"/SYSV"].iter().any(|s| path.starts_with(s));
        if system || path == last {
            return None;
        }
        last = path;
        Some(OsStr::from_bytes(path).into())
    })
}

/// "app-flatpak-org.mozilla.firefox-1234.scope" and "snap.steam.steam-1234.scope"
pub fn boxed(group: &str) -> Option<PathBuf> {
    let unit = group.lines().flat_map(|l| l.split('/')).find(|u| u.starts_with("app-flatpak-") || u.starts_with("snap."))?;
    if let Some(r) = unit.strip_prefix("app-flatpak-") {
        return Some(home().join(".var/app").join(r.rsplit_once('-')?.0));
    }
    Some(home().join("snap").join(unit.split('.').nth(1)?))
}

/// Which of those programs are busy in here. `open` is sorted, so everything in one folder is together.
/// This app itself always has something open, so an empty list means that looking failed.
pub fn users(path: &Path, open: &[(PathBuf, String)], _sure: bool) -> Vec<String> {
    if open.is_empty() {
        return vec!["a program that could not be checked".into()];
    }
    let from = open.partition_point(|o| o.0.as_path() < path);
    let found: BTreeSet<&String> = open[from..].iter().take_while(|o| o.0.starts_with(path)).map(|o| &o.1).collect();
    found.into_iter().cloned().collect()
}

/// Every place where something is mounted.
pub fn mount_points() -> Option<Vec<PathBuf>> {
    let info = fs::read("/proc/self/mountinfo").ok().filter(|i| !i.is_empty())?;
    Some(points(&info))
}

pub fn points(info: &[u8]) -> Vec<PathBuf> {
    info.split(|&b| b == b'\n').filter_map(|l| l.split(|&b| b == b' ').nth(4)).map(|m| unescape(m).into()).collect()
}

/// For work nobody waits for: it gets the time and the disk when no one else wants them.
pub fn gentle() {
    // SAFETY: plain system calls about the calling thread. 0 is that thread, 3 << 13 the disk's idle class.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
    }
}

/// A scan needs room for a moment; this hands it back to the system.
pub fn give_back_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: only returns unused memory.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// The trash for things in `root`, and the top of the drive when that is not the home folder's trash.
fn trash_of(root: &Path) -> (PathBuf, Option<PathBuf>) {
    let dev = |p: &Path| fs::metadata(p).ok().map(|m| m.dev());
    if dev(root) == dev(&home()) {
        return (env_or("XDG_DATA_HOME", ".local/share").join("Trash"), None);
    }
    let top = root.ancestors().find(|p| is_mount(p)).unwrap_or(root);
    (top.join(format!(".Trash-{}", uid())), Some(top.into()))
}

pub fn trash_dir(root: &Path) -> PathBuf {
    trash_of(root).0
}

pub fn percent(path: &Path) -> String {
    let mut s = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s += &format!("%{b:02X}");
        }
    }
    s
}

fn local_time() -> String {
    // SAFETY: both point to values of our own; all zeroes is a valid `tm`.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&libc::time(std::ptr::null_mut()), &mut t);
        t
    };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec)
}

pub fn to_trash(root: &Path, path: &Path) -> Result<Trashed, String> {
    let name = path.file_name().unwrap_or_default();
    let label = name.to_string_lossy();
    let fail = |e: io::Error| format!("{label} could not be moved: {e}");
    let meta = fs::symlink_metadata(path).map_err(fail)?;
    let (base, top) = trash_of(root);
    for d in [&base, &base.join("files"), &base.join("info")] {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(d).map_err(fail)?;
        let m = fs::symlink_metadata(d).map_err(fail)?;
        if !m.is_dir() || m.uid() != uid() {
            return Err(format!("{label} could not be moved: the trash folder is not yours"));
        }
        if m.dev() != meta.dev() {
            return Err(format!("{label} is on another drive than its trash"));
        }
    }
    let shown = top.and_then(|t| path.strip_prefix(t).ok()).unwrap_or(path);
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", percent(shown), local_time());
    for n in 0..10_000 {
        let mut free: OsString = name.into();
        if n > 0 {
            free.push(format!(".{n}"));
        }
        let mut info_name = free.clone();
        info_name.push(".trashinfo");
        let (file, info) = (base.join("files").join(&free), base.join("info").join(info_name));
        // Making the note first claims the name, so two programs can't pick the same one.
        let mut out = match fs::File::create_new(&info) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(fail(e)),
        };
        if fs::symlink_metadata(&file).is_ok() {
            let _ = fs::remove_file(&info);
            continue;
        }
        let moved = out.write_all(text.as_bytes()).and_then(|()| fs::rename(path, &file));
        if let Err(e) = moved {
            let _ = fs::remove_file(&info);
            return Err(fail(e));
        }
        return Ok(Trashed { from: path.into(), file, info: Some(info) });
    }
    Err(format!("{label} could not be moved: too many with the same name"))
}

/// Bytes and number of things in this drive's trash.
pub fn contents(root: &Path) -> (u64, usize) {
    let files = trash_dir(root).join("files");
    let items: Vec<_> = fs::read_dir(files).into_iter().flatten().flatten().map(|e| e.path()).collect();
    (items.iter().map(|p| weigh(p)).sum(), items.len())
}

/// For good. `expected` is the number of things the user agreed to; more than that means it changed meanwhile.
pub fn empty(root: &Path, expected: usize) -> Result<(), String> {
    let base = trash_dir(root);
    let real = fs::symlink_metadata(&base).is_ok_and(|m| m.is_dir() && m.uid() == uid());
    let files = base.join("files");
    if !real || !fs::symlink_metadata(&files).is_ok_and(|m| m.is_dir()) {
        return Err("The trash folder is missing or not yours, so it was left alone".into());
    }
    if mount_points().is_none_or(|m| m.iter().any(|m| m.starts_with(&base))) {
        return Err("A drive is connected inside the trash. Disconnect it first".into());
    }
    super::empty_folder(&files, expected, |name| {
        let mut info: OsString = name.into();
        info.push(".trashinfo");
        let _ = fs::remove_file(base.join("info").join(info));
    })
}

/// Whether KDE's animations are switched off.
pub fn still() -> bool {
    let kde = fs::read_to_string(home().join(".config/kdeglobals")).unwrap_or_default();
    kde.lines().any(|l| l.trim() == "AnimationDurationFactor=0")
}

/// Asks the file manager to open the folder with this item selected.
pub fn reveal(path: &Path) {
    let uri = format!("file://{}", percent(path));
    std::thread::spawn(move || {
        let bus = zbus::blocking::Connection::session()?;
        let name = "org.freedesktop.FileManager1";
        bus.call_method(Some(name), "/org/freedesktop/FileManager1", Some(name), "ShowItems", &(vec![uri], ""))
    });
}
