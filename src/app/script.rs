//! What the scripted check may do.
use super::*;

impl App {
    pub fn demo_open(&mut self, ctx: &Context, name: &str) {
        let id = self.demo_find(name);
        self.go(ctx, id);
    }

    pub fn demo_pick(&mut self, name: &str) {
        let id = self.demo_find(name);
        self.toggle(id);
    }

    pub(super) fn demo_find(&self, name: &str) -> u32 {
        let t = self.tree.lock().unwrap();
        t.find(name).first().copied().unwrap_or(0)
    }

    pub fn demo_do(&mut self, ctx: &Context, what: &str) {
        match what {
            "trash" => self.throw(ctx),
            "undo" => self.put_back(ctx),
            "ask" => self.confirm = true,
            "empty" => self.empty(ctx),
            "up" => self.go(ctx, 0),
            "big" => self.set_view(ctx, View::Biggest),
            "safe" => self.set_view(ctx, View::Safe),
            "scan" => self.start_scan(ctx, false),
            _ => {
                if let Some(s) = what.strip_prefix("search ") {
                    self.search = s.into();
                    self.refresh(ctx);
                }
            }
        }
    }

    pub fn state(&self) -> String {
        let t = self.tree.lock().unwrap();
        let picked: Vec<_> = self.picked.iter().map(|&i| t.name(i).to_string_lossy()).collect();
        format!(
            "{} in total, in {:?}, {} rows, picked {picked:?}, trash {:?}",
            t.get(0).size,
            t.name(self.here),
            self.rows.len(),
            self.drives[self.cur].trash
        )
    }

    pub fn filled(&self) -> bool {
        !self.rows.is_empty()
    }

    pub fn idle(&self) -> bool {
        !self.reading() && self.busy.is_none() && !self.judging
    }
}
