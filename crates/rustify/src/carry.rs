//! Moving a song to another place of its list: held for a moment it grows into a plate of
//! glass that floats over the others, which make room for it wherever it goes.
use super::*;
use crate::changes::Change;
use rust_glass::Order;
use rust_glass::animation::Spring;
use rust_glass::widgets::scroll::Lead;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    /// Pressed: it may still be a click.
    Hold,
    Drag,
    /// Let go, on its way to its place.
    Fall,
}
#[derive(Clone)]
pub struct Carry {
    list: Id,
    /// Tells its animations from those of the one before.
    turn: u64,
    key: String,
    track: Track,
    from: usize,
    slot: usize,
    /// Where it was taken from, and where the pointer went down.
    grab: f32,
    press: Vec2,
    x: Spring,
    y: Spring,
    since: f64,
    phase: Phase,
    /// It went somewhere, so letting go isn't a click.
    moved: bool,
    /// The list has it in its new place already.
    placed: bool,
    /// Where the list began in the frame before.
    top: Option<f32>,
    /// It goes along the bar at the edge, and the page with it.
    bar: bool,
    /// A second finger, and whether it came to the bar: it moves the page under the song.
    other: Option<(Vec2, bool)>,
    /// How fast the page goes on after that finger, in points a second.
    run: f32,
    pub frame: u64,
}
#[cfg(test)]
impl Carry {
    pub fn slot(&self) -> usize {
        self.slot
    }
    pub fn bar(&self) -> bool {
        self.bar
    }
}
/// How long it's held before it lifts by itself, in seconds.
const HOLD: f64 = 0.24;
const SLOP: f32 = 6.;

/// Where the row that is now at `i` was before the move.
fn before(i: usize, from: usize, slot: usize) -> usize {
    if i == slot {
        from
    } else if from <= i && i < slot {
        i + 1
    } else if slot < i && i <= from {
        i - 1
    } else {
        i
    }
}
/// How many places a row gives way while another goes from `from` to `slot`.
fn way(i: usize, from: usize, slot: usize) -> f32 {
    if from < i && i <= slot {
        -1.
    } else if slot <= i && i < from {
        1.
    } else {
        0.
    }
}

