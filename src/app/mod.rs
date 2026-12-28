use crate::look::*;
use crate::os::{self, BIN};
use crate::rings::{Hit, Rings, dir};
use crate::safety::{self, Verdicts};
use crate::scan::{self, Progress};
use crate::trash::{self, Busy, Guard, Trashed};
use crate::tree::{NONE, Tree};
use eframe::egui::*;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};

mod chart;
mod effects;
mod footer;
mod header;
mod messages;
mod nav;
mod rows;
mod scanning;
mod script;
mod trashing;

use footer::explain;

type Shared = Arc<Mutex<Tree>>;
const ROW: f32 = 48.0;
/// A scan older than this is made again by itself, behind the old one.
const FRESH: i64 = 3600;

struct Drive {
    name: String,
    root: PathBuf,
    free: u64,
    total: u64,
    /// A drive, not just a folder on one.
    whole: bool,
    trash: Option<(u64, usize)>,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Safe,
    Folder,
    Biggest,
}

struct Scan {
    tree: Shared,
    progress: Arc<Progress>,
    /// The first scan of a drive is shown while it grows. A later one stays behind the last result, which keeps working.
    first: bool,
    /// What was thrown away and put back meanwhile: this scan may or may not have seen that.
    gone: BTreeSet<PathBuf>,
    back: Vec<(Shared, u32)>,
}

enum Msg {
    Scanned(Shared, bool),
    /// The last one is true when these are all.
    Judged(Shared, Verdicts, bool),
    Trashed {
        tree: Shared,
        root: PathBuf,
        done: Vec<(u32, Trashed)>,
        errors: Vec<String>,
    },
    Restored {
        tree: Shared,
        done: Vec<u32>,
        errors: Vec<String>,
    },
    Weighed(PathBuf, (u64, usize)),
    Emptied(PathBuf, Result<(), String>),
}

struct Undo {
    tree: Shared,
    root: PathBuf,
    items: Vec<(u32, Trashed)>,
}

struct Spark {
    from: Pos2,
    out: Vec2,
    born: f64,
    life: f32,
    size: f32,
    spin: f32,
    color: Color32,
}

/// What the bottom bar says after something happened.
struct Note {
    text: String,
    undo: bool,
    bad: bool,
}

pub struct App {
    drives: Vec<Drive>,
    cur: usize,
    tree: Shared,
    when: i64,
    scan: Option<Scan>,
    here: u32,
    view: View,
    search: String,
    rows: Vec<u32>,
    chips: HashMap<u32, usize>,
    rows_at: f64,
    rows_old: bool,
    cursor: Option<usize>,
    scroll_to: Option<f32>,
    scroll: (f32, f32),
    picked: BTreeSet<u32>,
    rings: Rings,
    verdicts: Verdicts,
    guard: Arc<Guard>,
    judging: bool,
    over_row: Option<u32>,
    sparks: Vec<Spark>,
    row_spots: HashMap<u32, Rect>,
    target: Pos2,
    note: Option<Note>,
    undo: Option<Undo>,
    busy: Option<&'static str>,
    confirm: bool,
    still: bool,
    now: i64,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    demo: Option<crate::demo::Demo>,
}

