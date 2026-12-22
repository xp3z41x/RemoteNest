use crate::{
    motion,
    profile::{Audio, MAX_SIDE, MIN_SIDE, Profile, Screen},
    theme::{self, Look},
    widgets::{self, CONTROL_HEIGHT, Tone},
};
use egui::{
    Align, DragValue, Event, Layout, Popup, RectAlign, Response, ScrollArea, TextEdit, Ui, vec2,
};
use egui_phosphor::regular::CARET_DOWN;
use rust_i18n::t;

const LABEL_WIDTH: f32 = 96.0;
const FIELD_WIDTH: f32 = 408.0;
const SECTION_GAP: f32 = 10.0;

pub struct Editor {
    pub profile: Profile,
    pub password: String,
    pub error: Option<String>,
    saved_password: String,
    is_new: bool,
    focus_name: bool,
}

pub enum Outcome {
    Editing,
    Save,
    Cancel,
}

impl Editor {
    pub fn create(group: String) -> Self {
        Self::open(
            Profile {
                group,
                ..Default::default()
            },
            String::new(),
            None,
            true,
        )
    }

    pub fn edit(profile: Profile, password: Result<Option<String>, String>) -> Self {
        let (password, error) = match password {
            Ok(password) => (password.unwrap_or_default(), None),
            Err(error) => (String::new(), Some(error)),
        };
        Self::open(profile, password, error, false)
    }

    fn open(profile: Profile, password: String, error: Option<String>, is_new: bool) -> Self {
        Self {
            profile,
            saved_password: password.clone(),
            password,
            error,
            is_new,
            focus_name: true,
        }
    }

    pub fn password_changed(&self) -> bool {
        self.password != self.saved_password
    }

    pub fn saved_password(&self) -> Option<&str> {
        Some(self.saved_password.as_str()).filter(|password| !password.is_empty())
    }

    pub fn validate(&mut self) -> Result<(), String> {
        self.profile.normalize();
        self.profile.validate()?;
        if self.profile.username.is_empty() && !self.password.is_empty() {
            return Err(t!("invalid.no_username").into());
        }
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, look: &Look, groups: &[String]) -> Outcome {
        ui.set_width(label_width(ui) + FIELD_WIDTH + 8.0);
        ui.label(theme::title(
            if self.is_new {
                t!("editor.new_title")
            } else {
                t!("editor.edit_title")
            },
            22.0,
        ));
        ui.add_space(6.0);

        ui.spacing_mut().scroll.bar_outer_margin = -13.0;
        let height = ui.ctx().content_rect().height() - 234.0;
        let mut form = ScrollArea::vertical()
            .max_height(height)
            .min_scrolled_height(height);
        if self.focus_name {
            form = form.vertical_scroll_offset(0.0);
        }
        let mut save = form.show(ui, |ui| self.fields(ui, look, groups)).inner;

        if let Some(error) = &self.error {
            ui.colored_label(look.danger, error);
        }
        ui.add_space(6.0);
        let mut cancel = false;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), CONTROL_HEIGHT),
            Layout::right_to_left(Align::Center),
            |ui| {
                save |= widgets::button(ui, look, &t!("action.save"), Tone::Primary).clicked();
                cancel = widgets::button(ui, look, &t!("action.cancel"), Tone::Plain).clicked();
            },
        );
        if save {
            Outcome::Save
        } else if cancel {
            Outcome::Cancel
        } else {
            Outcome::Editing
        }
    }

    fn fields(&mut self, ui: &mut Ui, look: &Look, groups: &[String]) -> bool {
        let Self {
            profile,
            password,
            focus_name,
            ..
        } = self;

        let name = text_row(
            ui,
            look,
            &t!("field.name"),
            &mut profile.name,
            &t!("hint.name"),
            false,
        );
        if std::mem::take(focus_name) {
            name.request_focus();
        }
        let mut submitted = widgets::submits(&name);
        submitted |= row(ui, look, &t!("field.group"), |ui| {
            group_field(ui, look, &mut profile.group, groups)
        });
        submitted |= widgets::submits(&text_row(
            ui,
            look,
            &t!("field.host"),
            &mut profile.host,
            &t!("hint.host"),
            false,
        ));
        row(ui, look, &t!("field.port"), |ui| {
            let field = DragValue::new(&mut profile.port).range(1..=65535);
            (ui.add(field), ())
        });

        ui.add_space(SECTION_GAP);
        submitted |= widgets::submits(&text_row(
            ui,
            look,
            &t!("field.username"),
            &mut profile.username,
            &t!("hint.username"),
            false,
        ));
        submitted |= widgets::submits(&text_row(
            ui,
            look,
            &t!("field.password"),
            password,
            &t!("hint.password"),
            true,
        ));

        ui.add_space(SECTION_GAP);
        row(ui, look, &t!("field.display"), |ui| {
            let (value, label) = (&mut profile.screen, Screen::label);
            let field =
                widgets::segmented(ui, look, "screen", value, &Screen::ALL, label, FIELD_WIDTH);
            (field, ())
        });
        let windowed = profile.screen == Screen::Window;
        motion::reveal(ui, widgets::id("window size"), windowed, |ui| {
            row(ui, look, &t!("field.width"), |ui| {
                let side = |side| DragValue::new(side).range(MIN_SIDE..=MAX_SIDE);
                let width = ui.add(side(&mut profile.width));
                ui.add_space(16.0);
                let label = ui.colored_label(look.weak, t!("field.height"));
                ui.add(side(&mut profile.height)).labelled_by(label.id);
                (width, ())
            });
        });
        row(ui, look, &t!("field.audio"), |ui| {
            let (value, label) = (&mut profile.audio, Audio::label);
            let field =
                widgets::segmented(ui, look, "audio", value, &Audio::ALL, label, FIELD_WIDTH);
            (field, ())
        });
        row(ui, look, &t!("field.share"), |ui| {
            let switches = ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                widgets::switch(ui, look, &mut profile.clipboard, &t!("share.clipboard"));
                widgets::switch(ui, look, &mut profile.drives, &t!("share.drives"));
                widgets::switch(ui, look, &mut profile.printers, &t!("share.printers"));
            });
            (switches.response, ())
        });

        row(ui, look, &t!("field.startup"), |ui| {
            let label = t!("editor.open_at_start");
            let switch = ui.horizontal(|ui| {
                widgets::switch(ui, look, &mut profile.auto_open, &label);
            });
            (switch.response, ())
        });

        ui.add_space(SECTION_GAP);
        row(ui, look, &t!("field.notes"), |ui| {
            let edit = TextEdit::multiline(&mut profile.notes).desired_rows(3);
            (widgets::field(ui, look, edit, FIELD_WIDTH, 0.0), ())
        });
        submitted
    }
}

