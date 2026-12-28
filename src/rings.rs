//! The ring chart. Every folder has a fixed slice of the whole drive; opening one zooms the view to its
//! slice, so you see where you are going. Slices follow their size with a short delay, which makes a
//! running scan grow and a deleted folder close up.
use crate::look::*;
use crate::safety::Verdicts;
use crate::tree::{NONE, Tree};
use eframe::egui::*;
use std::collections::{BTreeSet, HashMap};
use std::f32::consts::TAU;

const LEVELS: f32 = 5.0;
const ZOOM: f32 = 0.35;

#[derive(Clone)]
pub struct Arc {
    pub id: u32,
    pub a0: f32,
    pub a1: f32,
    pub r0: f32,
    pub r1: f32,
    pub color: [f32; 3],
}

/// What one frame of the rings is drawn with.
struct Frame {
    view: (f64, f64, f32),
    /// How far the first reveal has come, 0 to 1.
    sweep: f32,
    radius: f32,
    /// Share of the way to a new value taken this frame.
    speed: f32,
    grow_from_nothing: bool,
}

#[derive(Default)]
pub struct Rings {
    share: HashMap<u32, f32>,
    tint: HashMap<u32, [f32; 3]>,
    from: u32,
    to: u32,
    zoom_at: f64,
    reveal_at: f64,
    pub arcs: Vec<Arc>,
    pub center: Pos2,
    pub hole: f32,
    dim: f32,
    dim_for: Option<u32>,
    moving: bool,
}

pub enum Hit {
    Arc(u32),
    Middle,
}

impl Rings {
    pub fn reset(&mut self, now: f64) {
        *self = Rings { reveal_at: now, zoom_at: -10.0, ..Default::default() };
    }

    /// Another scan, the same view: no animation.
    pub fn still_at(&mut self, id: u32) {
        *self = Rings { reveal_at: -10.0, zoom_at: -10.0, from: id, to: id, ..Default::default() };
    }

    pub fn reveal(&mut self, now: f64) {
        self.reveal_at = now;
        self.share.clear();
    }

    pub fn open(&mut self, id: u32, now: f64) {
        if id != self.to {
            self.from = self.to;
            self.to = id;
            self.zoom_at = now;
        }
    }

    fn target(t: &Tree, id: u32) -> f32 {
        let n = t.get(id);
        if n.gone || n.parent == NONE {
            return if n.gone { 0.0 } else { 1.0 };
        }
        (n.size as f64 / t.get(n.parent).size.max(1) as f64) as f32
    }

    fn shown(&self, t: &Tree, id: u32) -> f32 {
        self.share.get(&id).copied().unwrap_or_else(|| Self::target(t, id))
    }

