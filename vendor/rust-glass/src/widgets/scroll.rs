//! Scroll areas: vertical, horizontal, both, and long lists that lay out
//! only the visible rows.

use std::ops::Range;

use crate::animation::{POINTS, Spring, Tuning};
use crate::color::Color;
use crate::context::{Id, Sense};
use crate::geometry::{Rect, Vec2, vec2};
use crate::paint::Feather;
use crate::ui::Ui;
use crate::widgets::press::rubber_band;

/// How the page goes while something is carried over it. See [`Context::grip_lead`].
///
/// [`Context::grip_lead`]: crate::Context::grip_lead
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    /// Its bar is in sight, to be taken.
    Wait,
    /// What's carried goes along the bar itself.
    Edge(Vec2),
    /// A second finger holds the bar.
    Bar(Vec2),
    /// A second finger moves the page this much.
    Page(f32),
}

/// Scrolling with smooth wheel steps, elastic ends and no scroll bars:
/// the faded edges tell that there is more.
/// Vertical by default; [`Self::horizontal`] lays the content out in a row
/// and [`Self::both`] scrolls on two axes. `fade` dissolves content at the
/// edges, which keeps floating glass legible without a solid bar behind it.
///
/// Long lists draw only what is visible with [`Self::show_rows`].
pub struct ScrollArea {
    height: Option<f32>,
    width: Option<f32>,
    x: bool,
    y: bool,
    content_width: Option<f32>,
    fade: Feather,
    inset_top: f32,
    inset_bottom: f32,
    follow: Option<(f32, bool)>,
    snap: f32,
    grip: bool,
    id: &'static str,
}

#[derive(Clone, Copy, Default)]
struct Axis {
    offset: Spring,
    target: f32,
    content: f32,
}

#[derive(Clone, Copy, Default)]
struct State {
    axes: [Axis; 2],
    view_height: f32,
    /// When it last moved, how far it was, and where in the bar the finger took it.
    moved: f64,
    was: f32,
    held: Option<f32>,
    /// Where what's carried is along the bar, and since when it is there.
    lead: Option<(f32, f64)>,
    /// Where the second finger holds the bar, and since when.
    other: Option<(f32, f64)>,
    /// The offset was set for a layout that is yet to be measured.
    restored: bool,
}

impl Default for ScrollArea {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollArea {
    /// Vertical scrolling.
    pub fn new() -> Self {
        Self {
            height: None,
            width: None,
            x: false,
            y: true,
            content_width: None,
            fade: Feather::default(),
            inset_top: 0.0,
            inset_bottom: 0.0,
            follow: None,
            snap: 0.0,
            grip: false,
            id: "scroll",
        }
    }
    /// Horizontal scrolling. Children are placed side by side and centered
    /// on the height of the area. Vertical wheel movement passes to the area
    /// around it; shift with the wheel or a sideways swipe scrolls this one.
    pub fn horizontal() -> Self {
        Self { x: true, y: false, ..Self::new() }
    }
    /// Scrolling on both axes, for content larger than the view both ways.
    /// Children are stacked vertically in a column [`Self::content_width`]
    /// wide, or as wide as they need when that is not set.
    pub fn both() -> Self {
        Self { x: true, ..Self::new() }
    }
    /// Names the area. Needed when one `Ui` holds more than one scroll area.
    pub fn id(mut self, id: &'static str) -> Self {
        self.id = id;
        self
    }
    /// Sets the height. The default is the height left in the layout.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }
    /// Follow the bottom of a premeasured vertical log while the reader is
    /// already there. Pass the current content height including insets and
    /// set `jump` for the first history snapshot or an explicit return to end.
    pub fn follow_bottom(mut self, content_height: f32, jump: bool) -> Self {
        self.follow = Some((content_height, jump));
        self
    }
    /// Comes to rest only at multiples of `step` of a horizontal area, straight
    /// to the one where it would have stopped.
    pub fn snap(mut self, step: f32) -> Self {
        self.snap = step;
        self
    }
    /// A thin bar at the edge of the screen while the page moves, for a finger to
    /// take it far at once. What the page says with [`Context::grip_says`] goes beside it.
    pub fn grip(mut self, on: bool) -> Self {
        self.grip = on;
        self
    }
    /// Sets the width. The default is the width left in the layout.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// Width of the column the content is laid out in. A vertical area
    /// centers a narrower column, so
    /// a readable column in a wide window still scrolls from the window edge.
    /// For [`Self::both`] it is the width of the content.
    pub fn content_width(mut self, w: f32) -> Self {
        self.content_width = Some(w);
        self
    }
    /// Dissolve content over this distance at the top and bottom.
    pub fn fade(mut self, top: f32, bottom: f32) -> Self {
        self.fade.top = top;
        self.fade.bottom = bottom;
        self
    }
    /// Dissolve content over this distance at the left and right.
    pub fn fade_sides(mut self, left: f32, right: f32) -> Self {
        self.fade.left = left;
        self.fade.right = right;
        self
    }
    /// Space kept free for floating bars. Content scrolls below them.
    pub fn insets(mut self, top: f32, bottom: f32) -> Self {
        self.inset_top = top;
        self.inset_bottom = bottom;
        self
    }

