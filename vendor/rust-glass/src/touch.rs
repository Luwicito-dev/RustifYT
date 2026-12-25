//! Fingers: a touch is a press, a scroll with its run afterwards, a long press that stands for the
//! secondary button or lifts what is under it, or a swipe that nothing took.
//!
//! The host sends [`Event::Touch`]; here it becomes the pointer events that every widget already
//! knows, so none of them has to tell a finger from a mouse.

use crate::context::{Context, HostCommand, Id, Order, Sense};
use crate::geometry::{Rect, Vec2};
use crate::input::{Event, TouchPhase};

/// How far a finger goes before it's moving, in points.
const SLOP: f32 = 9.0;
/// How long a finger waits before it's seen as a press: a scroll that starts on a row doesn't light it.
const WAIT: f64 = 0.06;
/// How long it stays for the secondary click.
const LONG: f64 = 0.42;
/// How long it stays to lift what can be carried.
const HOLD: f64 = 0.3;
/// What the run after letting go loses each second.
const DRAG: f32 = 2.1;

/// Which movements of a finger a widget keeps for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// All of them, and no long press.
    All,
    /// Those from side to side: the page around still scrolls.
    Sideways,
}

/// A movement of a finger that no widget and no scroll area took.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swipe {
    /// Where it started.
    pub from: Vec2,
    /// How far it has gone.
    pub by: Vec2,
    /// Its speed, in points per second.
    pub speed: Vec2,
    /// The finger was lifted in this frame.
    pub done: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Mode {
    #[default]
    Idle,
    /// Down, and nobody knows yet.
    Wait,
    /// It's the pointer. `true` once it can't turn into a scroll.
    Press(bool),
    /// Moves what is under it, on this axis.
    Scroll(usize),
    /// Goes on by itself.
    Run(usize),
    /// Taken by no one.
    Swipe,
    /// Said all it had to say.
    Dead,
}

/// What the finger is doing.
#[derive(Default)]
pub(crate) struct Touch {
    mode: Mode,
    from: Vec2,
    at: Vec2,
    since: f64,
    trail: Vec<(f64, Vec2)>,
    speed: f32,
    over: [Option<Id>; 2],
    on: Option<(Id, Rect, Sense)>,
    claims: Vec<(Id, Claim)>,
    old_claims: Vec<(Id, Claim)>,
    /// What can be lifted, now and in the frame before. And whether the finger is on one of them.
    holds: Vec<Id>,
    old_holds: Vec<Id>,
    lifts: bool,
    lifted: bool,
    menu: bool,
    pub(crate) swipe: Option<Swipe>,
}

impl Touch {
    fn velocity(&self, now: f64) -> Vec2 {
        let recent = |t: f64| now - t < 0.09;
        let (Some(at), Some(last)) = (self.trail.iter().position(|s| recent(s.0)), self.trail.last()) else { return Vec2::ZERO };
        let first = self.trail[at];
        let dt = (last.0 - first.0) as f32;
        if dt >= 0.004 {
            return (last.1 - first.1) / dt;
        }
        // All that's recent came in one frame: a quick flick, or a slow frame. It's measured
        // from what there was before, or from where the finger went down.
        let before = self.trail[at.saturating_sub(1)];
        (last.1 - before.1) / ((last.0 - before.0) as f32).max(0.05)
    }
}

