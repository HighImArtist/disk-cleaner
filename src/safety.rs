//! What may be called safe, and what to say about the rest.
//!
//! Safe means: a program made it, makes it again by itself, and nothing of yours is in it. That has to be
//! proven for each folder, every time:
//!  1. it has the right name in the right place, or the right neighbour (`candidate`, `project`);
//!  2. everything in it is of a kind that program writes there (`Rules`). One unknown file and it stays;
//!  3. what it is made from is still there (the code, the project, the public package index);
//!  4. no running program uses it.
//!
//! When in doubt it is not safe.
use crate::os;
use crate::trash::{self, Busy, Guard};
use crate::tree::{NONE, Node, Tree};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DAY: i64 = 86400;
/// An Unreal project someone worked on this recently is left alone.
const REST: i64 = 7 * DAY;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Npm,
    Pip,
    Yarn,
    Go,
    Crates,
    CrateCode,
    Uv,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Safe {
    Python,
    Browser,
    Download(Tool),
    Checks,
    Unreal,
}

impl Safe {
    pub fn note(self) -> &'static str {
        match self {
            Safe::Python => "Python makes it again",
            Safe::Browser => "App makes it again",
            Safe::Download(Tool::Go) => "Go makes it again",
            Safe::Download(_) => "Downloads again",
            Safe::Checks => "Next check makes it",
            Safe::Unreal => "Unreal makes it again",
        }
    }
    pub fn long(self) -> &'static str {
        match self {
            Safe::Python => "Python writes this again the next time the program starts.",
            Safe::Browser => {
                "The app fills this again by itself. Pages and pictures load a little slower the first time. Logins and settings are not in here."
            }
            Safe::Download(Tool::Go) => "Go makes this again. The next build of each program takes longer.",
            Safe::Download(_) => {
                "Copies of downloaded packages. They are downloaded again when a program needs them, so that takes internet."
            }
            Safe::Checks => "Left over from code checks. The next check makes it again.",
            Safe::Unreal => {
                "Unreal makes this again when you open the project. That first start takes longer. Your maps, assets and code are not in here."
            }
        }
    }
}

