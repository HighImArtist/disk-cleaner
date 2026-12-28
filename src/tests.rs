use crate::safety::{self, Safe, Tool};
use crate::{
    os, scan,
    trash::{self, Busy, Guard},
    tree::*,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn put(p: &Path, mb: f64) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, vec![7u8; (mb * 1e6) as usize]).unwrap();
}

fn read(root: &Path) -> Tree {
    let t = Mutex::new(Tree::new(root));
    assert!(scan::scan(root, &t, &Default::default(), false));
    t.into_inner().unwrap()
}

fn id(t: &Tree, p: &Path) -> u32 {
    (0..t.nodes.len() as u32).find(|&i| t.path(i) == p).unwrap_or_else(|| panic!("{p:?} not found"))
}

struct Clean(PathBuf);
impl Drop for Clean {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One test, because it changes HOME for the whole process.
#[cfg(target_os = "linux")]
#[test]
fn everything_in_a_throwaway_home() {
    let real_home = trash::home();
    let h: PathBuf = real_home.join(format!(".cache/disk-cleaner-test-{}", std::process::id()));
    fs::create_dir_all(&h).unwrap();
    let _clean = Clean(h.clone());
    unsafe {
        std::env::set_var("HOME", &h);
        std::env::remove_var("XDG_DATA_HOME");
        std::env::remove_var("XDG_CACHE_HOME");
        std::env::remove_var("XDG_CONFIG_HOME");
    }
    put(&h.join("games/big one.bin"), 5.0);
    put(&h.join("games/line\nbreak%.bin"), 2.0);
    put(&h.join("code/app/node_modules/x/lib.js"), 3.0);
    put(&h.join("code/app/.git/pack"), 2.0);
    put(&h.join("code/app/tiny.txt"), 0.01);
    put(&h.join("busy/file.bin"), 2.0);
    put(&h.join("keep/a.bin"), 2.0);
    fs::hard_link(h.join("keep/a.bin"), h.join("keep/b.bin")).unwrap();
    std::os::unix::fs::symlink(h.join("keep"), h.join("games/link")).unwrap();
    rustix::fs::sync();

    // Scan: the same total as du.
    let mut t = read(&h);
    let du = std::process::Command::new("du").args(["-s", "--block-size=1"]).arg(&h).output().unwrap();
    let du: u64 = String::from_utf8(du.stdout).unwrap().split_whitespace().next().unwrap().parse().unwrap();
    assert_eq!(t.get(0).size, du);
    assert_eq!(t.get(id(&t, &h.join("code"))).git, 1);
    assert_eq!(t.path(t.biggest()[0]), h.join("games/big one.bin"));
    assert_eq!(t.path(t.find("BIG O")[0]), h.join("games/big one.bin"));
    let (games, big) = (id(&t, &h.join("games")), id(&t, &h.join("games/big one.bin")));
    assert_eq!(t.outermost(&[games, big]), [games]);

    // Save and load, also with something thrown away.
    let f = scan::cache_file(&h);
    t.save(&f, 5).unwrap();
    let (again, when) = Tree::load(&f).unwrap();
    let list = |t: &Tree| (0..t.nodes.len() as u32).map(|i| (t.path(i), t.get(i).size, t.get(i).git)).collect::<Vec<_>>();
    assert_eq!((when, list(&again)), (5, list(&t)));
    let bytes = fs::read(&f).unwrap();
    for cut in [0, 7, 20, 60, bytes.len() - 1] {
        fs::write(&f, &bytes[..cut]).unwrap();
        assert!(Tree::load(&f).is_none_or(|(t, _)| !t.nodes.is_empty()));
    }
    let before = t.get(0).size;
    t.set_gone(games, true);
    assert_eq!(t.get(0).size, before - t.get(games).size);
    t.save(&f, 5).unwrap();
    let less = Tree::load(&f).unwrap().0;
    assert!(list(&less).iter().all(|x| !x.0.starts_with(h.join("games"))));
    t.set_gone(games, false);
    assert_eq!(t.get(0).size, before);
    assert_eq!(
        (t.at(&h), t.at(&h.join("games/big one.bin")), t.at(&h.join("games/none")), t.at(Path::new("/x"))),
        (Some(0), Some(big), None, None)
    );

    // Thrown away before a new scan and put back after it.
    let mut new = less;
    new.graft(&t, games);
    assert_eq!((new.get(0).size, new.at(&h.join("games/big one.bin")).map(|i| new.get(i).size)), (before, Some(t.get(big).size)));

    // What may not go.
    for p in ["/", "/usr", "/etc/passwd", "/mnt", "/home", "relative"].iter().map(PathBuf::from).chain([
        h.clone(),
        h.join(".config"),
        h.join(".local"),
        h.join("games/../games"),
        h.join(".local/share/Trash/files/x"),
        real_home,
    ]) {
        assert!(Guard::now().protected(&p).is_some(), "{p:?}");
    }
    assert!(Guard::now().protected(&h.join("games/x")).is_none());
    for (_, d) in os::drives() {
        for p in ["", ".Trash-1000/files/x", "lost+found", "Windows/System32", "Program Files/App", "pagefile.sys"] {
            assert!(Guard::now().protected(&d.join(p)).is_some(), "{p} on {d:?}");
        }
        assert!(Guard::now().protected(&d.join("some folder/x")).is_none());
    }

    // Your own list: the folder and those above it stay, what is in it may go.
    put(&trash::keep_file(), 0.0);
    fs::write(
        trash::keep_file(),
        format!("# mine\n{}\n{} = Part of the shop.\n", h.join("keep/deep").display(), h.join("shop").display()),
    )
    .unwrap();
    assert!(
        Guard::now().protected(&h.join("keep")).is_some()
            && Guard::now().protected(&h.join("keep/deep")).is_some()
            && Guard::now().protected(&h.join("shop")).is_some()
    );
    assert!(Guard::now().protected(&h.join("keep/deep/x")).is_none() && Guard::now().protected(&h.join("keep/other")).is_none());
    assert_eq!(safety::risks(&Guard::now(), &h.join("shop/x"), t.get(big), None, i64::MAX), ["Part of the shop."]);
    fs::remove_file(trash::keep_file()).unwrap();

    // Which drives are offered.
    let info = "28 1 259:2 / / rw - ext4 /dev/nvme0n1p2 rw\n29 28 259:1 / /boot/efi rw - vfat /dev/nvme0n1p1 rw\n\
        30 28 8:17 / /mnt/e rw,relatime shared:1 - ext4 /dev/sdb1 rw\n31 28 8:17 /sub /mnt/again rw - ext4 /dev/sdb1 rw\n\
        32 28 8:33 / /run/media/me/My\\040Disk rw - fuseblk /dev/sdc1 rw\n33 28 7:1 / /snap/x/1 ro - squashfs /dev/loop1 ro\n\
        34 28 0:50 / /mnt/nas rw - nfs4 server:/x rw\n35 28 11:0 / /media/me/DVD ro - iso9660 /dev/sr0 ro\n36 28 8:49 / /data rw - xfs /dev/sdd1 rw\n";
    assert_eq!(
        os::mounted(info),
        [
            ("data".into(), "/data".into()),
            ("E:".into(), "/mnt/e".into()),
            ("My Disk".into(), PathBuf::from("/run/media/me/My Disk"))
        ]
    );

    // In use.
    let open = fs::File::open(h.join("busy/file.bin")).unwrap();
    assert!(trash::put(&h, &h.join("busy"), &mut Busy::now()).err().unwrap().contains("in use"));
    drop(open);

    // What is called safe: only with the right place and neighbour, at rest and closed.
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
    let later = now + 8 * 86400;
    for p in [
        "py/__pycache__/a.cpython-312.pyc",
        "py/a.py",
        "lost/__pycache__/b.cpython-312.pyc",
        "ue/Intermediate/x.o",
        "ue/DerivedDataCache/x",
        "ue/Saved/ShaderDebugInfo/x",
        "noue/Intermediate/x.o",
        ".config/App/Cache/Cache_Data/data_1",
        ".config/App/Local Storage/x",
        "docs/Code Cache/x",
        "docs/cache/x",
        ".npm/_cacache/content-v2/x",
        "web/node_modules/x",
        "rs/target/x",
        "py/.venv/x",
        "odd/__pycache__/.git/x",
        ".cache/huggingface/x",
    ] {
        put(&h.join(p), 1.5);
    }
    fs::write(h.join("ue/Game.uproject"), "{}").unwrap();
    let u = read(&h);
    let list = safety::candidates(&u, &Guard::now());
    let mut v = safety::judge(list, later, |_| {});
    v.count_inside(&u);
    let mut safe: Vec<_> =
        v.safe.iter().map(|(&i, &s)| (u.path(i).strip_prefix(&h).unwrap().to_str().unwrap().to_owned(), s)).collect();
    safe.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        safe,
        [
            (".config/App/Cache/Cache_Data".to_owned(), Safe::Browser),
            (".npm/_cacache".into(), Safe::Download(Tool::Npm)),
            ("py/__pycache__".into(), Safe::Python),
            ("ue/DerivedDataCache".into(), Safe::Unreal),
            ("ue/Intermediate".into(), Safe::Unreal),
            ("ue/Saved/ShaderDebugInfo".into(), Safe::Unreal),
        ]
    );
    assert!(v.inside[&0] > 8_000_000);
    let file = h.join("x.safe");
    v.save(&u, &file).unwrap();
    assert!(safety::Verdicts::load(&u, &Guard::now(), &file).safe == v.safe && v.moved_to(&u, &u).safe == v.safe);
    assert!(safety::proven(&h.join("ue/Intermediate"), now, &mut Busy::now()).unwrap_err().contains("7 days"));
    let app = fs::File::open(h.join(".config/App/Local Storage/x")).unwrap();
    assert!(safety::proven(&h.join(".config/App/Cache/Cache_Data"), now, &mut Busy::now()).unwrap_err().contains("close"));
    assert!(trash::put(&h, &h.join(".config/App/Cache/Cache_Data"), &mut Busy::now()).err().unwrap().contains("in use"));
    drop(app);
    for (i, _) in u.nodes.iter().enumerate().skip(1) {
        assert!(!safety::risks(&Guard::now(), &u.path(i as u32), u.get(i as u32), None, now).is_empty());
    }

