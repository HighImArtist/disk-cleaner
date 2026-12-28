//! The rings.
use super::*;

impl App {
    /// The colour a row has in the chart: that of the slice it sits in.
    pub(super) fn chip(&self, t: &Tree, mut id: u32) -> [f32; 3] {
        while id != NONE {
            if let Some(&i) = self.chips.get(&id) {
                return branch(i);
            }
            id = t.get(id).parent;
        }
        [120.0, 126.0, 140.0]
    }

    pub(super) fn picked_size(&self) -> u64 {
        if self.picked.is_empty() {
            return 0;
        }
        let t = self.tree.lock().unwrap();
        t.outermost(&self.picked).iter().map(|&i| t.get(i).size).sum()
    }

    pub(super) fn chart(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let resp = ui.interact(rect, ui.scope_id().with("rings"), Sense::click());
        resp.widget_info(|| {
            WidgetInfo::labeled(accesskit::Role::Image, true, "Ring chart. The list beside it shows the same folders")
        });
        let hit = resp.hover_pos().and_then(|p| self.rings.hit(p));
        let on_arc = match hit {
            Some(Hit::Arc(id)) => Some(id),
            _ => None,
        };
        let over = on_arc.or(self.over_row);
        let mut open = None;
        let part = self.scan.as_ref().filter(|s| s.first).map(|s| self.scanned_part(s));
        {
            let tree = self.tree.clone();
            let t = tree.lock().unwrap();
            self.rings.paint(
                ui.painter(),
                rect,
                &t,
                &self.picked,
                over,
                part,
                (self.view == View::Safe && !(self.judging && self.verdicts.is_empty()) && self.search.trim().is_empty())
                    .then_some(&self.verdicts),
                self.still,
            );
            let shown = over.unwrap_or(self.here);
            let n = t.get(shown);
            let (c, hole) = (self.rings.center, self.rings.hole);
            let up = t.get(self.here).parent;
            let in_middle = matches!(hit, Some(Hit::Middle)) && up != NONE;
            let glow = ctx.animate_bool_with_time(resp.id.with("middle"), in_middle, 0.12);
            let p = ui.painter();
            p.circle_filled(c, hole - 5.0, blend(BG, RAISED, 0.35 + glow * 0.65));
            // Counting instead of jumping, except when it only follows the mouse.
            let safe_view = over.is_none() && self.view == View::Safe && self.search.trim().is_empty();
            let full = if safe_view { self.verdicts.inside.get(&0).copied().unwrap_or(0) } else { n.size };
            let size = if over.is_none() && !self.still {
                ctx.animate_value_with_time(resp.id.with("size"), full as f32, 0.45) as u64
            } else {
                full
            };
            text(p, c - vec2(0.0, 4.0), Align2::CENTER_CENTER, human(size), semi((hole * 0.34).clamp(20.0, 34.0)), TEXT);
            let name = if safe_view {
                "Safe to delete".into()
            } else if shown == 0 {
                self.drives[self.cur].name.clone()
            } else {
                t.name(shown).to_string_lossy().into_owned()
            };
            let g = fit(p, &name, &medium(14.0), TEXT, hole * 1.5);
            p.galley(c - vec2(g.size().x / 2.0, hole * 0.46), g, TEXT);
            let below = if over.is_some() {
                format!(
                    "{:.0}% of {}",
                    100.0 * n.size as f64 / t.get(self.here).size.max(1) as f64,
                    if self.here == 0 { "the drive's files" } else { "this folder" }
                )
            } else if safe_view && up == NONE {
                format!("of {}", human(n.size))
            } else if up != NONE {
                "Go back".into()
            } else {
                String::new()
            };
            text(p, c + vec2(0.0, hole * 0.36), Align2::CENTER_CENTER, below, body(13.0), blend(MUTED, TEXT, glow));
            if let Some(id) = on_arc {
                resp.clone().on_hover_ui_at_pointer(|ui| explain(ui, &self.guard, &t, &self.verdicts, id, self.now));
            }
            match hit {
                Some(Hit::Middle) if up != NONE => open = Some(up),
                Some(Hit::Arc(id)) if t.get(id).is_dir => open = Some(id),
                Some(Hit::Arc(id)) => open = Some(t.get(id).parent).filter(|&p| p != self.here),
                _ => {}
            }
        }
        if let Some(id) = open {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
            if resp.clicked() {
                self.go(&ctx, id);
            }
        }
        // Right click on a slice picks it, without having to look it up in the list.
        if let Some(id) = on_arc
            && resp.secondary_clicked()
        {
            self.toggle(id);
        }
    }
}