    /// Shows the area with the content drawn by `f`.
    pub fn show<R>(self, ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.show_inner(ui, |ui, _| f(ui))
    }

    /// A vertical list of `count` rows, each `row_height` tall, of which only
    /// the visible ones are laid out. `f` gets the range of rows to draw and
    /// must give each row exactly `row_height`.
    ///
    /// ```
    /// # use rust_glass::prelude::*;
    /// # fn f(ui: &mut Ui, names: &[String]) {
    /// ScrollArea::new().height(300.0).show_rows(ui, 28.0, names.len(), |ui, rows| {
    ///     for i in rows {
    ///         ui.label(&names[i]);
    ///     }
    /// });
    /// # }
    /// ```
    pub fn show_rows<R>(
        self,
        ui: &mut Ui,
        row_height: f32,
        count: usize,
        f: impl FnOnce(&mut Ui, Range<usize>) -> R,
    ) -> R {
        let inset = self.inset_top;
        self.show_inner(ui, |ui, visible| {
            let stride = row_height + ui.spacing;
            let top = (visible.min.y - inset).max(0.0);
            let first = ((top / stride).floor() as usize).min(count);
            let n = (visible.height() / stride).ceil() as usize + 2;
            let last = (first + n).min(count);
            ui.space(first as f32 * stride);
            let out = f(ui, first..last);
            let total = (count as f32 * stride - ui.spacing).max(0.0);
            ui.reserve(vec2(0.0, total));
            out
        })
    }