    rules(&h);
    assert!(!os::users(&h, &[], true).is_empty() && Guard::now().protected(&h.join("games")).is_none());
    let info = b"30 28 8:17 / /mnt/\xff/in rw - ext4 /dev/sdb1 rw\n32 28 8:33 / /mnt/e/My\\040Disk/in rw - ext4 /dev/sdc1 rw\n";
    let odd = PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"/mnt/\xff/in"));
    assert_eq!(os::points(info), [odd, "/mnt/e/My Disk/in".into()]);
    assert_eq!(
        os::boxed("0::/user.slice/app.slice/app-flatpak-org.mozilla.firefox-123.scope"),
        Some(h.join(".var/app/org.mozilla.firefox"))
    );
    assert_eq!(os::boxed("0::/user.slice/snap.steam.steam-1a2b.scope\n"), Some(h.join("snap/steam")));
    assert_eq!(os::boxed("0::/user.slice/app.slice/app-code.scope"), None);

    // Trash and back, twice the same name, and the note other programs read.
    let one = trash::put(&h, &h.join("games"), &mut Busy::now()).unwrap();
    assert!(!h.join("games").exists() && h.join("keep/a.bin").exists());
    put(&h.join("games/new.bin"), 1.0);
    assert!(trash::restore(&one).unwrap_err().contains("still in the trash"));
    let two = trash::put(&h, &h.join("games"), &mut Busy::now()).unwrap();
    assert_eq!(trash::contents(&h).1, 2);
    trash::restore(&one).unwrap();
    assert!(h.join("games/line\nbreak%.bin").exists());
    let odd = trash::put(&h, &h.join("games/line\nbreak%.bin"), &mut Busy::now()).unwrap();
    let listed = std::process::Command::new("gio").args(["trash", "--list"]).env("HOME", &h).output();
    if let Ok(o) = listed {
        println!("gio sees: {}", String::from_utf8_lossy(&o.stdout));
    }
    trash::restore(&odd).unwrap();

    // Emptying only what was agreed to, never through a link.
    std::os::unix::fs::symlink(h.join("keep"), os::trash_dir(&h).join("files/link")).unwrap();
    assert!(trash::empty(&h, 1).is_err());
    assert_eq!(trash::contents(&h).1, 2);
    trash::empty(&h, 2).unwrap();
    assert_eq!(trash::contents(&h), (0, 0));
    assert!(h.join("keep/a.bin").exists());
    assert!(trash::restore(&two).is_err());
}

