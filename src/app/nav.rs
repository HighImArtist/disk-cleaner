//! Moving around the tree and listing what to show.
use super::*;

impl App {
    /// If the open folder was thrown away, go up to one that is still there.
    pub(super) fn leave_gone(&mut self, ctx: &Context) {
        let up = {
            let t = self.tree.lock().unwrap();
            let mut at = self.here;
            while t.is_gone(at) && at != 0 {
                at = t.get(at).parent;
            }
            at
        };
        if up != self.here {
            self.go(ctx, up);
        }
    }

    pub(super) fn go(&mut self, ctx: &Context, id: u32) {
        self.here = id;
        self.view = View::Folder;
        self.search.clear();
        self.rings.open(id, ctx.input(|i| i.time));
        self.refresh(ctx);
    }

    pub(super) fn set_view(&mut self, ctx: &Context, v: View) {
        self.view = v;
        self.search.clear();
        self.refresh(ctx);
    }

    pub(super) fn refresh(&mut self, ctx: &Context) {
        self.rows_at = ctx.input(|i| i.time);
        self.cursor = None;
        self.scroll_to = Some(0.0);
        self.over_row = None;
        self.list();
    }

    pub(super) fn list(&mut self) {
        let t = self.tree.lock().unwrap();
        self.rows = match self.view {
            _ if !self.search.trim().is_empty() => t.find(self.search.trim()),
            View::Folder => t.folder(self.here),
            View::Biggest => t.biggest(),
            View::Safe => t.top(self.verdicts.safe.keys().copied().filter(|&i| !t.is_gone(i)).collect(), 400),
        };
        self.chips = t.kids(self.here).enumerate().map(|(i, k)| (k, i)).collect();
        self.rows_old = false;
    }

    pub(super) fn toggle(&mut self, id: u32) {
        if self.reading() || self.busy.is_some() {
            return;
        }
        let t = self.tree.lock().unwrap();
        if id == 0 || t.is_gone(id) || self.picked.iter().any(|&p| t.is_inside(id, p)) {
            return;
        }
        if !self.picked.remove(&id) {
            self.picked.retain(|&p| !t.is_inside(p, id));
            self.picked.insert(id);
        }
        drop(t);
        self.confirm = false;
        self.note = None;
    }

    pub(super) fn keys(&mut self, ctx: &Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ctx.memory_mut(|m| m.request_focus(Id::unique("search")));
        }
        if !self.search.is_empty() && !self.confirm && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.search.clear();
            self.refresh(ctx);
        }
        if ctx.memory(|m| m.has_focus(Id::unique("search"))) {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
            self.put_back(ctx);
        }
        if ctx.memory(|m| m.focused().is_some()) {
            return; // a control reached with Tab gets the keys
        }
        let down = |k| ctx.input(|i| i.key_pressed(k));
        let step = down(Key::ArrowDown) as i64 - down(Key::ArrowUp) as i64;
        if step != 0 && !self.rows.is_empty() {
            let c = self.cursor.map_or(0, |c| (c as i64 + step).clamp(0, self.rows.len() as i64 - 1) as usize);
            self.cursor = Some(c);
            let (y, (top, height)) = (c as f32 * ROW, self.scroll);
            if y < top {
                self.scroll_to = Some(y);
            } else if y + ROW > top + height {
                self.scroll_to = Some(y + ROW - height);
            }
        }
        let at = self.cursor.and_then(|c| self.rows.get(c).copied());
        if let Some(id) = at {
            if down(Key::Space) {
                self.toggle(id);
            }
            let dir = self.tree.lock().unwrap().get(id).is_dir;
            if dir && (down(Key::Enter) || down(Key::ArrowRight)) {
                self.go(ctx, id);
            }
        }
        // Mac laptops have no Delete key; there it is Command and Backspace.
        if cfg!(target_os = "macos") && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Backspace)) {
            self.throw(ctx);
            return;
        }
        if down(Key::Backspace) || down(Key::ArrowLeft) {
            let up = self.tree.lock().unwrap().get(self.here).parent;
            if up != NONE {
                self.go(ctx, up);
            }
        }
        if down(Key::Delete) {
            self.throw(ctx);
        }
    }
}
