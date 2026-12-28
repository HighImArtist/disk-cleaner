//! The drive bar, the tabs and the path above the list.
use super::*;

impl App {
    pub(super) fn top_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let mut open = None;
        // With many drives each gets less room; the button and the text on the right need about 330.
        let w = ((rect.width() - 330.0) / self.drives.len().max(1) as f32 - 10.0).clamp(64.0, 196.0);
        for (i, d) in self.drives.iter().enumerate() {
            let r = Rect::from_min_size(rect.min + vec2(i as f32 * (w + 10.0), 0.0), vec2(w, rect.height()));
            let resp = ui.interact(r, ui.scope_id().with(("drive", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| {
                WidgetInfo::selected(accesskit::Role::Tab, true, i == self.cur, format!("{} {} free", d.name, human(d.free)))
            });
            let on = ctx.animate_bool_with_time(resp.id.with("on"), i == self.cur, 0.2);
            let over = ctx.animate_bool_with_time(resp.id.with("over"), resp.hovered(), 0.12);
            let p = ui.painter();
            p.rect_filled(r, 12, blend(blend(BG, PANEL, 0.5 + over * 0.5), RAISED, on));
            let mut room = w - 28.0;
            if w >= 150.0 {
                let free = text(
                    p,
                    r.right_top() + vec2(-14.0, 12.0),
                    Align2::RIGHT_TOP,
                    format!("{} free", human(d.free)),
                    body(14.0),
                    blend(MUTED, TEXT, on),
                );
                room -= free.width() + 8.0;
            }
            let color_now = blend(MUTED, TEXT, on.max(over));
            p.galley(r.left_top() + vec2(14.0, 11.0), fit(p, &d.name, &semi(16.0), color_now, room), color_now);
            let bar = Rect::from_min_max(pos2(r.left() + 14.0, r.bottom() - 15.0), pos2(r.right() - 14.0, r.bottom() - 10.0));
            p.rect_filled(bar, 3, HOVER);
            let used = 1.0 - d.free as f32 / d.total.max(1) as f32;
            let used = ctx.animate_value_with_time(resp.id.with("used"), used, if self.still { 0.0 } else { 0.7 });
            // The part that would come free lights up while picking.
            let trashed = d.trash.map_or(0, |t| t.0);
            let extra = if i == self.cur { self.picked_size() + trashed } else { trashed };
            let extra = (extra as f32 / d.total.max(1) as f32).min(used);
            let extra = ctx.animate_value_with_time(resp.id.with("extra"), extra, 0.25);
            let at = |f: f32| bar.left() + bar.width() * f;
            p.rect_filled(Rect::from_min_max(bar.min, pos2(at(used - extra), bar.max.y)), 3, blend(MUTED, color(branch(0)), on));
            if extra * bar.width() > 0.5 {
                p.rect_filled(Rect::from_min_max(pos2(at(used - extra), bar.min.y), pos2(at(used), bar.max.y)), 3, CORAL);
            }
            focus_ring(ui, &resp, r, 12);
            if resp.clicked() && i != self.cur && self.busy.is_none() {
                open = Some(i);
            }
        }
        let scanning = self.scan.is_some();
        let label = if scanning { "Stop" } else { "Scan again" };
        let bw = button_width(ui, label);
        let b = Rect::from_min_max(pos2(rect.right() - bw, rect.center().y - 20.0), pos2(rect.right(), rect.center().y + 20.0));
        if button(ui, b, label, Kind::Plain, self.busy.is_none(), 0.0).clicked() {
            if scanning { self.stop_scan() } else { self.start_scan(&ctx, false) }
        }
        let info = if let Some(s) = &self.scan {
            let files = count(s.progress.files.load(Ordering::Relaxed));
            match self.scanned_part(s) {
                p if !s.first => format!("Updating, {:.0}%", p * 100.0),
                p if p > 0.0 => format!("Scanning, {:.0}%, {files} files", p * 100.0),
                _ => format!("Scanning, {files} files"),
            }
        } else if self.when > 0 {
            match self.now - self.when {
                ..60 => "Scanned just now".into(),
                s @ 60..3600 => format!("Scanned {} min ago", s / 60),
                s @ 3600..86400 => format!("Scanned {} h ago", s / 3600),
                _ => format!("Scanned {}", ago(self.when, self.now)),
            }
        } else {
            String::new()
        };
        text(ui.painter(), pos2(b.left() - 16.0, rect.center().y), Align2::RIGHT_CENTER, info, body(14.0), MUTED);
        if let Some(i) = open {
            self.open_drive(&ctx, i);
        }
    }

    /// How far the scan is, going by what the drive (or the last scan) says there is. 0 when unknown.
    pub(super) fn scanned_part(&self, s: &Scan) -> f32 {
        let d = &self.drives[self.cur];
        let all = if !s.first {
            self.tree.lock().unwrap().get(0).size
        } else if d.whole {
            d.total.saturating_sub(d.free)
        } else {
            return 0.0;
        };
        let now = s.tree.lock().unwrap().get(0).size;
        (now as f32 / all.max(1) as f32).min(0.99)
    }

    pub(super) fn tabs(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let searching = !self.search.trim().is_empty();
        let mut x = rect.left();
        let mut set = None;
        for (v, name) in [(View::Safe, "Safe to delete"), (View::Folder, "Folders"), (View::Biggest, "Biggest files")] {
            let r = Rect::from_min_size(pos2(x, rect.top()), vec2(button_width(ui, name) - 4.0, rect.height()));
            x = r.right() + 6.0;
            let resp = ui.interact(r, ui.scope_id().with(name), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let active = self.view == v && !searching;
            resp.widget_info(|| WidgetInfo::selected(accesskit::Role::Tab, true, active, name));
            let on = ctx.animate_bool_with_time(resp.id.with("on"), active, 0.16);
            let over = ctx.animate_bool_with_time(resp.id.with("over"), resp.hovered(), 0.12);
            ui.painter().rect_filled(r, 10, blend(blend(BG, RAISED, over), Color32::from_rgb(0xdf, 0xe4, 0xee), on));
            text(ui.painter(), r.center(), Align2::CENTER_CENTER, name, medium(15.0), blend(TEXT, INK, on));
            focus_ring(ui, &resp, r, 10);
            if resp.clicked() {
                set = Some(v);
            }
        }
        let r = Rect::from_min_max(pos2((x + 8.0).max(rect.right() - 210.0), rect.top()), rect.max);
        ui.painter().rect_filled(r, 10, PANEL);
        magnifier(ui.painter(), pos2(r.left() + 18.0, r.center().y), MUTED);
        let edit = TextEdit::singleline(&mut self.search)
            .id(Id::unique("search"))
            .hint_text(RichText::new("Search").color(MUTED))
            .frame(Frame::NONE)
            .align(Align2::LEFT_CENTER);
        let inner = Rect::from_min_max(pos2(r.left() + 34.0, r.top() + 2.0), pos2(r.right() - 10.0, r.bottom() - 2.0));
        let e = ui.put(inner, edit);
        focus_ring(ui, &e, r, 10);
        if e.changed() {
            self.refresh(&ctx);
        }
        if let Some(v) = set {
            self.set_view(&ctx, v);
        }
    }

    /// Where you are, each part clickable.
    pub(super) fn crumbs(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let y = rect.center().y;
        let say = |ui: &Ui, s: String| {
            text(ui.painter(), pos2(rect.left() + 2.0, y), Align2::LEFT_CENTER, s, body(14.0), MUTED);
        };
        if !self.search.trim().is_empty() {
            let n = self.rows.len();
            let more = if n == 300 {
                "The 300 biggest with"
            } else if n == 0 {
                "Nothing over 1 MB with"
            } else {
                "Everything over 1 MB with"
            };
            return say(ui, format!("{more} “{}” in the name", self.search.trim()));
        }
        match self.view {
            View::Biggest => return say(ui, format!("The biggest files on {}, from every folder", self.drives[self.cur].name)),
            View::Safe => {
                say(
                    ui,
                    if self.judging {
                        "Programs make these again by themselves. Checking again…"
                    } else {
                        "Programs make these again by themselves"
                    }
                    .into(),
                );
                let left: Vec<u32> = self.rows.iter().copied().filter(|r| !self.picked.contains(r)).collect();
                if !left.is_empty() && self.busy.is_none() {
                    let size: u64 = {
                        let t = self.tree.lock().unwrap();
                        left.iter().map(|&i| t.get(i).size).sum()
                    };
                    let label = format!("Tick all ({})", human(size));
                    let r =
                        Rect::from_min_max(pos2(rect.right() - button_width(ui, &label), y - 16.0), pos2(rect.right(), y + 16.0));
                    if button(ui, r, &label, Kind::Plain, true, 0.0).clicked() {
                        for id in left {
                            self.toggle(id);
                        }
                    }
                }
                return;
            }
            View::Folder => {}
        }
        let (mut parts, small) = {
            let t = self.tree.lock().unwrap();
            let mut parts = vec![];
            let mut at = self.here;
            while at != NONE {
                let name = if at == 0 { self.drives[self.cur].name.clone() } else { t.name(at).to_string_lossy().into_owned() };
                parts.push((at, name));
                at = t.get(at).parent;
            }
            parts.reverse();
            let n = t.get(self.here);
            (parts, (n.small_n > 0).then(|| format!("+ {} small files, {}", count(n.small_n as u64), human(n.small))))
        };
        let right = small.map_or(rect.right(), |s| {
            text(ui.painter(), pos2(rect.right() - 2.0, y), Align2::RIGHT_CENTER, s, body(14.0), MUTED).left() - 16.0
        });
        let width = |ui: &Ui, s: &str| ui.painter().layout_no_wrap(s.into(), medium(14.0), TEXT).size().x + 22.0;
        while parts.len() > 2 && parts.iter().map(|p| width(ui, &p.1)).sum::<f32>() > right - rect.left() {
            parts.remove(1);
            if !parts[0].1.ends_with('…') {
                parts[0].1 += "  …";
            }
        }
        let mut x = rect.left() + 2.0;
        let last = parts.len() - 1;
        let mut open = None;
        for (i, (id, name)) in parts.iter().enumerate() {
            let g = fit(ui.painter(), name, &medium(14.0), TEXT, (right - x).max(30.0));
            let r = Rect::from_min_size(pos2(x, y - 14.0), vec2(g.size().x, 28.0));
            let resp = ui.interact(r, ui.scope_id().with(("crumb", i)), Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Link, true, name));
            let c = if i == last || resp.hovered() { TEXT } else { MUTED };
            ui.painter().galley_with_override_text_color(pos2(x, y - g.size().y / 2.0), g, c);
            focus_ring(ui, &resp, r, 6);
            if i != last {
                chevron(ui.painter(), pos2(r.right() + 11.0, y), MUTED);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    open = Some(*id);
                }
            }
            x = r.right() + 22.0;
        }
        if let Some(id) = open {
            self.go(&ctx, id);
        }
    }
}
