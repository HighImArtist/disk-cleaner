//! The little burst when something leaves.
use super::*;

impl App {
    /// Break the slice into pieces that fly to the trash button.
    pub(super) fn burst(&mut self, ctx: &Context, id: u32) {
        if self.still || self.sparks.len() > 600 {
            return;
        }
        let now = ctx.input(|i| i.time);
        let mut seed = id as u64 * 7919 + 17;
        let mut rnd = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        let mid = self.rings.center;
        if let Some(a) = self.rings.arcs.iter().find(|a| a.id == id).cloned() {
            let area = (a.a1 - a.a0) * (a.r1 * a.r1 - a.r0 * a.r0) / 2.0;
            for _ in 0..(area / 60.0).clamp(24.0, 150.0) as usize {
                let d = dir(a.a0 + (a.a1 - a.a0) * rnd());
                let c = mix(rgb(CORAL), a.color, rnd() * 0.6);
                self.sparks.push(Spark {
                    from: mid + d * (a.r0 + (a.r1 - a.r0) * rnd()),
                    out: d * (40.0 + 90.0 * rnd()) + vec2(rnd() - 0.5, rnd() - 0.8) * 70.0,
                    born: now + rnd() as f64 * 0.22,
                    life: 0.6 + 0.35 * rnd(),
                    size: 3.0 + 5.0 * rnd(),
                    spin: (rnd() - 0.5) * 14.0,
                    color: color(c),
                });
            }
        } else if let Some(r) = self.row_spots.get(&id).copied() {
            for _ in 0..40 {
                self.sparks.push(Spark {
                    from: pos2(r.left() + r.width() * rnd(), r.top() + r.height() * rnd()),
                    out: vec2((rnd() - 0.5) * 120.0, -60.0 * rnd()),
                    born: now + rnd() as f64 * 0.2,
                    life: 0.55 + 0.3 * rnd(),
                    size: 3.0 + 4.0 * rnd(),
                    spin: (rnd() - 0.5) * 14.0,
                    color: CORAL,
                });
            }
        }
    }

    /// Paints the flying pieces; returns how strongly the button should light up.
    pub(super) fn paint_sparks(&mut self, p: &Painter) -> f32 {
        let now = p.ctx().input(|i| i.time);
        let mut landing: f32 = 0.0;
        let mut m = Mesh::default();
        for s in &self.sparks {
            let f = ((now - s.born) as f32 / s.life).clamp(0.0, 1.0);
            let left = (now - s.born) as f32 - s.life;
            if left > 0.0 {
                landing = landing.max(1.0 - left / 0.25);
                continue;
            }
            let e = f * f * (3.0 - 2.0 * f);
            let (a, b, c) = (s.from, s.from + s.out, self.target);
            let pos = a.lerp(b, e).lerp(b.lerp(c, e), e);
            let half = s.size * (1.0 - 0.6 * e) / 2.0;
            let r = eframe::emath::Rot2::from_angle(s.spin * f);
            let i = m.vertices.len() as u32;
            for v in [vec2(-half, -half), vec2(half, -half), vec2(half, half), vec2(-half, half)] {
                m.colored_vertex(pos + r * v, s.color);
            }
            m.add_triangle(i, i + 1, i + 2);
            m.add_triangle(i, i + 2, i + 3);
        }
        if !self.sparks.is_empty() {
            p.add(Shape::mesh(m));
            p.ctx().request_repaint();
        }
        self.sparks.retain(|s| (now - s.born) as f32 <= s.life + 0.25);
        landing.max(0.0)
    }
}