/// The same trip on Windows and macOS, in a new folder in the home folder. It puts two small things in the
/// real trash and takes them out again. DISK_CLEANER_NO_BIN skips that part, for a Windows without a Recycle Bin (Wine).
#[cfg(not(target_os = "linux"))]
#[test]
fn a_round_trip() {
    let h = trash::home().join(format!("disk-cleaner-test-{}", std::process::id()));
    let _clean = Clean(h.clone());
    put(&h.join("games/big one \u{e9}.bin"), 5.0);
    put(&h.join("code/app/.git/pack"), 2.0);
    put(&h.join("code/app/tiny.txt"), 0.01);
    put(&h.join("keep/a.bin"), 2.0);
    fs::hard_link(h.join("keep/a.bin"), h.join("keep/b.bin")).unwrap();

    // Scan: every file once, and close to the real size.
    let mut t = read(&h);
    let size = t.get(0).size;
    assert!((9_000_000..9_500_000).contains(&size), "{size}");
    assert_eq!(t.get(id(&t, &h.join("code"))).git, 1);
    let big = t.biggest()[0];
    assert_eq!(t.path(big), h.join("games/big one \u{e9}.bin"));
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
    assert!((now - t.get(big).newest).abs() < 120);

    // Save and load.
    let f = h.join("x.scan");
    t.save(&f, 5).unwrap();
    t.save(&f, 5).unwrap();
    let again = Tree::load(&f).unwrap().0;
    assert_eq!(again.path(again.biggest()[0]), t.path(big));
    t.set_gone(big, true);
    assert!(t.get(0).size < size);
    assert!(!scan::cache_file(&h).file_stem().unwrap().to_string_lossy().contains([':', '\\', '/']));

    // What may not go.
    let mut no = vec![
        trash::home(),
        PathBuf::from("relative"),
        h.join("../x"),
        trash::home().parent().unwrap().into(),
        trash::home().join("Documents"),
    ];
    #[cfg(windows)]
    no.extend(
        [
            "C:\\",
            "c:\\windows",
            "C:\\WINDOWS\\System32\\drivers",
            "C:\\Program Files\\App",
            "C:\\ProgramData",
            "C:\\Users",
            "C:\\Users\\someone-else\\x",
            "C:\\pagefile.sys",
            "C:\\$Recycle.Bin\\S-1\\$RABC",
            "\\\\server\\share\\x",
            "\\\\?\\C:\\x",
            "D:\\Windows\\x",
            "C:\\games\\odd.",
            "C:\\games\\odd \\x",
        ]
        .map(PathBuf::from),
    );
    #[cfg(target_os = "macos")]
    no.extend(
        [
            "/",
            "/System/Library",
            "/Applications",
            "/Applications/Safari.app",
            "/usr",
            "/Library",
            "/Users",
            "/Users/someone-else/x",
            "/Volumes",
        ]
        .map(PathBuf::from),
    );
    no.push(PathBuf::from(trash::home().to_string_lossy().to_uppercase()));
    for p in no {
        assert!(Guard::now().protected(&p).is_some(), "{p:?}");
    }
    assert!(Guard::now().protected(&h.join("games")).is_none(), "{:?}", Guard::now().protected(&h.join("games")));
    #[cfg(windows)]
    assert!(Guard::now().protected(Path::new("C:\\games\\x")).is_none());

    // In use. Windows only knows when the other one does not share the file.
    #[cfg(windows)]
    let open = std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 1)
        .open(h.join("code/app/.git/pack"))
        .unwrap();
    #[cfg(not(windows))]
    let open = fs::File::open(h.join("code/app/.git/pack")).unwrap();
    assert!(trash::put(&h, &h.join("code"), &mut Busy::now()).err().unwrap().contains("in use"));
    drop(open);
    assert!(h.join("code/app/tiny.txt").exists());

    let (free, total) = trash::space(&h);
    assert!(free > 0 && total > free);
    println!("drives {:?}, still {}, {} running", os::drives(), os::still(), os::open_files().len());
    assert!(!os::open_files().is_empty());
    let real = trash::home();
    pretend_home(&h);
    rules(&h);
    unsafe { std::env::set_var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, real) };
    if std::env::var_os("DISK_CLEANER_NO_BIN").is_some() {
        return println!("Recycle Bin skipped");
    }

    // Trash and back: a folder and a file.
    for p in [h.join("games"), h.join("keep/a.bin")] {
        let gone = trash::put(&h, &p, &mut Busy::now()).unwrap_or_else(|e| panic!("{e}"));
        assert!(!p.exists());
        assert!(gone.file.exists(), "in the trash as {:?}", gone.file);
        trash::restore(&gone).unwrap_or_else(|e| panic!("{e}"));
        assert!(p.exists() && !gone.file.exists());
    }
    assert_eq!(fs::metadata(h.join("games/big one \u{e9}.bin")).unwrap().len(), 5_000_000);
}

