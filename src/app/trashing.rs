//! Throwing away, putting back and emptying the trash.
use super::*;

impl App {
    pub(super) fn can_trash(&self) -> bool {
        !self.picked.is_empty() && !self.reading() && self.busy.is_none()
    }

    pub(super) fn throw(&mut self, ctx: &Context) {
        if !self.can_trash() {
            return;
        }
        self.busy = Some("Throwing away…");
        self.note = None;
        let (tree, root, picked, when) = (self.tree.clone(), self.root(), self.picked.clone(), self.when);
        let safe: BTreeSet<u32> = self.verdicts.safe.keys().copied().collect();
        self.work(ctx, move || {
            let todo: Vec<_> = {
                let t = tree.lock().unwrap();
                t.outermost(&picked).into_iter().map(|id| (id, t.path(id))).collect()
            };
            let (mut done, mut errors) = (vec![], vec![]);
            let mut busy = Busy::now();
            for (id, path) in todo {
                busy.refresh();
                // It, or the folder around it, was called safe a while ago; make sure it still is.
                let cache = {
                    let t = tree.lock().unwrap();
                    std::iter::successors(Some(id), |&i| Some(t.get(i).parent).filter(|&p| p != NONE))
                        .find(|i| safe.contains(i))
                        .map(|i| t.path(i))
                };
                if let Some(cache) = cache
                    && let Err(why) = safety::proven(&cache, unix_now(), &mut busy)
                {
                    errors.push(format!("{} stays: {why}", path.file_name().unwrap_or_default().to_string_lossy()));
                    continue;
                }
                match trash::put(&root, &path, &mut busy) {
                    Ok(x) => {
                        tree.lock().unwrap().set_gone(id, true);
                        done.push((id, x));
                    }
                    Err(e) => {
                        if std::fs::symlink_metadata(&path).is_err() {
                            tree.lock().unwrap().set_gone(id, true);
                        }
                        errors.push(e);
                    }
                }
            }
            let _ = tree.lock().unwrap().save(&scan::cache_file(&root), when);
            Msg::Trashed { tree, root, done, errors }
        });
    }

    pub(super) fn put_back(&mut self, ctx: &Context) {
        if self.busy.is_some() || self.reading() {
            return;
        }
        let Some(u) = self.undo.take() else { return };
        self.busy = Some("Putting it back…");
        self.note = None;
        let (when, current) = (self.when, Arc::ptr_eq(&u.tree, &self.tree));
        self.work(ctx, move || {
            let (mut done, mut errors) = (vec![], vec![]);
            for (id, x) in u.items {
                match trash::restore(&x) {
                    Ok(()) => {
                        u.tree.lock().unwrap().set_gone(id, false);
                        done.push(id);
                    }
                    Err(e) => errors.push(e),
                }
            }
            if current {
                let _ = u.tree.lock().unwrap().save(&scan::cache_file(&u.root), when);
            }
            Msg::Restored { tree: u.tree, done, errors }
        });
    }

    pub(super) fn empty(&mut self, ctx: &Context) {
        self.confirm = false;
        self.busy = Some("Emptying…");
        self.note = None;
        let root = self.root();
        let n = self.drives[self.cur].trash.map_or(0, |t| t.1);
        self.work(ctx, move || Msg::Emptied(root.clone(), trash::empty(&root, n)));
    }
}