    /// `f` gets the visible part of the content, relative to its top left.
    fn show_inner<R>(self, ui: &mut Ui, f: impl FnOnce(&mut Ui, Rect) -> R) -> R {
        let id = ui.make_id(self.id);
        let h = self.height.unwrap_or_else(|| ui.available_height());
        let w = self.width.unwrap_or_else(|| ui.available_width());
        let view = ui.allocate(vec2(w, h));
        let mut s: State = ui.ctx.get(id);
        let dt = ui.ctx.dt;
        let on = [self.x, self.y];
        let size = [w, h];
        if let Some((height, jump)) = self.follow {
            let axis = &mut s.axes[1];
            let old_end = (axis.content - s.view_height).max(0.0);
            let end = (height - h).max(0.0);
            // Set the real bounds before wheel processing. A synthetic large
            // offset would trigger elastic overscroll for the entire log.
            if jump || s.view_height == 0.0
                || (end != old_end && axis.target >= old_end - 1.0)
            {
                axis.offset.set(end);
                axis.target = end;
            }
            axis.content = height;
            s.view_height = h;
        }
        let restored = std::mem::take(&mut s.restored);
        let max = [0, 1].map(|a| {
            let max = (s.axes[a].content - size[a]).max(0.0);
            if restored { max.max(s.axes[a].target) } else { max }
        });
        let wheel = ui.ctx.scroll_area_axes(id, view.intersect(ui.clip), ui.layer, self.x, self.y);
        let wheel = [wheel.x, wheel.y];
        let limit = if ui.ctx.theme.reduce_motion { 0.5 } else { 46.0 };
        let mut shown = [0.0; 2];
        for a in 0..2 {
            let ax = &mut s.axes[a];
            if !on[a] {
                *ax = Axis::default();
                continue;
            }
            let finger = ui.ctx.touch_scrolls(id, a);
            if wheel[a] != 0.0 {
                // Past the ends a finger pulls against something.
                let out = ax.target - ax.target.clamp(0.0, max[a]);
                let give = if finger.is_some() && out * -wheel[a] >= 0.0 && out != 0.0 { (1.0 - out.abs() / 210.0).max(0.0) * 0.5 } else { 1.0 };
                ax.target -= wheel[a] * give;
                ui.ctx.add_scroll_energy(wheel[a] * 0.004);
            }
            // Past the ends the target is pulled back, so it gives and returns.
            let over = ax.target - ax.target.clamp(0.0, max[a]);
            if over != 0.0 && finger != Some(true) {
                ui.ctx.touch_stop();
                ax.target = ax.target.clamp(0.0, max[a]) + rubber_band(over, limit);
                let back = (-dt * 11.0).exp();
                let o = ax.target - ax.target.clamp(0.0, max[a]);
                ax.target = ax.target.clamp(0.0, max[a]) + if o.abs() < 0.4 { 0.0 } else { o * back };
                ui.ctx.request_repaint();
            }
            let snaps = a == 0 && self.snap > 0.0 && finger != Some(true);
            if snaps {
                let reach = if finger.is_some() { ui.ctx.touch_reach() } else { 0.0 };
                if finger.is_some() {
                    ui.ctx.touch_stop();
                }
                ax.target = (((ax.target - reach) / self.snap).round() * self.snap).clamp(0.0, max[a]);
            }
            let tuning = Tuning::new(if snaps { 0.38 } else { 0.17 }, 1.0);
            // Under a finger there's nothing to soften: it goes with it.
            if finger.is_some() && !snaps {
                ax.offset.set(ax.target);
                ui.ctx.request_repaint();
            } else if ax.offset.step_within(ax.target, tuning, dt, POINTS) {
                ui.ctx.request_repaint();
            }
            shown[a] = (ax.offset.value * ui.ctx.pixels_per_point).round() / ui.ctx.pixels_per_point;
        }
        let off = [s.axes[0].offset.value, s.axes[1].offset.value];

        let (old_clip, old_mask) = (ui.clip, ui.mask);
        // Room for shadows and for glass that swells under a press, on the
        // sides that do not scroll.
        let room = vec2(if self.x { 0.0 } else { 30.0 }, if self.y { 0.0 } else { 30.0 });
        let sides = view.expand2(room);
        ui.clip = ui.clip.intersect(sides);
        let edge = |o: f32, m: f32| (o / 24.0).clamp(0.0, 1.0) * (m > 0.5) as u32 as f32;
        let feather = Feather {
            left: self.fade.left * edge(off[0], max[0]),
            right: self.fade.right * edge(max[0] - off[0], max[0]),
            top: self.fade.top * edge(off[1], max[1]),
            bottom: self.fade.bottom * edge(max[1] - off[1], max[1]),
        };
        if self.fade.left + self.fade.right + self.fade.top + self.fade.bottom > 0.0 {
            ui.mask = ui.painter().add_mask(sides, 0.0, false, feather);
        }
        // A vertical area centers a column narrower than itself.
        let column = match self.content_width {
            Some(cw) if !self.x => cw.min(view.width()),
            _ => view.width(),
        };
        let indent = ((view.width() - column) * 0.5).max(0.0);
        let min = vec2(view.min.x - shown[0] + indent, view.min.y - shown[1] + self.inset_top);
        let visible = Rect::from_min_size(vec2(off[0], off[1]), view.size());
        let revealing = ui.ctx.reveal.is_some() && ui.ctx.reveal_rect.is_none();
        let (out, used) = if self.x && !self.y {
            let body = Rect { min, max: vec2(min.x + 1.0e5, view.max.y - self.inset_bottom) };
            ui.row_sized(id, body, |ui| f(ui, visible))
        } else {
            let width = if self.x { self.content_width.unwrap_or(1.0e5) } else { column };
            let body = Rect { min, max: vec2(min.x + width, min.y + 1.0e5) };
            ui.in_rect_sized(id, body, |ui| f(ui, visible))
        };
        ui.clip = old_clip;
        ui.mask = old_mask;
        // A widget inside got focus from the keyboard or a screen reader:
        // scroll just far enough to show it.
        if revealing && let Some(target) = ui.ctx.reveal_rect {
            const MARGIN: f32 = 12.0;
            let shown = [
                (view.min.x + MARGIN, view.max.x - MARGIN),
                (view.min.y + self.inset_top + MARGIN, view.max.y - self.inset_bottom - MARGIN),
            ];
            let wanted = [(target.min.x, target.max.x), (target.min.y, target.max.y)];
            for a in 0..2 {
                let ((start, end), (low, high)) = (shown[a], wanted[a]);
                let shift = if low < start {
                    low - start
                } else if high > end {
                    (high - end).min(low - start)
                } else {
                    0.0
                };
                if on[a] && shift != 0.0 {
                    s.axes[a].target = (s.axes[a].target + shift).clamp(0.0, max[a]);
                    ui.ctx.request_repaint();
                }
            }
        }
        if self.grip && self.y {
            self.show_grip(ui, id, view, max[1], &mut s);
        }
        let push = if self.y { std::mem::take(&mut ui.ctx.scroll_push) } else { 0.0 };
        if push != 0.0 {
            s.axes[1].target = (s.axes[1].target + push).clamp(0.0, max[1]);
            ui.ctx.request_repaint();
        }
        let content = [used.x, used.y + self.inset_top + self.inset_bottom];
        for a in 0..2 {
            if on[a] && (content[a] - s.axes[a].content).abs() > 0.5 {
                s.axes[a].content = content[a];
                ui.ctx.request_repaint();
            }
        }

        ui.ctx.set(id, s);
        out
    }

