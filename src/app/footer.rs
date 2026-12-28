//! The bar with the verdict and the buttons.
use super::*;

impl App {
    pub(super) fn bottom(&mut self, ui: &mut Ui, rect: Rect, pulse: f32) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(
            rect,
            14,
            blend(PANEL, CORAL, 0.10 * ctx.animate_bool_with_time(ui.scope_id().with("warn"), self.confirm, 0.2)),
        );
        let y = rect.center().y;
        let mut right = rect.right() - 12.0;
        let mut place = |ui: &Ui, label: &str| {
            let w = button_width(ui, label);
            let r = Rect::from_min_max(pos2(right - w, y - 21.0), pos2(right, y + 21.0));
            right = r.left() - 10.0;
            r
        };
        let free = self.busy.is_none() && !self.reading();
        let trashed = self.drives[self.cur].trash.unwrap_or((0, 0));
        let (big, small);
        if self.confirm {
            let r = place(ui, "Delete for good");
            if button(ui, r, "Delete for good", Kind::Danger, free, 0.0).clicked() {
                self.empty(&ctx);
            }
            let r = place(ui, "Keep it");
            if button(ui, r, "Keep it", Kind::Plain, true, 0.0).clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.confirm = false;
            }
            big = format!("Delete {} for good?", human(trashed.0));
            small = format!(
                "{} in the {BIN} of {}. You can't get this back afterwards",
                things(trashed.1),
                self.drives[self.cur].name
            );
        } else {
            let label = format!("Move to {BIN}");
            let r = place(ui, &label);
            self.target = r.center();
            if button(ui, r, &label, Kind::Danger, self.can_trash(), pulse).clicked() {
                self.throw(&ctx);
            }
            if trashed.1 > 0 {
                let label = format!("Empty {BIN} ({})", human(trashed.0));
                let r = place(ui, &label);
                if button(ui, r, &label, Kind::Plain, free, 0.0).clicked() {
                    self.confirm = true;
                    self.note = None;
                }
            }
            if let Some(b) = self.busy {
                (big, small) = (b.to_owned(), String::new());
            } else if !self.picked.is_empty() {
                let r = place(ui, "Clear");
                if button(ui, r, "Clear", Kind::Quiet, true, 0.0).clicked() {
                    self.picked.clear();
                }
                let t = self.tree.lock().unwrap();
                let ids = t.outermost(&self.picked);
                big = format!("{} picked, {}", things(ids.len()), human(ids.iter().map(|&i| t.get(i).size).sum()));
                let risky = t.top(ids.into_iter().filter(|&i| self.verdicts.safe(&t, i).is_none()).collect(), usize::MAX);
                small = match risky.first() {
                    None => "All of this comes back by itself, and you can undo it".into(),
                    Some(&i) => {
                        let why =
                            safety::risks(&self.guard, &t.path(i), t.get(i), self.verdicts.not_yet.get(&i), self.now).remove(0);
                        if risky.len() == 1 {
                            format!("Careful: {why}")
                        } else {
                            format!("Careful, {} to check first. {why}", things(risky.len()))
                        }
                    }
                };
            } else if let Some(n) = &self.note {
                (big, small) = (
                    n.text.clone(),
                    if n.undo { format!("The space comes free when you empty the {BIN}") } else { String::new() },
                );
                if n.undo && self.undo.is_some() {
                    let r = place(ui, "Undo");
                    if button(ui, r, "Undo", Kind::Plain, free, 0.0).clicked() {
                        self.put_back(&ctx);
                    }
                }
            } else if self.reading() {
                big = "Looking through the drive".into();
                small = "You can look around already. Throwing away works when it is done".into();
            } else {
                big = "Tick what can go".into();
                small = "Click a folder or a ring to look inside".into();
            }
        }
        let x = rect.left() + 20.0;
        let bad = self.note.as_ref().is_some_and(|n| n.bad) && self.picked.is_empty() && !self.confirm;
        let room = right - x;
        let p = ui.painter();
        let g = fit(p, &big, &semi(16.0), TEXT, room);
        let whole = g.size().x < room - 1.0 && !g.text().contains('…');
        let top = if small.is_empty() { y - g.size().y / 2.0 } else { y - 21.0 };
        let r = Rect::from_min_size(pos2(x, top), g.size());
        p.galley_with_override_text_color(r.min, g, if bad { blend(CORAL, TEXT, 0.35) } else { TEXT });
        p.galley(pos2(x, y + 3.0), fit(p, &small, &body(13.5), MUTED, room), MUTED);
        if !whole {
            ui.interact(r, ui.scope_id().with("whole"), Sense::hover()).on_hover_text(big);
        }
    }
}

/// What a slice or row says when the mouse rests on it.
pub(super) fn explain(ui: &mut Ui, guard: &Guard, t: &Tree, v: &Verdicts, id: u32, now: i64) {
    ui.set_max_width(360.0);
    ui.spacing_mut().item_spacing.y = 6.0;
    let n = t.get(id);
    let line = |ui: &mut Ui, s: &str, font: FontId, c: Color32| {
        ui.add(Label::new(RichText::new(s).font(font).color(c)).wrap());
    };
    let name: String = t.name(id).to_string_lossy().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    line(ui, &format!("{name}, {}", human(n.size)), semi(15.0), TEXT);
    if let Some(s) = v.safe(t, id) {
        line(ui, "Safe to delete", medium(14.0), color(branch(1)));
        line(ui, s.long(), body(14.0), TEXT);
        return;
    }
    line(ui, "Check first", medium(14.0), color(branch(2)));
    for r in safety::risks(guard, &t.path(id), n, v.not_yet.get(&id), now) {
        line(ui, &r, body(14.0), TEXT);
    }
    if let Some(&safe) = v.inside.get(&id) {
        line(ui, &format!("{} inside is safe. See Safe to delete.", human(safe)), body(14.0), MUTED);
    }
}
