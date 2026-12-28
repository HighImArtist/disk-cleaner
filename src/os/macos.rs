//! macOS: the Trash of Finder.
use super::{app_folder, empty_folder, home, is_mount, under, weigh};
use crate::safety::Tool;
use crate::trash::Trashed;
use objc2_foundation::{NSArray, NSFileManager, NSURL};
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub const BIN: &str = "Trash";
/// Where apps keep their things, in the home folder.
pub const APPS: &[&str] = &["Library/Caches", "Library/Application Support", "Library/Containers"];
pub const DOWNLOADS: &[(&str, Tool)] = &[
    (".npm/_cacache", Tool::Npm),
    (".cargo/registry/cache", Tool::Crates),
    (".cargo/registry/src", Tool::CrateCode),
    (".cache/uv", Tool::Uv),
    ("Library/Caches/pip", Tool::Pip),
    ("Library/Caches/Yarn", Tool::Yarn),
    ("Library/Caches/go-build", Tool::Go),
];
pub const SETTINGS: &[&str] = &[
    "Library/Application Support",
    "Library/Containers",
    "Library/Group Containers",
    "Library/Preferences",
    ".config",
    ".local",
];
pub const CACHES: &[&str] = &["Library/Caches", ".cache"];

pub fn cache_dir() -> PathBuf {
    home().join("Library/Caches")
}

pub fn config_dir() -> PathBuf {
    home().join("Library/Application Support")
}

pub fn cache_name(root: &Path) -> OsString {
    root.to_string_lossy().trim_start_matches('/').replace('/', "-").into()
}

/// Other drives. The system's own is a link in /Volumes, so it is left out; its files are in the home folder.
pub fn drives() -> Vec<(String, PathBuf)> {
    let mut out: Vec<_> = fs::read_dir("/Volumes")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().as_bytes().starts_with(b".") && !e.file_name().as_bytes().starts_with(b"com.apple."))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(_, p)| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) && is_mount(p))
        .filter(|(_, p)| rustix::fs::statvfs(p).is_ok_and(|s| !s.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY)))
        .collect();
    out.sort();
    out
}

/// Folders that stay, with everything above them. What is in them may go.
pub fn kept() -> Vec<PathBuf> {
    let list = [
        "Library/Application Support",
        "Library/Caches",
        "Library/Containers",
        "Library/Group Containers",
        "Library/Preferences",
        "Library/Keychains",
        "Library/Mobile Documents",
        "Library/CloudStorage",
        "Library/LaunchAgents",
        "Library/Mail",
        "Library/Messages",
        "Applications",
        "Desktop",
        "Documents",
        "Downloads",
        "Movies",
        "Music",
        "Pictures",
        "Public",
        ".config",
        ".local",
        ".ssh",
        ".claude",
    ];
    list.iter().map(|p| home().join(p)).collect()
}

pub fn system(path: &Path, in_home: bool, on_drive: bool) -> Option<&'static str> {
    if path.iter().any(|c| c == "Backups.backupdb") {
        return Some("it is a Time Machine backup");
    }
    let ours = in_home && !under(path, &home().join("Library/Keychains")) || on_drive;
    (!ours).then_some("it belongs to the system")
}

pub fn is_trash(name: &OsStr) -> bool {
    [".Trash", ".Trashes", ".Spotlight-V100", ".fseventsd", ".DocumentRevisions-V100", ".TemporaryItems"]
        .iter()
        .any(|n| name == *n)
}

pub fn in_trash(path: &Path) -> bool {
    path.iter().any(is_trash)
}

/// Macs have had SSDs for years, and an external disk only gets a bit slower from it.
pub fn spinning(_: &Path) -> bool {
    false
}

/// The folder an app keeps its profile in, for a cache at `rest` in the home folder.
pub fn profile(rest: &Path) -> PathBuf {
    if let Ok(r) = rest.strip_prefix("Library/Containers") {
        return home().join("Library/Containers").join(app_folder(r));
    }
    let r = rest.strip_prefix("Library/Caches").or(rest.strip_prefix("Library/Application Support")).unwrap_or(rest);
    home().join("Library/Application Support").join(app_folder(r))
}

const PATHS: usize = 1024;

/// `vnode_fdinfowithpath` of macOS: 24 bytes about the open file, then what and where it is.
#[repr(C)]
struct FileInfo {
    about: [u64; 3],
    file: libc::vnode_info_path,
}

