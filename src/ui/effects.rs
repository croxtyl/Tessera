//! What flies over the conversation when someone celebrates.
use super::*;
use crate::model::Effect;

/// Seconds that one of them lasts.
const LENGTH: f64 = 6.0;

#[derive(Default)]
pub(super) struct Show { room: String, /** Messages from before the room was opened stay quiet. */ since: u64, last: String, now: Option<(Effect, f64)> }

/// The same number for the same piece each time, so nothing has to be kept between pictures.
fn chance(piece: usize, salt: u32) -> f32 {
    let mut n = (piece as u32).wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
    n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
    ((n ^ (n >> 15)) & 0xffff) as f32 / 65_535.0
}

const PAPER: [Color32; 6] = [Color32::from_rgb(255, 154, 61), Color32::from_rgb(110, 166, 247), Color32::from_rgb(255, 100, 130), Color32::from_rgb(120, 200, 120), Color32::from_rgb(250, 210, 80), Color32::from_rgb(180, 130, 240)];

impl Show {
    /// Looks for a new message that asks for something.
    pub fn watch(&mut self, state: &State, time: f64) {
        if self.room != state.timeline.room { *self = Self { room: state.timeline.room.clone(), since: now_ms().saturating_sub(5_000), ..Self::default() }; }
        if !state.settings.view.effects || !state.focused || state.timeline.focus.is_some() { return; }
        let new = state.timeline.rows.iter().rev().take(8).find_map(|r| match r { Row::Message(m) if m.time_ms > self.since => m.effect.map(|e| (e, &m.key, m.time_ms)), _ => None });
        if let Some((effect, key, at)) = new && self.last != *key { (self.last, self.since, self.now) = (key.clone(), at, Some((effect, time))); }
    }

    pub fn paint(&mut self, ui: &Ui, area: Rect) {
        let time = ui.input(|i| i.time);
        let Some((effect, begun)) = self.now else { return };
        let at = (time - begun) as f32;
        if f64::from(at) > LENGTH { self.now = None; return; }
        ui.ctx().request_repaint();
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("effects"))).with_clip_rect(area);
        let fade = ((LENGTH as f32 - at) / 1.0).clamp(0.0, 1.0);
        let spot = |x: f32, y: f32| area.min + vec2(x * area.width(), y * area.height());
        match effect {
            Effect::Confetti => for i in 0..160 {
                // Thrown up from both lower corners, then falling.
                let left = i % 2 == 0;
                let (up, side) = (0.9 + chance(i, 1) * 0.9, 0.15 + chance(i, 2) * 0.75);
                let (x, y) = (if left { at * side * 0.5 } else { 1.0 - at * side * 0.5 }, 1.0 - up * at + 0.32 * at * at);
                let turn = at * (3.0 + chance(i, 3) * 6.0) + i as f32;
                let (sin, cos) = turn.sin_cos();
                let (a, b) = (vec2(cos, sin) * 5.0, vec2(-sin, cos) * 3.0 * (turn * 1.7).sin());
                let c = spot(x, y);
                painter.add(egui::Shape::convex_polygon(vec![c - a - b, c + a - b, c + a + b, c - a + b], PAPER[i % 6].gamma_multiply(fade), Stroke::NONE));
            },
            Effect::Fireworks => for shell in 0..9 {
                let age = at - shell as f32 * 0.55;
                if !(0.0..1.8).contains(&age) { continue; }
                let (x, y) = (0.15 + chance(shell, 1) * 0.7, 0.15 + chance(shell, 2) * 0.4);
                if age < 0.4 { painter.circle_filled(spot(x, 1.0 - (1.0 - y) * age / 0.4), 2.5, PAPER[shell % 6]); continue; }
                let open = age - 0.4;
                for ray in 0..36 {
                    let (sin, cos) = (ray as f32 * std::f32::consts::TAU / 36.0).sin_cos();
                    let far = (70.0 + chance(ray + shell * 40, 3) * 90.0) * (1.0 - (-3.0 * open).exp());
                    let c = spot(x, y) + vec2(cos * far, sin * far + 40.0 * open * open);
                    painter.circle_filled(c, 2.4, PAPER[(shell + ray % 2) % 6].gamma_multiply((1.0 - open / 1.4).clamp(0.0, 1.0)));
                }
            },
            Effect::Rain => for i in 0..180 {
                let y = (chance(i, 1) + at * (0.9 + chance(i, 2) * 0.5)).fract();
                let top = spot(chance(i, 3), y);
                painter.line_segment([top, top + vec2(-1.5, 14.0)], Stroke::new(1.3, Color32::from_rgb(110, 160, 230).gamma_multiply(0.6 * fade)));
            },
            Effect::Snow => for i in 0..140 {
                let y = (chance(i, 1) + at * (0.08 + chance(i, 2) * 0.12)).fract();
                let x = chance(i, 3) + (at * (0.5 + chance(i, 4)) + i as f32).sin() * 0.012;
                painter.circle(spot(x, y), 1.5 + chance(i, 5) * 2.5, Color32::WHITE.gamma_multiply(0.9 * fade), Stroke::new(0.5, Color32::from_gray(170).gamma_multiply(fade)));
            },
            Effect::Invaders => for i in 0..40 {
                // Eleven by eight, like the machines of old.
                const SHAPE: [u16; 8] = [0b00100000100, 0b00010001000, 0b00111111100, 0b01101110110, 0b11111111111, 0b10111111101, 0b10100000101, 0b00011011000];
                let y = (i / 8) as f32 * 0.16 - 0.8 + at * 0.32;
                let x = 0.08 + (i % 8) as f32 * 0.115 + ((at * 2.0).floor() % 4.0 - 1.5).abs() * 0.03;
                let c = spot(x, y);
                if !area.expand(30.0).contains(c) { continue; }
                for (row, bits) in SHAPE.iter().enumerate() { for column in 0..11 { if bits >> column & 1 == 1 { painter.rect_filled(Rect::from_min_size(c + vec2(column as f32, row as f32) * 3.0, vec2(3.0, 3.0)), 0, PAPER[i / 8 % 6].gamma_multiply(fade)); } } }
            },
            Effect::Hearts => for i in 0..60 {
                let y = 1.05 - (at * (0.14 + chance(i, 1) * 0.16) + chance(i, 2) * 0.35 - 0.2);
                let c = spot(chance(i, 3) + (at * 1.4 + i as f32).sin() * 0.015, y);
                let (s, color) = (4.0 + chance(i, 4) * 6.0, Color32::from_rgb(235, 60 + (chance(i, 5) * 80.0) as u8, 100).gamma_multiply(fade * 0.9));
                for side in [-1.0, 1.0] { painter.circle_filled(c + vec2(side * s * 0.5, 0.0), s * 0.56, color); }
                painter.add(egui::Shape::convex_polygon(vec![c + vec2(-s * 1.0, s * 0.25), c + vec2(s * 1.0, s * 0.25), c + vec2(0.0, s * 1.35)], color, Stroke::NONE));
            },
        }
    }
}