    fn show_grip(&self, ui: &mut Ui, id: Id, view: Rect, max: f32, s: &mut State) {
        const STAYS: f64 = 1.4;
        let (now, dt, at) = (ui.ctx.time, ui.ctx.dt, s.axes[1].offset.value);
        let says = std::mem::take(&mut ui.ctx.grip_label);
        let lead = ui.ctx.grip_lead.take();
        if lead.is_none() {
            s.lead = None;
        } else {
            s.moved = now;
        }
        if !matches!(lead, Some(Lead::Bar(_))) {
            s.other = None;
        }
        let speed = if dt > 0.0 { (at - s.was).abs() / dt } else { 0.0 };
        if at != s.was && s.view_height != 0.0 {
            s.moved = now;
        }
        (s.was, s.view_height) = (at, view.height());
        if let Some(Lead::Page(by)) = lead {
            let to = (at - by).clamp(0.0, max);
            s.axes[1].target = to;
            s.axes[1].offset.set(to);
            ui.ctx.request_repaint();
        }
        // A flick takes a short page to its end just as well.
        if max < view.height() * 1.2 {
            s.held = None;
            return;
        }
        if speed > 2600.0 {
            ui.ctx.rushing = true;
            // What was let go by is looked at once it slows down.
            ui.ctx.request_repaint();
        }
        let on = s.held.is_some() || s.moved > 0.0 && now - s.moved < STAYS;
        let shown = ui.ctx.animate_bool(id.with("grip"), on, Tuning::new(if on { 0.2 } else { 0.45 }, 1.0)).clamp(0.0, 1.0);
        if on && s.held.is_none() {
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64((STAYS - (now - s.moved)).max(0.001)));
        }
        if shown < 0.01 {
            return;
        }
        let (top, low) = (view.min.y + 10.0, view.max.y - self.inset_bottom - 4.0);
        let room = low - top;
        if room < 120.0 {
            return;
        }
        let long = (room * view.height() / (max + view.height())).clamp(48.0, room * 0.5);
        let y = top + (at / max).clamp(0.0, 1.0) * (room - long);
        let edge = ui.ctx.screen.max.x;
        let clip = std::mem::replace(&mut ui.clip, Rect { min: vec2(view.min.x, view.min.y), max: vec2(edge, view.max.y) });
        let hit = ui.make_id(("grip", self.id));
        if let Some(Lead::Bar(p)) = lead {
            s.lead = None;
            if s.other.is_none() {
                ui.ctx.host_commands.push(crate::context::HostCommand::Buzz);
            }
            // Beside the bar, it comes to the finger: quickly, but seen.
            let off = p.y - y;
            let (grab, since) = *s.other.get_or_insert((off.clamp(0.0, long), if (-12.0..=long + 12.0).contains(&off) { now - 1.0 } else { now }));
            let to = ((p.y - grab - top) / (room - long)).clamp(0.0, 1.0) * max;
            let to = if now - since < 0.3 { at + (to - at) * (1.0 - (-dt * 16.0).exp()) } else { to };
            s.axes[1].target = to;
            s.axes[1].offset.set(to);
            ui.ctx.request_repaint();
        } else if let Some(Lead::Edge(p)) = lead {
            if s.lead.is_none() {
                ui.ctx.host_commands.push(crate::context::HostCommand::Buzz);
            }
            let (last, since) = s.lead.unwrap_or((p.y, now));
            s.lead = Some((p.y, since));
            // As far as the bar would take it, from wherever it came: nothing jumps. By either
            // end the page goes on alone, or a finger that came near one couldn't get there.
            let near = |far: f32| (1.0 - far / 64.0).clamp(0.0, 1.0).powi(2);
            let alone = (near(low - p.y) - near(p.y - top)) * (max / 1.4).max(1800.0) * ((now - since) as f32 / 0.5).clamp(0.0, 1.0);
            let to = (at + (p.y - last) * max / (room - long) + alone * dt).clamp(0.0, max);
            s.axes[1].target = to;
            s.axes[1].offset.set(to);
            ui.ctx.request_repaint();
        } else if on {
            // Wide enough for a finger, over nothing that is pressed.
            let zone = Rect { min: vec2(edge - 26.0, y - 10.0), max: vec2(edge, y + long + 10.0) };
            ui.ctx.claim_touch(hit, crate::touch::Claim::All);
            let r = ui.interact(hit, zone, Sense::Drag);
            match (r.held, r.pointer) {
                (true, Some(p)) => {
                    if s.held.is_none() {
                        ui.ctx.host_commands.push(crate::context::HostCommand::Buzz);
                    }
                    let grab = *s.held.get_or_insert(p.y - y);
                    let to = ((p.y - grab - top) / (room - long)).clamp(0.0, 1.0) * max;
                    s.axes[1].target = to;
                    s.axes[1].offset.set(to);
                    s.moved = now;
                    ui.ctx.request_repaint();
                }
                _ => s.held = None,
            }
        }
        let grown = ui.ctx.animate_bool(id.with("grip-held"), s.held.is_some() || matches!(lead, Some(Lead::Bar(_) | Lead::Edge(_))), Tuning::new(0.22, 0.8)).max(0.0);
        let wide = 4.0 + 3.0 * grown;
        let bar = Rect { min: vec2(edge - 4.0 - wide, y), max: vec2(edge - 4.0, y + long) };
        let accent = ui.ctx.theme.accent;
        let mask = std::mem::take(&mut ui.mask);
        let mut p = ui.painter();
        p.fill(bar.expand(1.0), wide, Color::black(0.22 * shown));
        p.fill(bar, wide, Color::WHITE.lerp(accent, 0.35 + 0.65 * grown.min(1.0)).fade((0.62 + 0.38 * grown.min(1.0)) * shown));
        if grown > 0.02 && lead.is_none() && !says.is_empty() {
            let text = ui.ctx.text.layout(&says, &crate::text::TextStyle::new(15.0).weight(crate::text::Weight::Semibold));
            let size = vec2(text.size.x + 32.0, 38.0);
            let k = grown.min(1.0) * shown;
            let mid = vec2(edge - 26.0 - size.x * 0.5 + 10.0 * (1.0 - k), (y + long * 0.5).clamp(top + 19.0, low - 19.0));
            let mut g = crate::material::Glass::group(
                vec![crate::material::GlassShape::new(Rect::from_center_size(mid, size * (0.8 + 0.2 * k)), crate::material::Corner::Capsule)],
                ui.ctx.theme.thick,
            );
            let c = ui.ctx.prepare_glass(id.with("grip-says"), &mut g, false).surface().text_color();
            let mut p = ui.painter();
            p.opacity *= k;
            p.glass(&g);
            p.text(mid - text.size * 0.5, &text, c);
        }
        ui.mask = mask;
        ui.clip = clip;
    }
}

