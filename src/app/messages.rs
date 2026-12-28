//! What the threads report back.
use super::*;

impl App {
    pub(super) fn messages(&mut self, ctx: &Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Scanned(tree, ok) => self.scanned(ctx, &tree, ok),
                Msg::Judged(tree, verdicts, all) => self.judged(ctx, &tree, verdicts, all),
                Msg::Trashed { tree, root, done, errors } => self.trashed(ctx, tree, root, done, errors),
                Msg::Restored { tree, done, errors } => self.restored(ctx, tree, done, errors),
                Msg::Weighed(root, weight) => {
                    for d in self.drives.iter_mut().filter(|d| d.root == root) {
                        d.trash = Some(weight);
                        (d.free, d.total) = trash::space(&root);
                    }
                }
                Msg::Emptied(root, result) => self.emptied(ctx, &root, result),
            }
        }
    }

    fn scanned(&mut self, ctx: &Context, tree: &Shared, ok: bool) {
        if !self.scan.as_ref().is_some_and(|s| Arc::ptr_eq(&s.tree, tree)) {
            return;
        }
        let Some(scan) = self.scan.take() else { return };
        if !ok {
            self.say("The scan failed. Check that the drive is connected and scan again", false, true);
        } else if !scan.first {
            self.swap(ctx, scan);
        } else {
            self.when = unix_now();
            if self.here == 0 && self.view == View::Folder && self.search.is_empty() {
                self.view = View::Safe;
            }
            self.judge(ctx);
            self.rings.reveal(ctx.input(|i| i.time));
            self.refresh(ctx);
            let bad = scan.progress.unreadable.load(Ordering::Relaxed);
            if bad > 0 {
                self.say(format!("Scan done. {} folders belong to the system and could not be read", count(bad)), false, false);
            }
        }
    }

    fn judged(&mut self, ctx: &Context, tree: &Shared, verdicts: Verdicts, all: bool) {
        if !Arc::ptr_eq(tree, &self.tree) {
            return;
        }
        let first = self.verdicts.is_empty();
        self.verdicts = verdicts;
        self.judging = !all;
        if self.view == View::Safe && first {
            self.refresh(ctx);
        } else if self.view == View::Safe {
            self.list();
        }
    }

    fn trashed(&mut self, ctx: &Context, tree: Shared, root: PathBuf, done: Vec<(u32, Trashed)>, errors: Vec<String>) {
        self.busy = None;
        let size: u64 = {
            let t = tree.lock().unwrap();
            done.iter().map(|d| t.get(d.0).size).sum()
        };
        if Arc::ptr_eq(&tree, &self.tree) {
            for (id, _) in &done {
                self.burst(ctx, *id);
            }
            self.picked.clear();
            self.leave_gone(ctx);
            self.verdicts.count_inside(&self.tree.lock().unwrap());
            self.refresh(ctx);
        } else if root == self.root() {
            // A new scan took the place of the old one just now.
            {
                let (old, mut new) = (tree.lock().unwrap(), self.tree.lock().unwrap());
                for id in done.iter().filter_map(|d| new.at(&old.path(d.0))).collect::<Vec<_>>() {
                    new.set_gone(id, true);
                }
                self.verdicts.count_inside(&new);
            }
            self.picked.clear();
            self.leave_gone(ctx);
            self.list();
            self.save();
        }
        let mut text = String::new();
        if !done.is_empty() {
            text = format!("{} in the {BIN}, {}. ", things(done.len()), human(size));
        }
        text += &errors.join(". ");
        self.say(text.trim_end_matches(". "), !done.is_empty(), !errors.is_empty());
        if root == self.root() {
            self.trash_changed(ctx, size as i64, done.len() as i64);
        }
        if let Some(s) = &mut self.scan {
            let t = tree.lock().unwrap();
            s.gone.extend(done.iter().map(|d| t.path(d.0)));
        }
        if !done.is_empty() {
            self.undo = Some(Undo { tree, root, items: done });
        }
    }

    fn restored(&mut self, ctx: &Context, tree: Shared, done: Vec<u32>, errors: Vec<String>) {
        self.busy = None;
        let (size, root) = {
            let t = tree.lock().unwrap();
            (done.iter().map(|&i| t.get(i).size).sum::<u64>(), t.path(0))
        };
        if !Arc::ptr_eq(&tree, &self.tree) && root == self.root() {
            // Thrown away before the last scan, so that one doesn't know it.
            {
                let (old, mut new) = (tree.lock().unwrap(), self.tree.lock().unwrap());
                done.iter().for_each(|&i| new.graft(&old, i));
            }
            self.save();
        }
        if let Some(s) = &mut self.scan {
            let t = tree.lock().unwrap();
            done.iter().for_each(|&i| {
                s.gone.remove(&t.path(i));
            });
            s.back.extend(done.iter().map(|&i| (tree.clone(), i)));
        }
        self.verdicts.count_inside(&self.tree.lock().unwrap());
        self.refresh(ctx);
        let text = if errors.is_empty() { "Everything is back in its place".into() } else { errors.join(". ") };
        self.say(text, false, !errors.is_empty());
        if root == self.root() {
            self.trash_changed(ctx, -(size as i64), -(done.len() as i64));
        }
    }

    fn emptied(&mut self, ctx: &Context, root: &Path, result: Result<(), String>) {
        self.busy = None;
        if self.undo.as_ref().is_some_and(|u| u.root == root) {
            self.undo = None;
        }
        let before = self.drives.iter().find(|d| d.root == root).map_or(0, |d| d.free);
        let now = trash::space(root).0;
        match result {
            Ok(()) => self.say(format!("The {BIN} is empty. You got {} back", human(now.saturating_sub(before))), false, false),
            Err(e) => self.say(e, false, true),
        }
        self.weigh(ctx);
    }
}