fn unix_now() -> i64 {
    std::time::SystemTime::UNIX_EPOCH.elapsed().map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn safe_file(root: &Path) -> PathBuf {
    scan::cache_file(root).with_extension("safe")
}

fn things(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

impl App {
    pub fn new(cc: &eframe::CreationContext, only: Option<PathBuf>) -> Self {
        setup(&cc.egui_ctx);
        let list = match only {
            Some(p) => vec![(p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned(), p)],
            None => os::drives().into_iter().chain([("Home".to_owned(), trash::home())]).collect(),
        };
        let drives = list
            .into_iter()
            .filter(|d| d.1.is_dir())
            .map(|(name, root)| {
                let (free, total) = trash::space(&root);
                Drive { name, whole: os::is_mount(&root), root, free, total, trash: None }
            })
            .collect::<Vec<_>>();
        let (tx, rx) = mpsc::channel();
        let mut app = App {
            tree: Arc::new(Mutex::new(Tree::new(Path::new("/")))),
            drives,
            cur: 0,
            when: 0,
            scan: None,
            here: 0,
            view: View::Folder,
            search: String::new(),
            rows: vec![],
            chips: HashMap::new(),
            rows_at: 0.0,
            rows_old: true,
            cursor: None,
            scroll_to: None,
            scroll: (0.0, 400.0),
            picked: BTreeSet::new(),
            rings: Rings::default(),
            verdicts: Verdicts::default(),
            guard: Arc::new(Guard::now()),
            judging: false,
            over_row: None,
            sparks: vec![],
            row_spots: HashMap::new(),
            target: Pos2::ZERO,
            note: None,
            undo: None,
            busy: None,
            confirm: false,
            still: os::still(),
            now: unix_now(),
            tx,
            rx,
            demo: crate::demo::Demo::from_env(),
        };
        app.open_drive(&cc.egui_ctx, 0);
        app
    }

    fn root(&self) -> PathBuf {
        self.drives[self.cur].root.clone()
    }

    fn work(&self, ctx: &Context, f: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(f());
            os::give_back_memory();
            ctx.request_repaint();
        });
    }

    // --- drives and scanning

    fn say(&mut self, text: impl Into<String>, undo: bool, bad: bool) {
        self.note = Some(Note { text: text.into(), undo, bad });
    }

    // --- looking around

    // --- throwing away

    // --- the window
}

impl eframe::App for App {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.now = unix_now();
        self.messages(&ctx);
        if let Some(mut d) = self.demo.take() {
            d.step(self, &ctx, frame.info().cpu_usage.unwrap_or(0.0));
            self.demo = Some(d);
        }
        self.keys(&ctx);
        if self.reading() && ctx.input(|i| i.time) - self.rows_at > 0.25 {
            self.rows_at = ctx.input(|i| i.time);
            self.list();
        }
        let all = ui.max_rect().shrink2(vec2(20.0, 16.0));
        ui.painter().rect_filled(ctx.content_rect(), 0, BG);
        let top = Rect::from_min_size(all.min, vec2(all.width(), 58.0));
        let foot = Rect::from_min_max(pos2(all.left(), all.bottom() - 66.0), all.max);
        let mid = Rect::from_min_max(pos2(all.left(), top.bottom() + 16.0), pos2(all.right(), foot.top() - 14.0));
        let split = mid.left() + (mid.width() * 0.47).min(mid.height() + 30.0);
        let left = Rect::from_min_max(mid.min, pos2(split - 12.0, mid.bottom()));
        let right = Rect::from_min_max(pos2(split + 12.0, mid.top()), mid.max);
        self.top_bar(ui, top);
        self.tabs(ui, Rect::from_min_size(right.min, vec2(right.width(), 40.0)));
        self.crumbs(ui, Rect::from_min_size(right.min + vec2(0.0, 48.0), vec2(right.width(), 28.0)));
        self.rows(ui, Rect::from_min_max(right.min + vec2(0.0, 84.0), right.max));
        self.chart(ui, left);
        let front = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("sparks")));
        let pulse = self.paint_sparks(&front);
        self.bottom(ui, foot, pulse);
        // "Updating, 40%" and "Scanned 5 min ago"
        ctx.request_repaint_after(std::time::Duration::from_secs(if self.scan.is_some() { 1 } else { 30 }));
    }

    fn raw_input_hook(&mut self, _: &Context, raw: &mut RawInput) {
        if let Some(d) = &mut self.demo {
            raw.events.append(&mut d.events);
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if let Some(s) = &self.scan {
            s.progress.stop.store(true, Ordering::Relaxed);
        }
    }
}
