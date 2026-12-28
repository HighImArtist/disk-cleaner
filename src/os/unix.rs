//! What Linux and macOS share.
use crate::scan::Found;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, fstat, open};
use std::collections::HashSet;
use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/nonexistent".into())
}

pub fn name_bytes(name: &OsStr) -> Vec<u8> {
    name.as_bytes().to_vec()
}

pub fn name_from(bytes: &[u8]) -> OsString {
    OsString::from_vec(bytes.to_vec())
}

/// Text output goes to the terminal by itself here.
pub fn console() {}

/// Which drive a folder is on, and where it lies on it.
pub fn place(path: &Path) -> Option<(u64, u64)> {
    fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

pub fn is_mount(path: &Path) -> bool {
    match (fs::symlink_metadata(path), path.parent().map(fs::symlink_metadata)) {
        (Ok(a), Some(Ok(b))) => a.dev() != b.dev(),
        (_, None) => true,
        _ => false,
    }
}

/// Free and total bytes of the drive.
pub fn space(root: &Path) -> (u64, u64) {
    rustix::fs::statvfs(root).map(|s| (s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize)).unwrap_or((0, 1))
}

/// Kind, bytes on disk, time of change, and its number if it has more than one name.
#[cfg(target_os = "linux")]
fn look(fd: &rustix::fd::OwnedFd, name: &CString) -> Option<(FileType, u64, i64, Option<u64>)> {
    use rustix::fs::{StatxFlags, statx};
    let want = StatxFlags::BLOCKS | StatxFlags::MTIME | StatxFlags::NLINK | StatxFlags::TYPE | StatxFlags::INO;
    let s = statx(fd, name, AtFlags::SYMLINK_NOFOLLOW | AtFlags::STATX_DONT_SYNC, want).ok()?;
    let twin = (s.stx_nlink > 1).then_some(s.stx_ino);
    Some((FileType::from_raw_mode(s.stx_mode as u32), s.stx_blocks * 512, s.stx_mtime.tv_sec, twin))
}

#[cfg(target_os = "macos")]
fn look(fd: &rustix::fd::OwnedFd, name: &CString) -> Option<(FileType, u64, i64, Option<u64>)> {
    let s = rustix::fs::statat(fd, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
    let twin = (s.st_nlink > 1).then_some(s.st_ino);
    Some((FileType::from_raw_mode(s.st_mode), s.st_blocks as u64 * 512, s.st_mtime, twin))
}

/// False when the folder could not be read.
pub fn read_folder(f: &mut Found, drive: u64, links: &Mutex<HashSet<(u64, u64, i64)>>) -> bool {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let Ok(fd) = open(&f.path, flags, Mode::empty()) else { return false };
    match fstat(&fd) {
        #[allow(clippy::unnecessary_cast)]
        Ok(s) if s.st_dev as u64 == drive => f.own = s.st_blocks as u64 * 512,
        _ => return true, // another drive is mounted here
    }
    let Ok(mut dir) = Dir::read_from(&fd) else { return true };
    let mut files: Vec<(u64, CString)> = Vec::new();
    while let Some(Ok(e)) = dir.read() {
        let name = e.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        f.git |= name.to_bytes() == b".git";
        match e.file_type() {
            FileType::Directory => f.dirs.push((OsString::from_vec(name.to_bytes().to_vec()), e.ino())),
            _ => files.push((e.ino(), name.to_owned())),
        }
    }
    files.sort_unstable_by_key(|x| x.0);
    for (ino, name) in files {
        let Some((kind, size, mtime, twin)) = look(&fd, &name) else { continue };
        let name = OsString::from_vec(name.into_bytes());
        if kind == FileType::Directory {
            f.dirs.push((name, ino)); // the drive doesn't tell kinds in its lists
            continue;
        }
        // One file under two names takes its space once.
        if twin.is_some_and(|i| !links.lock().unwrap().insert((i, 0, 0))) {
            continue;
        }
        f.file(name, size, mtime, kind == FileType::RegularFile);
    }
    true
}

pub fn weigh(path: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(path) else { return 0 };
    let mut size = m.blocks() * 512;
    if m.is_dir() {
        size += fs::read_dir(path).into_iter().flatten().flatten().map(|e| weigh(&e.path())).sum::<u64>();
    }
    size
}

/// Empties the folder that holds the thrown away things. `after` runs for each one that is gone.
pub fn empty_folder(files: &Path, expected: usize, after: impl Fn(&OsStr)) -> Result<(), String> {
    let names: Vec<OsString> =
        fs::read_dir(files).into_iter().flatten().flatten().map(|e| e.file_name()).filter(|n| n != ".DS_Store").collect();
    if names.len() > expected {
        return Err("Something new went into the trash meanwhile. Check it and try again".into());
    }
    let mut failed = 0;
    for name in &names {
        let p = files.join(name);
        let gone = match fs::symlink_metadata(&p) {
            Ok(m) if m.is_dir() => fs::remove_dir_all(&p),
            Ok(_) => fs::remove_file(&p),
            Err(e) => Err(e),
        };
        if gone.is_ok() { after(name) } else { failed += 1 }
    }
    if failed > 0 { Err(format!("{failed} of {} could not be deleted", names.len())) } else { Ok(()) }
}