const BROWSER: [&str; 7] =
    ["Cache_Data", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache", "GrShaderCache", "ShaderCache"];

/// Goes by name and place only; `proven` looks at the disk.
pub fn candidate(guard: &Guard, path: &Path, is_dir: bool) -> Option<Safe> {
    named(path).filter(|_| is_dir && guard.protected(path).is_none())
}

fn named(path: &Path) -> Option<Safe> {
    let name = path.file_name()?.to_str()?;
    match name {
        "__pycache__" => return Some(Safe::Python),
        ".pytest_cache" | ".mypy_cache" | ".ruff_cache" => return Some(Safe::Checks),
        "Intermediate" | "DerivedDataCache" => return Some(Safe::Unreal),
        "ShaderDebugInfo" if path.parent()?.file_name()? == "Saved" => return Some(Safe::Unreal),
        _ => {}
    }
    let rest = path.strip_prefix(trash::home()).ok()?;
    if BROWSER.contains(&name) && os::APPS.iter().any(|p| rest.starts_with(p)) {
        return Some(Safe::Browser);
    }
    os::DOWNLOADS.iter().find(|d| rest == Path::new(d.0)).map(|d| Safe::Download(d.1))
}

/// The folder whose programs have to be closed. An app keeps its profile open, not always its cache.
pub fn scope(path: &Path, kind: Safe) -> PathBuf {
    match kind {
        Safe::Browser => {
            let Ok(rest) = path.strip_prefix(trash::home()) else { return path.into() };
            let p = os::profile(rest);
            if p.is_dir() { p } else { path.into() }
        }
        Safe::Unreal => project(path).unwrap_or_else(|| path.into()),
        _ => path.into(),
    }
}

/// The Unreal project this belongs to: the folder with the .uproject file, right above it.
fn project(path: &Path) -> Option<PathBuf> {
    let mut dir = path.parent()?;
    if path.file_name()? == "ShaderDebugInfo" {
        dir = dir.parent()?;
    }
    let has = std::fs::read_dir(dir).ok()?.flatten().any(|e| {
        let p = e.path();
        p.extension().is_some_and(|x| x == "uproject") && p.is_file()
    });
    has.then(|| dir.into())
}

/// When a file was last changed, in seconds since 1970.
pub fn changed(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// The files Chromium writes in its caches.
fn chromium(name: &str, is_dir: bool, parent: &str) -> bool {
    if is_dir {
        let gpu = name.len() == 32 && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        return gpu || ["index-dir", "js", "wasm", "webui_js", "electron-preload"].contains(&name);
    }
    let db = |s: &str, base: &str| s.strip_prefix(base).is_some_and(|r| ["", "-journal", "-wal", "-shm"].contains(&r));
    let numbered = |s: &str| {
        s.strip_prefix("sqldb").is_some_and(|r| {
            let n = r.bytes().take_while(u8::is_ascii_digit).count();
            n > 0 && db(&r[n..], "")
        })
    };
    ["index", "the-real-index", "temp-index", "cache.journal"].contains(&name)
        || name.strip_prefix("data_").is_some_and(digits)
        || name.strip_prefix("f_").is_some_and(|r| hex(r, 6))
        || name.rsplit_once('_').is_some_and(|(a, b)| hex(a, 16) && ["0", "1", "s"].contains(&b))
        || name.strip_prefix("todelete_").is_some_and(|r| r.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_'))
        || db(name, "cache.db")
        || numbered(name)
        || parent == "electron-preload" && name.ends_with(".cache")
}

/// Kinds of files people make themselves. Unreal writes too many kinds of its own to list those.
const OWN: [&str; 29] = [
    "uasset", "umap", "uproject", "blend", "psd", "kra", "xcf", "ai", "fbx", "max", "ma", "mb", "ztl", "spp", "sbs", "doc",
    "docx", "odt", "xls", "xlsx", "ods", "ppt", "pptx", "pdf", "kdbx", "mp4", "mov", "wav", "flac",
];

/// Whether this is something the program itself puts here. `rel` counts from the cache folder.
fn expected(kind: Safe, rel: &Path, is_dir: bool) -> bool {
    let parts: Option<Vec<&str>> = rel.iter().map(|c| c.to_str()).collect();
    let Some(parts) = parts else { return false };
    let (top, name) = (parts[0], parts[parts.len() - 1]);
    let parent = if parts.len() > 1 { parts[parts.len() - 2] } else { "" };
    let first = parts.len() == 1;
    // Finder leaves these everywhere.
    if name == ".DS_Store" && !is_dir {
        return true;
    }
    match kind {
        Safe::Browser => chromium(name, is_dir, parent),
        // module.cpython-312.opt-1.pyc; `has_source` looks for the code.
        Safe::Python => first && !is_dir && name.contains(".cpython-") && name.contains(".pyc"),
        Safe::Checks if first && !is_dir => ["CACHEDIR.TAG", ".gitignore", "README.md", "missing_stubs"].contains(&name),
        Safe::Checks => top == "v" || top.starts_with(|c: char| c.is_ascii_digit()),
        Safe::Unreal => {
            is_dir || !rel.extension().and_then(|e| e.to_str()).is_some_and(|e| OWN.contains(&e.to_lowercase().as_str()))
        }
        Safe::Download(Tool::Npm) => ["content-v2", "index-v5", "tmp"].contains(&top),
        Safe::Download(Tool::Pip) => {
            ["http", "http-v2", "wheels", "selfcheck"].contains(&top)
                || first && !is_dir && ["CACHEDIR.TAG", ".gitignore"].contains(&name)
        }
        Safe::Download(Tool::Yarn) => top == ".tmp" || top.strip_prefix('v').is_some_and(digits),
        // `fuzz` holds inputs that were found by trying for hours, so that is not in the list.
        Safe::Download(Tool::Go) => {
            hex(top, 2) || first && !is_dir && ["README", "trim.txt", "testexpire.txt", "log.txt", "CACHEDIR.TAG"].contains(&name)
        }
        Safe::Download(Tool::Crates | Tool::CrateCode)
            if top.starts_with("index.crates.io-") || top.starts_with("github.com-1ecc6299db9ec823") =>
        {
            kind == Safe::Download(Tool::CrateCode) || first && is_dir || parts.len() == 2 && !is_dir && name.ends_with(".crate")
        }
        Safe::Download(_) => false,
    }
}

/// Goes through everything in it as it is now. Gives the newest change, or the reason why it has to stay.
fn look_inside(path: &Path, kind: Safe) -> Result<i64, String> {
    let unread = |_| "part of it could not be read".to_owned();
    let mut newest = 0;
    let mut stack = vec![path.to_path_buf()];
    // The code of a crate, when it was unpacked, and when something in it last changed.
    let mut crates: HashMap<PathBuf, (i64, i64)> = HashMap::new();
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(unread)? {
            let e = e.map_err(unread)?;
            let (name, full) = (e.file_name(), e.path());
            if [".git", ".hg", ".svn", ".jj"].iter().any(|v| name == *v) {
                return Err("there is a code project in it".into());
            }
            let kind_of = e.file_type().map_err(unread)?;
            let rel = full.strip_prefix(path).unwrap_or(&full);
            if !expected(kind, rel, kind_of.is_dir()) || !kind_of.is_dir() && !kind_of.is_file() && kind != Safe::Unreal {
                return Err(format!("there is something in it that doesn't belong there: {}", rel.display()));
            }
            if kind_of.is_dir() {
                stack.push(full);
                continue;
            }
            let time = changed(&e.metadata().map_err(unread)?);
            newest = newest.max(time);
            if kind == Safe::Download(Tool::CrateCode) {
                let x = crates.entry(rel.iter().take(2).collect()).or_default();
                if name == ".cargo-ok" { x.0 = x.0.max(time) } else { x.1 = x.1.max(time) }
            }
            if kind == Safe::Download(Tool::Pip) && name == "origin.json" {
                let text = std::fs::read_to_string(&full).map_err(unread)?;
                if !text.contains("\"url\": \"https://files.pythonhosted.org/") {
                    return Err("a package in it was made from a private place".into());
                }
            }
            if kind == Safe::Download(Tool::Pip)
                && full.extension().is_some_and(|x| x == "whl")
                && !d.join("origin.json").is_file()
            {
                return Err("it is not clear where a package in it was made from".into());
            }
        }
    }
    if let Some(c) = crates.iter().find(|c| c.1.1 > c.1.0 + 2) {
        return Err(format!("the code of {} was changed by hand", c.0.file_name().unwrap_or_default().to_string_lossy()));
    }
    Ok(newest)
}

/// Whether every compiled file still has its .py next to the folder.
fn has_source(path: &Path) -> bool {
    let (Some(code), Ok(list)) = (path.parent(), std::fs::read_dir(path)) else { return false };
    list.flatten().filter(|e| e.file_name() != ".DS_Store").all(|e| {
        let name = e.file_name();
        // module.cpython-312.opt-1.pyc
        let module = name.to_str().filter(|n| n.contains(".pyc")).and_then(|n| n.split(".cpython-").next());
        module.is_some_and(|m| code.join(format!("{m}.py")).is_file())
    })
}

/// Looks at the disk as it is now. Err says why not (yet).
pub fn proven(path: &Path, now: i64, busy: &mut Busy) -> Result<Safe, String> {
    let kind = candidate(&busy.guard, path, true).ok_or("it is not a known cache")?;
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        return Err("it is gone or replaced since the scan".into());
    }
    if kind == Safe::Unreal && project(path).is_none() {
        return Err("no Unreal project belongs to it".into());
    }
    if kind == Safe::Download(Tool::Uv) {
        return Err(
            "Python environments can use files from it directly. The command `uv cache prune` cleans it without that risk".into(),
        );
    }
    // The tag every one of these tools puts in its cache, so a folder that only has the name doesn't count.
    let tag =
        || std::fs::read(path.join("CACHEDIR.TAG")).is_ok_and(|b| b.starts_with(b"Signature: 8a477f597d28d172789f06886806bc55"));
    if kind == Safe::Checks && !tag() {
        return Err("the mark of the program that makes it is missing".into());
    }
    let newest = look_inside(path, kind)?;
    if kind == Safe::Python && !has_source(path) {
        return Err("the code it was made from is gone, so Python can't make it again".into());
    }
    if kind == Safe::Unreal && now - newest < REST {
        return Err("this was worked on in the last 7 days".into());
    }
    let tools: &[&str] = match kind {
        Safe::Download(Tool::Npm) => &["npm", "npx"],
        Safe::Download(Tool::Pip) => &["pip", "pip3"],
        Safe::Download(Tool::Yarn) => &["yarn"],
        Safe::Download(Tool::Go) => &["go"],
        Safe::Download(Tool::Crates | Tool::CrateCode) => &["cargo", "rustc", "rust-analyzer"],
        Safe::Checks => &["pytest", "mypy", "ruff"],
        _ => &[],
    };
    if let Some(t) = busy.runs(tools) {
        return Err(format!("close {t} first"));
    }
    let mut progs = busy.users(path, true);
    progs.extend(busy.users(&scope(path, kind), true));
    progs.sort();
    progs.dedup();
    if !progs.is_empty() {
        let more = if progs.len() > 3 { " and more" } else { "" };
        return Err(format!("close {}{more} first", progs[..progs.len().min(3)].join(", ")));
    }
    Ok(kind)
}

#[derive(Default, Clone)]
pub struct Verdicts {
    pub safe: HashMap<u32, Safe>,
    /// Would be safe, were it not for this.
    pub not_yet: HashMap<u32, String>,
    /// How much safe stuff is inside each folder above it.
    pub inside: HashMap<u32, u64>,
}

/// Everything in the tree that could be a cache, biggest first. Doesn't touch the disk, because the window waits for the tree.
pub fn candidates(t: &Tree, guard: &Guard) -> Vec<(u32, PathBuf, i64)> {
    let mut out = vec![];
    // Only folders whose name can match get a path, which keeps this quick on a full drive.
    let names =
        ["__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", "Intermediate", "DerivedDataCache", "ShaderDebugInfo"];
    let downloads: Vec<u32> = os::DOWNLOADS.iter().filter_map(|d| t.at(&trash::home().join(d.0))).collect();
    t.visit(0, &mut |id, n| {
        if !n.is_dir || n.size < 1_000_000 {
            return false; // nothing in here can be big enough either
        }
        let name = t.name(id).to_str().unwrap_or("");
        if names.contains(&name) || BROWSER.contains(&name) || downloads.contains(&id) {
            let path = t.path(id);
            if candidate(guard, &path, true).is_some() {
                out.push((id, path, n.newest));
                return false;
            }
        }
        true
    });
    out.sort_by_key(|x| std::cmp::Reverse(t.get(x.0).size));
    out.truncate(400);
    out
}

/// Proves them one by one. `so_far` gets a look now and then, so a slow disk doesn't keep the window empty.
pub fn judge(list: Vec<(u32, PathBuf, i64)>, now: i64, mut so_far: impl FnMut(&Verdicts)) -> Verdicts {
    let mut v = Verdicts::default();
    let mut busy = Busy::now();
    let mut told = Instant::now();
    for (id, path, newest) in list {
        // The scan already knows this one is in use; no need to read the whole folder again.
        let unreal = named(&path) == Some(Safe::Unreal);
        if unreal && now - newest < REST {
            v.not_yet.insert(id, "this was worked on in the last 7 days".into());
            continue;
        }
        match proven(&path, now, &mut busy) {
            Ok(kind) => {
                v.safe.insert(id, kind);
            }
            Err(why) => {
                v.not_yet.insert(id, why);
            }
        }
        if told.elapsed() > Duration::from_millis(250) {
            so_far(&v);
            told = Instant::now();
        }
    }
    v
}

impl Verdicts {
    pub fn is_empty(&self) -> bool {
        self.safe.is_empty() && self.not_yet.is_empty()
    }

    /// The same answers for another scan of the same drive.
    pub fn moved_to(&self, from: &Tree, to: &Tree) -> Verdicts {
        let mut v = Verdicts::default();
        v.safe.extend(self.safe.iter().filter_map(|(&i, &s)| Some((to.at(&from.path(i))?, s))));
        v.not_yet.extend(self.not_yet.iter().filter_map(|(&i, w)| Some((to.at(&from.path(i))?, w.clone()))));
        v.count_inside(to);
        v
    }

    /// Kept for the next start: what was safe is shown at once, while it is checked again. A folder that is thrown
    /// away is always proven again first, so an old answer can't do harm.
    pub fn save(&self, t: &Tree, file: &Path) -> io::Result<()> {
        let mut b = vec![];
        for &id in self.safe.keys().filter(|&&i| !t.is_gone(i)) {
            let name = os::name_bytes(t.path(id).as_os_str());
            b.extend_from_slice(&(name.len() as u32).to_le_bytes());
            b.extend_from_slice(&name);
        }
        std::fs::write(file, b)
    }

    pub fn load(t: &Tree, guard: &Guard, file: &Path) -> Verdicts {
        let mut v = Verdicts::default();
        let data = std::fs::read(file).unwrap_or_default();
        let mut rest = &data[..];
        while let Some((len, more)) = rest.split_first_chunk::<4>() {
            let Some((name, more)) = more.split_at_checked(u32::from_le_bytes(*len) as usize) else { break };
            rest = more;
            let path = PathBuf::from(os::name_from(name));
            if let (Some(kind), Some(id)) = (candidate(guard, &path, true), t.at(&path)) {
                v.safe.insert(id, kind);
            }
        }
        v.count_inside(t);
        v
    }

    pub fn count_inside(&mut self, t: &Tree) {
        self.inside.clear();
        for &id in self.safe.keys() {
            if t.is_gone(id) {
                continue;
            }
            let mut at = t.get(id).parent;
            while at != NONE {
                *self.inside.entry(at).or_default() += t.get(id).size;
                at = t.get(at).parent;
            }
        }
    }

    /// Safe itself, or part of something safe.
    pub fn safe(&self, t: &Tree, mut id: u32) -> Option<Safe> {
        while id != NONE {
            if let Some(&s) = self.safe.get(&id) {
                return Some(s);
            }
            id = t.get(id).parent;
        }
        None
    }
}

/// What could go wrong. The first line is the most serious.
pub fn risks(guard: &Guard, path: &Path, n: &Node, not_yet: Option<&String>, now: i64) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    if let Some(why) = guard.protected(path) {
        return vec![format!("This can't be thrown away here: {why}.")];
    }
    if let Some(why) = not_yet {
        out.push(format!("This is a cache, but not safe right now: {why}."));
    }
    if n.git > 0 {
        out.push(if n.git == 1 {
            "There is a code project in here. Work that is not on GitHub would be lost.".into()
        } else {
            format!("There are {} code projects in here. Work that is not on GitHub would be lost.", n.git)
        });
    }
    let home = trash::home();
    let rest = path.strip_prefix(&home).unwrap_or(path);
    let low = path.to_string_lossy().to_lowercase().replace('\\', "/");
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let part = |s: &str| low.split('/').any(|p| p == s);
    let ends = |list: &[&str]| !n.is_dir && list.iter().any(|e| name.ends_with(e));

    let main = if low.contains("epic/unrealengine") && low.contains("/zen") || low.contains("deriveddatacache") {
        Some("Unreal's cache. It comes back, but Unreal then prepares every project again, which can take hours.")
    } else if part("backups") || part("backup") || name.contains("backup") || ends(&[".bak"]) {
        Some("This looks like a backup. Only delete it if you have another copy.")
    } else if ["compatdata", "savegames", "saves", "save", "save-backups", "playersaves"].iter().any(|s| part(s)) {
        Some("Game saves can be in here. They don't come back.")
    } else if part("shadercache") || low.contains("glcache") || low.contains("/dstorage") || low.contains("mesa_shader") {
        Some("Game shaders. They come back, but the game prepares them again and the first start is slow.")
    } else if part("node_modules") || part(".venv") || part("venv") || part("site-packages") {
        Some("Programs need these packages. The program stops working until you install them again.")
    } else if part("target") || part("binaries") || part(".next") {
        Some("Built programs. If you start something from here, it stops working until it is built again.")
    } else if part("intermediate") {
        Some("Unreal's build files, but no resting project was found next to them.")
    } else if part("steamapps") || part("heroic") || low.contains("/gta6/") || part("gta6") || part("playvice") {
        Some("Part of a game. It won't start until you download it again, and saves can sit in the same folder.")
    } else if ends(&[".gguf", ".safetensors", ".onnx", ".ckpt", ".pt", ".pth"]) || part("huggingface") || part("speech-models") {
        Some("An AI model. What uses it stops working until you download it again.")
    } else if part("vault") || ends(&[".pdf", ".docx", ".doc", ".xlsx", ".odt", ".pptx", ".md", ".txt", ".kdbx"]) {
        Some("Your own documents. They don't come back.")
    } else if ends(&[
        ".jpg", ".jpeg", ".png", ".heic", ".mp4", ".mkv", ".mov", ".webm", ".mp3", ".wav", ".flac", ".psd", ".blend",
    ]) {
        Some("A picture, video, sound or design. If you made it, it does not come back.")
    } else if ends(&[".db", ".sqlite", ".sqlite3", ".kdb"]) {
        Some("A database. A program keeps its data in here.")
    } else if ends(&[".zip", ".7z", ".rar", ".gz", ".zst", ".xz", ".iso", ".tar"]) {
        Some("A packed file. Check that you unpacked it, or can download it again.")
    } else if os::SETTINGS.iter().any(|p| rest.starts_with(p)) {
        Some("Settings and data of a program. You can lose logins, settings or saves.")
    } else if os::CACHES.iter().any(|p| rest.starts_with(p)) || name.contains("cache") {
        Some("It is called a cache, but some programs also keep things here that don't come back.")
    } else {
        None
    };
    out.extend(main.map(str::to_owned).or(guard.warning(path).cloned()));
    if n.newest > 0 && now - n.newest < 2 * DAY {
        out.push("Something in here changed in the last 2 days, so it is probably in use.".into());
    }
    if out.is_empty() {
        out.push("The app can't tell whether you still need this. If it is yours, it does not come back.".into());
    }
    out
}
