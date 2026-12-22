use crate::{
    canvas::Rendering,
    desktop::Desktop,
    editor::{Editor, Outcome},
    glass::{self, Material, Scenery},
    language::{Language, plural},
    motion,
    preferences::Preferences,
    profile::{Profile, Screen},
    store::{Settings, Store},
    theme::{self, Look},
    title_bar::{self, Clicked},
    widgets::{self, CONTROL_HEIGHT, Tone},
};
use egui::{
    self, Align, Align2, Area, Context, Event, Id, Key, KeyboardShortcut, Label, LayerId, Layout,
    Modifiers, Order, Popup, Rangef, Rect, Response, RichText, Role, ScrollArea, Sense, Shape,
    TextEdit, TextStyle, TextureHandle, TextureOptions, Ui, UiBuilder, WidgetInfo, emath::easing,
    layers::ShapeIdx, pos2, text_edit::TextEditState, vec2,
};
use egui_phosphor::regular::{
    CARET_RIGHT, COPY, DESKTOP, EXPORT, HOUSE, MAGNIFYING_GLASS, PENCIL_SIMPLE, PLAY, PLUS, TRASH,
};
use rust_i18n::t;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    io,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use system::{Startup, Waiting};
use uuid::Uuid;

mod system;

const NEW: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::N);
const EDIT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::E);
const FIND: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::F);
const RECENT_LIMIT: usize = 5;
const GAP: f32 = 16.0;
const SIDEBAR_WIDTH: f32 = 300.0;
const CONTENT_WIDTH: f32 = 680.0;
const CONTENT_MIN_WIDTH: f32 = 460.0;
const RELAUNCH_GUARD: Duration = Duration::from_secs(1);
const NOTICE_TIME: Duration = Duration::from_secs(3);
const ERROR_TIME: Duration = Duration::from_secs(9);

#[derive(Clone, Copy)]
enum Action {
    Home,
    New,
    Select(Uuid),
    Connect(Uuid),
    Edit(Uuid),
    Duplicate(Uuid),
    AskDelete(Uuid),
    Delete(Uuid),
    Import,
    Export(Option<Uuid>),
    Autostart(bool),
    HideWarnings(bool),
    Render(Rendering),
    Language(Language),
}

struct Notice {
    text: String,
    is_error: bool,
    since: Option<Instant>,
}

struct Group {
    key: String,
    name: String,
    profiles: Vec<Profile>,
}

#[derive(Default)]
struct Highlight {
    target: Option<Uuid>,
    y: f32,
    from: f32,
    start: f64,
}

pub struct App<D> {
    store: Store,
    profiles: Vec<Profile>,
    desktop: D,
    settings: Settings,
    scenery: Scenery,
    mark: Option<TextureHandle>,
    selected: Option<Uuid>,
    shown: Option<Option<Uuid>>,
    shown_since: f64,
    highlight: Highlight,
    search: String,
    focus_search: bool,
    reveal_selected: bool,
    collapsed: HashSet<String>,
    editor: Option<Editor>,
    editing: bool,
    deleting: Option<Profile>,
    confirming: bool,
    notice: Option<Notice>,
    last_launch: Option<Instant>,
    startup: Startup,
    waiting: Option<Waiting>,
    renderer: Option<String>,
    preferences: Preferences,
    preferring: bool,
    preferences_shown: bool,
}

impl<D: Desktop> App<D> {
    pub fn new(store: Store, profiles: Vec<Profile>, settings: Settings, desktop: D) -> Self {
        Self {
            settings,
            startup: Startup::new(&profiles),
            store,
            profiles,
            desktop,
            scenery: Scenery::default(),
            mark: None,
            selected: None,
            shown: None,
            shown_since: 0.0,
            highlight: Highlight::default(),
            search: String::new(),
            focus_search: false,
            reveal_selected: false,
            collapsed: HashSet::new(),
            editor: None,
            editing: false,
            deleting: None,
            confirming: false,
            notice: None,
            last_launch: None,
            waiting: None,
            renderer: None,
            preferences: Preferences::default(),
            preferring: false,
            preferences_shown: false,
        }
    }

    pub fn rendering(&self) -> Rendering {
        self.settings.rendering
    }

