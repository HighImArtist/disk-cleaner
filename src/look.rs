//! Colours, fonts and the few controls the window is made of.
use eframe::egui::*;
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x11, 0x13, 0x18);
pub const PANEL: Color32 = Color32::from_rgb(0x1a, 0x1d, 0x24);
pub const RAISED: Color32 = Color32::from_rgb(0x27, 0x2b, 0x35);
pub const HOVER: Color32 = Color32::from_rgb(0x34, 0x3a, 0x47);
pub const TEXT: Color32 = Color32::from_rgb(0xec, 0xee, 0xf3);
pub const MUTED: Color32 = Color32::from_rgb(0xa4, 0xab, 0xba);
pub const INK: Color32 = Color32::from_rgb(0x10, 0x12, 0x17);
/// Only for what is on its way out.
pub const CORAL: Color32 = Color32::from_rgb(0xff, 0x6b, 0x57);

const RING: [[u8; 3]; 9] = [
    [0x5b, 0x9d, 0xff],
    [0x37, 0xcf, 0xa8],
    [0xf5, 0xb9, 0x3d],
    [0xa9, 0x84, 0xff],
    [0x4c, 0xc9, 0xf0],
    [0xf5, 0x8f, 0xc7],
    [0xa3, 0xd9, 0x55],
    [0xff, 0x9f, 0x5a],
    [0x8f, 0xa3, 0xff],
];

pub fn branch(i: usize) -> [f32; 3] {
    RING[i % RING.len()].map(|c| c as f32)
}

pub fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn rgb(c: Color32) -> [f32; 3] {
    [c.r() as f32, c.g() as f32, c.b() as f32]
}

pub fn color(c: [f32; 3]) -> Color32 {
    let [r, g, b] = c.map(|v| v.clamp(0.0, 255.0) as u8);
    Color32::from_rgb(r, g, b)
}

pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    color(mix(rgb(a), rgb(b), t))
}

pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(4)
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

pub fn setup(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let fallback = f.families[&FontFamily::Proportional].clone();
    for (name, data) in [
        ("regular", &include_bytes!("../assets/Geist-Regular.ttf")[..]),
        ("medium", &include_bytes!("../assets/Geist-Medium.ttf")[..]),
        ("semi", &include_bytes!("../assets/Geist-SemiBold.ttf")[..]),
    ] {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
        let mut list = vec![name.to_owned()];
        list.extend(fallback.iter().cloned());
        let family = if name == "regular" { FontFamily::Proportional } else { FontFamily::Name(name.into()) };
        f.families.insert(family, list);
    }
    ctx.set_fonts(f);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Body, body(15.0)),
            (TextStyle::Button, medium(15.0)),
            (TextStyle::Small, body(13.0)),
            (TextStyle::Heading, semi(20.0)),
            (TextStyle::Monospace, FontId::monospace(14.0)),
        ]
        .into();
        s.visuals = Visuals::dark();
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = RAISED;
        v.window_stroke = Stroke::new(1.0, HOVER);
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = Color32::from_rgb(0x2f, 0x55, 0x93);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.text_cursor.stroke = Stroke::new(2.0, color(branch(0)));
        v.widgets.hovered.weak_bg_fill = HOVER;
        v.widgets.active.weak_bg_fill = HOVER;
        v.widgets.inactive.bg_fill = HOVER;
        v.menu_corner_radius = 10.into();
        s.spacing.button_padding = vec2(12.0, 8.0);
        s.spacing.scroll = style::ScrollStyle::floating();
        s.interaction.selectable_labels = false;
    });
}

pub fn text(p: &Painter, pos: Pos2, align: Align2, s: impl Into<String>, font: FontId, c: Color32) -> Rect {
    p.text(pos, align, s.into(), font, c)
}

/// Text cut in the middle, so both the start of a path and the name at the end stay readable.
pub fn fit(p: &Painter, s: &str, font: &FontId, c: Color32, width: f32) -> Arc<Galley> {
    let clean: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let whole = p.layout_no_wrap(clean.clone(), font.clone(), c);
    if whole.size().x <= width {
        return whole;
    }
    let chars: Vec<char> = clean.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    let cut = |n: usize| -> String {
        let head = n / 3;
        let tail = n - head;
        chars[..head].iter().chain(&['…']).chain(&chars[chars.len() - tail..]).collect()
    };
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if p.layout_no_wrap(cut(mid), font.clone(), c).size().x <= width { lo = mid } else { hi = mid }
    }
    p.layout_no_wrap(cut(lo), font.clone(), c)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Plain,
    Danger,
    Quiet,
}