impl Desk {
    /// A row was pressed: it may be about to move.
    pub fn carry_press(&mut self, ui: &mut Ui, list: Id, i: usize, a: Rect, r: &Response, t: &Track, key: &str) {
        let touch = ui.ctx.input.touch;
        // Said before any finger comes: the first one has to know it too.
        ui.ctx.touch_hold(r.id);
        if !r.held || self.v.carry.is_some() || if touch { !ui.ctx.touch_lifted() } else { !ui.ctx.input.pressed } {
            return;
        }
        let press = ui.ctx.input.press_origin;
        self.v.carry_turn += 1;
        self.v.carry = Some(Carry {
            list,
            turn: self.v.carry_turn,
            key: key.to_owned(),
            track: t.clone(),
            from: i,
            slot: i,
            grab: press.y - a.top(),
            press,
            x: Spring::new(0.),
            y: Spring::new(f32::NAN),
            since: ui.ctx.time,
            // A finger that got here has held it for long enough.
            phase: if touch { Phase::Drag } else { Phase::Hold },
            moved: touch,
            placed: false,
            top: None,
            bar: false,
            other: None,
            run: 0.,
            frame: ui.ctx.frame,
        });
        ui.ctx.request_repaint();
    }
    /// Whether this row is the one in the air, so what's done to it isn't a click.
    pub fn carried(&self, list: Id) -> bool {
        self.v.carry.as_ref().is_some_and(|c| c.list == list && c.moved)
    }
    /// Follows the pointer. Says where from and where to when it's let go somewhere else.
    pub fn carry_step(&mut self, ui: &mut Ui, list: Id, area: Rect, step: f32, n: usize, key_at: &dyn Fn(usize) -> String) -> Option<(usize, usize)> {
        let c = self.v.carry.as_mut().filter(|c| c.list == list)?;
        c.frame = ui.ctx.frame;
        let (now, dt) = (ui.ctx.time, ui.ctx.dt);
        if c.y.value.is_nan() {
            c.y = Spring::new(step * c.from as f32);
        }
        // It stays under the finger however fast the page goes by.
        let went = area.top() - c.top.replace(area.top()).unwrap_or(area.top());
        if c.phase == Phase::Drag {
            c.y.value -= went;
        }
        let mut done = None;
        let pointer = ui.ctx.input.pointer.unwrap_or(c.press);
        let away = pointer - c.press;
        if c.phase == Phase::Hold {
            if !ui.ctx.input.down {
                self.v.carry = None;
                return None;
            }
            if away.length() > SLOP || now - c.since > HOLD {
                c.phase = Phase::Drag;
            }
        }
        if c.phase == Phase::Drag {
            c.moved |= away.length() > SLOP || now - c.since > 0.6;
            let last = step * n.saturating_sub(1) as f32;
            let top = (pointer.y - c.grab - area.top()).max(-step * 0.45).min(last + step * 0.45);
            c.y.step(top, ui.ctx.tuning(Tuning::new(0.07, 1.)), dt);
            c.x.step((away.x * 0.12).clamp(-26., 26.), ui.ctx.tuning(Tuning::new(0.16, 0.8)), dt);
            if c.moved {
                c.slot = (((c.y.value + step * 0.5) / step).floor().max(0.) as usize).min(n.saturating_sub(1));
            }
            // Near an edge the list goes on by itself, faster the closer it is.
            let floor = if self.v.bar_cover.top() > ui.clip.center().y && self.v.pane == Pane::None { self.v.bar_cover.top() - 14. } else { ui.clip.bottom() };
            let (high, low) = (ui.clip.top().max(area.top().min(ui.clip.top() + 1.)), ui.clip.bottom().min(floor));
            let near = 170f32.min((low - high) * 0.3);
            let push = if pointer.y < high + near {
                -(high + near - pointer.y) / near
            } else if pointer.y > low - near {
                (pointer.y - low + near) / near
            } else {
                0.
            };
            // At the edge it takes the bar, with the song in the hand.
            let edge = ui.ctx.screen.right() - pointer.x;
            let far = area.height() > (low - high) * 1.6;
            let came = c.press.x < ui.ctx.screen.right() - 34. || away.y.abs() > 30.;
            c.bar = ui.ctx.input.touch && c.moved && far && edge < if c.bar { 64. } else { 34. } && (c.bar || came);
            // One finger holds the song and another takes the bar, or slides the page.
            let mut by = 0.;
            let second = ui.ctx.input.second.filter(|_| ui.ctx.input.down);
            c.other = second.map(|p| match c.other {
                Some((last, bar)) => {
                    by = p.y - last.y;
                    if dt > 0. && !bar {
                        c.run += (by / dt - c.run) * 0.35;
                    }
                    (p, bar)
                }
                None => {
                    c.run = 0.;
                    (p, far && p.x > ui.ctx.screen.right() - 56.)
                }
            });
            if second.is_none() {
                by = c.run * dt;
                c.run *= (-dt * 2.6).exp();
                if c.run.abs() < 20. {
                    c.run = 0.;
                }
            }
            ui.ctx.grip_lead = match c.other {
                Some((p, true)) => Some(Lead::Bar(p)),
                Some(_) => Some(Lead::Page(by)),
                None if c.run != 0. => Some(Lead::Page(by)),
                None if c.bar && ui.ctx.input.down => Some(Lead::Edge(pointer)),
                None if ui.ctx.input.touch && far && ui.ctx.input.down => Some(Lead::Wait),
                None => None,
            };
            if c.moved && !c.bar && c.other.is_none() && c.run == 0. && push != 0. {
                // A nudge at the start of the edge, a run at its end, and flying past it.
                let p = push.clamp(-1.5, 1.5);
                ui.ctx.scroll_push = p.signum() * (24. + 1500. * p.abs().powf(2.6)) * dt;
            }
            if ui.ctx.input.take_key(Key::Escape) {
                c.slot = c.from;
                c.moved = true;
                c.phase = Phase::Fall;
            } else if !ui.ctx.input.down {
                c.phase = Phase::Fall;
                done = (c.slot != c.from).then_some((c.from, c.slot));
            }
            c.since = if c.phase == Phase::Fall { now } else { c.since };
        } else if c.phase == Phase::Fall {
            c.placed |= c.slot != c.from && c.slot < n && key_at(c.slot) == c.key;
            let to = step * c.slot as f32;
            let tune = ui.ctx.tuning(Tuning::new(0.3, 0.76));
            c.y.step(to, tune, dt);
            c.x.step(0., tune, dt);
            let still = (c.y.value - to).abs() < 0.5 && c.y.velocity.abs() < 12.;
            let wait = c.slot != c.from && !c.placed && now - c.since < 1.5;
            if still && !wait && now - c.since > 0.22 {
                self.v.carry = None;
            }
        }
        ui.ctx.request_repaint();
        done
    }
    /// How much the row at `i` moves out of the way, and how much of it is seen.
    pub fn carry_shift(&mut self, ui: &mut Ui, list: Id, i: usize, step: f32) -> (f32, f32) {
        let Some(c) = self.v.carry.as_ref().filter(|c| c.list == list) else { return (0., 1.) };
        let was = if c.placed { before(i, c.from, c.slot) } else { i };
        if was == c.from {
            let lift = self.lift(ui);
            return (0., (1. - lift * 3.).max(0.));
        }
        let c = self.v.carry.as_ref().unwrap();
        let goal = way(was, c.from, c.slot) * step;
        if ui.ctx.rush {
            // Rows that go by this fast don't step aside: they are already there.
            ui.ctx.set(list.with(("way", c.turn, was)), Spring::new(goal));
        }
        let v = ui.ctx.animate(list.with(("way", c.turn, was)), goal, Tuning::new(0.26, 0.82));
        (if c.placed { v - goal } else { v }, 1.)
    }
    fn lift(&mut self, ui: &mut Ui) -> f32 {
        let Some(c) = &self.v.carry else { return 0. };
        // A quick click doesn't show it.
        let up = c.phase == Phase::Drag || c.phase == Phase::Hold && ui.ctx.time - c.since > 0.1;
        let landed = c.phase == Phase::Fall && ui.ctx.time - c.since > 0.12;
        let tune = if up { Tuning::new(0.26, 0.66) } else { Tuning::new(0.2, 0.95) };
        ui.ctx.animate(c.list.with(("lift", c.turn)), (up || c.phase == Phase::Fall && !landed) as u32 as f32, tune).clamp(0., 1.25)
    }
    /// The song in the air and the place that waits for it, over all the rows.
    pub fn carry_draw(&mut self, ui: &mut Ui, list: Id, area: Rect, step: f32) {
        if self.v.carry.as_ref().is_none_or(|c| c.list != list) {
            return;
        }
        let lift = self.lift(ui);
        let Some(c) = self.v.carry.clone() else { return };
        if lift < 0.01 && c.phase != Phase::Fall {
            return;
        }
        let k = lift.min(1.);
        let h = step - 2.;
        let small = h < 50.;
        // Its place, lit.
        if ui.ctx.rush {
            ui.ctx.set(list.with(("slot", c.turn)), Spring::new(step * c.slot as f32));
        }
        let slot = ui.ctx.animate(list.with(("slot", c.turn)), step * c.slot as f32, Tuning::new(0.2, 0.86));
        let b = rect(area.left(), area.top() + slot, area.width(), h);
        {
            let mut p = ui.painter();
            p.fill(b, 14., accent_color().fade(0.1 * k));
            p.stroke(b.shrink(1.), 13., 1.4, accent_color().fade(0.55 * k));
        }
        let y = if c.y.value.is_nan() { step * c.from as f32 } else { c.y.value };
        let at = rect(area.left() + c.x.value, area.top() + y, area.width(), h);
        ui.ctx.cursor = rust_glass::context::Cursor::Grab;
        let id = list.with(("carried", c.turn));
        let layer = ui.ctx.layer(Id::new("carried song"), Order::Tooltip);
        let mut ui = Ui::new(ui.ctx, layer, id, at);
        let ui = &mut ui;
        let plate = at.expand2(vec2(9., 7.) * lift);
        let mut m = ui.ctx.theme.regular;
        m.shadow *= 1. + 1.1 * k;
        let mut g = Glass::new(plate, Corner::Radius(14. + 6. * k), m).presence(k);
        ui.ctx.prepare_glass(id.with("plate"), &mut g, true);
        {
            let mut p = ui.painter();
            p.glass(&g);
            p.fill(plate, 14. + 6. * k, accent_color().fade(0.16 * k));
            p.stroke_gradient(plate, 14. + 6. * k, 1.3, accent_color().lerp(WHITE, 0.5).fade(0.8 * k), accent_color().fade(0.25 * k));
        }
        ui.opacity = if c.phase == Phase::Fall { 1. } else { (lift * 3.).min(1.) };
        let art = (h - 14.).min(46.) * (1. + 0.1 * lift);
        let left = if small { 5. + art * 0.5 } else { 66. };
        self.cover(ui, Rect::from_center_size(vec2(at.left() + left, at.center().y), vec2(art, art)), &c.track.art, false, Icon::Music);
        let x = if small { left + art * 0.5 + 9. } else { 102. };
        let number = format!("{}", c.slot + 1);
        let nw = ui.ctx.measure(&number, 13., Weight::Bold).x + 20.;
        let w = at.width() - x - nw - 52.;
        let mid = at.center().y;
        text(ui, rect(at.left() + x, mid - if small { 21. } else { 24. }, w, 24.), &c.track.title, if small { 14. } else { 15.5 }, Weight::Semibold, WHITE);
        text(ui, rect(at.left() + x, mid - 1., w, 21.), &c.track.artist_names, if small { 12. } else { 13.5 }, Weight::Regular, MUTED);
        let p = Rect::from_center_size(vec2(at.right() - 18. - nw * 0.5, mid), vec2(nw, 24.) * (0.7 + 0.3 * k));
        ui.painter().fill(p, Corner::Capsule, accent_color().fade(k));
        center(ui, p, &number, 13., Weight::Bold, INK.fade(k));
        // Two lines to hold it by.
        for dy in [-3.5, 3.5] {
            ui.painter().fill(Rect::from_center_size(vec2(p.left() - 20., mid + dy), vec2(16., 2.2)), Corner::Capsule, MUTED.fade(k));
        }
    }
    /// Moves a song of a playlist, now or once the change before is saved.
    pub fn move_song(&mut self, ctx: &mut Context, uri: &str, uids: &[String], from: usize, to: usize) {
        let Some(id) = uids.get(from).filter(|id| !id.is_empty()).cloned() else { return };
        self.v.moves.push_back(Change::Move(uri.to_owned(), id, landing(uids, from, to)));
        self.moves_tick(ctx);
    }
    pub fn moves_tick(&mut self, ctx: &mut Context) {
        if self.pending.is_none() {
            if let Some(c) = self.v.moves.pop_front() {
                self.change(ctx, c);
            }
        }
        // The list it was in isn't seen any more.
        if self.v.carry.as_ref().is_some_and(|c| c.frame + 3 < ctx.frame) {
            self.v.carry = None;
        }
    }
}
/// The place `to` of a list in terms of the songs around it.
fn landing(uids: &[String], from: usize, to: usize) -> actions::PlaylistPosition {
    use actions::PlaylistPosition::*;
    if to == 0 {
        return Top;
    }
    match uids.get(if to >= from { to + 1 } else { to }).filter(|u| !u.is_empty()) {
        Some(next) => BeforeUid(next.clone()),
        None => Bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_others_make_room_and_end_where_they_should() {
        for n in 1..7usize {
            for from in 0..n {
                for to in 0..n {
                    let mut list: Vec<usize> = (0..n).collect();
                    let x = list.remove(from);
                    list.insert(to, x);
                    for (i, was) in list.iter().enumerate() {
                        assert_eq!(before(i, from, to), *was, "{n} {from} {to}");
                        // What gave way is exactly where the new order puts it.
                        if *was != from {
                            assert_eq!(*was as f32 + way(*was, from, to), i as f32);
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn a_place_is_told_by_its_neighbour() {
        let ids: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        for from in 0..4 {
            for to in 0..4 {
                let mut l = ids.clone();
                let x = l.remove(from);
                let at = match landing(&ids, from, to) {
                    actions::PlaylistPosition::Top => 0,
                    actions::PlaylistPosition::Bottom => l.len(),
                    actions::PlaylistPosition::BeforeUid(k) => l.iter().position(|i| *i == k).unwrap_or(from),
                    actions::PlaylistPosition::AfterUid(_) => unreachable!(),
                };
                if from != to {
                    assert_eq!(at, to, "{from} {to}");
                }
                l.insert(at.min(l.len()), x);
            }
        }
    }
}
