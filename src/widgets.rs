use crate::{
    glass::{self, Material},
    motion,
    theme::{self, Look},
};
use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Id, Key, Layout, Popup, Rect, Response, Role,
    Sense, Shape, Stroke, StrokeKind, TextEdit, TextStyle, Ui, WidgetInfo, emath::easing, pos2,
    vec2,
};
use egui_phosphor::regular::CARET_DOWN;
use std::borrow::Cow;

pub const CONTROL_HEIGHT: f32 = 36.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Plain,
    Danger,
    Destructive,
}

pub fn button(ui: &mut Ui, look: &Look, label: &str, tone: Tone) -> Response {
    let color = match tone {
        Tone::Primary | Tone::Destructive => Color32::WHITE,
        Tone::Plain => look.strong,
        Tone::Danger => look.danger,
    };
    let material = match tone {
        Tone::Primary => &look.primary,
        Tone::Destructive => &look.destructive,
        Tone::Plain | Tone::Danger => &look.chip,
    };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::medium(14.5), color);
    let size = vec2(text.size().x + 34.0, CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    let rect = pressable(ui, look, rect, &response, material);
    ui.painter()
        .galley(rect.center() - text.size() / 2.0, text, color);
    response
}

pub fn icon_button(ui: &mut Ui, look: &Look, glyph: &str, name: &str, tone: Tone) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(CONTROL_HEIGHT, CONTROL_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    let (material, color) = match tone {
        Tone::Primary => (&look.primary, Color32::WHITE),
        _ => (&look.chip, look.strong),
    };
    let rect = pressable(ui, look, rect, &response, material);
    let font = theme::icon(18.0);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, glyph, font, color);
    response.on_hover_text(name)
}

fn pressable(ui: &Ui, look: &Look, rect: Rect, response: &Response, material: &Material) -> Rect {
    let hover = hover(ui, response);
    let press = ui.animate_bool_with_time_and_easing(
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.09,
        easing::quadratic_out,
    );
    let line = glass::hairline(ui.ctx());
    let rect = rect.shrink(line * press);
    let mut material = *material;
    let (tint, strength) = material.tint;
    material.tint = (
        tint.lerp_to_gamma(look.strong, 0.12 * hover),
        (strength + 0.07 * hover).min(1.0),
    );
    material.rim.1 = (material.rim.1 + 0.25 * hover).min(1.0);
    glass::paint(ui, rect, &material);
    let around = rect.expand(3.0 * line);
    focus_ring(ui, look, around, material.radius + 3.0, response);
    rect
}

pub fn dropdown(ui: &mut Ui, look: &Look, text: &str, name: &str) -> Response {
    let size = vec2(ui.available_width(), CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), name);
        info.current_text_value = Some(text.to_owned());
        info
    });
    let rect = pressable(ui, look, rect, &response, &look.chip);
    let font = TextStyle::Body.resolve(ui.style());
    let left = rect.left_center() + vec2(12.0, 0.0);
    line(ui, text, font, look.strong, left, rect.width() - 44.0);
    let caret = rect.right_center() - vec2(12.0, 0.0);
    let font = theme::icon(16.0);
    ui.painter()
        .text(caret, Align2::RIGHT_CENTER, CARET_DOWN, font, look.strong);
    response
}

pub fn widest<'a>(ui: &Ui, labels: impl IntoIterator<Item = Cow<'a, str>>, least: f32) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    labels.into_iter().fold(least, |width, label| {
        let text = label.into_owned();
        let galley = ui
            .painter()
            .layout_no_wrap(text, font.clone(), Color32::WHITE);
        width.max(galley.size().x.ceil())
    })
}

pub fn hover(ui: &Ui, response: &Response) -> f32 {
    ui.animate_bool_with_time_and_easing(
        response.id.with("hover"),
        response.hovered(),
        0.14,
        easing::quadratic_out,
    )
}

pub fn reveal_focus(response: &Response) {
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
}

pub fn focus_ring(ui: &Ui, look: &Look, rect: Rect, radius: f32, response: &Response) {
    reveal_focus(response);
    let shown = ui.animate_bool_with_time_and_easing(
        response.id.with("focus"),
        response.has_focus(),
        0.14,
        easing::quadratic_out,
    );
    if shown > 0.0 {
        let stroke = Stroke::new(
            2.0 * glass::hairline(ui.ctx()),
            look.focus.gamma_multiply(shown),
        );
        let corners = CornerRadius::same(radius as u8);
        ui.painter()
            .rect_stroke(rect, corners, stroke, StrokeKind::Inside);
    }
}

pub fn field(ui: &mut Ui, look: &Look, edit: TextEdit<'_>, width: f32, inset: f32) -> Response {
    let behind = ui.painter().add(Shape::Noop);
    let margin = egui::Margin {
        left: (12.0 + inset) as i8,
        right: 12,
        top: 9,
        bottom: 9,
    };
    let response = ui.add(
        edit.frame(Frame::NONE.inner_margin(margin))
            .text_color(look.strong)
            .desired_width(width),
    );
    let rect = response.rect;
    let mut material = look.field;
    material.rim.1 += 0.3 * hover(ui, &response);
    ui.painter()
        .set(behind, glass::panel(ui.ctx(), rect, &material));
    focus_ring(ui, look, rect, material.radius, &response);
    response
}

pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    look: &Look,
    id: &str,
    value: &mut T,
    options: &[T],
    label: fn(T) -> String,
    width: f32,
) -> Response {
    let (rect, container) = ui.allocate_exact_size(vec2(width, CONTROL_HEIGHT), Sense::hover());
    container.widget_info(|| WidgetInfo::new(Role::RadioGroup));
    glass::paint(ui, rect, &look.field);
    let inner = rect.shrink(3.0);
    let step = inner.width() / options.len() as f32;
    let id = ui.make_persistent_id(id);
    let chosen = options.iter().position(|option| option == value);
    let left = motion::ease_to(
        ui.ctx(),
        id,
        chosen.unwrap_or(0) as f32 * step,
        0.24,
        easing::cubic_out,
    );
    let slot = |x: f32| Rect::from_min_size(inner.min + vec2(x, 0.0), vec2(step, inner.height()));
    let marker = Material {
        radius: 8.5,
        ..look.selected
    };
    glass::paint(ui, slot(left), &marker);
    for (index, &option) in options.iter().enumerate() {
        let area = slot(index as f32 * step);
        let response = ui.interact(area, id.with(index), Sense::click());
        let selected = option == *value;
        response.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), selected, label(option))
        });
        if response.clicked() {
            *value = option;
        }
        let on = ui.animate_bool(id.with(("on", index)), selected || response.hovered());
        ui.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            label(option),
            theme::medium(13.5),
            look.weak.lerp_to_gamma(look.strong, on),
        );
        focus_ring(ui, look, area, marker.radius, &response);
    }
    container
}

pub fn switch(ui: &mut Ui, look: &Look, on: &mut bool, label: &str) -> Response {
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        TextStyle::Body.resolve(ui.style()),
        look.strong,
    );
    let size = vec2(44.0 + text.size().x, CONTROL_HEIGHT);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, label));
    let shown =
        ui.animate_bool_with_time_and_easing(response.id.with("on"), *on, 0.2, easing::cubic_out);
    let track = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(36.0, 20.0));
    let (off, off_strength) = look.field.tint;
    let (lit, lit_strength) = look.primary.tint;
    let material = Material {
        radius: 10.0,
        tint: (
            off.lerp_to_gamma(lit, shown),
            off_strength + (lit_strength - off_strength) * shown,
        ),
        ..look.field
    };
    glass::paint(ui, track, &material);
    let knob = pos2(track.left() + 10.0 + 16.0 * shown, track.center().y);
    let color = look.weak.lerp_to_gamma(Color32::WHITE, shown);
    ui.painter()
        .circle_filled(knob, 6.5 + 0.8 * hover(ui, &response), color);
    let position = pos2(rect.left() + 44.0, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(position, text, look.strong);
    let around = track.expand(3.0 * glass::hairline(ui.ctx()));
    focus_ring(ui, look, around, material.radius + 3.0, &response);
    response
}

pub fn panel<R>(
    ui: &mut Ui,
    material: &Material,
    margin: i8,
    content: impl FnOnce(&mut Ui) -> R,
) -> R {
    let behind = ui.painter().add(Shape::Noop);
    let inner = Frame::new().inner_margin(margin).show(ui, content);
    let shape = glass::panel(ui.ctx(), inner.response.rect, material);
    ui.painter().set(behind, shape);
    inner.inner
}

pub fn menu(popup: Popup<'_>, look: &Look, width: f32, content: impl FnOnce(&mut Ui)) {
    let material = Material {
        radius: 16.0,
        ..look.dialog
    };
    popup.frame(Frame::NONE).gap(6.0).show(|ui| {
        panel(ui, &material, 6, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 2.0;
            content(ui);
        });
    });
}

pub fn menu_item(ui: &mut Ui, look: &Look, glyph: &str, label: &str, tone: Tone) -> bool {
    let size = vec2(ui.available_width(), 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::MenuItem, ui.is_enabled(), label));
    let shown = hover(ui, &response);
    ui.painter()
        .rect_filled(rect, 10.0, look.hover.gamma_multiply(1.4 * shown));
    let color = if tone == Tone::Danger {
        look.danger
    } else {
        look.strong
    };
    let mut left = rect.left() + 12.0;
    if !glyph.is_empty() {
        let center = pos2(left, rect.center().y);
        ui.painter()
            .text(center, Align2::LEFT_CENTER, glyph, theme::icon(16.0), color);
        left += 26.0;
    }
    line(
        ui,
        label,
        TextStyle::Body.resolve(ui.style()),
        color,
        pos2(left, rect.center().y),
        rect.right() - left - 10.0,
    );
    focus_ring(ui, look, rect, 10.0, &response);
    let clicked = response.clicked();
    if clicked {
        ui.close();
    }
    clicked
}

pub fn line(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    left_center: egui::Pos2,
    width: f32,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    let galley = ui.painter().layout_job(job);
    let position = left_center - vec2(0.0, galley.size().y / 2.0);
    ui.painter().galley(position, galley, color);
}

pub fn row<T>(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    label_width: f32,
    content: impl FnOnce(&mut Ui) -> (Response, T),
) -> T {
    ui.horizontal(|ui| {
        let size = vec2(label_width, CONTROL_HEIGHT);
        let label = ui
            .allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(label_width);
                ui.colored_label(look.weak, label)
            })
            .inner;
        let (field, value) = content(ui);
        reveal_focus(&field);
        field.labelled_by(label.id);
        value
    })
    .inner
}

pub fn submits(field: &Response) -> bool {
    field.lost_focus() && field.ctx.input(|input| input.key_pressed(Key::Enter))
}

pub fn id(name: &'static str) -> Id {
    Id::unique(name)
}
