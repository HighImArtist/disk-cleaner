//! Windows: the Recycle Bin.
use super::{app_folder, under};
use crate::safety::Tool;
use crate::scan::Found;
use crate::trash::Trashed;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::rc::Rc;
use std::sync::Mutex;
use windows::Win32::Foundation::{CloseHandle, E_ABORT, ERROR_NO_MORE_FILES, ERROR_SHARING_VIOLATION, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{
    GetCurrentThread, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, HRESULT, HSTRING, PCWSTR, PWSTR, Ref, implement};

pub const BIN: &str = "Recycle Bin";
/// Where apps keep their things, in the home folder.
pub const APPS: &[&str] = &["AppData/Local", "AppData/Roaming"];
pub const DOWNLOADS: &[(&str, Tool)] = &[
    ("AppData/Local/npm-cache/_cacache", Tool::Npm),
    (".cargo/registry/cache", Tool::Crates),
    (".cargo/registry/src", Tool::CrateCode),
    ("AppData/Local/uv/cache", Tool::Uv),
    ("AppData/Local/pip/cache", Tool::Pip),
    ("AppData/Local/Yarn/Cache", Tool::Yarn),
    ("AppData/Local/go-build", Tool::Go),
];
pub const SETTINGS: &[&str] = &["AppData", ".config"];
pub const CACHES: &[&str] = &[".cache"];

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

pub fn home() -> PathBuf {
    env("USERPROFILE").unwrap_or_else(|| "C:\\nonexistent".into())
}

pub fn cache_dir() -> PathBuf {
    env("LOCALAPPDATA").unwrap_or_else(|| home().join("AppData/Local"))
}

pub fn config_dir() -> PathBuf {
    env("APPDATA").unwrap_or_else(|| home().join("AppData/Roaming"))
}

/// "C:\Users\me" becomes "C--Users-me".
pub fn cache_name(root: &Path) -> OsString {
    root.to_string_lossy().replace(['\\', '/', ':'], "-").into()
}

pub fn name_bytes(name: &OsStr) -> Vec<u8> {
    name.encode_wide().flat_map(u16::to_le_bytes).collect()
}

pub fn name_from(bytes: &[u8]) -> OsString {
    OsString::from_wide(&bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect::<Vec<_>>())
}

/// A message window, for when there is no window of our own to say it in.
pub fn notice(title: &str, text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_SETFOREGROUND, MessageBoxW};
    let text16 = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (body, head) = (text16(text), text16(title));
    let flags = MB_ICONERROR | MB_SETFOREGROUND;
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe { MessageBoxW(None, PCWSTR(body.as_ptr()), PCWSTR(head.as_ptr()), flags) };
}

/// A window app has no text output of its own; this borrows the terminal it was started from.
pub fn console() {
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// "C:\" for anything on C. None for network folders and other special places.
fn drive_of(path: &Path) -> Option<PathBuf> {
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) => Some(format!("{}:\\", d as char).into()),
            _ => None,
        },
        _ => None,
    }
}

/// Fixed drives. USB sticks have no Recycle Bin, so what goes there is gone at once.
pub fn drives() -> Vec<(String, PathBuf)> {
    let there = unsafe { GetLogicalDrives() };
    const FIXED: u32 = 3;
    (0..26u8)
        .filter(|i| there & (1 << i) != 0)
        .map(|i| format!("{}:", (b'A' + i) as char))
        .filter(|n| unsafe { GetDriveTypeW(&HSTRING::from(format!("{n}\\"))) } == FIXED)
        .map(|n| (n.clone(), format!("{n}\\").into()))
        .collect()
}