/// Makes this program and everything it starts see `h` as the home folder.
fn pretend_home(h: &Path) {
    unsafe {
        for (name, at) in [("HOME", ""), ("USERPROFILE", ""), ("LOCALAPPDATA", "AppData/Local"), ("APPDATA", "AppData/Roaming")] {
            if cfg!(windows) || name == "HOME" {
                let dir: PathBuf = h.join(at).components().collect();
                fs::create_dir_all(&dir).unwrap();
                std::env::set_var(name, dir);
            }
        }
        for name in
            ["XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "PYTHONDONTWRITEBYTECODE", "CARGO_TARGET_DIR", "RUSTFLAGS"]
        {
            std::env::remove_var(name);
        }
    }
}

const TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55\n";

/// What is called safe, and above all what is not. Each case is a folder with files in it; "a=b" gives a file its text.
fn rules(h: &Path) {
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64 + 8 * 86400;
    let mut busy = Busy::without_tools();
    let mut try_it = |dir: &str, files: &[&str]| {
        let dir = h.join(dir);
        for f in files {
            let (name, text) = f.split_once('=').unwrap_or((f, "x"));
            let p = dir.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        let r = safety::proven(&dir, now, &mut busy);
        fs::remove_dir_all(&dir).unwrap();
        r
    };
    let app = format!("{}/App/Default", os::APPS[0]);
    let of = |t: Tool| os::DOWNLOADS.iter().find(|d| d.1 == t).unwrap().0;
    let tag = &*format!("CACHEDIR.TAG={TAG}");
    let pypi = "wheels/a/origin.json={\"archive_info\": {}, \"url\": \"https://files.pythonhosted.org/packages/x\"}";
    fs::create_dir_all(h.join("ue2/Saved")).unwrap();
    fs::write(h.join("ue2/My.uproject"), "{}").unwrap();
    fs::create_dir_all(h.join("py2")).unwrap();
    fs::write(h.join("py2/a.py"), "").unwrap();

    let good: Vec<(String, Vec<&str>, Safe)> = vec![
        (
            format!("{app}/Cache/Cache_Data"),
            vec![
                "index",
                "data_0",
                "f_00001a",
                "0123456789abcdef_0",
                "0123456789abcdef_s",
                "index-dir/the-real-index",
                "sqldb0",
                "sqldb0-journal",
            ],
            Safe::Browser,
        ),
        (
            format!("{app}/Code Cache"),
            vec!["js/index", "js/0123456789abcdef_0", "wasm/index-dir/the-real-index", "electron-preload/abc.cache"],
            Safe::Browser,
        ),
        (format!("{app}/GPUCache"), vec!["index", "data_3", "AG5CX7EOPFFK5WHICXQOGFEUUCV7PCZU/cache.db-wal"], Safe::Browser),
        ("py2/__pycache__".into(), vec!["a.cpython-312.pyc", "a.cpython-313.opt-1.pyc"], Safe::Python),
        ("py2/.pytest_cache".into(), vec![tag, "README.md", ".gitignore", "v/cache/nodeids"], Safe::Checks),
        ("py2/.mypy_cache".into(), vec![tag, "3.12/a.data.json"], Safe::Checks),
        ("py2/.ruff_cache".into(), vec![tag, "0.9.1/123"], Safe::Checks),
        ("ue2/Intermediate".into(), vec!["Build/Linux/a.o", "Build/readme.txt"], Safe::Unreal),
        ("ue2/DerivedDataCache".into(), vec!["VT/aa", "Compressed.ddp"], Safe::Unreal),
        ("ue2/Saved/ShaderDebugInfo".into(), vec!["VULKAN_SM6/a.usf"], Safe::Unreal),
        (of(Tool::Npm).into(), vec!["content-v2/sha512/aa/x", "index-v5/aa/x", "tmp/x"], Safe::Download(Tool::Npm)),
        (of(Tool::Pip).into(), vec!["http-v2/a/x", "wheels/a/b.whl", pypi], Safe::Download(Tool::Pip)),
        (of(Tool::Yarn).into(), vec!["v6/npm-a/x"], Safe::Download(Tool::Yarn)),
        (of(Tool::Go).into(), vec!["0a/0abc-d", "trim.txt", "README"], Safe::Download(Tool::Go)),
        (of(Tool::Crates).into(), vec!["index.crates.io-1949cf8c6b5b557f/itoa-1.0.0.crate"], Safe::Download(Tool::Crates)),
        (
            of(Tool::CrateCode).into(),
            vec![
                "index.crates.io-1949cf8c6b5b557f/itoa-1.0.0/src/lib.rs",
                "index.crates.io-1949cf8c6b5b557f/itoa-1.0.0/.cargo-ok",
            ],
            Safe::Download(Tool::CrateCode),
        ),
    ];
    for (dir, files, kind) in &good {
        assert_eq!(try_it(dir, files), Ok(*kind), "{dir}");
        // Anything else in it, or a code project, and it stays.
        let ue = *kind == Safe::Unreal;
        for extra in [
            if ue { "Build/My level.umap" } else { "my notes.txt" },
            if ue { "Portrait.PSD" } else { "photos/holiday.jpg" },
            "sub/.git/HEAD",
        ] {
            let mut more = files.clone();
            more.push(extra);
            assert!(try_it(dir, &more).is_err(), "{dir} with {extra}");
        }
    }

    let bad: Vec<(String, Vec<&str>, &str)> = vec![
        // The right name in the wrong place, or without what it is made from.
        ("docs/Cache_Data".into(), vec!["index"], "not a known cache"),
        ("docs/registry/src".into(), vec!["x"], "not a known cache"),
        ("noue/Intermediate".into(), vec!["Build/a.o"], "no Unreal project"),
        ("py2/__pycache__".into(), vec!["a.cpython-312.pyc", "gone.cpython-312.pyc"], "is gone"),
        ("py2/__pycache__".into(), vec!["a.cpython-312.pyc", "a.fast-1.py312.nbi"], "doesn't belong"),
        ("py2/.pytest_cache".into(), vec!["README.md", "v/cache/nodeids"], "mark"),
        ("py2/.mypy_cache".into(), vec!["CACHEDIR.TAG=something else", "3.12/a"], "mark"),
        ("py2/.pytest_cache".into(), vec![tag, "d/plugin/data"], "doesn't belong"),
        // Things that would not come back.
        (of(Tool::Go).into(), vec!["0a/x", "fuzz/mod/FuzzX/abc"], "doesn't belong"),
        (
            of(Tool::Pip).into(),
            vec!["wheels/a/b.whl", "wheels/a/origin.json={\"url\": \"https://git.company.example/x\"}"],
            "private place",
        ),
        (of(Tool::Pip).into(), vec!["wheels/a/b.whl"], "not clear"),
        (of(Tool::Crates).into(), vec!["my-company-0a1b2c/tool-1.0.0.crate"], "doesn't belong"),
        (of(Tool::CrateCode).into(), vec!["index.crates.io-1949cf8c6b5b557f/itoa-1.0.0/src/lib.rs"], "changed by hand"),
        (of(Tool::Uv).into(), vec![tag, "archive-v0/x/lib.py"], "uv cache prune"),
        (format!("{app}/Local Storage"), vec!["leveldb/LOG"], "not a known cache"),
        (format!("{app}/Service Worker/CacheStorage"), vec!["index"], "not a known cache"),
    ];
    for (dir, files, why) in &bad {
        let e = try_it(dir, files).expect_err(dir);
        assert!(e.contains(why), "{dir} {files:?}: {e}");
    }

    // A crate someone changed after it was unpacked.
    let krate = h.join(of(Tool::CrateCode)).join("index.crates.io-1949cf8c6b5b557f/itoa-1.0.0");
    put(&krate.join(".cargo-ok"), 0.0);
    put(&krate.join("src/lib.rs"), 0.0);
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    fs::OpenOptions::new().write(true).open(krate.join("src/lib.rs")).unwrap().set_modified(later).unwrap();
    assert!(
        safety::proven(&h.join(of(Tool::CrateCode)), now, &mut Busy::without_tools()).unwrap_err().contains("changed by hand")
    );

    // Links and closed folders.
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let real = h.join("real/Cache_Data");
        put(&real.join("index"), 0.0);
        let link = h.join(&app).join("Cache/Cache_Data");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&real, &link).unwrap();
        assert!(safety::proven(&link, now, &mut Busy::without_tools()).unwrap_err().contains("replaced"));
        fs::remove_file(&link).unwrap();
        put(&link.join("index"), 0.0);
        symlink(h.join("real"), link.join("data_1")).unwrap();
        assert!(safety::proven(&link, now, &mut Busy::without_tools()).unwrap_err().contains("doesn't belong"));
        fs::remove_file(link.join("data_1")).unwrap();
        fs::create_dir(link.join("index-dir")).unwrap();
        fs::set_permissions(link.join("index-dir"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(link.join("index-dir")).is_err() {
            assert!(safety::proven(&link, now, &mut Busy::without_tools()).unwrap_err().contains("could not be read"));
        }
        fs::set_permissions(link.join("index-dir"), fs::Permissions::from_mode(0o700)).unwrap();

        // A folder above it that became a link since the scan.
        put(&h.join("swap/a/x.bin"), 0.0);
        put(&h.join("other/a/x.bin"), 0.0);
        fs::remove_dir_all(h.join("swap")).unwrap();
        symlink(h.join("other"), h.join("swap")).unwrap();
        assert!(trash::put(h, &h.join("swap/a/x.bin"), &mut Busy::now()).err().unwrap().contains("changed since the scan"));
        assert!(h.join("other/a/x.bin").exists());
        fs::remove_file(h.join("swap")).unwrap();
    }
}

// --- the same promise, with the real programs

fn run(cmd: &str, args: &[&str], dir: &Path) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).current_dir(dir).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{cmd} {args:?}: {text}{}", String::from_utf8_lossy(&out.stderr));
    Some(text)
}