/// Scroll position of the area `id` inside `ui`, for saving and restoring.
pub fn scroll_offset(ui: &mut Ui, id: &'static str) -> Vec2 {
    let id: Id = ui.make_id(id);
    let s: State = ui.ctx.get(id);
    vec2(s.axes[0].target, s.axes[1].target)
}

/// Current on-screen scroll offset of the area `id` inside `ui`.
pub fn scroll_position(ui: &mut Ui, id: &'static str) -> Vec2 {
    let id: Id = ui.make_id(id);
    let s: State = ui.ctx.get(id);
    vec2(s.axes[0].offset.value, s.axes[1].offset.value)
}

/// Jump the area `id` inside `ui` to `offset`. Call before the area is shown.
pub fn set_scroll_offset(ui: &mut Ui, id: &'static str, offset: Vec2) {
    let id: Id = ui.make_id(id);
    let mut s: State = ui.ctx.get(id);
    for (a, v) in [offset.x, offset.y].into_iter().enumerate() {
        s.axes[a].target = v.max(0.0);
        s.axes[a].offset.set(v.max(0.0));
    }
    ui.ctx.set(id, s);
}

/// Jump the area `id` inside `ui` to `offset`, which may lie past the end of
/// the content as it was last laid out. Use it before the first layout, or
/// when the content is about to change its length.
pub fn restore_scroll_offset(ui: &mut Ui, id: &'static str, offset: Vec2) {
    set_scroll_offset(ui, id, offset);
    let id = ui.make_id(id);
    let mut s: State = ui.ctx.get(id);
    s.restored = true;
    ui.ctx.set(id, s);
}

