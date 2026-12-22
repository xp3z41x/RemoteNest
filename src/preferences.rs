use crate::{
    canvas::Rendering,
    language::Language,
    theme::{self, Look},
    widgets::{self, CONTROL_HEIGHT, Tone},
};
use egui::{Align, Label, Layout, Popup, RectAlign, RichText, ScrollArea, Ui, vec2};
use rust_i18n::t;

const WIDTH: f32 = 440.0;
const INDENT: f32 = 44.0;

#[derive(Clone, Copy, Default)]
pub struct Preferences {
    pub autostart: bool,
    pub hide_warnings: bool,
    pub hidden_elsewhere: bool,
    pub waiting: bool,
}

pub enum Outcome {
    Open,
    Close,
    Autostart(bool),
    HideWarnings(bool),
    Render(Rendering),
    Language(Language),
}

impl Preferences {
    pub fn show(
        mut self,
        ui: &mut Ui,
        look: &Look,
        mut rendering: Rendering,
        renderer: Option<&str>,
        language: Language,
    ) -> Outcome {
        let mut outcome = Outcome::Open;
        ui.set_width(WIDTH);
        ui.label(theme::title(t!("settings.title"), 22.0));
        ui.add_space(6.0);
        ui.spacing_mut().scroll.bar_outer_margin = -13.0;
        let height = ui.ctx().content_rect().height() - 202.0;
        ScrollArea::vertical().max_height(height).show(ui, |ui| {
            outcome = self.options(ui, look, &mut rendering, renderer, language);
        });
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), CONTROL_HEIGHT),
            Layout::right_to_left(Align::Center),
            |ui| {
                if widgets::button(ui, look, &t!("action.done"), Tone::Primary).clicked() {
                    outcome = Outcome::Close;
                }
            },
        );
        outcome
    }

    fn options(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        rendering: &mut Rendering,
        renderer: Option<&str>,
        language: Language,
    ) -> Outcome {
        let mut outcome = Outcome::Open;
        let labels = [t!("settings.language"), t!("settings.drawing")];
        let label_width = widgets::widest(ui, labels, 72.0);
        widgets::row(ui, look, &t!("settings.language"), label_width, |ui| {
            let name = t!("settings.language");
            let field = widgets::dropdown(ui, look, language.name(), &name);
            let popup = Popup::menu(&field).align(RectAlign::BOTTOM_END);
            widgets::menu(popup, look, 220.0, |ui| {
                for choice in Language::ALL {
                    if widgets::menu_item(ui, look, "", choice.name(), Tone::Plain) {
                        outcome = Outcome::Language(choice);
                    }
                }
            });
            (field, ())
        });
        ui.add_space(8.0);

        if widgets::switch(ui, look, &mut self.autostart, &t!("settings.autostart")).changed() {
            outcome = Outcome::Autostart(self.autostart);
        }
        note(ui, look, &t!("settings.autostart_note"));
        ui.add_space(8.0);

        let label = t!("settings.hide_warnings");
        if widgets::switch(ui, look, &mut self.hide_warnings, &label).changed() {
            outcome = Outcome::HideWarnings(self.hide_warnings);
        }
        note(ui, look, &t!("settings.hide_warnings_note"));
        let status = if self.waiting {
            Some(t!("settings.waiting"))
        } else if self.hidden_elsewhere && !self.hide_warnings {
            Some(t!("settings.hidden_elsewhere"))
        } else {
            None
        };
        if let Some(status) = status {
            ui.add_space(4.0);
            indented(ui, RichText::new(status).color(look.strong));
        }

        ui.add_space(8.0);
        let before = *rendering;
        widgets::row(ui, look, &t!("settings.drawing"), label_width, |ui| {
            let (value, label) = (&mut *rendering, Rendering::label);
            let width = ui.available_width();
            let options = &Rendering::ALL;
            let field = widgets::segmented(ui, look, "drawing", value, options, label, width);
            (field, ())
        });
        if *rendering != before {
            outcome = Outcome::Render(*rendering);
        }
        ui.horizontal(|ui| {
            ui.add_space(label_width + 8.0);
            let name = renderer.map_or_else(|| Rendering::Cpu.label(), str::to_owned);
            ui.weak(t!("settings.using", name = name));
        });

        outcome
    }
}

fn note(ui: &mut Ui, look: &Look, text: &str) {
    indented(ui, RichText::new(text).color(look.weak));
}

fn indented(ui: &mut Ui, text: RichText) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(INDENT);
        ui.add(Label::new(text).wrap());
    });
}