impl Context {
    /// Says, in every frame, which movements of a finger over `id` are its own.
    pub fn claim_touch(&mut self, id: Id, claim: Claim) {
        self.touch.claims.push((id, claim));
    }
    /// Says, in every frame, that `id` can be carried: a finger that stays on it lifts it,
    /// and from then on its movements are its own. See [`Context::touch_lifted`].
    pub fn touch_hold(&mut self, id: Id) {
        self.touch.holds.push(id);
    }
    /// The finger that is down lifted what it was on.
    pub fn touch_lifted(&self) -> bool {
        self.touch.lifted
    }
    /// The page goes by, under a finger or by itself.
    pub fn touch_moving(&self) -> bool {
        matches!(self.touch.mode, Mode::Scroll(_) | Mode::Run(_) | Mode::Swipe)
    }
    /// How much further what was flung would go by itself.
    pub(crate) fn touch_reach(&self) -> f32 {
        if matches!(self.touch.mode, Mode::Run(_)) { self.touch.speed / DRAG } else { 0.0 }
    }
    /// The movement of a finger that nothing else took, while it lasts and when it ends.
    pub fn swipe(&self) -> Option<Swipe> {
        self.touch.swipe
    }
    /// The finger that is held did what a secondary click does, seen in the next frame.
    pub fn touch_menu(&mut self) {
        self.touch.menu = true;
        self.request_repaint();
    }
    /// Whether a finger moves the area `id` on this axis: `Some(true)` while it's down.
    pub(crate) fn touch_scrolls(&self, id: Id, axis: usize) -> Option<bool> {
        match self.touch.mode {
            Mode::Scroll(a) if a == axis && self.touch.over[a] == Some(id) => Some(true),
            Mode::Run(a) if a == axis && self.touch.over[a] == Some(id) => Some(false),
            _ => None,
        }
    }
    /// The area got to its end.
    pub(crate) fn touch_stop(&mut self) {
        if matches!(self.touch.mode, Mode::Run(_)) {
            self.touch.mode = Mode::Idle;
        }
    }
    /// The areas that scroll while no pointer is over them.
    pub(crate) fn touch_targets(&self) -> Option<[Option<Id>; 2]> {
        match self.touch.mode {
            Mode::Scroll(0) | Mode::Run(0) => Some([self.touch.over[0], None]),
            Mode::Scroll(_) | Mode::Run(_) => Some([None, self.touch.over[1]]),
            _ => None,
        }
    }

    fn claimed(&self) -> Option<Claim> {
        let (id, rect, sense) = self.touch.on?;
        let said = self.touch.old_claims.iter().rev().find(|c| c.0 == id).map(|c| c.1);
        said.or((sense == Sense::Drag).then_some(if rect.width() > rect.height() * 1.6 { Claim::Sideways } else { Claim::All }))
    }

    /// Turns the touches among `events` into what the rest understands.
    pub(crate) fn touch_events(&mut self, events: &[Event], time: f64) -> Vec<Event> {
        self.touch.old_claims = std::mem::take(&mut self.touch.claims);
        self.touch.old_holds = std::mem::take(&mut self.touch.holds);
        // A finger that stays still for a frame is still there, with what it had gone.
        self.touch.swipe = (self.touch.mode == Mode::Swipe).then(|| Swipe { from: self.touch.from, by: self.touch.at - self.touch.from, speed: self.touch.velocity(time), done: false });
        let mut out = Vec::with_capacity(events.len() + 2);
        // The finger isn't anywhere once lifted, but what it let go had to see where.
        if self.input.touch && !self.input.down && matches!(self.touch.mode, Mode::Idle | Mode::Dead) && self.input.pointer.is_some() {
            out.push(Event::PointerLeft);
        }
        if std::mem::take(&mut self.touch.menu) {
            self.long_press(&mut out);
        }
        for e in events {
            match e {
                Event::Touch(phase, at) => self.touch_event(*phase, *at, time, &mut out),
                e => {
                    if matches!(e, Event::PointerDown | Event::Scroll(_)) || matches!(e, Event::PointerMoved(_)) && !self.input.down {
                        self.input.touch = false;
                        self.touch.mode = Mode::Idle;
                    }
                    out.push(e.clone());
                }
            }
        }
        match self.touch.mode {
            Mode::Wait if time - self.touch.since >= WAIT => self.touch_press(&mut out),
            Mode::Press(false) if self.touch.lifts => {
                if time - self.touch.since >= HOLD {
                    self.touch.mode = Mode::Press(true);
                    self.touch.lifted = true;
                    self.host_commands.push(HostCommand::Buzz);
                    self.request_repaint();
                }
            }
            Mode::Press(false) if self.hold_menu && time - self.touch.since >= LONG && self.claimed().is_none() => self.long_press(&mut out),
            Mode::Run(axis) => {
                let v = self.touch.speed;
                let step = v * self.dt;
                self.touch.speed = v * (-self.dt * DRAG).exp();
                out.push(Event::Scroll(if axis == 0 { Vec2 { x: step, y: 0.0 } } else { Vec2 { x: 0.0, y: step } }));
                if self.touch.speed.abs() < 14.0 {
                    self.touch.mode = Mode::Idle;
                }
                self.request_repaint();
            }
            _ => {}
        }
        match self.touch.mode {
            Mode::Wait => self.touch_again(WAIT),
            Mode::Press(false) if self.touch.lifts => self.touch_again(HOLD),
            Mode::Press(false) if self.hold_menu && self.claimed().is_none() => self.touch_again(LONG),
            _ => {}
        }
        out
    }