/// Move to an offset using the same spring as wheel scrolling.
pub fn scroll_to(ui: &mut Ui, id: &'static str, offset: Vec2) {
    if ui.ctx.theme.reduce_motion {
        return set_scroll_offset(ui, id, offset);
    }
    let id = ui.make_id(id);
    let mut s: State = ui.ctx.get(id);
    for (axis, v) in s.axes.iter_mut().zip([offset.x, offset.y]) {
        axis.target = v.max(0.0);
    }
    ui.ctx.set(id, s);
    ui.ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Context;
    use crate::geometry::rect;
    use crate::widgets::panel::region;

    #[test]
    fn a_very_short_area_does_not_panic() {
        let mut ctx = Context::new();
        for t in 0..3 {
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, t as f64 / 60.0, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                ScrollArea::new().height(20.0).show(ui, |ui| {
                    for _ in 0..20 {
                        ui.label("Row");
                    }
                });
            });
            ctx.end_frame();
        }
    }

    #[test]
    fn a_restored_offset_is_kept_for_content_of_a_new_length() {
        let mut ctx = Context::new();
        let (mut top, mut offset) = (0.0, 0.0);
        for t in 0..8 {
            // The first layout, and a later one that gets longer.
            let (wanted, length) = if t < 4 { (500.0, 1000.0) } else { (1500.0, 2000.0) };
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, t as f64 / 60.0, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                if t % 4 == 0 {
                    restore_scroll_offset(ui, "scroll", vec2(0.0, wanted));
                }
                ScrollArea::new().show(ui, |ui| {
                    top = ui.next_pos().y;
                    ui.space(length);
                });
                offset = scroll_offset(ui, "scroll").y;
            });
            ctx.end_frame();
            assert_eq!((top, offset), (-wanted, wanted), "frame {t}");
        }
    }

    #[test]
    fn a_narrow_column_is_centered() {
        let mut ctx = Context::new();
        let mut at = Rect::default();
        for t in 0..3 {
            ctx.begin_frame(vec2(1000.0, 300.0), 1.0, t as f64 / 60.0, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 1000.0, 300.0), |ui| {
                ScrollArea::new().content_width(400.0).show(ui, |ui| {
                    at = ui.label("Row").rect;
                });
            });
            ctx.end_frame();
        }
        assert_eq!(at.min.x, 300.0);
    }

    #[test]
    fn masks_inside_a_fading_area_keep_its_fade() {
        let mut ctx = Context::new();
        let mut selected = 0;
        ctx.begin_frame(vec2(400.0, 300.0), 1.0, 0.0, &[]);
        region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
            ScrollArea::new().fade(20.0, 20.0).height(100.0).show(ui, |ui| {
                for _ in 0..10 {
                    ui.segmented(&mut selected, &["One", "Two"]);
                }
            });
        });
        ctx.end_frame();
        let masks = &ctx.paint.data.masks;
        // The first mask is the fade of the area, the rest belong to the
        // segmented controls and must be combined with it.
        assert!(masks.len() > 1);
        assert_eq!(masks[0].parent, 0);
        assert!(masks[1..].iter().all(|m| m.parent == 1));
    }
}
