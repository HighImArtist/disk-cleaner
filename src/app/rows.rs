//! The list beside the rings.
use super::*;

/// What a click on a row asks for. It happens after the list is drawn.
#[derive(Default)]
struct Clicked {
    open: Option<u32>,
    pick: Option<u32>,
}

impl App {
    pub(super) fn rows(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(rect, 14, PANEL);
        self.over_row = None;
        self.row_spots.clear();
        if self.rows.is_empty() {
            text(ui.painter(), rect.center(), Align2::CENTER_CENTER, self.why_empty(), body(15.0), MUTED);
            return;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(6.0, 6.0))));
        child.spacing_mut().item_spacing = Vec2::ZERO;
        let mut area = ScrollArea::vertical().id_salt("list").auto_shrink([false, false]);
        if let Some(y) = self.scroll_to.take() {
            area = area.vertical_scroll_offset(y);
        }
        let rows = std::mem::take(&mut self.rows);
        let tree = self.tree.clone();
        let mut clicked = Clicked::default();
        let out = area.show_rows(&mut child, ROW, rows.len(), |ui, range| {
            let t = tree.lock().unwrap();
            let biggest = t.get(rows[0]).size.max(1);
            let first = range.start;
            for i in range {
                self.row(ui, &t, rows[i], i, i - first, biggest, &mut clicked);
            }
        });
        self.scroll = (out.state.clamped_offset().y, out.inner_rect.height());
        self.rows = rows;
        if let Some(id) = clicked.pick {
            self.toggle(id);
        }
        if let Some(id) = clicked.open {
            self.go(&ctx, id);
        }
    }

    fn why_empty(&self) -> &'static str {
        if self.reading() {
            "Reading the drive. The biggest folders appear here first"
        } else if !self.search.trim().is_empty() {
            "Try a shorter word. Files under 1 MB are not listed"
        } else if self.judging {
            "Checking what is safe"
        } else if self.view == View::Safe {
            "Nothing here is certain enough. Folders shows the rest, with the risks"
        } else {
            "Nothing over 1 MB in here"
        }
    }

    /// `index` is the row's place in the list, `from_top` its place on screen.
    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, t: &Tree, id: u32, index: usize, from_top: usize, biggest: u64, clicked: &mut Clicked) {
        let ctx = ui.ctx().clone();
        let n = t.get(id);
        let (full, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        let r = full.shrink2(vec2(2.0, 1.5));
        let resp = ui.interact(r, Id::unique(("row", id)), Sense::click());
        let box_r = Rect::from_min_size(r.min, vec2(44.0, r.height()));
        let tick = ui.interact(box_r, Id::unique(("tick", id)), Sense::click());
        self.row_spots.insert(id, r);
        let inherited = self.picked.iter().any(|&p| t.is_inside(id, p));
        let picked = inherited || self.picked.contains(&id);
        let name = t.name(id).to_string_lossy();
        resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::ListItem, true, format!("{name}, {}", human(n.size))));
        tick.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, !inherited, picked, format!("Pick {name}")));
        let hover = resp.hovered() || tick.hovered();
        if hover {
            self.over_row = Some(id);
        }
        // New lists slide in, top rows first; done within a third of a second.
        let wait = from_top.min(12) as f64 * 0.014;
        let since = ctx.input(|i| i.time) - self.rows_at - wait;
        let come = if self.still || self.reading() { 1.0 } else { ease((since / 0.24) as f32) };
        if come < 1.0 {
            ctx.request_repaint();
        }
        let mut p = ui.painter().clone();
        p.multiply_opacity(come);
        let r = r.translate(vec2((1.0 - come) * 18.0, 0.0));
        let on = ctx.animate_bool_with_time(tick.id.with("on"), picked, 0.16);
        let lit = ctx.animate_bool_with_time(resp.id.with("lit"), hover || self.cursor == Some(index), 0.1);
        let chip = self.chip(t, id);
        p.rect_filled(r, 9, blend(PANEL, RAISED, lit));
        // The row itself is the bar.
        let part =
            ctx.animate_value_with_time(resp.id.with("bar"), n.size as f32 / biggest as f32, if self.still { 0.0 } else { 0.35 });
        let bar = Rect::from_min_size(r.min, vec2((r.width() * part * come).max(9.0), r.height()));
        p.rect_filled(bar, 9, color(mix(mix(rgb(PANEL), chip, 0.20 + 0.08 * lit), rgb(CORAL), 0.24 * on)));
        check(&p, pos2(r.left() + 22.0, r.center().y), on, if tick.hovered() { 1.0 } else { 0.0 });
        let size = text(&p, pos2(r.right() - 34.0, r.center().y), Align2::RIGHT_CENTER, human(n.size), semi(15.0), TEXT);
        if n.is_dir {
            chevron(&p, pos2(r.right() - 16.0, r.center().y), blend(MUTED, TEXT, lit));
        }
        let side = text(
            &p,
            pos2(r.right() - 122.0, r.center().y),
            Align2::RIGHT_CENTER,
            self.side_note(t, id),
            body(13.0),
            blend(MUTED, TEXT, on),
        );
        let left = r.left() + 46.0;
        let room = side.left().min(size.left()) - 14.0 - left;
        // Outside the folder view a name alone does not say where the item is.
        if self.view != View::Folder || !self.search.trim().is_empty() {
            let (path, root) = (t.path(id), t.path(0));
            let folder = path
                .parent()
                .and_then(|f| f.strip_prefix(&root).ok())
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            let folder = if folder.is_empty() { "Top of the drive" } else { &folder };
            p.galley(pos2(left, r.top() + 5.0), fit(&p, &name, &medium(15.0), TEXT, room), TEXT);
            p.galley(pos2(left, r.top() + 25.0), fit(&p, folder, &body(12.5), MUTED, room), MUTED);
        } else {
            let g = fit(&p, &name, &medium(15.0), TEXT, room);
            p.galley(pos2(left, r.center().y - g.size().y / 2.0), g, TEXT);
        }
        focus_ring(ui, &resp, r.shrink(2.0), 7);
        focus_ring(ui, &tick, box_r.shrink(6.0), 6);
        if tick.clicked() || (resp.clicked() && !n.is_dir) {
            clicked.pick = Some(id);
        } else if resp.clicked() {
            clicked.open = Some(id);
        }
        let path = t.path(id);
        let tip = |ui: &mut Ui| explain(ui, &self.guard, t, &self.verdicts, id, self.now);
        let _ = tick.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(tip);
        resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(tip).context_menu(|ui| item_menu(ui, &path));
    }

    /// The short text left of the size.
    fn side_note(&self, t: &Tree, id: u32) -> String {
        let newest = t.get(id).newest;
        match self.verdicts.safe(t, id) {
            Some(s) if self.view == View::Safe => s.note().to_owned(),
            Some(_) => "Safe to delete".into(),
            None if newest > 0 => ago(newest, self.now),
            None => String::new(),
        }
    }
}

fn item_menu(ui: &mut Ui, path: &Path) {
    if ui.button("Show in file manager").clicked() {
        os::reveal(path);
        ui.close();
    }
    if ui.button("Copy path").clicked() {
        ui.ctx().copy_text(path.to_string_lossy().into_owned());
        ui.close();
    }
}