    /// Slice of the whole drive, 0 to 1, and how deep.
    fn slice(&self, t: &Tree, id: u32) -> (f64, f64, f32) {
        let mut path = vec![id];
        while t.get(path[path.len() - 1]).parent != NONE {
            path.push(t.get(path[path.len() - 1]).parent);
        }
        let (mut x0, mut x1) = (0.0f64, 1.0f64);
        for w in path.windows(2).rev() {
            let (kid, parent) = (w[0], w[1]);
            let before: f64 = t.kids(parent).take_while(|&k| k != kid).map(|k| self.shown(t, k) as f64).sum();
            let width = x1 - x0;
            x0 += before * width;
            x1 = x0 + self.shown(t, kid) as f64 * width;
        }
        (x0, x1, path.len() as f32 - 1.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        p: &Painter,
        rect: Rect,
        t: &Tree,
        picked: &BTreeSet<u32>,
        over: Option<u32>,
        scan: Option<f32>,
        safe: Option<&Verdicts>,
        still: bool,
    ) {
        let (now, dt) = p.ctx().input(|i| (i.time, i.stable_dt.min(0.05)));
        self.moving = false;
        self.center = rect.center();
        let radius = rect.width().min(rect.height()) / 2.0 - 10.0;
        self.hole = radius * 0.3;

        let (view, zoomed) = self.view(t, now, still);
        let scanning = scan.is_some();
        let sweep = if still || scanning { 1.0 } else { ease((now - self.reveal_at) as f32 / 0.5) };
        self.moving |= sweep < 1.0;
        let frame = Frame {
            view,
            sweep,
            radius,
            speed: if still { 1.0 } else { 1.0 - (-dt * 9.0).exp() },
            grow_from_nothing: scanning && !still,
        };
        self.lay_out(t, safe, &frame);
        self.fade_others(over, dt, still);
        let names = self.draw_arcs(p, t, picked);
        if zoomed {
            self.draw_names(p, t, names);
        }
        if let Some(part) = scan {
            self.moving = true;
            draw_scan_light(p, self.center, radius, part, now);
        }
        if self.moving {
            p.ctx().request_repaint();
        }
    }

    /// The part of the drive that is on screen, and whether a zoom has come to rest.
    fn view(&mut self, t: &Tree, now: f64, still: bool) -> ((f64, f64, f32), bool) {
        let k = if still { 1.0 } else { ((now - self.zoom_at) as f32 / ZOOM).min(1.0) };
        let to = self.slice(t, self.to);
        if k >= 1.0 {
            return (to, true);
        }
        self.moving = true;
        let e = if k < 0.5 { 8.0 * k.powi(4) } else { 1.0 - (-2.0 * k + 2.0f32).powi(4) / 2.0 };
        let from = self.slice(t, self.from);
        let m = e as f64;
        ((from.0 + (to.0 - from.0) * m, from.1 + (to.1 - from.1) * m, from.2 + (to.2 - from.2) * e), false)
    }

    /// Which slices are in sight, and where.
    fn lay_out(&mut self, t: &Tree, safe: Option<&Verdicts>, f: &Frame) {
        self.arcs.clear();
        let (hole, span) = (self.hole, f.radius - self.hole);
        // Inner rings are wider: they matter most and carry names.
        let at = |l: f32| hole + span * (1.0 - (1.0 - (l / LEVELS).clamp(0.0, 1.0)).powf(1.35));
        let zoom = 1.0 / (f.view.1 - f.view.0).max(1e-9);
        let angle = |x: f64| ((x - f.view.0) * zoom).clamp(0.0, 1.0) as f32 * TAU * f.sweep;
        let mut stack = vec![(0u32, 0.0f64, 1.0f64, 0.0f32, None::<usize>)];
        while let Some((id, x0, x1, depth, hue)) = stack.pop() {
            let level = depth - f.view.2;
            if level > 0.0 && level < LEVELS + 0.99 && id != 0 {
                let (a0, a1) = (angle(x0), angle(x1));
                let (r0, r1) = (at(level - 1.0), at(level));
                if a1 - a0 > 0.008 && r1 - r0 > 0.5 {
                    let color = self.color_of(t, id, hue, level, safe, f.speed);
                    self.arcs.push(Arc { id, a0, a1, r0, r1, color });
                }
            }
            if level + 1.0 >= LEVELS + 0.99 {
                continue;
            }
            let width = x1 - x0;
            let mut x = x0;
            for (i, kid) in t.kids(id).enumerate() {
                let goal = Self::target(t, kid);
                let big = |s: f32| s as f64 * width * zoom * TAU as f64 > 0.006;
                if !big(goal) && !self.share.get(&kid).is_some_and(|&s| big(s)) {
                    self.share.remove(&kid);
                    x += goal as f64 * width;
                    continue;
                }
                let s = self.share.entry(kid).or_insert(if f.grow_from_nothing { 0.0 } else { goal });
                *s += (goal - *s) * f.speed;
                if (goal - *s).abs() < 0.0005 {
                    *s = goal;
                } else {
                    self.moving = true;
                }
                let next = x + *s as f64 * width;
                if next >= f.view.0 && x <= f.view.1 {
                    let hue = if id == self.to { Some(i) } else { hue };
                    stack.push((kid, x, next, depth + 1.0, hue));
                }
                x = next;
            }
        }
    }

    /// Moves a slice's colour towards what it should be now.
    fn color_of(&mut self, t: &Tree, id: u32, hue: Option<usize>, level: f32, safe: Option<&Verdicts>, speed: f32) -> [f32; 3] {
        let mut c = hue.map_or([120.0, 126.0, 140.0], branch);
        if !t.get(id).is_dir {
            c = mix(c, [150.0, 158.0, 172.0], 0.55);
        }
        c = mix(c, rgb(BG), (level.max(1.0) - 1.0) * 0.115);
        // With the safe list open, everything else goes grey.
        if let Some(v) = safe
            && v.safe(t, id).is_none()
        {
            let holds = v.inside.contains_key(&id);
            c = mix([88.0, 94.0, 108.0], rgb(BG), if holds { 0.15 } else { 0.55 } + level.max(1.0) * 0.04);
        }
        let tint = self.tint.entry(id).or_insert(c);
        if hue.is_none() {
            c = *tint; // on its way out of sight, so it keeps its colour
        }
        *tint = mix(*tint, c, speed);
        self.moving |= (0..3).any(|i| (tint[i] - c[i]).abs() > 1.5);
        *tint
    }

    /// Everything that has nothing to do with the hovered slice steps back.
    fn fade_others(&mut self, over: Option<u32>, dt: f32, still: bool) {
        let goal = if over.is_some() { 1.0 } else { 0.0 };
        if over.is_some() {
            self.dim_for = over;
        }
        self.dim += (goal - self.dim) * if still { 1.0 } else { 1.0 - (-dt * 16.0).exp() };
        if (self.dim - goal).abs() > 0.01 {
            self.moving = true;
        } else {
            self.dim = goal;
        }
    }

    /// Draws the slices and returns those with room for a name, with their colour.
    fn draw_arcs(&self, p: &Painter, t: &Tree, picked: &BTreeSet<u32>) -> Vec<(usize, [f32; 3])> {
        let mut mesh = Mesh::default();
        let mut names = Vec::new();
        for (index, a) in self.arcs.iter().enumerate() {
            let mut c = a.color;
            let mut lift = 0.0;
            if self.dim > 0.0
                && let Some(o) = self.dim_for
            {
                if a.id == o {
                    c = mix(c, [255.0; 3], 0.22 * self.dim);
                    lift = 5.0 * self.dim;
                } else if !t.is_inside(a.id, o) && !t.is_inside(o, a.id) {
                    c = mix(c, rgb(BG), 0.55 * self.dim);
                }
            }
            if !picked.is_empty() && (picked.contains(&a.id) || picked.iter().any(|&q| t.is_inside(a.id, q))) {
                c = mix(c, rgb(CORAL), 0.85);
            }
            slice(&mut mesh, self.center, a.a0, a.a1, a.r0, a.r1 + lift, c);
            let chord = 2.0 * (a.r0 + a.r1) / 2.0 * ((a.a1 - a.a0).min(TAU / 2.0) / 2.0).sin();
            if a.r1 - a.r0 > 24.0 && chord > 44.0 {
                names.push((index, c));
            }
        }
        p.add(Shape::mesh(mesh));
        names
    }

    fn draw_names(&self, p: &Painter, t: &Tree, names: Vec<(usize, [f32; 3])>) {
        for (index, c) in names {
            let a = &self.arcs[index];
            let mid = (a.a0 + a.a1) / 2.0;
            let pos = self.center + dir(mid) * (a.r0 + a.r1) / 2.0;
            let name = t.name(a.id).to_string_lossy().into_owned();
            let light = c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11 > 105.0;
            let g = p.layout_no_wrap(name, medium(13.0), if light { INK } else { TEXT });
            // Every corner has to lie inside the slice.
            let half = g.size() / 2.0 + vec2(3.0, -2.0);
            let inside = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)].iter().all(|&s| {
                let d = pos + s * half - self.center;
                let (r, turn) = (d.length(), (d.x.atan2(-d.y) - mid + TAU * 1.5).rem_euclid(TAU) - TAU / 2.0);
                r > a.r0 && r < a.r1 && turn.abs() < (a.a1 - a.a0) / 2.0
            });
            if inside {
                p.galley(pos - g.size() / 2.0, g, TEXT);
            }
        }
    }

    pub fn hit(&self, pos: Pos2) -> Option<Hit> {
        let d = pos - self.center;
        let r = d.length();
        if r < self.hole {
            return Some(Hit::Middle);
        }
        let a = d.x.atan2(-d.y).rem_euclid(TAU);
        self.arcs.iter().find(|s| r >= s.r0 && r < s.r1 && a >= s.a0 && a < s.a1).map(|s| Hit::Arc(s.id))
    }
}