    fn touch_again(&mut self, after: f64) {
        let left = (self.touch.since + after - self.time).max(0.001);
        self.request_repaint_after(std::time::Duration::from_secs_f64(left + 0.001));
    }

    fn long_press(&mut self, out: &mut Vec<Event>) {
        self.drop_press();
        self.touch.mode = Mode::Dead;
        out.push(Event::PointerMoved(self.touch.from));
        out.push(Event::SecondaryDown);
        self.host_commands.push(HostCommand::Buzz);
        self.request_repaint();
    }

    fn touch_press(&mut self, out: &mut Vec<Event>) {
        out.push(Event::PointerMoved(self.touch.from));
        out.push(Event::PointerDown);
        if self.touch.at != self.touch.from {
            out.push(Event::PointerMoved(self.touch.at));
        }
        self.touch.mode = Mode::Press(false);
        self.request_repaint();
    }

    fn touch_event(&mut self, phase: TouchPhase, at: Vec2, time: f64, out: &mut Vec<Event>) {
        match phase {
            TouchPhase::Down => {
                let caught = matches!(self.touch.mode, Mode::Run(_)) && self.touch.speed.abs() > 90.0;
                self.input.touch = true;
                (self.touch.lifts, self.touch.lifted) = (false, false);
                self.touch.trail.clear();
                self.touch.trail.push((time, at));
                (self.touch.from, self.touch.at, self.touch.since) = (at, at, time);
                (self.touch.on, self.touch.over) = self.under(at);
                if caught && self.claimed() != Some(Claim::All) {
                    // It stops what was running, and doesn't press what happened to be there.
                    let Mode::Run(axis) = self.touch.mode else { return };
                    self.touch.mode = Mode::Scroll(axis);
                    return;
                }
                self.touch.lifts = self.claimed().is_none() && self.touch.old_holds.iter().chain(&self.touch.holds).any(|h| self.touch.on.is_some_and(|on| on.0 == *h));
                self.touch.mode = Mode::Wait;
            }
            TouchPhase::Move => {
                let by = at - self.touch.at;
                self.touch.at = at;
                self.touch.trail.push((time, at));
                if self.touch.trail.len() > 24 {
                    self.touch.trail.remove(0);
                }
                let far = at - self.touch.from;
                match self.touch.mode {
                    Mode::Wait | Mode::Press(false) => {
                        if far.length() < SLOP {
                            if self.touch.mode != Mode::Wait {
                                out.push(Event::PointerMoved(at));
                            }
                            return;
                        }
                        let axis = (far.y.abs() >= far.x.abs()) as usize;
                        let claim = self.claimed();
                        let mine = claim == Some(Claim::All) || claim == Some(Claim::Sideways) && axis == 0;
                        if !mine && self.touch.over[axis].is_some() {
                            self.drop_press();
                            self.touch.mode = Mode::Scroll(axis);
                            // What it took to know doesn't show as a jump.
                            out.push(Event::PointerLeft);
                            out.push(Event::Scroll(on_axis(by, axis)));
                        } else if mine || claim.is_some() {
                            if self.touch.mode == Mode::Wait {
                                self.touch_press(out);
                            } else {
                                out.push(Event::PointerMoved(at));
                            }
                            self.touch.mode = Mode::Press(true);
                        } else {
                            self.drop_press();
                            out.push(Event::PointerLeft);
                            self.touch.mode = Mode::Swipe;
                            self.touch.swipe = Some(Swipe { from: self.touch.from, by: far, speed: Vec2::ZERO, done: false });
                        }
                    }
                    Mode::Press(true) => out.push(Event::PointerMoved(at)),
                    Mode::Scroll(axis) => out.push(Event::Scroll(on_axis(by, axis))),
                    Mode::Swipe => {
                        self.touch.swipe = Some(Swipe { from: self.touch.from, by: far, speed: self.touch.velocity(time), done: false });
                    }
                    _ => {}
                }
            }
            TouchPhase::Up | TouchPhase::Cancel => {
                let gone = phase == TouchPhase::Cancel;
                // Lifted where it was last seen: the last bit says nothing.
                let speed = self.touch.velocity(time);
                let mode = std::mem::take(&mut self.touch.mode);
                self.touch.lifted = false;
                match mode {
                    Mode::Wait | Mode::Press(_) if gone => {
                        self.drop_press();
                        out.push(Event::PointerLeft);
                    }
                    Mode::Wait => {
                        self.touch_press(out);
                        out.push(Event::PointerUp);
                        self.touch.mode = Mode::Idle;
                    }
                    Mode::Press(_) => out.push(Event::PointerUp),
                    Mode::Scroll(axis) if !gone => {
                        let v = if axis == 0 { speed.x } else { speed.y };
                        if v.abs() > 70.0 {
                            self.touch.speed = v.clamp(-9000.0, 9000.0);
                            self.touch.mode = Mode::Run(axis);
                        }
                    }
                    Mode::Swipe => {
                        let (by, speed) = if gone { (Vec2::ZERO, Vec2::ZERO) } else { (self.touch.at - self.touch.from, speed) };
                        self.touch.swipe = Some(Swipe { from: self.touch.from, by, speed, done: true });
                    }
                    _ => {}
                }
                self.request_repaint();
            }
        }
    }

