//! Disk Cleaner: see what fills a drive, and throw it away through the trash.
// Without this a terminal opens next to the window on Windows.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod app;
mod demo;
mod look;
mod os;
mod rings;
mod safety;
mod scan;
#[cfg(test)]
mod tests;
mod trash;
mod tree;

use std::path::{Path, PathBuf};

/// `disk-cleaner --scan /some/drive` reads a drive without a window and says how long it took.
fn scan_only(root: &Path) {
    let t = std::sync::Mutex::new(tree::Tree::new(root));
    let start = std::time::Instant::now();
    let ok = scan::scan(root, &t, &Default::default(), false);
    let t = t.into_inner().unwrap();
    println!(
        "{} in {:.1?}: {:.1} GB, {} files",
        if ok { "Done" } else { "Failed" },
        start.elapsed(),
        t.get(0).size as f64 / 1e9,
        t.files
    );
}

/// `disk-cleaner --safe /some/drive` prints what the last scan of it offers as safe, and what it held back.
fn safe_only(root: &Path) {
    let Some((t, _)) = tree::Tree::load(&scan::cache_file(root)) else { return println!("Not scanned yet") };
    let start = std::time::Instant::now();
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64);
    let v = safety::judge(safety::candidates(&t, &trash::Guard::now()), now, |_| {});
    let mb = |i: &u32| t.get(*i).size / 1_000_000;
    for i in t.top(v.safe.keys().copied().collect(), usize::MAX) {
        println!("safe {:>6} MB  {}  ({})", mb(&i), t.path(i).display(), v.safe[&i].note());
    }
    for i in t.top(v.not_yet.keys().copied().collect(), usize::MAX) {
        println!("held {:>6} MB  {}  ({})", mb(&i), t.path(i).display(), v.not_yet[&i]);
    }
    println!("checked in {:.1?}", start.elapsed());
}

/// The folder itself when this goes through a link, so the rules about what has to stay see the right place.
fn real(path: &Path) -> PathBuf {
    let p = path.canonicalize().unwrap_or_else(|_| path.into());
    // Windows puts \\?\ in front of a full path.
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(s) if !s.starts_with("UNC") => s.into(),
        _ => p,
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if let [_, a, root] = &args[..]
        && let Some(run) = [("--scan", scan_only as fn(&Path)), ("--safe", safe_only)].iter().find(|x| x.0 == a)
    {
        os::console();
        run.1(&real(Path::new(root)));
        return Ok(());
    }
    let only = args.get(1).map(PathBuf::from).filter(|p| p.is_absolute()).map(|p| real(&p));
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Disk Cleaner")
            .with_app_id("disk-cleaner")
            .with_inner_size([1320.0, 840.0])
            .with_min_inner_size([980.0, 640.0]),
        multisampling: 4,
        ..Default::default()
    };
    let run = eframe::run_native("disk-cleaner", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, only)))));
    // A Windows program without a console has nowhere to print why no window came.
    #[cfg(windows)]
    if let Err(e) = &run {
        os::notice(
            "Disk Cleaner could not start",
            &format!(
                "Disk Cleaner could not open its window.\n\nIt draws with DirectX 12, which this PC did not provide. Update Windows, install the latest driver for your graphics card (from NVIDIA, AMD or Intel) and restart.\n\nDetails: {e}"
            ),
        );
    }
    run
}