pub fn dir(a: f32) -> Vec2 {
    vec2(a.sin(), -a.cos())
}

/// Angles run clockwise from the top.
fn slice(m: &mut Mesh, c: Pos2, a0: f32, a1: f32, r0: f32, r1: f32, col: [f32; 3]) {
    let gap = 0.8f32;
    let (r0, r1) = (r0 + gap, (r1 - gap).max(r0 + gap + 0.5));
    let steps = (((a1 - a0) / 0.035).ceil() as usize).max(1);
    let (inner, outer) = (color(mix(col, [0.0; 3], 0.10)), color(mix(col, [255.0; 3], 0.05)));
    let cut = |r: f32| (gap / r).min((a1 - a0) * 0.3);
    let base = m.vertices.len() as u32;
    for i in 0..=steps {
        let f = i as f32 / steps as f32;
        for (r, col) in [(r0, inner), (r1, outer)] {
            let g = cut(r);
            m.colored_vertex(c + dir(a0 + g + (a1 - a0 - 2.0 * g) * f) * r, col);
        }
        if i > 0 {
            let j = base + 2 * i as u32;
            m.add_triangle(j - 2, j - 1, j);
            m.add_triangle(j - 1, j + 1, j);
        }
    }
}

/// A light going round the rim: the drive is being read.
fn draw_scan_light(p: &Painter, center: Pos2, radius: f32, part: f32, now: f64) {
    let mut m = Mesh::default();
    let part = part * TAU;
    if part > 0.01 {
        slice(&mut m, center, 0.0, part, radius + 3.0, radius + 8.0, branch(0));
    }
    let head = (now * 2.4) as f32 % TAU;
    for i in 0..36 {
        let f = i as f32 / 36.0;
        let a = head - f * 1.5;
        let c = mix(rgb(TEXT), rgb(BG), ease(f));
        slice(&mut m, center, a - 0.046, a, radius + 4.0, radius + 7.0, c);
    }
    p.add(Shape::mesh(m));
}