/// Folders that stay, with everything above them. What is in them may go.
pub fn kept() -> Vec<PathBuf> {
    let list = [
        "AppData/Local",
        "AppData/LocalLow",
        "AppData/Roaming",
        "AppData/Local/Microsoft",
        "AppData/Roaming/Microsoft",
        "AppData/Local/Packages",
        "AppData/Local/Programs",
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Videos",
        "Music",
        "OneDrive",
        "Saved Games",
        "Favorites",
        "Links",
        "Contacts",
        "Searches",
        ".config",
        ".ssh",
        ".claude",
    ];
    let mut out: Vec<_> = list.iter().map(|p| home().join(p)).collect();
    out.extend(["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(|n| env(n)));
    out
}

pub fn system(path: &Path, in_home: bool, _: bool) -> Option<&'static str> {
    if drive_of(path).is_none() {
        return Some("it is not on a drive of this PC");
    }
    // Windows drops a dot or space at the end of a name, and would then take another file than the one meant.
    let odd = |c: Component| matches!(c, Component::Normal(n) if n.encode_wide().last().is_some_and(|l| l == b'.' as u16 || l == b' ' as u16));
    if path.components().any(odd) {
        return Some("Windows can't handle its name");
    }
    let own = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"];
    if own.iter().filter_map(|n| env(n)).any(|s| under(path, &s) || under(&s, path)) {
        return Some("it belongs to Windows or an installed program. Remove programs in Windows settings");
    }
    let others = home().parent().is_some_and(|u| u.parent().is_some() && under(path, u)) && !in_home;
    others.then_some("it belongs to another account")
}

pub fn is_trash(name: &OsStr) -> bool {
    ["$RECYCLE.BIN", "System Volume Information"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

pub fn in_trash(path: &Path) -> bool {
    path.iter().any(is_trash)
}

pub fn is_mount(path: &Path) -> bool {
    path.parent().is_none()
}

pub fn spinning(_: &Path) -> bool {
    false
}

/// Folders on other drives are links here and never followed, so the drive needs no number.
pub fn place(path: &Path) -> Option<(u64, u64)> {
    path.is_dir().then_some((0, 0))
}

/// The folder an app keeps its profile in, for a cache at `rest` in the home folder.
pub fn profile(rest: &Path) -> PathBuf {
    // Browsers: everything up to "User Data".
    let mut p = PathBuf::new();
    for c in rest.components() {
        p.push(c);
        if c.as_os_str() == "User Data" {
            return home().join(p);
        }
    }
    let base: PathBuf = rest.components().take(2).collect();
    home().join(&base).join(app_folder(rest.strip_prefix(&base).unwrap_or(rest)))
}

/// Free and total bytes of the drive.
pub fn space(root: &Path) -> (u64, u64) {
    let (mut free, mut total) = (0, 0);
    let r = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(root.as_os_str()), Some(&mut free), Some(&mut total), None) };
    if r.is_ok() { (free, total) } else { (0, 1) }
}

/// From Windows' clock (1601, in steps of 100 ns) to seconds since 1970.
fn unix_time(t: i64) -> i64 {
    (t - 116_444_736_000_000_000).div_euclid(10_000_000)
}

/// False when the folder could not be read.
pub fn read_folder(f: &mut Found, _drive: u64, links: &Mutex<HashSet<(u64, u64, i64)>>) -> bool {
    let open = fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY.0 | SYNCHRONIZE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(&f.path);
    let Ok(dir) = open else { return false };
    let mut buf = vec![0u64; 8192];
    let bytes = buf.len() * 8;
    let mut files = vec![];
    let mut first = true;
    loop {
        // Gives names, sizes on disk and file numbers of a whole batch at once.
        let r = unsafe {
            GetFileInformationByHandleEx(
                HANDLE(dir.as_raw_handle()),
                FileIdBothDirectoryInfo,
                buf.as_mut_ptr().cast(),
                bytes as u32,
            )
        };
        if let Err(e) = r {
            if e.code() == HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
                break;
            }
            return if first { read_plain(f) } else { false };
        }
        first = false;
        let mut at = 0usize;
        loop {
            // SAFETY: Windows filled the buffer with entries of this kind, each at the offset the one before it gives.
            let (e, name) = unsafe {
                let e = buf.as_ptr().byte_add(at).cast::<FILE_ID_BOTH_DIR_INFO>();
                let name = std::slice::from_raw_parts((&raw const (*e).FileName).cast::<u16>(), (*e).FileNameLength as usize / 2);
                (&*e, OsString::from_wide(name))
            };
            if name != "." && name != ".." {
                f.git |= name == ".git";
                let has = |a: FILE_FLAGS_AND_ATTRIBUTES| e.FileAttributes & a.0 != 0;
                // Links to other places carry this bit in their tag. Folders in OneDrive have a tag without it.
                let link = has(FILE_ATTRIBUTE_REPARSE_POINT) && e.EaSize & 0x2000_0000 != 0;
                if has(FILE_ATTRIBUTE_DIRECTORY) && !link {
                    f.dirs.push((name, e.FileId as u64));
                } else {
                    files.push((name, e.AllocationSize as u64, unix_time(e.LastWriteTime), e.FileId as u64, !link));
                }
            }
            if e.NextEntryOffset == 0 {
                break;
            }
            at += e.NextEntryOffset as usize;
        }
    }
    // One file under two names takes its space once. The number alone is not unique on every kind of drive.
    let mut seen = links.lock().unwrap();
    files.retain(|x| x.1 == 0 || x.3 == 0 || x.3 == u64::MAX || seen.insert((x.3, x.1, x.2)));
    drop(seen);
    for (name, size, mtime, _, plain) in files {
        f.file(name, size, mtime, plain);
    }
    true
}