    pub fn start_canvas(&mut self, renderer: Option<&str>) {
        self.scenery = Scenery::default();
        self.mark = None;
        self.renderer = renderer.map(str::to_owned);
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let context = ui.ctx().clone();
        let look = theme::animate(&context, self.settings.dark);
        let screen = context.content_rect();
        let scenery = self.scenery.show(&context, &look.palette);
        context.layer_painter(LayerId::background()).add(scenery);

        let groups = self.groups();
        let mut action = self.shortcut(&context, &groups);

        let mark = self.mark.get_or_insert_with(|| {
            let pixels = include_bytes!("../assets/mark.rgba");
            let image = egui::ColorImage::from_rgba_unmultiplied([44, 44], pixels);
            context.load_texture("mark", image, TextureOptions::LINEAR)
        });
        match title_bar::show(ui, &look, mark, self.settings.dark) {
            Some(Clicked::Theme) => {
                if let Err(error) = self.update_settings(|settings| settings.dark = !settings.dark)
                {
                    self.notify(error, true);
                }
            }
            Some(Clicked::Settings) if !self.is_covered() => self.open_preferences(),
            _ => {}
        }

        let body = Rect::from_min_max(
            pos2(screen.left() + GAP, screen.top() + title_bar::HEIGHT),
            screen.max - vec2(GAP, GAP),
        );
        let side = body.with_max_x(body.left() + SIDEBAR_WIDTH);
        glass::paint(ui, side, &look.surface);
        let inner = UiBuilder::new()
            .id_salt("sidebar")
            .max_rect(side.shrink(12.0));
        ui.scope_builder(inner, |ui| self.sidebar(ui, &look, &groups, &mut action));

        let main = Rect::from_min_max(pos2(side.right(), screen.top() + 40.0), screen.max);
        let inner = UiBuilder::new().id_salt("main").max_rect(main);
        ui.scope_builder(inner, |ui| self.main(ui, &look, &mut action));
        if self.is_covered() {
            action = None;
        }

        self.show_editor(&context, &look);
        self.show_delete(&context, &look, &mut action);
        self.show_preferences(&context, &look, &mut action);
        self.show_notice(&context, &look, main);
        if let Some(action) = action {
            self.perform(action);
            context.request_repaint();
        }
    }

    fn is_covered(&self) -> bool {
        self.editor.is_some() || self.deleting.is_some() || self.preferences_shown
    }

    fn selected(&self) -> Option<&Profile> {
        self.profile(self.selected?)
    }

    fn profile(&self, id: Uuid) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    fn groups(&self) -> Vec<Group> {
        let mut groups = BTreeMap::<(bool, String), Vec<Profile>>::new();
        for profile in self.profiles.iter().filter(|p| p.matches(&self.search)) {
            groups
                .entry((profile.group.is_empty(), profile.group.to_lowercase()))
                .or_default()
                .push(profile.clone());
        }
        groups
            .into_iter()
            .map(|((ungrouped, key), mut profiles)| {
                profiles.sort_by_cached_key(|profile| profile.name.to_lowercase());
                let name = if ungrouped {
                    t!("list.ungrouped").into()
                } else {
                    profiles[0].group.clone()
                };
                Group {
                    key,
                    name,
                    profiles,
                }
            })
            .collect()
    }

    fn is_open(&self, group: &Group) -> bool {
        !self.search.trim().is_empty() || !self.collapsed.contains(&group.key)
    }

    fn shortcut(&mut self, context: &Context, groups: &[Group]) -> Option<Action> {
        if self.is_covered() || Popup::is_any_open(context) {
            return None;
        }
        let consume = |shortcut| context.input_mut(|input| input.consume_shortcut(shortcut));
        if consume(&FIND) {
            self.focus_search = true;
        }
        if consume(&NEW) {
            return Some(Action::New);
        }
        if consume(&EDIT) {
            return self.selected.map(Action::Edit);
        }
        if context.memory(|memory| memory.focused().is_some()) {
            return None;
        }
        let pressed = |key| context.input(|input| input.key_pressed(key));
        let step = i32::from(pressed(Key::ArrowDown)) - i32::from(pressed(Key::ArrowUp));
        if step != 0 {
            let visible: Vec<Uuid> = groups
                .iter()
                .filter(|group| self.is_open(group))
                .flat_map(|group| group.profiles.iter().map(|profile| profile.id))
                .collect();
            let current = visible.iter().position(|&id| Some(id) == self.selected);
            let next = match current {
                Some(index) => index.saturating_add_signed(step as isize),
                None if step > 0 => 0,
                None => visible.len().saturating_sub(1),
            };
            self.reveal_selected = true;
            return visible.get(next).copied().map(Action::Select);
        }
        let target = self
            .selected()
            .filter(|profile| profile.matches(&self.search))
            .map(|profile| profile.id);
        if pressed_once(context, Key::Enter) {
            return target.map(Action::Connect);
        }
        if pressed_once(context, Key::Delete) {
            return target.map(Action::AskDelete);
        }
        None
    }