fn group_field(
    ui: &mut Ui,
    look: &Look,
    group: &mut String,
    groups: &[String],
) -> (Response, bool) {
    let picker = if groups.is_empty() {
        0.0
    } else {
        CONTROL_HEIGHT + ui.spacing().item_spacing.x
    };
    let edit = TextEdit::singleline(group).hint_text(t!("hint.group"));
    let field = widgets::field(ui, look, edit, FIELD_WIDTH - picker, 0.0);
    if !groups.is_empty() {
        let button = widgets::icon_button(
            ui,
            look,
            CARET_DOWN,
            &t!("action.choose_group"),
            Tone::Plain,
        );
        let popup = Popup::menu(&button).align(RectAlign::BOTTOM_END);
        widgets::menu(popup, look, 220.0, |ui| {
            ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                for name in groups {
                    if widgets::menu_item(ui, look, "", name, Tone::Plain) {
                        group.clone_from(name);
                    }
                }
            });
        });
    }
    let submitted = widgets::submits(&field);
    (field, submitted)
}

fn label_width(ui: &Ui) -> f32 {
    let labels = [
        t!("field.name"),
        t!("field.group"),
        t!("field.host"),
        t!("field.port"),
        t!("field.username"),
        t!("field.password"),
        t!("field.display"),
        t!("field.width"),
        t!("field.audio"),
        t!("field.share"),
        t!("field.startup"),
        t!("field.notes"),
    ];
    widgets::widest(ui, labels, LABEL_WIDTH)
}

fn row<T>(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    content: impl FnOnce(&mut Ui) -> (Response, T),
) -> T {
    let width = label_width(ui);
    widgets::row(ui, look, label, width, content)
}

fn text_row(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    value: &mut String,
    hint: &str,
    secret: bool,
) -> Response {
    row(ui, look, label, |ui| {
        let id = ui.scope_id().with(label);
        if secret && ui.memory(|memory| memory.has_focus(id)) {
            ui.input_mut(|input| {
                for event in &mut input.events {
                    if let Event::Paste(text) = event {
                        text.truncate(text.trim_end_matches(['\r', '\n']).len());
                    }
                }
            });
        }
        let edit = TextEdit::singleline(value)
            .id(id)
            .hint_text(hint)
            .password(secret)
            .char_limit(512);
        let field = widgets::field(ui, look, edit, FIELD_WIDTH, 0.0);
        (field.clone(), field)
    })
}
