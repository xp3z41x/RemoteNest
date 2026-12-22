use crate::{
    glass,
    theme::{self, Look},
    widgets,
    window_frame::{self, Zones},
};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, LayerId, Order, Rect, Response, Role, Sense, Stroke,
    StrokeKind, TextureHandle, Ui, UiBuilder, ViewportCommand, WidgetInfo, pos2, vec2,
};
use egui_phosphor::regular::{GEAR_SIX, MOON, SUN};
use rust_i18n::t;

pub const HEIGHT: f32 = 46.0;
const BUTTON_WIDTH: f32 = 44.0;

#[derive(Clone, Copy, PartialEq)]
enum Caption {
    Settings,
    Theme,
    Minimize,
    Maximize,
    Restore,
    Close,
}

pub enum Clicked {
    Settings,
    Theme,
}

pub fn show(ui: &mut Ui, look: &Look, mark: &TextureHandle, dark: bool) -> Option<Clicked> {
    let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
    let screen = ui.ctx().content_rect();
    let bar = Rect::from_min_size(screen.min, vec2(screen.width(), HEIGHT));
    let logo = Rect::from_center_size(bar.left_center() + vec2(30.0, 0.0), vec2(22.0, 22.0));
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(mark.id(), logo, uv, Color32::WHITE);
    ui.painter().text(
        bar.left_center() + vec2(50.0, 0.0),
        Align2::LEFT_CENTER,
        "RemoteNest",
        theme::bold(14.5),
        look.strong,
    );
    let layer = LayerId::new(Order::Tooltip, widgets::id("caption"));
    let ui = &mut ui.new_child(UiBuilder::new().layer_id(layer));
    let slot = |index: f32| {
        Rect::from_min_size(
            pos2(bar.right() - 6.0 - BUTTON_WIDTH * index, bar.top()),
            vec2(BUTTON_WIDTH, HEIGHT),
        )
    };
    let toggle = if maximized {
        Caption::Restore
    } else {
        Caption::Maximize
    };
    let name = if dark {
        t!("window.light_theme")
    } else {
        t!("window.dark_theme")
    };
    let settings = button(
        ui,
        look,
        slot(5.0),
        Caption::Settings,
        &t!("settings.title"),
    );
    let settings = settings.on_hover_text(t!("settings.title"));
    let theme = button(ui, look, slot(4.0), Caption::Theme, &name).on_hover_text(name);
    let minimize = button(
        ui,
        look,
        slot(3.0),
        Caption::Minimize,
        &t!("window.minimize"),
    );
    let name = if maximized {
        t!("window.restore")
    } else {
        t!("window.maximize")
    };
    let maximize = button(ui, look, slot(2.0), toggle, &name);
    let close = button(ui, look, slot(1.0), Caption::Close, &t!("window.close"));

    let context = ui.ctx();
    if minimize.clicked() {
        context.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
    if maximize.clicked() {
        context.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    if close.clicked() {
        context.send_viewport_cmd(ViewportCommand::Close);
    }
    let scale = ui.pixels_per_point();
    window_frame::set_zones(Zones {
        caption: Some(bar * scale),
        controls: [&settings, &theme, &minimize, &close]
            .map(|button| button.rect * scale)
            .into(),
        maximize: Some(maximize.rect * scale),
    });
    if !maximized {
        ui.ctx().layer_painter(LayerId::debug()).rect_stroke(
            screen,
            CornerRadius::same(8),
            Stroke::new(glass::hairline(ui.ctx()), look.rim),
            StrokeKind::Inside,
        );
    }
    if settings.clicked() {
        Some(Clicked::Settings)
    } else {
        theme.clicked().then_some(Clicked::Theme)
    }
}

fn button(ui: &mut Ui, look: &Look, rect: Rect, kind: Caption, name: &str) -> Response {
    let index = (ui.ctx().content_rect().right() - rect.right()) as i32;
    let id = widgets::id("caption").with(index);
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::Default);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let hover = widgets::hover(ui, &response);
    let pill = Rect::from_center_size(rect.center(), vec2(38.0, 30.0));
    let (fill, ink) = if kind == Caption::Close {
        (
            Color32::from_rgb(0xD0, 0x45, 0x3F),
            look.strong.lerp_to_gamma(Color32::WHITE, hover),
        )
    } else {
        (look.strong.gamma_multiply(0.12), look.strong)
    };
    let held = if response.is_pointer_button_down_on() {
        0.7
    } else {
        1.0
    };
    ui.painter().rect_filled(
        pill,
        CornerRadius::same(9),
        fill.gamma_multiply(hover * held),
    );
    widgets::focus_ring(ui, look, pill, 9.0, &response);
    draw(ui, look, rect, kind, ink);
    response
}

fn draw(ui: &Ui, look: &Look, rect: Rect, kind: Caption, ink: Color32) {
    let painter = ui.painter();
    let pixel = 1.0 / ui.pixels_per_point();
    let snap = |value: f32| (value / pixel).round() * pixel + pixel * 0.5;
    let center = pos2(snap(rect.center().x), snap(rect.center().y));
    let stroke = Stroke::new(glass::hairline(ui.ctx()), ink);
    let square = |x: f32, y: f32, size: f32| {
        let rect = Rect::from_min_size(center + vec2(x, y), vec2(size, size));
        painter.rect_stroke(rect, CornerRadius::same(2), stroke, StrokeKind::Middle);
    };
    match kind {
        Caption::Settings => {
            let font = theme::icon(17.0);
            painter.text(rect.center(), Align2::CENTER_CENTER, GEAR_SIX, font, ink);
        }
        Caption::Theme => {
            let dark = look.darkness();
            for (glyph, shown) in [(SUN, dark), (MOON, 1.0 - dark)] {
                let position = rect.center() + vec2(0.0, 8.0 * (1.0 - shown));
                let color = ink.gamma_multiply(shown);
                painter.text(
                    position,
                    Align2::CENTER_CENTER,
                    glyph,
                    theme::icon(17.0),
                    color,
                );
            }
        }
        Caption::Minimize => {
            painter.line_segment([center - vec2(5.0, 0.0), center + vec2(5.0, 0.0)], stroke);
        }
        Caption::Maximize => square(-5.0, -5.0, 10.0),
        Caption::Restore => {
            square(-5.0, -3.0, 8.0);
            let corner = [vec2(-2.0, -5.0), vec2(5.0, -5.0), vec2(5.0, 2.0)];
            let [left, top, bottom] = corner.map(|offset| center + offset);
            painter.line_segment([left, top], stroke);
            painter.line_segment([top, bottom], stroke);
        }
        Caption::Close => {
            painter.line_segment([center - vec2(5.0, 5.0), center + vec2(5.0, 5.0)], stroke);
            painter.line_segment([center + vec2(-5.0, 5.0), center + vec2(5.0, -5.0)], stroke);
        }
    }
}