    fn sidebar(&mut self, ui: &mut Ui, look: &Look, groups: &[Group], action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            let width = ui.available_width() - CONTROL_HEIGHT - ui.spacing().item_spacing.x;
            let edit = TextEdit::singleline(&mut self.search).hint_text(t!("list.search_hint"));
            let search = widgets::field(ui, look, edit, width, 22.0);
            search.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::TextInput, true, t!("list.search"));
                info.current_text_value = Some(self.search.clone());
                info
            });
            ui.painter().text(
                search.rect.left_center() + vec2(12.0, 0.0),
                Align2::LEFT_CENTER,
                MAGNIFYING_GLASS,
                theme::icon(16.0),
                look.weak,
            );
            if search.lost_focus()
                && ui.input(|input| input.key_pressed(Key::Enter))
                && !self.search.trim().is_empty()
            {
                self.selected = groups.first().map(|group| group.profiles[0].id);
                self.reveal_selected = true;
            }
            if std::mem::take(&mut self.focus_search) {
                search.request_focus();
            }
            let new = widgets::icon_button(ui, look, PLUS, &t!("action.new"), Tone::Primary);
            if new.clicked() {
                *action = Some(Action::New);
            }
        });
        ui.add_space(4.0);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| self.list(ui, look, groups, action));
    }

    fn list(&mut self, ui: &mut Ui, look: &Look, groups: &[Group], action: &mut Option<Action>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let highlight = ui.painter().add(Shape::Noop);
        let top = ui.cursor().top();
        let mut marked = None;

        let home = list_item(
            ui,
            look,
            HOUSE,
            &t!("list.home"),
            None,
            self.selected.is_none(),
            None,
        );
        if home.clicked() {
            *action = Some(Action::Home);
        }
        if self.selected.is_none() {
            marked = Some((home.rect, ui.clip_rect()));
        }
        ui.add_space(8.0);

        for group in groups {
            let open = self.is_open(group);
            let id = widgets::id("group").with(&group.key);
            let label = format!("{} ({})", group.name, group.profiles.len());
            if group_header(ui, look, id, &label, open).clicked()
                && self.search.trim().is_empty()
                && !self.collapsed.remove(&group.key)
            {
                self.collapsed.insert(group.key.clone());
            }
            motion::reveal(ui, id, open, |ui| {
                for profile in &group.profiles {
                    let row = self.list_row(ui, look, profile, action);
                    if self.selected == Some(profile.id) {
                        marked = Some((row.rect, ui.clip_rect()));
                    }
                }
            });
            ui.add_space(8.0);
        }
        if groups.is_empty() {
            let text = if self.profiles.is_empty() {
                t!("list.empty")
            } else {
                t!("list.no_matches")
            };
            ui.horizontal(|ui| {
                ui.add_space(44.0);
                ui.weak(text);
            });
        }
        if let Some((rect, clip)) = marked {
            self.highlight(ui, look, highlight, rect, clip, top);
        }
    }

    fn highlight(
        &mut self,
        ui: &Ui,
        look: &Look,
        slot: ShapeIdx,
        rect: Rect,
        clip: Rect,
        top: f32,
    ) {
        let now = ui.input(|input| input.time);
        let target = rect.top() - top;
        let state = &mut self.highlight;
        if state.target != self.selected {
            state.target = self.selected;
            state.from = state.y - target;
            state.start = now;
        }
        let progress = ((now - state.start) as f32 / 0.26).clamp(0.0, 1.0);
        state.y = target + state.from * (1.0 - easing::cubic_out(progress));
        if progress < 1.0 {
            ui.request_repaint();
        }
        let rect = Rect::from_min_size(pos2(rect.left(), top + state.y), rect.size());
        let clip = if progress < 1.0 { ui.clip_rect() } else { clip };
        ui.painter().with_clip_rect(clip).set(
            slot,
            glass::panel(ui.ctx(), rect.shrink(1.0), &look.selected),
        );
    }

    fn list_row(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        profile: &Profile,
        action: &mut Option<Action>,
    ) -> Response {
        let id = profile.id;
        let selected = self.selected == Some(id);
        let address = profile.address();
        let row = list_item(
            ui,
            look,
            DESKTOP,
            &profile.name,
            Some(&address),
            selected,
            None,
        );
        if selected && std::mem::take(&mut self.reveal_selected) {
            row.scroll_to_me(None);
        }
        let connect_key = row.has_focus() && pressed_once(ui.ctx(), Key::Enter);
        if row.double_clicked() || connect_key {
            *action = Some(Action::Connect(id));
        } else if row.has_focus() && pressed_once(ui.ctx(), Key::Delete) {
            *action = Some(Action::AskDelete(id));
        } else if row.clicked() || row.secondary_clicked() {
            *action = Some(Action::Select(id));
        }
        widgets::menu(Popup::context_menu(&row), look, 176.0, |ui| {
            for (glyph, label, tone, choice) in [
                (PLAY, t!("action.connect"), Tone::Plain, Action::Connect(id)),
                (
                    PENCIL_SIMPLE,
                    t!("action.edit"),
                    Tone::Plain,
                    Action::Edit(id),
                ),
                (
                    COPY,
                    t!("action.duplicate"),
                    Tone::Plain,
                    Action::Duplicate(id),
                ),
                (
                    EXPORT,
                    t!("action.export"),
                    Tone::Plain,
                    Action::Export(Some(id)),
                ),
                (
                    TRASH,
                    t!("action.delete"),
                    Tone::Danger,
                    Action::AskDelete(id),
                ),
            ] {
                if widgets::menu_item(ui, look, glyph, &label, tone) {
                    *action = Some(choice);
                }
            }
        });
        row
    }

    fn main(&mut self, ui: &mut Ui, look: &Look, action: &mut Option<Action>) {
        let now = ui.input(|input| input.time);
        if self.shown != Some(self.selected) {
            self.shown = Some(self.selected);
            self.shown_since = now;
        }
        let progress = ((now - self.shown_since) as f32 / 0.28).clamp(0.0, 1.0);
        if progress < 1.0 {
            ui.request_repaint();
        }
        let shown = easing::cubic_out(progress);
        ScrollArea::vertical()
            .id_salt(self.selected)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.multiply_opacity(shown);
                let area = ui.available_rect_before_wrap();
                if area.top() >= ui.clip_rect().top() {
                    ui.set_clip_rect(ui.ctx().content_rect());
                }
                let top = area.top() + 6.0 + 12.0 * (1.0 - shown);
                let column = column(ui.ctx().content_rect(), area);
                let content =
                    Rect::from_min_size(pos2(column.min, top), vec2(column.span(), area.height()));
                ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    match self.selected() {
                        Some(profile) => details(ui, look, profile, action),
                        None => self.home(ui, look, action),
                    }
                    ui.add_space(GAP);
                });
            });
    }

    fn home(&self, ui: &mut Ui, look: &Look, action: &mut Option<Action>) {
        card(ui, look, |ui| {
            ui.label(theme::title(t!("home.title"), 28.0));
            if self.profiles.is_empty() {
                ui.label(t!("home.intro"));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if widgets::button(ui, look, &t!("action.add"), Tone::Primary).clicked() {
                        *action = Some(Action::New);
                    }
                    if widgets::button(ui, look, &t!("action.import"), Tone::Plain).clicked() {
                        *action = Some(Action::Import);
                    }
                });
                return;
            }
            let count = self.profiles.len();
            ui.weak(t!(plural("home.saved", count), count = count));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if widgets::button(ui, look, &t!("action.import"), Tone::Plain).clicked() {
                    *action = Some(Action::Import);
                }
                if widgets::button(ui, look, &t!("action.export"), Tone::Plain).clicked() {
                    *action = Some(Action::Export(None));
                }
            });
        });
        if self.profiles.is_empty() {
            return;
        }
        let mut recent: Vec<_> = self
            .profiles
            .iter()
            .filter_map(|profile| Some((profile.last_connected?, profile)))
            .collect();
        recent.sort_by_key(|&(time, _)| std::cmp::Reverse(time));
        ui.add_space(GAP - 8.0);
        card(ui, look, |ui| {
            ui.label(theme::title(t!("home.recent"), 17.0));
            if recent.is_empty() {
                ui.weak(t!("home.recent_empty"));
                return;
            }
            ui.spacing_mut().item_spacing.y = 2.0;
            for (time, profile) in recent.into_iter().take(RECENT_LIMIT) {
                let (address, note) = (profile.address(), time_ago(now(), time));
                let scope = UiBuilder::new().scope_id(widgets::id("recent").with(profile.id));
                let row = ui
                    .scope_builder(scope, |ui| {
                        list_item(
                            ui,
                            look,
                            DESKTOP,
                            &profile.name,
                            Some(&address),
                            false,
                            Some(&note),
                        )
                    })
                    .inner;
                if row.clicked() {
                    *action = Some(Action::Connect(profile.id));
                }
            }
        });
    }

    fn show_editor(&mut self, context: &Context, look: &Look) {
        let mut names = BTreeMap::new();
        for profile in self.profiles.iter().filter(|p| !p.group.is_empty()) {
            names
                .entry(profile.group.to_lowercase())
                .or_insert_with(|| profile.group.clone());
        }
        let names: Vec<_> = names.into_values().collect();
        let editor = &mut self.editor;
        let modal = motion::dialog(
            context,
            widgets::id("editor"),
            self.editing,
            look.scrim,
            |ui| {
                widgets::panel(ui, &look.dialog, 26, |ui| {
                    editor
                        .as_mut()
                        .map_or(Outcome::Cancel, |editor| editor.show(ui, look, &names))
                })
            },
        );
        let Some(modal) = modal else {
            if self.editor.take().is_some() {
                context.data_mut(|data| data.remove_by_type::<TextEditState>());
            }
            return;
        };
        if !self.editing {
            return;
        }
        let dismissed = modal.should_close() && !modal.backdrop_response.clicked();
        match modal.inner {
            Outcome::Save => {
                if let Some(mut editor) = self.editor.take() {
                    match self.save(&mut editor) {
                        Ok(()) => self.editing = false,
                        Err(error) => editor.error = Some(error),
                    }
                    self.editor = Some(editor);
                }
            }
            Outcome::Cancel => self.editing = false,
            Outcome::Editing => self.editing = !dismissed,
        }
    }

    fn show_delete(&mut self, context: &Context, look: &Look, action: &mut Option<Action>) {
        let profile = self.deleting.clone().unwrap_or_default();
        let open = self.confirming;
        let modal = motion::dialog(context, widgets::id("delete"), open, look.scrim, |ui| {
            widgets::panel(ui, &look.dialog, 26, |ui| {
                ui.set_width(360.0);
                ui.label(theme::title(t!("delete.title"), 20.0));
                ui.colored_label(look.weak, t!("delete.text", name = profile.name));
                ui.add_space(10.0);
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), CONTROL_HEIGHT),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        let cancel = widgets::button(ui, look, &t!("action.cancel"), Tone::Plain);
                        if open && ui.memory(|memory| memory.focused().is_none()) {
                            cancel.request_focus();
                        }
                        let delete =
                            widgets::button(ui, look, &t!("delete.confirm"), Tone::Destructive);
                        (cancel.clicked(), delete.clicked())
                    },
                )
                .inner
            })
        });
        let Some(modal) = modal else {
            self.deleting = None;
            return;
        };
        let (cancel, delete) = modal.inner;
        if delete && open {
            *action = Some(Action::Delete(profile.id));
        } else if cancel || modal.should_close() {
            self.confirming = false;
        }
    }

    fn show_notice(&mut self, context: &Context, look: &Look, main: Rect) {
        let left = self.notice.as_mut().map_or(Duration::ZERO, |notice| {
            let time = if notice.is_error {
                ERROR_TIME
            } else {
                NOTICE_TIME
            };
            let since = notice.since.get_or_insert_with(Instant::now);
            time.saturating_sub(since.elapsed())
        });
        let id = widgets::id("notice");
        let shown =
            context.animate_bool_with_time_and_easing(id, !left.is_zero(), 0.24, easing::cubic_out);
        if !left.is_zero() {
            context.request_repaint_after(left);
        }
        let Some(notice) = self.notice.as_ref().filter(|_| shown > 0.0) else {
            return;
        };
        let center = column(context.content_rect(), main).center();
        let bottom = pos2(center, main.bottom() - 10.0 - 18.0 * shown);
        let color = if notice.is_error {
            look.danger
        } else {
            look.strong
        };
        let material = Material {
            radius: 18.0,
            ..look.dialog
        };
        Area::new(id)
            .order(Order::Tooltip)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(bottom)
            .interactable(false)
            .fade_in(false)
            .show(context, |ui| {
                ui.multiply_opacity(shown);
                ui.set_max_width(2.0 * (center - main.left()) - 80.0);
                widgets::panel(ui, &material, 11, |ui| {
                    ui.add(Label::new(RichText::new(&notice.text).color(color)).wrap());
                });
            });
    }

    fn perform(&mut self, action: Action) {
        let result = match action {
            Action::Home => {
                self.selected = None;
                Ok(())
            }
            Action::New => {
                let group = self.selected().map(|p| p.group.clone()).unwrap_or_default();
                self.open_editor(Editor::create(group));
                Ok(())
            }
            Action::Select(id) => {
                self.selected = Some(id);
                Ok(())
            }
            Action::Connect(id) => self.connect(id),
            Action::Edit(id) => {
                self.edit(id);
                Ok(())
            }
            Action::Duplicate(id) => self.duplicate(id),
            Action::AskDelete(id) => {
                self.selected = Some(id);
                self.deleting = self.profile(id).cloned();
                self.confirming = true;
                Ok(())
            }
            Action::Delete(id) => self.delete(id),
            Action::Import => {
                self.ask_import();
                Ok(())
            }
            Action::Export(id) => {
                self.ask_export(id);
                Ok(())
            }
            Action::Autostart(on) => self.set_autostart(on),
            Action::HideWarnings(on) => self.set_hide_warnings(on),
            Action::Language(language) => self.set_language(language),
            Action::Render(rendering) => {
                self.update_settings(|settings| settings.rendering = rendering)
            }
        };
        if let Err(text) = result {
            self.notify(text, true);
        }
    }

    fn open_editor(&mut self, editor: Editor) {
        self.editor = Some(editor);
        self.editing = true;
    }

    fn report(&mut self, text: impl Into<String>) {
        self.notify(text.into(), false);
    }

    fn notify(&mut self, text: String, is_error: bool) {
        self.notice = Some(Notice {
            text,
            is_error,
            since: (!is_error).then(Instant::now),
        });
    }

    fn shows_error(&self) -> bool {
        self.notice.as_ref().is_some_and(|notice| {
            notice.is_error
                && notice
                    .since
                    .is_none_or(|since| since.elapsed() < ERROR_TIME)
        })
    }

    fn commit(&mut self, change: impl FnOnce(&mut Vec<Profile>)) -> Result<(), String> {
        let mut profiles = self.profiles.clone();
        change(&mut profiles);
        self.store
            .save(&profiles)
            .map_err(|error| t!("error.save_connections", error = error))?;
        self.profiles = profiles;
        Ok(())
    }

    fn connect(&mut self, id: Uuid) -> Result<(), String> {
        let just_launched = self
            .last_launch
            .is_some_and(|time| time.elapsed() < RELAUNCH_GUARD);
        if just_launched {
            return Ok(());
        }
        self.last_launch = Some(Instant::now());
        self.startup.queue.retain(|&queued| queued != id);
        self.open(id)
    }

    fn edit(&mut self, id: Uuid) {
        if let Some(profile) = self.profile(id).cloned() {
            self.selected = Some(id);
            let password = self.desktop.password(id).map_err(password_error);
            self.open_editor(Editor::edit(profile, password));
        }
    }

    fn save(&mut self, editor: &mut Editor) -> Result<(), String> {
        editor.validate()?;
        let profile = editor.profile.clone();
        let changed = editor.password_changed();
        if changed {
            let password = Some(editor.password.as_str()).filter(|text| !text.is_empty());
            self.desktop
                .set_password(&profile, password)
                .map_err(password_error)?;
        }
        let saved = self.commit(|profiles| {
            match profiles.iter_mut().find(|found| found.id == profile.id) {
                Some(found) => {
                    *found = Profile {
                        last_connected: found.last_connected,
                        ..profile.clone()
                    }
                }
                None => profiles.push(profile.clone()),
            }
        });
        if saved.is_err() && changed {
            let _ = self.desktop.set_password(&profile, editor.saved_password());
        }
        saved?;
        self.selected = Some(profile.id);
        self.reveal_selected = true;
        self.report(t!("notice.saved", name = profile.name));
        Ok(())
    }

    fn duplicate(&mut self, id: Uuid) -> Result<(), String> {
        let Some(copy) = self.profile(id).map(Profile::duplicate) else {
            return Ok(());
        };
        let password = self.desktop.password(id).map_err(password_error)?;
        if password.is_some() {
            self.desktop
                .set_password(&copy, password.as_deref())
                .map_err(password_error)?;
        }
        if let Err(error) = self.commit(|profiles| profiles.push(copy.clone())) {
            let _ = self.desktop.set_password(&copy, None);
            return Err(error);
        }
        self.selected = Some(copy.id);
        self.reveal_selected = true;
        self.report(t!("notice.created", name = copy.name));
        Ok(())
    }

    fn delete(&mut self, id: Uuid) -> Result<(), String> {
        self.confirming = false;
        let Some(profile) = self.profile(id).cloned() else {
            return Ok(());
        };
        self.commit(|profiles| profiles.retain(|profile| profile.id != id))?;
        self.selected = None;
        self.report(t!("notice.deleted", name = profile.name));
        self.desktop
            .set_password(&profile, None)
            .map_err(password_error)
    }
}