/// For drives that can't list in batches.
fn read_plain(f: &mut Found) -> bool {
    let Ok(list) = fs::read_dir(&f.path) else { return false };
    for e in list.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let name = e.file_name();
        f.git |= name == ".git";
        if m.is_dir() {
            f.dirs.push((name, 0));
        } else {
            let mtime = crate::safety::changed(&m);
            f.file(name, m.len(), mtime, m.is_file());
        }
    }
    true
}

/// Every running program's own file, with its name. `users` finds the other files.
pub fn open_files() -> Vec<(PathBuf, String)> {
    let mut out = vec![];
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut p);
        while more.is_ok() {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p.th32ProcessID) {
                let mut buf = vec![0u16; 32768];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                    let path = PathBuf::from(OsString::from_wide(&buf[..len as usize]));
                    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    out.push((path, name));
                }
                let _ = CloseHandle(h);
            }
            more = Process32NextW(list, &mut p);
        }
        let _ = CloseHandle(list);
    }
    out
}

/// Which programs are busy in here. Windows itself also refuses to move a folder with something open in it.
pub fn users(path: &Path, open: &[(PathBuf, String)], sure: bool) -> Vec<String> {
    let found: BTreeSet<&String> = open.iter().filter(|o| under(&o.0, path)).map(|o| &o.1).collect();
    if found.is_empty() && locked(path, sure) {
        return vec!["another program".into()];
    }
    found.into_iter().cloned().collect()
}

/// Whether a file in here is open somewhere. Those nearest the top come first: that is where a running app has
/// its lock file and databases. Unless it has to be `sure`, a few thousand are enough.
fn locked(path: &Path, sure: bool) -> bool {
    let busy = |p: &Path| {
        let r = fs::OpenOptions::new().read(true).share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(p);
        r.is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32))
    };
    if !path.is_dir() {
        return busy(path);
    }
    let (mut todo, mut left) = (VecDeque::from([path.to_path_buf()]), if sure { usize::MAX } else { 5000 });
    while let Some(d) = todo.pop_front() {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                todo.push_back(e.path());
            } else if kind.is_file() {
                if left == 0 {
                    return false;
                }
                left -= 1;
                if busy(&e.path()) {
                    return true;
                }
            }
        }
    }
    false
}

/// A drive connected in a folder is a link on Windows, and a link moves without what is behind it.
pub fn mount_points() -> Option<Vec<PathBuf>> {
    Some(vec![])
}