pub fn focus_ring(ui: &Ui, r: &Response, rect: Rect, radius: u8) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), radius + 2, Stroke::new(2.0, TEXT), StrokeKind::Outside);
    }
}

pub fn button_width(ui: &Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(label.into(), medium(15.0), TEXT).size().x + 36.0
}

/// `pulse` 0..1 makes it light up and swell, for when something lands on it.
pub fn button(ui: &mut Ui, rect: Rect, label: &str, kind: Kind, enabled: bool, pulse: f32) -> Response {
    let r = ui.interact(
        rect,
        ui.scope_id().with(("button", label.split(" (").next())),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    r.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, enabled, label));
    let over = ui.ctx().animate_bool_with_time(r.id.with("over"), enabled && r.hovered(), 0.12);
    let down = ui.ctx().animate_bool_with_time(r.id.with("down"), r.is_pointer_button_down_on() && enabled, 0.07);
    let on = ui.ctx().animate_bool_with_time(r.id.with("on"), enabled, 0.18);
    let base = match kind {
        Kind::Plain => blend(RAISED, HOVER, over),
        Kind::Danger => blend(CORAL, Color32::from_rgb(0xff, 0x8a, 0x79), over),
        Kind::Quiet => blend(BG, RAISED, over),
    };
    let on = on.max(pulse);
    let fill = blend(blend(PANEL, base, on), Color32::WHITE, pulse * 0.25);
    let ink = if kind == Kind::Danger { INK } else { TEXT };
    let shown = rect.expand(pulse * 4.0 - down * 1.5);
    ui.painter().rect_filled(shown, 10, fill);
    let c = blend(Color32::from_rgb(0x7f, 0x87, 0x96), ink, on);
    text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, medium(15.0), c);
    focus_ring(ui, &r, rect, 10);
    if enabled { r.on_hover_cursor(CursorIcon::PointingHand) } else { r }
}

pub fn check(p: &Painter, c: Pos2, on: f32, over: f32) {
    let r = Rect::from_center_size(c, Vec2::splat(20.0));
    p.rect(
        r,
        6,
        blend(blend(PANEL, HOVER, over), CORAL, on),
        Stroke::new(1.5, blend(blend(Color32::from_rgb(0x6d, 0x75, 0x86), TEXT, over), CORAL, on)),
        StrokeKind::Inside,
    );
    if on > 0.05 {
        let (a, b, d) = (c + vec2(-4.5, 0.5), c + vec2(-1.2, 3.8), c + vec2(5.0, -3.6));
        let s = Stroke::new(2.2, INK);
        p.line_segment([a, a + (b - a) * (on * 2.0).min(1.0)], s);
        if on > 0.5 {
            p.line_segment([b, b + (d - b) * (on * 2.0 - 1.0)], s);
        }
    }
}

pub fn chevron(p: &Painter, c: Pos2, col: Color32) {
    let s = Stroke::new(1.8, col);
    p.line_segment([c + vec2(-2.5, -4.5), c + vec2(2.0, 0.0)], s);
    p.line_segment([c + vec2(2.0, 0.0), c + vec2(-2.5, 4.5)], s);
}

pub fn magnifier(p: &Painter, c: Pos2, col: Color32) {
    p.circle_stroke(c - vec2(1.0, 1.0), 5.0, Stroke::new(1.7, col));
    p.line_segment([c + vec2(2.7, 2.7), c + vec2(6.5, 6.5)], Stroke::new(1.7, col));
}

pub fn human(n: u64) -> String {
    let n = n as f64;
    match n {
        n if n < 1e3 => format!("{n:.0} B"),
        n if n < 1e6 => format!("{:.0} KB", n / 1e3),
        n if n < 1e9 => format!("{:.0} MB", n / 1e6),
        n if n < 1e11 => format!("{:.1} GB", n / 1e9),
        n => format!("{:.0} GB", n / 1e9),
    }
}

pub fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn ago(t: i64, now: i64) -> String {
    let days = (now - t) / 86400;
    match days {
        ..=0 => "last 24 hours".into(),
        1 => "yesterday".into(),
        2..=59 => format!("{days} days ago"),
        60..=729 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}