/// Every cache of this kind under `at` that is proven safe goes to the trash. Gives how many.
fn throw(h: &Path, at: &Path, want: impl Fn(Safe) -> bool) -> usize {
    let t = read(at);
    let mut n = 0;
    let mut busy = Busy::without_tools();
    for i in 1..t.nodes.len() as u32 {
        let p = t.path(i);
        let Some(kind) = safety::candidate(&Guard::now(), &p, t.get(i).is_dir).filter(|&k| want(k)) else { continue };
        let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
        match safety::proven(&p, now, &mut busy) {
            Ok(_) => {
                trash::put(h, &p, &mut busy).unwrap_or_else(|e| panic!("{e}"));
                n += 1;
            }
            Err(e) => println!("  held: {kind:?} {} ({e})", p.strip_prefix(h).unwrap().display()),
        }
    }
    n
}

/// Lets real programs fill their caches, throws those away, and checks that the programs do the same as before.
/// Needs internet and takes a minute: `cargo test programs_make_it_again -- --ignored --nocapture`.
/// DISK_CLEANER_NEED="npm go" does only those, and fails when one is not installed.
#[ignore]
#[test]
fn programs_make_it_again() {
    let real = trash::home();
    let h = real.join(format!("disk-cleaner-real-{}", std::process::id()));
    fs::create_dir_all(&h).unwrap();
    let h = PathBuf::from(h.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
    let _clean = Clean(h.clone());
    unsafe {
        std::env::set_var("RUSTUP_HOME", std::env::var_os("RUSTUP_HOME").map_or(real.join(".rustup"), PathBuf::from));
        std::env::set_var("CARGO_HOME", h.join(".cargo"));
        std::env::set_var("npm_config_update_notifier", "false");
        for v in ["GOCACHE", "PIP_NO_CACHE_DIR"] {
            std::env::remove_var(v);
        }
        // Their usual places, said out loud: Windows gives them the real home folder otherwise.
        let of = |t: Tool| h.join(os::DOWNLOADS.iter().find(|d| d.1 == t).unwrap().0).components().collect::<PathBuf>();
        std::env::set_var("PIP_CACHE_DIR", of(Tool::Pip));
        std::env::set_var("npm_config_cache", of(Tool::Npm).parent().unwrap());
    }
    pretend_home(&h);
    let need = std::env::var("DISK_CLEANER_NEED").unwrap_or_default();
    let wanted = |name: &str| need.is_empty() || need.split_whitespace().any(|n| n == name);
    let mut done = vec![];
    let there = |cmd: &str, arg: &str| std::process::Command::new(cmd).arg(arg).output().is_ok_and(|o| o.status.success());

    let python = ["python3", "python"].into_iter().find(|p| there(p, "--version"));
    if let Some(python) = python.filter(|_| wanted("python")) {
        let d = h.join("py");
        fs::create_dir_all(d.join("shop")).unwrap();
        fs::write(d.join("shop/price.py"), "def total(a: int, b: int) -> int:\n    return a + b\n").unwrap();
        fs::write(
            d.join("test_shop.py"),
            "from shop.price import total\n\n\ndef test_total() -> None:\n    assert total(2, 3) == 5\n",
        )
        .unwrap();
        run(python, &["-m", "venv", "env"], &d);
        let py = d.join(if cfg!(windows) { "env/Scripts/python.exe" } else { "env/bin/python" });
        let py = py.to_str().unwrap();
        let install = ["-m", "pip", "install", "-q", "--disable-pip-version-check", "pytest", "mypy", "ruff"];
        let work = || {
            assert!(run(py, &["-m", "pytest", "-q"], &d).unwrap().contains("1 passed"));
            assert!(run(py, &["-m", "mypy", "shop"], &d).unwrap().contains("Success"));
            assert!(run(py, &["-m", "ruff", "check", "."], &d).unwrap().contains("All checks passed"));
        };
        run(py, &install, &d);
        work();
        assert_eq!(throw(&h, &d, |k| k == Safe::Checks), 3, "pytest, mypy and ruff");
        let n = throw(&h, &d, |k| k == Safe::Python);
        assert!(n > 20, "{n} folders with compiled Python");
        work();
        assert!(d.join("shop/__pycache__").is_dir());
        assert_eq!(throw(&h, &h, |k| k == Safe::Download(Tool::Pip)), 1, "pip");
        fs::remove_dir_all(d.join("env")).unwrap();
        run(python, &["-m", "venv", "env"], &d);
        run(py, &install, &d);
        work();
        done.push("python");
    }

    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    if wanted("npm") && there(npm, "--version") {
        let d = h.join("web");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("package.json"), r#"{"name":"x","version":"1.0.0","dependencies":{"is-odd":"3.0.1"}}"#).unwrap();
        let work = || {
            run(npm, &["install", "--no-audit", "--no-fund"], &d);
            assert_eq!(run("node", &["-p", "require('is-odd')(3)"], &d).unwrap().trim(), "true");
        };
        work();
        assert_eq!(throw(&h, &h, |k| k == Safe::Download(Tool::Npm)), 1, "npm");
        fs::remove_dir_all(d.join("node_modules")).unwrap();
        work();
        done.push("npm");
    }

    if wanted("go") && there("go", "version") {
        let d = h.join("gohello");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("go.mod"), "module hello\n\ngo 1.21\n").unwrap();
        fs::write(d.join("main.go"), "package main\n\nimport \"fmt\"\n\nfunc main() { fmt.Println(\"hello\") }\n").unwrap();
        assert_eq!(run("go", &["run", "."], &d).unwrap().trim(), "hello");
        assert_eq!(throw(&h, &h, |k| k == Safe::Download(Tool::Go)), 1, "go");
        assert_eq!(run("go", &["run", "."], &d).unwrap().trim(), "hello");
        done.push("go");
    }

    if wanted("cargo") && there("cargo", "--version") {
        let d = h.join("rs");
        fs::create_dir_all(d.join("src")).unwrap();
        fs::write(
            d.join("Cargo.toml"),
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nitoa = \"1\"\n[workspace]\n",
        )
        .unwrap();
        fs::write(d.join("src/main.rs"), "fn main() { println!(\"{}\", itoa::Buffer::new().format(7)) }\n").unwrap();
        assert_eq!(run("cargo", &["run", "-q"], &d).unwrap().trim(), "7");
        let crates = |k| matches!(k, Safe::Download(Tool::Crates | Tool::CrateCode));
        assert_eq!(throw(&h, &h, crates), 2, "cargo's two folders");
        fs::remove_dir_all(d.join("target")).unwrap();
        assert_eq!(run("cargo", &["run", "-q"], &d).unwrap().trim(), "7");
        done.push("cargo");
    }

    // One browser that goes wrong must not hide how the next one does.
    let mut failed = vec![];
    for (name, exe) in browsers().into_iter().filter(|b| wanted(b.0)) {
        match std::panic::catch_unwind(|| browser(&h, name, &exe)) {
            Ok(()) => done.push(name),
            Err(_) => failed.push(name),
        }
    }
    println!("came back by themselves: {done:?}");
    assert!(failed.is_empty(), "these went wrong: {failed:?}");
    for need in need.split_whitespace() {
        assert!(done.contains(&need), "{need} was not tested");
    }
}

