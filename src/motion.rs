use crate::title_bar;
use egui::{
    Align2, Area, Color32, Context, Event, Frame, Id, Modal, ModalResponse, MouseWheelUnit,
    RawInput, TouchPhase, Ui, Vec2,
    collapsing_header::CollapsingState,
    emath::{TSTransform, easing},
    layers::ShapeIdx,
    plugin::Plugin,
    vec2,
};

const WHEEL_STIFFNESS: f32 = 17.0;
const WHEEL_POINTS_PER_LINE: f32 = 72.0;

#[derive(Default)]
pub struct SmoothWheel {
    remaining: Vec2,
    velocity: Vec2,
    step: Vec2,
    last_time: Option<f64>,
}

impl SmoothWheel {
    fn is_active(&self) -> bool {
        self.remaining != Vec2::ZERO
    }

    fn advance(&mut self, elapsed: f32) {
        let decay = (-WHEEL_STIFFNESS * elapsed).exp();
        self.step = Vec2::ZERO;
        for axis in 0..2 {
            let (distance, velocity) = (self.remaining[axis], self.velocity[axis]);
            let pull = velocity + WHEEL_STIFFNESS * distance;
            let next = (distance + pull * elapsed) * decay;
            let speed = (velocity - pull * WHEEL_STIFFNESS * elapsed) * decay;
            let settled = next.abs() < 0.25 && speed.abs() < 8.0;
            if settled || next * distance < 0.0 {
                self.step[axis] = distance;
                self.remaining[axis] = 0.0;
                self.velocity[axis] = 0.0;
            } else {
                self.step[axis] = distance - next;
                self.remaining[axis] = next;
                self.velocity[axis] = speed;
            }
        }
    }
}

impl Plugin for SmoothWheel {
    fn debug_name(&self) -> &'static str {
        "SmoothWheel"
    }

    fn input_hook(&mut self, _context: &Context, input: &mut RawInput) {
        let was_active = self.is_active();
        let (remaining, velocity) = (&mut self.remaining, &mut self.velocity);
        input.events.retain(|event| {
            let Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta,
                phase: TouchPhase::Move,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            if !modifiers.is_none() {
                return true;
            }
            for axis in 0..2 {
                if delta[axis] * remaining[axis] < 0.0 {
                    remaining[axis] = 0.0;
                    velocity[axis] = 0.0;
                }
                remaining[axis] += delta[axis] * WHEEL_POINTS_PER_LINE;
            }
            false
        });
        let elapsed = input
            .time
            .zip(self.last_time)
            .filter(|_| was_active)
            .map_or(input.predicted_dt, |(now, last)| (now - last) as f32);
        self.last_time = input.time;
        if self.is_active() {
            self.advance(elapsed.min(0.05));
        } else {
            self.step = Vec2::ZERO;
        }
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        if self.step != Vec2::ZERO {
            ui.input_mut(|input| input.smooth_scroll_delta += self.step);
        }
        if self.is_active() {
            ui.request_repaint();
        }
    }
}

pub fn ease_to(
    context: &Context,
    id: Id,
    target: f32,
    seconds: f32,
    easing: fn(f32) -> f32,
) -> f32 {
    let (now, frame) = context.input(|input| (input.time, input.predicted_dt));
    let (from, to, start) = context
        .data(|data| data.get_temp::<(f32, f32, f64)>(id))
        .unwrap_or((target, target, f64::NEG_INFINITY));
    let progress = (((now - start) as f32 + frame * 0.5) / seconds).clamp(0.0, 1.0);
    let value = if progress < 1.0 {
        from + (to - from) * easing(progress)
    } else {
        to
    };
    let state = if to == target {
        (from, to, start)
    } else {
        (value, target, now)
    };
    context.data_mut(|data| data.insert_temp(id, state));
    if to != target || progress < 1.0 {
        context.request_repaint();
    }
    value
}

pub fn dialog<R>(
    context: &Context,
    id: Id,
    open: bool,
    backdrop: Color32,
    content: impl FnOnce(&mut Ui) -> R,
) -> Option<ModalResponse<R>> {
    let shown = context.animate_bool_with_time_and_easing(
        id.with("open"),
        open,
        0.22,
        easing::cubic_in_out,
    );
    if shown <= 0.0 {
        return None;
    }
    let area: Area = Modal::default_area(id)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, title_bar::HEIGHT / 2.0))
        .fade_in(false);
    let modal = Modal::new(id)
        .area(area)
        .backdrop_color(backdrop.gamma_multiply(shown))
        .frame(Frame::NONE)
        .show(context, |ui| {
            ui.multiply_opacity(shown);
            if !open {
                ui.visuals_mut().disabled_alpha = 1.0;
                ui.disable();
            }
            let layer = ui.layer_id();
            let start = context.graphics(|graphics| {
                graphics
                    .get(layer)
                    .map_or(ShapeIdx(0), |list| list.next_idx())
            });
            let inner = ui.scope(content);
            let center = inner.response.rect.center().to_vec2();
            let scale = 0.95 + 0.05 * shown;
            let drop = vec2(0.0, 14.0 * (1.0 - shown));
            let transform = TSTransform::from_translation(center * (1.0 - scale) + drop)
                * TSTransform::from_scaling(scale);
            context.graphics_mut(|graphics| {
                let list = graphics.entry(layer);
                let end = list.next_idx();
                list.transform_after_rounding_range(start, end, transform);
            });
            inner.inner
        });
    Some(modal)
}

pub fn reveal(ui: &mut Ui, id: Id, open: bool, content: impl FnOnce(&mut Ui)) -> f32 {
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, open);
    state.set_open(open);
    let openness = state.openness(ui.ctx());
    state.show_body_unindented(ui, |ui| {
        ui.multiply_opacity(openness);
        content(ui);
    });
    openness
}