/// Every file and folder that your running programs have open, with the program's name. Asks macOS itself.
pub fn open_files() -> Vec<(PathBuf, String)> {
    let mut out = vec![];
    let text = |b: &[u8]| PathBuf::from(OsStr::from_bytes(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]));
    // SAFETY: every call gets a buffer of our own with its real size, and only the part macOS says it filled is read.
    unsafe {
        let mut pids = vec![0i32; 1024 + libc::proc_listallpids(std::ptr::null_mut(), 0).max(0) as usize];
        let n = libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * 4) as i32).max(0) as usize;
        pids.truncate(n);
        for pid in pids {
            let mut exe = [0u8; 4 * PATHS];
            if libc::proc_pidpath(pid, exe.as_mut_ptr().cast(), exe.len() as u32) <= 0 {
                continue;
            }
            let exe = text(&exe);
            let name = exe.file_name().unwrap_or_default().to_string_lossy().into_owned();
            out.push((exe, name.clone()));
            let mut cwd: libc::proc_vnodepathinfo = std::mem::zeroed();
            let size = size_of_val(&cwd) as i32;
            if libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, (&raw mut cwd).cast(), size) == size {
                out.push((text(path_of(&cwd.pvi_cdir)), name.clone()));
            }
            let room = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0).max(0) as usize;
            let one = size_of::<libc::proc_fdinfo>();
            let mut fds: Vec<libc::proc_fdinfo> = Vec::with_capacity(room / one + 32);
            let got = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), (fds.capacity() * one) as i32);
            fds.set_len(got.max(0) as usize / one);
            const FILE: u32 = 1;
            const WITH_PATH: i32 = 2;
            for fd in fds.iter().filter(|f| f.proc_fdtype == FILE) {
                let mut info: FileInfo = std::mem::zeroed();
                let size = size_of::<FileInfo>() as i32;
                if libc::proc_pidfdinfo(pid, fd.proc_fd, WITH_PATH, (&raw mut info).cast(), size) == size {
                    out.push((text(path_of(&info.file)), name.clone()));
                }
            }
        }
    }
    out.retain(|o| o.0.is_absolute());
    out
}

fn path_of(v: &libc::vnode_info_path) -> &[u8] {
    // SAFETY: the path is a plain array of 1024 bytes, however the library divides it.
    unsafe { std::slice::from_raw_parts((&raw const v.vip_path).cast::<u8>(), size_of_val(&v.vip_path)) }
}

/// Which of those programs are busy in here. This app itself always has something open, so an empty list
/// means that looking failed; then nothing counts as free.
pub fn users(path: &Path, open: &[(PathBuf, String)], _sure: bool) -> Vec<String> {
    if open.is_empty() {
        return vec!["a program that could not be checked".into()];
    }
    let found: BTreeSet<&String> = open.iter().filter(|o| under(&o.0, path)).map(|o| &o.1).collect();
    found.into_iter().cloned().collect()
}

/// Every place where something is mounted.
pub fn mount_points() -> Option<Vec<PathBuf>> {
    // SAFETY: the first call only counts, the second fills at most the room there is.
    let list = unsafe {
        let n = libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT).max(0) as usize + 8;
        let mut list: Vec<libc::statfs> = Vec::with_capacity(n);
        let got = libc::getfsstat(list.as_mut_ptr(), (n * size_of::<libc::statfs>()) as i32, libc::MNT_NOWAIT);
        if got <= 0 {
            return None;
        }
        list.set_len(got as usize);
        list
    };
    let text = |m: &libc::statfs| m.f_mntonname.iter().map(|&c| c as u8).take_while(|&c| c != 0).collect::<Vec<u8>>();
    Some(list.iter().map(|m| OsStr::from_bytes(&text(m)).into()).collect())
}

unsafe extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, priority: i32) -> i32;
}

/// For work nobody waits for: it gets the time nobody else wants. 0x11 is macOS' own class for that, "utility".
pub fn gentle() {
    // SAFETY: only changes the calling thread.
    unsafe { pthread_set_qos_class_self_np(0x11, 0) };
}

pub fn give_back_memory() {}

pub fn to_trash(_root: &Path, path: &Path) -> Result<Trashed, String> {
    let label = path.file_name().unwrap_or_default().to_string_lossy();
    let file = objc2::rc::autoreleasepool(|_| {
        let url = NSURL::from_file_path(path).ok_or("its name can't be read")?;
        let mut now = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut now))
            .map_err(|e| e.localizedDescription().to_string())?;
        Ok::<_, String>(now.and_then(|u| u.to_file_path()))
    });
    match file {
        Ok(file) => Ok(Trashed { from: path.into(), file: file.unwrap_or_default(), info: None }),
        Err(e) => Err(format!("{label} could not be moved: {e}")),
    }
}

fn trash_dir(root: &Path) -> PathBuf {
    let me = fs::metadata(home()).map(|m| m.uid()).unwrap_or(u32::MAX);
    match drives().into_iter().find(|d| under(root, &d.1)) {
        Some(d) => d.1.join(".Trashes").join(me.to_string()),
        None => home().join(".Trash"),
    }
}

/// Bytes and number of things in this drive's Trash. macOS only shows it to apps with Full Disk Access;
/// without that it counts as empty here, and Finder is the place to empty it.
pub fn contents(root: &Path) -> (u64, usize) {
    let list = fs::read_dir(trash_dir(root)).into_iter().flatten().flatten().filter(|e| e.file_name() != ".DS_Store");
    let items: Vec<_> = list.map(|e| e.path()).collect();
    (items.iter().map(|p| weigh(p)).sum(), items.len())
}

/// For good. `expected` is the number of things the user agreed to; more than that means it changed meanwhile.
pub fn empty(root: &Path, expected: usize) -> Result<(), String> {
    let files = trash_dir(root);
    if !fs::symlink_metadata(&files).is_ok_and(|m| m.is_dir()) || fs::read_dir(&files).is_err() {
        return Err("macOS does not let this app into the Trash. Empty it in Finder".into());
    }
    if mount_points().is_none_or(|m| m.iter().any(|m| under(m, &files))) {
        return Err("A drive is connected inside the Trash. Disconnect it first".into());
    }
    empty_folder(&files, expected, |_| {})
}

/// Whether "Reduce motion" is on.
pub fn still() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Opens Finder with this item selected.
pub fn reveal(path: &Path) {
    if let Some(url) = NSURL::from_file_path(path) {
        objc2_app_kit::NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    }
}