fn browsers() -> Vec<(&'static str, PathBuf)> {
    let list: &[(&str, &str)] = if cfg!(windows) {
        &[
            ("chrome", r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            ("edge", r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
        ]
    } else if cfg!(target_os = "macos") {
        &[
            ("chrome", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            ("edge", "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
        ]
    } else {
        &[("chrome", "/usr/bin/google-chrome"), ("edge", "/usr/bin/microsoft-edge"), ("brave", "/usr/bin/brave-browser")]
    };
    list.iter().map(|x| (x.0, x.1.into())).filter(|x: &(_, PathBuf)| x.1.exists()).collect()
}

/// Never leaves a browser running when a check fails.
struct Stop(std::process::Child);
impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A browser remembers a login (cookie) and settings of a page, loses its caches, and has to remember both.
fn browser(h: &Path, name: &str, exe: &Path) {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/", server.local_addr().unwrap().port());
    let (tell, told) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for s in server.incoming().flatten() {
            let tell = tell.clone();
            std::thread::spawn(move || {
                let mut s = s;
                let mut b = [0; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let ask = String::from_utf8_lossy(&b[..n]).into_owned();
                let (kind, extra, text) = if ask.starts_with("GET / ") {
                    let page = "<script src=big.js></script><script>\
                        let a = 'login:' + (document.cookie.includes('login=quiet') ? 'kept' : 'none') + '_setting:' + (localStorage.dark || 'none') + '_code:' + big();\
                        document.cookie = 'login=quiet; max-age=9999999'; localStorage.dark = 'kept'; fetch('/told?' + a)</script>";
                    ("text/html", "no-store", page.to_owned())
                } else if let Some(t) = ask.strip_prefix("GET /told?") {
                    let _ = tell.send(t.split(' ').next().unwrap_or("").to_owned());
                    ("text/plain", "no-store", String::new())
                } else {
                    (
                        "text/javascript",
                        "max-age=31536000",
                        format!("function big() {{ return 'ok' }} /*{}*/", "x".repeat(2_000_000)),
                    )
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nCache-Control: {extra}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
            });
        }
    });
    let place = match (cfg!(windows), cfg!(target_os = "macos"), name) {
        (true, _, "edge") => "AppData/Local/Microsoft/Edge/User Data",
        (true, ..) => "AppData/Local/Google/Chrome/User Data",
        (_, true, "edge") => "Library/Application Support/Microsoft Edge",
        (_, true, _) => "Library/Application Support/Google/Chrome",
        (.., "edge") => ".config/microsoft-edge",
        (.., "brave") => ".config/BraveSoftware/Brave-Browser",
        _ => ".config/google-chrome",
    };
    let profile: PathBuf = h.join(place).components().collect();
    fs::create_dir_all(&profile).unwrap();
    let start = || {
        let _ = fs::remove_file(profile.join("DevToolsActivePort"));
        let on = std::process::Command::new(exe)
            .args([
                "--headless=new",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-component-update",
                "--password-store=basic",
                "--use-mock-keychain",
            ])
            .args(["--remote-debugging-port=0", &format!("--user-data-dir={}", profile.display()), &url])
            // GitHub's Linux machines don't let every browser set up its sandbox.
            .args((cfg!(target_os = "linux") && std::env::var_os("CI").is_some()).then_some("--no-sandbox"))
            .stdout(std::process::Stdio::null())
            .stderr(fs::File::create(h.join("browser.log")).unwrap())
            .spawn()
            .unwrap();
        let on = Stop(on);
        let told = told.recv_timeout(std::time::Duration::from_secs(40)).unwrap_or_else(|_| {
            let log = fs::read_to_string(h.join("browser.log")).unwrap_or_default();
            panic!("{name} never opened the page. It said:\n{}", log.lines().rev().take(12).collect::<Vec<_>>().join("\n"))
        });
        (on, told)
    };
    let gone = |on: &mut Stop, seconds: u64| {
        (0..seconds * 4).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(250));
            on.0.try_wait().unwrap().is_some()
        })
    };
    // Asks it to close, like closing its window does, so it saves what it knows.
    let close = |mut on: Stop| {
        let port = (0..20).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(250));
            fs::read_to_string(profile.join("DevToolsActivePort")).ok().filter(|t| t.contains("/devtools"))
        });
        if let Some(port) = port {
            let (port, path) = port.trim().split_once('\n').unwrap();
            let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{}", port.trim())).unwrap();
            write!(s, "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: AAAAAAAAAAAAAAAAAAAAAA==\r\nSec-WebSocket-Version: 13\r\n\r\n", path.trim(), port.trim()).unwrap();
            let _ = s.read(&mut [0; 1024]).unwrap();
            let text = br#"{"id":1,"method":"Browser.close"}"#;
            let mut frame = vec![0x81, 0x80 | text.len() as u8, 0, 0, 0, 0];
            frame.extend_from_slice(text);
            s.write_all(&frame).unwrap();
            if gone(&mut on, 20) {
                return;
            }
        }
        // Chrome takes no orders like that for its usual folder. On Linux and macOS this signal closes it just as neatly.
        #[cfg(unix)]
        {
            unsafe { libc::kill(on.0.id() as i32, libc::SIGTERM) };
            if gone(&mut on, 20) {
                return;
            }
        }
        // Windows without a window has no neat way. It writes its logins away every 30 seconds, so give it that.
        println!("  {name}: closed the hard way, after waiting for it to save");
        std::thread::sleep(std::time::Duration::from_secs(35));
        #[cfg(windows)]
        let _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &on.0.id().to_string()]).output();
        let _ = on.0.kill();
        assert!(gone(&mut on, 20), "{name} did not close");
    };
    let visit = || {
        let (on, told) = start();
        close(on);
        told
    };
    let (new, known) = ("login:none_setting:none_code:ok", "login:kept_setting:kept_code:ok");
    assert_eq!(visit(), new, "{name}");
    assert_eq!(visit(), known, "{name} forgets by itself");

    // While it runs nothing of it is safe.
    // Only its own: another browser's caches are free to go.
    let maker = match name {
        "edge" => ["Edge", "microsoft-edge"],
        "brave" => ["Brave", "Brave"],
        _ => ["Google", "google-chrome"],
    };
    let caches = || {
        let t = read(h);
        (1..t.nodes.len() as u32)
            .map(|i| (t.path(i), t.get(i).is_dir))
            .filter(|p| safety::candidate(&Guard::now(), &p.0, p.1) == Some(Safe::Browser))
            .map(|p| p.0)
            .filter(|p| maker.iter().any(|m| p.to_string_lossy().contains(m)))
            .collect::<Vec<_>>()
    };
    let (on, _) = start();
    let list = caches();
    assert!(list.iter().any(|p| p.ends_with("Cache_Data")) && list.len() > 2, "{name}: {list:?}");
    for p in &list {
        let e = safety::proven(p, 0, &mut Busy::now()).expect_err(&format!("{name} runs, but {p:?} is called safe"));
        assert!(e.starts_with("close "), "{name} {p:?}: {e}");
        assert!(trash::put(h, p, &mut Busy::now()).is_err());
    }
    close(on);

    // Closed: every cache is safe, and what the browser knew is still there afterwards.
    let mut left = caches();
    for _ in 0..30 {
        left.retain(|p| safety::proven(p, 0, &mut Busy::now()).is_err());
        if left.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    for p in &left {
        println!("  held: {} ({})", p.strip_prefix(h).unwrap().display(), safety::proven(p, 0, &mut Busy::now()).unwrap_err());
    }
    let n = throw(h, h, |k| k == Safe::Browser);
    assert!(n > 2 && !caches().iter().any(|p| p.ends_with("Cache_Data")), "{name}: {n} thrown away, left {left:?}");
    assert_eq!(visit(), known, "{name} lost something");
    assert!(caches().iter().any(|p| p.ends_with("Cache_Data")), "{name} made its cache again");
    println!("  {name}: {n} caches thrown away, login and settings kept");
}
