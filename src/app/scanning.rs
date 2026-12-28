//! Reading a drive, and judging what was found.
use super::*;

impl App {
    pub(super) fn open_drive(&mut self, ctx: &Context, i: usize) {
        if let Some(s) = self.scan.take() {
            s.progress.stop.store(true, Ordering::Relaxed);
        }
        self.cur = i;
        let root = self.root();
        self.confirm = false;
        self.note = None;
        self.guard = Arc::new(Guard::now());
        self.weigh(ctx);
        match Tree::load(&scan::cache_file(&root)) {
            Some((t, when)) if t.path(0) == root => {
                let known = Verdicts::load(&t, &self.guard, &safe_file(&root));
                self.show(ctx, Arc::new(Mutex::new(t)), when, View::Safe, known);
                if unix_now() - when > FRESH {
                    self.start_scan(ctx, true);
                }
            }
            _ => {
                self.show(ctx, Arc::new(Mutex::new(Tree::new(&root))), 0, View::Folder, Verdicts::default());
                self.start_scan(ctx, false);
            }
        }
    }

    pub(super) fn show(&mut self, ctx: &Context, tree: Shared, when: i64, view: View, known: Verdicts) {
        self.tree = tree;
        self.when = when;
        self.here = 0;
        self.picked.clear();
        self.search.clear();
        self.view = view;
        self.verdicts = known;
        self.judging = false;
        if when > 0 {
            self.judge(ctx);
        }
        self.rings.reset(ctx.input(|i| i.time));
        self.refresh(ctx);
        ctx.request_repaint();
    }

    /// Checks on the disk which caches are safe right now. What was known stays in sight until then.
    pub(super) fn judge(&mut self, ctx: &Context) {
        self.judging = true;
        let quick = self.verdicts.is_empty();
        let (tree, root, tx, again) = (self.tree.clone(), self.root(), self.tx.clone(), ctx.clone());
        self.work(ctx, move || {
            let guard = Guard::now();
            let list = safety::candidates(&tree.lock().unwrap(), &guard);
            let v = safety::judge(list, unix_now(), |v| {
                if quick {
                    let mut v = v.clone();
                    v.count_inside(&tree.lock().unwrap());
                    let _ = tx.send(Msg::Judged(tree.clone(), v, false));
                    again.request_repaint();
                }
            });
            let mut v = v;
            {
                let t = tree.lock().unwrap();
                v.count_inside(&t);
                let _ = v.save(&t, &safe_file(&root));
            }
            Msg::Judged(tree, v, true)
        });
    }

    pub(super) fn weigh(&mut self, ctx: &Context) {
        let root = self.root();
        let d = &mut self.drives[self.cur];
        (d.free, d.total) = trash::space(&root);
        self.work(ctx, move || Msg::Weighed(root.clone(), trash::contents(&root)));
    }

    /// The trash got this much bigger or smaller. Saves counting everything in it again.
    pub(super) fn trash_changed(&mut self, ctx: &Context, size: i64, n: i64) {
        let root = self.root();
        let d = &mut self.drives[self.cur];
        (d.free, d.total) = trash::space(&root);
        match &mut d.trash {
            Some(t) => *t = (t.0.saturating_add_signed(size), t.1.saturating_add_signed(n as isize)),
            None => self.weigh(ctx),
        }
    }

    pub(super) fn start_scan(&mut self, ctx: &Context, quiet: bool) {
        let root = self.root();
        let first = self.when == 0;
        let tree = Arc::new(Mutex::new(Tree::new(&root)));
        let progress = Arc::new(Progress::default());
        if first {
            self.show(ctx, tree.clone(), 0, View::Folder, Verdicts::default());
            self.note = None;
            self.confirm = false;
        }
        self.scan = Some(Scan { tree: tree.clone(), progress: progress.clone(), first, gone: BTreeSet::new(), back: vec![] });
        self.work(ctx, move || {
            let ok = scan::scan(&root, &tree, &progress, quiet);
            if ok {
                let _ = tree.lock().unwrap().save(&scan::cache_file(&root), unix_now());
            }
            Msg::Scanned(tree, ok)
        });
    }

    pub(super) fn stop_scan(&mut self) {
        if let Some(s) = self.scan.take() {
            s.progress.stop.store(true, Ordering::Relaxed);
            self.say("Scan stopped", false, false);
        }
    }

    pub(super) fn save(&self) {
        let (tree, root, when) = (self.tree.clone(), self.root(), self.when);
        std::thread::spawn(move || tree.lock().unwrap().save(&scan::cache_file(&root), when));
    }

    /// Whether there is nothing but a half-read drive to look at.
    pub(super) fn reading(&self) -> bool {
        self.scan.as_ref().is_some_and(|s| s.first)
    }

    /// Puts a finished scan in the place of the old one, without changing what you were looking at.
    pub(super) fn swap(&mut self, ctx: &Context, s: Scan) {
        let before = std::mem::replace(&mut self.tree, s.tree);
        {
            let (old, mut new) = (before.lock().unwrap(), self.tree.lock().unwrap());
            for id in s.gone.iter().filter_map(|p| new.at(p)).collect::<Vec<_>>() {
                new.set_gone(id, true);
            }
            for (tree, id) in &s.back {
                // The one that is locked already can't be locked again.
                if Arc::ptr_eq(tree, &before) {
                    new.graft(&old, *id);
                } else {
                    new.graft(&tree.lock().unwrap(), *id);
                }
            }
            let mut at = self.here;
            while new.at(&old.path(at)).is_none() && old.get(at).parent != NONE {
                at = old.get(at).parent;
            }
            self.here = new.at(&old.path(at)).unwrap_or(0);
            self.picked = self.picked.iter().filter_map(|&i| new.at(&old.path(i))).collect();
            self.verdicts = self.verdicts.moved_to(&old, &new);
        }
        let changed = !s.gone.is_empty() || !s.back.is_empty();
        self.when = unix_now();
        self.rings.still_at(self.here);
        self.over_row = None;
        self.cursor = None;
        self.list();
        if changed {
            self.save();
        }
        self.judge(ctx);
    }
}