fn pressed_once(context: &Context, wanted: Key) -> bool {
    context.input(|input| {
        input.events.iter().any(|event| {
            matches!(event, Event::Key { key, pressed: true, repeat: false, .. } if *key == wanted)
        })
    })
}

fn column(window: Rect, area: Rect) -> Rangef {
    let margin = 1.5 * GAP;
    let left = area.left() + margin;
    let centered = 2.0 * (window.center().x - left);
    let width = centered
        .clamp(CONTENT_MIN_WIDTH, CONTENT_WIDTH)
        .min(area.width() - 2.0 * margin);
    let left = left.max(window.center().x - width / 2.0);
    Rangef::new(left, left + width)
}

fn card(ui: &mut Ui, look: &Look, content: impl FnOnce(&mut Ui)) {
    widgets::panel(ui, &look.surface, 24, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
}

fn details(ui: &mut Ui, look: &Look, profile: &Profile, action: &mut Option<Action>) {
    card(ui, look, |ui| {
        ui.add(Label::new(theme::title(&profile.name, 28.0)).wrap());
        let address = RichText::new(profile.address()).color(look.weak);
        ui.add(Label::new(address).selectable(true));
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            for (label, tone, choice) in [
                (
                    t!("action.connect"),
                    Tone::Primary,
                    Action::Connect(profile.id),
                ),
                (t!("action.edit"), Tone::Plain, Action::Edit(profile.id)),
                (
                    t!("action.duplicate"),
                    Tone::Plain,
                    Action::Duplicate(profile.id),
                ),
                (
                    t!("action.export"),
                    Tone::Plain,
                    Action::Export(Some(profile.id)),
                ),
                (
                    t!("action.delete"),
                    Tone::Danger,
                    Action::AskDelete(profile.id),
                ),
            ] {
                if widgets::button(ui, look, &label, tone).clicked() {
                    *action = Some(choice);
                }
            }
        });
    });
    ui.add_space(GAP - 8.0);

    let shared: Vec<_> = [
        (profile.clipboard, t!("share.clipboard")),
        (profile.drives, t!("share.drives")),
        (profile.printers, t!("share.printers")),
    ]
    .into_iter()
    .filter_map(|(on, label)| on.then_some(label))
    .collect();
    let or = |text: &str, empty: Cow<'static, str>| {
        if text.is_empty() {
            empty.into_owned()
        } else {
            text.to_owned()
        }
    };
    let rows = [
        (t!("field.group"), or(&profile.group, t!("value.none"))),
        (
            t!("field.username"),
            or(&profile.username, t!("value.no_username")),
        ),
        (
            t!("field.display"),
            if profile.screen == Screen::Window {
                t!(
                    "value.window",
                    width = profile.width,
                    height = profile.height
                )
                .into()
            } else {
                profile.screen.label()
            },
        ),
        (t!("field.audio"), profile.audio.label()),
        (
            t!("field.shared"),
            or(&shared.join(", "), t!("value.nothing_shared")),
        ),
        (
            t!("field.startup"),
            if profile.auto_open {
                t!("value.opens_automatically").into()
            } else {
                t!("value.startup_off").into()
            },
        ),
        (
            t!("field.last_opened"),
            profile
                .last_connected
                .map_or_else(|| t!("value.never").into(), |time| time_ago(now(), time)),
        ),
    ];
    card(ui, look, |ui| {
        ui.spacing_mut().interact_size.y = 26.0;
        let width = widgets::widest(ui, rows.iter().map(|(label, _)| label.clone()), 120.0);
        for (label, value) in rows {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(width, 24.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(width);
                        ui.weak(label);
                    },
                );
                ui.add(Label::new(value).wrap());
            });
        }
    });
    if !profile.notes.trim().is_empty() {
        ui.add_space(GAP - 8.0);
        card(ui, look, |ui| {
            ui.label(theme::title(t!("field.notes"), 17.0));
            ui.add(Label::new(&profile.notes).wrap().selectable(true));
        });
    }
}