    /// The press ends without having been a click.
    fn drop_press(&mut self) {
        self.active = None;
        self.input.forget_press();
        self.drop_drag();
    }

    /// The widget at `p`, and the areas around it that scroll on each axis.
    fn under(&self, p: Vec2) -> (Option<(Id, Rect, Sense)>, [Option<Id>; 2]) {
        let (top, over) = self.hits_at(p, true);
        (top.map(|h| (h.id, h.rect, h.sense)), over)
    }
}

/// Order of what is drawn: its layer, how recently it was raised, its place.
pub(crate) type Depth = (Order, u64, usize);

fn on_axis(v: Vec2, axis: usize) -> Vec2 {
    if axis == 0 { Vec2 { x: v.x, y: 0.0 } } else { Vec2 { x: 0.0, y: v.y } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{rect, vec2};
    use crate::widgets::panel::region;
    use crate::widgets::scroll::{ScrollArea, scroll_offset};

    /// A page of rows with a slider that is wide, drawn by a finger that does `script`.
    struct Page {
        ctx: Context,
        t: f64,
        clicks: usize,
        menus: usize,
        offset: f32,
        pulled: f32,
        carried: f32,
    }
    impl Page {
        fn new() -> Self {
            let mut p = Page { ctx: Context::new(), t: 0.0, clicks: 0, menus: 0, offset: 0.0, pulled: 0.0, carried: 0.0 };
            p.step(&[]);
            p.step(&[]);
            p
        }
        fn step(&mut self, ev: &[Event]) {
            self.t += 1.0 / 60.0;
            self.ctx.begin_frame(vec2(400.0, 600.0), 1.0, self.t, ev);
            let (clicks, menus, offset, pulled, carried) = (&mut self.clicks, &mut self.menus, &mut self.offset, &mut self.pulled, &mut self.carried);
            region(&mut self.ctx, "page", rect(0.0, 0.0, 400.0, 600.0), |ui| {
                ScrollArea::new().show(ui, |ui| {
                    ui.spacing = 0.0;
                    let s = ui.allocate_response(vec2(400.0, 40.0), Sense::Drag);
                    *pulled += s.delta.x;
                    for _ in 0..60 {
                        let r = ui.allocate_response(vec2(400.0, 50.0), Sense::Press);
                        *clicks += r.clicked as usize;
                        if !ui.ctx.hold_menu {
                            ui.ctx.touch_hold(r.id);
                            *carried += if r.held && ui.ctx.touch_lifted() { ui.ctx.input.delta.y } else { 0.0 };
                        }
                        *menus += r.secondary_clicked as usize;
                    }
                });
                *offset = scroll_offset(ui, "scroll").y;
            });
            self.ctx.end_frame();
        }
        fn touch(&mut self, phase: TouchPhase, x: f32, y: f32) {
            self.step(&[Event::Touch(phase, vec2(x, y))]);
        }
        fn rest(&mut self, frames: usize) {
            for _ in 0..frames {
                self.step(&[]);
            }
        }
    }

    #[test]
    fn a_tap_clicks_once() {
        let mut p = Page::new();
        p.touch(TouchPhase::Down, 200.0, 300.0);
        p.touch(TouchPhase::Up, 200.0, 300.0);
        p.rest(20);
        assert_eq!((p.clicks, p.menus, p.offset), (1, 0, 0.0));
        p.touch(TouchPhase::Down, 200.0, 300.0);
        p.rest(10);
        assert_eq!(p.clicks, 1);
        p.touch(TouchPhase::Up, 201.0, 302.0);
        p.rest(20);
        assert_eq!((p.clicks, p.menus), (2, 0));
        assert!(p.ctx.input.pointer.is_none());
    }

    #[test]
    fn a_finger_scrolls_with_what_it_moves_and_goes_on() {
        let mut p = Page::new();
        p.touch(TouchPhase::Down, 200.0, 500.0);
        p.rest(6);
        for i in 1..=10 {
            p.touch(TouchPhase::Move, 200.0, 500.0 - i as f32 * 20.0);
        }
        assert!((p.offset - 200.0).abs() < 1.0, "{}", p.offset);
        p.touch(TouchPhase::Up, 200.0, 300.0);
        p.rest(30);
        let after = p.offset;
        assert!(after > 500.0, "{after}");
        assert_eq!((p.clicks, p.menus), (0, 0));
        // Touching stops it, and doesn't press the row.
        p.touch(TouchPhase::Down, 200.0, 300.0);
        let held = p.offset;
        p.rest(4);
        p.touch(TouchPhase::Up, 200.0, 300.0);
        p.rest(30);
        assert!((p.offset - held).abs() < 1.0);
        assert_eq!(p.clicks, 0);
    }

    #[test]
    fn a_held_row_is_carried_and_opens_nothing() {
        let mut p = Page::new();
        p.ctx.hold_menu = false;
        p.rest(2);
        p.touch(TouchPhase::Down, 200.0, 300.0);
        p.rest(40);
        assert!(p.ctx.touch_lifted());
        for i in 1..=10 {
            p.touch(TouchPhase::Move, 200.0, 300.0 + i as f32 * 10.0);
        }
        p.touch(TouchPhase::Up, 200.0, 400.0);
        p.rest(20);
        assert!(p.carried > 80.0, "{}", p.carried);
        assert_eq!((p.menus, p.offset), (0, 0.0));
        assert!(!p.ctx.touch_lifted());
        // Moved before that, the page goes as always.
        p.touch(TouchPhase::Down, 200.0, 400.0);
        p.rest(6);
        for i in 1..=10 {
            p.touch(TouchPhase::Move, 200.0, 400.0 - i as f32 * 10.0);
        }
        assert!((p.offset - 100.0).abs() < 1.0, "{}", p.offset);
    }

    #[test]
    fn pulling_past_the_top_comes_back() {
        let mut p = Page::new();
        p.touch(TouchPhase::Down, 200.0, 200.0);
        for i in 1..=10 {
            p.touch(TouchPhase::Move, 200.0, 200.0 + i as f32 * 20.0);
        }
        assert!(p.offset < -20.0 && p.offset > -200.0, "{}", p.offset);
        p.rest(5);
        p.touch(TouchPhase::Up, 200.0, 400.0);
        p.rest(120);
        assert_eq!(p.offset, 0.0);
    }

    #[test]
    fn holding_is_the_secondary_click() {
        let mut p = Page::new();
        p.touch(TouchPhase::Down, 200.0, 300.0);
        p.rest(40);
        p.touch(TouchPhase::Up, 200.0, 300.0);
        p.rest(10);
        assert_eq!((p.clicks, p.menus), (0, 1));
        assert!(p.ctx.host_commands.iter().any(|c| matches!(c, HostCommand::Buzz)));
    }

    #[test]
    fn a_slider_keeps_what_goes_sideways() {
        let mut p = Page::new();
        p.touch(TouchPhase::Down, 100.0, 20.0);
        for i in 1..=10 {
            p.touch(TouchPhase::Move, 100.0 + i as f32 * 10.0, 20.0 + i as f32);
        }
        assert!((p.pulled - 100.0).abs() < 1.0, "{}", p.pulled);
        p.touch(TouchPhase::Up, 200.0, 30.0);
        p.rest(5);
        assert_eq!(p.offset, 0.0);
        // Up and down over it, the page moves and the slider doesn't.
        p.touch(TouchPhase::Down, 100.0, 20.0);
        for i in 1..=5 {
            p.touch(TouchPhase::Move, 100.0, 20.0 - i as f32 * 10.0);
        }
        p.touch(TouchPhase::Up, 100.0, -30.0);
        assert!(p.offset > 30.0 && p.pulled < 101.0);
    }

    #[test]
    fn what_nobody_takes_is_a_swipe() {
        let mut p = Page::new();
        p.touch(TouchPhase::Down, 100.0, 300.0);
        for i in 1..=6 {
            p.touch(TouchPhase::Move, 100.0 + i as f32 * 20.0, 300.0);
        }
        let s = p.ctx.swipe().unwrap();
        assert!(!s.done && s.by == vec2(120.0, 0.0) && s.speed.x > 600.0);
        p.touch(TouchPhase::Up, 220.0, 300.0);
        assert!(p.ctx.swipe().unwrap().done);
        p.rest(1);
        assert!(p.ctx.swipe().is_none());
        assert_eq!((p.clicks, p.offset), (0, 0.0));
    }

    #[test]
    fn a_still_finger_keeps_its_swipe_and_a_flick_in_one_frame_has_speed() {
        let mut p = Page::new();
        p.touch(TouchPhase::Down, 100.0, 300.0);
        p.touch(TouchPhase::Move, 160.0, 300.0);
        p.rest(12);
        let s = p.ctx.swipe().expect("it's still down");
        assert!(!s.done && s.by.x == 60.0 && s.speed.x == 0.0);
        p.touch(TouchPhase::Up, 160.0, 300.0);
        p.rest(3);
        let at = |x: f32| vec2(x, 300.0);
        p.step(&[Event::Touch(TouchPhase::Down, at(200.0)), Event::Touch(TouchPhase::Move, at(180.0)), Event::Touch(TouchPhase::Move, at(160.0)), Event::Touch(TouchPhase::Up, at(160.0))]);
        let s = p.ctx.swipe().unwrap();
        assert!(s.done && s.speed.x < -500.0, "{s:?}");
    }
}