/// For work nobody waits for: it gets the time nobody else wants.
pub fn gentle() {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

pub fn give_back_memory() {}

/// Watches the one delete: stops it when the thing would not go to the Recycle Bin, and remembers its place there.
#[implement(IFileOperationProgressSink)]
struct Watch {
    place: Rc<RefCell<Option<PathBuf>>>,
    refused: Rc<RefCell<bool>>,
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Watch_Impl {
    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> windows::core::Result<()> {
        // Too big for the bin, or a drive without one: Windows would delete it for good.
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            *self.refused.borrow_mut() = true;
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, new: Ref<IShellItem>) -> windows::core::Result<()> {
        if let Some(item) = new.as_ref() {
            *self.place.borrow_mut() = unsafe {
                item.GetDisplayName(SIGDN_FILESYSPATH).ok().map(|s| {
                    let p = OsString::from_wide(s.as_wide());
                    CoTaskMemFree(Some(s.0.cast()));
                    p.into()
                })
            };
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

pub fn to_trash(_root: &Path, path: &Path) -> Result<Trashed, String> {
    let label = path.file_name().unwrap_or_default().to_string_lossy();
    // The shell only takes backslashes.
    let path = &*path.components().collect::<PathBuf>();
    let (place, refused) = (Rc::new(RefCell::new(None)), Rc::new(RefCell::new(false)));
    let done = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let r = recycle(path, Watch { place: place.clone(), refused: refused.clone() });
        if com.is_ok() {
            CoUninitialize();
        }
        r
    };
    if *refused.borrow() {
        return Err(format!("{label} stays: it does not fit in the Recycle Bin, so Windows would delete it for good"));
    }
    if fs::symlink_metadata(path).is_ok() {
        let why = done.err().map_or("Windows stopped it. Something in it may be open".into(), |e| e.message());
        return Err(format!("{label} could not be moved: {why}"));
    }
    let file = place.take().unwrap_or_default();
    // The bin keeps a thing as $R1A2B3C.ext, and where it came from as $I1A2B3C.ext.
    let info = file
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|n| n.strip_prefix("$R"))
        .map(|n| file.with_file_name(format!("$I{n}")));
    Ok(Trashed { from: path.into(), file, info })
}

unsafe fn recycle(path: &Path, watch: Watch) -> windows::core::Result<()> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(
            FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOFX_EARLYFAILURE | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
        )?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        let watch: IFileOperationProgressSink = watch.into();
        op.DeleteItem(&item, &watch)?;
        op.PerformOperations()
    }
}

/// Bytes and number of things in this drive's Recycle Bin.
pub fn contents(root: &Path) -> (u64, usize) {
    let Some(drive) = drive_of(root) else { return (0, 0) };
    let mut q = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    match unsafe { SHQueryRecycleBinW(&HSTRING::from(drive.as_os_str()), &mut q) } {
        Ok(()) => (q.i64Size.max(0) as u64, q.i64NumItems.max(0) as usize),
        Err(_) => (0, 0),
    }
}

/// For good. `expected` is the number of things the user agreed to; more than that means it changed meanwhile.
pub fn empty(root: &Path, expected: usize) -> Result<(), String> {
    let Some(drive) = drive_of(root) else { return Err("This drive has no Recycle Bin".into()) };
    if contents(root).1 > expected {
        return Err("Something new went into the Recycle Bin meanwhile. Check it and try again".into());
    }
    let quiet = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    unsafe { SHEmptyRecycleBinW(None, &HSTRING::from(drive.as_os_str()), quiet) }
        .map_err(|e| format!("The Recycle Bin could not be emptied: {}", e.message()))
}

/// Whether animations are switched off in Windows' settings.
pub fn still() -> bool {
    let mut on = BOOL(1);
    let r = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    r.is_ok() && !on.as_bool()
}

/// Opens Explorer with this item selected. A name can't hold a quote on Windows, so this can't break out of them.
pub fn reveal(path: &Path) {
    let mut arg = OsString::from("/select,\"");
    arg.push(path);
    arg.push("\"");
    let _ = std::process::Command::new("explorer.exe").raw_arg(arg).spawn();
}