fn group_header(ui: &mut Ui, look: &Look, id: Id, label: &str, open: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, open, label));
    let hover = widgets::hover(ui, &response);
    let turn = ui.animate_bool_with_time_and_easing(id.with("turn"), open, 0.2, easing::cubic_out);
    let color = look.weak.lerp_to_gamma(look.strong, hover);
    let glyph = ui
        .painter()
        .layout_no_wrap(CARET_RIGHT.into(), theme::icon(13.0), color);
    let center = pos2(rect.left() + 16.0, rect.center().y);
    let caret = egui::epaint::TextShape::new(center - glyph.size() / 2.0, glyph, color)
        .with_angle_and_anchor(turn * std::f32::consts::FRAC_PI_2, Align2::CENTER_CENTER);
    ui.painter().add(caret);
    let left = pos2(rect.left() + 28.0, rect.center().y);
    widgets::line(
        ui,
        label,
        theme::medium(13.0),
        color,
        left,
        rect.width() - 34.0,
    );
    widgets::focus_ring(ui, look, rect, 10.0, &response);
    response
}

fn list_item(
    ui: &mut Ui,
    look: &Look,
    glyph: &str,
    name: &str,
    address: Option<&str>,
    selected: bool,
    note: Option<&str>,
) -> Response {
    let height = if address.is_some() { 50.0 } else { 40.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, name));
    widgets::reveal_focus(&response);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hover = widgets::hover(ui, &response);
    if !selected {
        ui.painter().rect_filled(
            rect.shrink(1.0),
            look.selected.radius,
            look.hover.gamma_multiply(hover),
        );
    }
    let on = ui.animate_bool(response.id.with("selected"), selected);
    let tint = look.weak.lerp_to_gamma(look.strong, on.max(hover));
    let icon = pos2(rect.left() + 24.0, rect.center().y);
    ui.painter()
        .text(icon, Align2::CENTER_CENTER, glyph, theme::icon(19.0), tint);

    let left = rect.left() + 44.0;
    let mut width = rect.right() - left - 12.0;
    let small = TextStyle::Small.resolve(ui.style());
    if let Some(note) = note {
        let galley = ui
            .painter()
            .layout_no_wrap(note.to_owned(), small.clone(), look.weak);
        width -= galley.size().x + 12.0;
        let position = pos2(
            rect.right() - 12.0 - galley.size().x,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(position, galley, look.weak);
    }
    let offset = if address.is_some() { 9.5 } else { 0.0 };
    let center = rect.center().y;
    let font = theme::medium(14.5);
    widgets::line(
        ui,
        name,
        font,
        look.strong,
        pos2(left, center - offset),
        width,
    );
    if let Some(address) = address {
        let position = pos2(left, center + offset);
        let color = look.weak.lerp_to_gamma(look.strong, 0.5 * on);
        widgets::line(ui, address, small, color, position, width);
    }
    widgets::focus_ring(ui, look, rect.shrink(1.0), look.selected.radius, &response);
    response
}

fn password_error(error: io::Error) -> String {
    t!("error.password_access", error = error).into()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn time_ago(now: u64, then: u64) -> String {
    let minutes = usize::try_from(now.saturating_sub(then) / 60).unwrap_or(usize::MAX);
    let (key, count) = match minutes {
        0 => return t!("time.now").into(),
        1..60 => (plural("time.minutes", minutes), minutes),
        60..1440 => (plural("time.hours", minutes / 60), minutes / 60),
        _ => (plural("time.days", minutes / 1440), minutes / 1440),
    };
    t!(key, count = count).into()
}

#[cfg(test)]
mod tests;
