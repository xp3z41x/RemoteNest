use super::*;
use crate::{store::Opened, warnings::Prompt};
use egui_kittest::{Harness, kittest::Queryable};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    path::PathBuf,
    rc::Rc,
    sync::mpsc::{Receiver, channel},
};

#[derive(Default)]
struct State {
    connected: Vec<(String, Option<String>)>,
    passwords: HashMap<Uuid, String>,
    failure: Option<String>,
    unreadable: bool,
    offline: bool,
    autostart: bool,
    unverified: usize,
    prompts: HashMap<Prompt, u32>,
    declines: bool,
    files: Vec<PathBuf>,
    language: Option<Language>,
}

fn reply<T>(value: T) -> Receiver<T> {
    let (sender, receiver) = channel();
    sender.send(value).unwrap();
    receiver
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<State>>);

impl Desktop for Fake {
    fn connect(&self, profile: &Profile, verify_server: bool) -> Result<(), String> {
        let mut state = self.0.borrow_mut();
        state.unverified += usize::from(!verify_server);
        if let Some(failure) = &state.failure {
            return Err(failure.clone());
        }
        let password = state.passwords.get(&profile.id).cloned();
        state.connected.push((profile.host.clone(), password));
        Ok(())
    }

    fn password(&self, id: Uuid) -> io::Result<Option<String>> {
        let state = self.0.borrow();
        if state.unreadable {
            return Err(io::Error::other("locked"));
        }
        Ok(state.passwords.get(&id).cloned())
    }

    fn set_password(&self, profile: &Profile, password: Option<&str>) -> io::Result<()> {
        let passwords = &mut self.0.borrow_mut().passwords;
        match password {
            Some(password) => passwords.insert(profile.id, password.into()),
            None => passwords.remove(&profile.id),
        };
        Ok(())
    }

    fn network_ready(&self) -> bool {
        !self.0.borrow().offline
    }

    fn language(&self) -> Language {
        Language::English
    }

    fn set_language(&self, language: Language) {
        self.0.borrow_mut().language = Some(language);
    }

    fn autostart(&self) -> io::Result<bool> {
        Ok(self.0.borrow().autostart)
    }

    fn set_autostart(&self, on: bool) -> io::Result<()> {
        self.0.borrow_mut().autostart = on;
        Ok(())
    }

    fn prompt(&self, prompt: &Prompt) -> io::Result<Option<u32>> {
        Ok(self.0.borrow().prompts.get(prompt).copied())
    }

    fn set_prompt(&self, prompt: &Prompt, value: Option<u32>) -> io::Result<()> {
        assert_ne!(prompt, &Prompt::Redirection);
        self.0.borrow_mut().set(prompt, value);
        Ok(())
    }

    fn set_redirection_prompt(&self, value: Option<u32>) -> Receiver<Result<(), String>> {
        let mut state = self.0.borrow_mut();
        if state.declines {
            return reply(Err("declined".into()));
        }
        state.set(&Prompt::Redirection, value);
        reply(Ok(()))
    }

    fn choose_files(&self) -> Receiver<Vec<PathBuf>> {
        reply(self.0.borrow().files.clone())
    }

    fn choose_destination(&self, _name: &str) -> Receiver<Vec<PathBuf>> {
        reply(self.0.borrow().files.clone())
    }
}

impl State {
    fn set(&mut self, prompt: &Prompt, value: Option<u32>) {
        match value {
            Some(value) => self.prompts.insert(prompt.clone(), value),
            None => self.prompts.remove(prompt),
        };
    }
}

struct Fixture {
    ui: Harness<'static, App<Fake>>,
    desktop: Fake,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new(names: &[(&str, &str)]) -> Self {
        Self::with(names, |_| {})
    }

    fn with(names: &[(&str, &str)], change: impl Fn(&mut Profile)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let Opened::Ready(store, _) = Store::open(dir.path()).unwrap() else {
            panic!("store is locked");
        };
        let mut profiles: Vec<_> = names
            .iter()
            .map(|(name, group)| Profile {
                name: (*name).into(),
                group: (*group).into(),
                host: format!("{}.example.com", name.to_lowercase()),
                username: "ana".into(),
                ..Default::default()
            })
            .collect();
        profiles.iter_mut().for_each(change);
        store.save(&profiles).unwrap();
        let desktop = Fake::default();
        let settings = store.settings().unwrap();
        let mut app = App::new(store, profiles, settings, desktop.clone());
        app.startup.next += Duration::from_secs(3600);
        let mut ready = false;
        let mut ui = Harness::builder()
            .with_size([1000.0, 900.0])
            .with_step_dt(1.0 / 60.0)
            .with_max_steps(200)
            .build_ui_state(
                move |ui, app: &mut App<Fake>| {
                    if !std::mem::replace(&mut ready, true) {
                        theme::install(ui.ctx());
                        return;
                    }
                    app.advance(ui.ctx());
                    app.show(ui);
                },
                app,
            );
        ui.run();
        Self { ui, desktop, dir }
    }

    fn settle(&mut self) {
        self.ui.run();
        self.ui.run_steps(5);
    }

    fn click(&mut self, label: &str) {
        self.ui.get_by_label(label).click();
        self.settle();
    }

    fn fill(&mut self, label: &str, text: &str) {
        self.click(label);
        self.ui.get_by_label(label).type_text(text);
        self.settle();
    }

    fn press(&mut self, key: Key) {
        self.ui.key_press(key);
        self.settle();
    }

    fn press_with_control(&mut self, key: Key) {
        self.ui.key_press_modifiers(Modifiers::COMMAND, key);
        self.settle();
    }

    fn saved(&self) -> Vec<Profile> {
        let bytes = fs::read(self.dir.path().join("connections.json")).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn id(&self, name: &str) -> Uuid {
        let mut profiles = self.ui.state().profiles.iter();
        profiles.find(|profile| profile.name == name).unwrap().id
    }

    fn launch_next(&mut self) {
        self.ui.state_mut().startup.next = Instant::now();
        self.settle();
    }

    fn hosts(&self) -> Vec<String> {
        let state = self.desktop.0.borrow();
        state
            .connected
            .iter()
            .map(|(host, _)| host.clone())
            .collect()
    }

    fn prompt(&self, prompt: Prompt) -> Option<u32> {
        self.desktop.0.borrow().prompts.get(&prompt).copied()
    }

    fn notice(&self) -> (&str, bool) {
        let notice = self.ui.state().notice.as_ref().unwrap();
        (&notice.text, notice.is_error)
    }

    fn connections(&self) -> usize {
        self.desktop.0.borrow().connected.len()
    }
}

#[test]
fn creates_a_connection_and_opens_it() {
    let mut app = Fixture::new(&[]);
    app.press_with_control(Key::N);
    app.ui.get_by_label("Name").type_text("Web");
    app.ui.run();
    app.fill("Group", "Production");
    app.fill("Host", "web.example.com");
    app.fill("Username", "ana");
    app.fill("Password", "secret");
    app.press(Key::Enter);

    let saved = app.saved();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "Web");
    assert_eq!(saved[0].group, "Production");
    assert!(app.ui.query_by_label("Production (1)").is_some());
    let raw = fs::read_to_string(app.dir.path().join("connections.json")).unwrap();
    assert!(!raw.contains("secret"));

    app.click("Connect");
    assert_eq!(
        app.desktop.0.borrow().connected,
        [("web.example.com".into(), Some("secret".into()))]
    );
    assert!(app.saved()[0].last_connected.is_some());
}

#[test]
fn invalid_input_keeps_the_editor_open() {
    let mut app = Fixture::new(&[]);
    app.click("New connection");
    app.click("Save");
    assert!(app.ui.query_by_label("Name is required.").is_some());
    assert!(app.ui.state().editor.is_some());
    app.press(Key::Escape);
    assert!(app.ui.state().editor.is_none());
    assert!(app.saved().is_empty());
}

#[test]
fn editing_keeps_identity_history_and_password() {
    let mut app = Fixture::new(&[("Web", "")]);
    let id = app.id("Web");
    app.ui.state_mut().profiles[0].last_connected = Some(5);
    app.desktop
        .0
        .borrow_mut()
        .passwords
        .insert(id, "old".into());
    app.click("Web");
    app.press_with_control(Key::E);
    app.fill("Name", "2");
    app.click("Save");
    let saved = &app.saved()[0];
    assert!(saved.name.contains('2'));
    assert_eq!((saved.id, saved.last_connected), (id, Some(5)));
    assert_eq!(app.desktop.0.borrow().passwords[&id], "old");
}

#[test]
fn clearing_the_password_removes_it() {
    let mut app = Fixture::new(&[("Web", "")]);
    let id = app.id("Web");
    app.desktop
        .0
        .borrow_mut()
        .passwords
        .insert(id, "old".into());
    app.click("Web");
    app.click("Edit");
    app.click("Password");
    app.press_with_control(Key::A);
    app.press(Key::Backspace);
    app.click("Save");
    assert!(app.desktop.0.borrow().passwords.is_empty());
}

#[test]
fn unreadable_password_is_reported_and_preserved() {
    let mut app = Fixture::new(&[("Web", "")]);
    let id = app.id("Web");
    {
        let mut state = app.desktop.0.borrow_mut();
        state.passwords.insert(id, "old".into());
        state.unreadable = true;
    }
    app.click("Web");
    app.click("Edit");
    assert!(app.ui.query_by_label_contains("locked").is_some());
    app.click("Save");
    assert_eq!(app.desktop.0.borrow().passwords[&id], "old");
}

#[test]
fn duplicate_copies_the_password() {
    let mut app = Fixture::new(&[("Web", "Lab")]);
    let id = app.id("Web");
    app.desktop.0.borrow_mut().passwords.insert(id, "pw".into());
    app.click("Web");
    app.click("Duplicate");
    let copy = app.id("Web (copy)");
    assert_eq!(app.desktop.0.borrow().passwords[&copy], "pw");
    assert_eq!(app.ui.state().selected, Some(copy));
    assert_eq!(app.saved().len(), 2);
}

#[test]
fn delete_asks_first_and_defaults_to_cancel() {
    let mut app = Fixture::new(&[("Web", "")]);
    let id = app.id("Web");
    app.desktop.0.borrow_mut().passwords.insert(id, "pw".into());
    app.press(Key::ArrowDown);
    app.press(Key::Delete);
    app.press(Key::Enter);
    assert!(!app.ui.state().confirming);
    assert_eq!(app.saved().len(), 1);

    app.click("Delete");
    app.click("Delete permanently");
    assert!(app.saved().is_empty());
    assert!(app.desktop.0.borrow().passwords.is_empty());
}

#[test]
fn double_click_connects_once() {
    let mut app = Fixture::new(&[("Web", "")]);
    for _ in 0..3 {
        app.ui.get_by_label("Web").click();
    }
    app.ui.run();
    assert_eq!(app.connections(), 1);
}

#[test]
fn keyboard_selects_and_connects() {
    let mut app = Fixture::new(&[("Beta", "Lab"), ("alpha", "Lab"), ("Loose", "")]);
    app.press(Key::ArrowDown);
    assert_eq!(app.ui.state().selected, Some(app.id("alpha")));
    app.press(Key::ArrowDown);
    app.press(Key::Enter);
    assert_eq!(app.desktop.0.borrow().connected[0].0, "beta.example.com");
}

#[test]
fn search_then_enter_selects_the_first_match() {
    let mut app = Fixture::new(&[("Web", ""), ("Db", "")]);
    app.click("Web");
    app.press_with_control(Key::F);
    app.ui.get_by_label("Search").type_text("db");
    app.settle();
    assert!(app.ui.query_by_label("Ungrouped (1)").is_some());
    app.press(Key::Delete);
    assert!(!app.ui.state().confirming);
    app.press(Key::Enter);
    assert_eq!(app.connections(), 0);
    assert_eq!(app.ui.state().selected, Some(app.id("Db")));
    app.press(Key::Enter);
    assert_eq!(app.desktop.0.borrow().connected[0].0, "db.example.com");
}

#[test]
fn keys_ignore_a_selection_hidden_by_the_search() {
    let mut app = Fixture::new(&[("Web", ""), ("Db", "")]);
    app.click("Web");
    app.ui.state_mut().search = "db".into();
    app.press(Key::Enter);
    app.press(Key::Delete);
    assert_eq!(app.connections(), 0);
    assert!(!app.ui.state().confirming);
}

#[test]
fn double_clicking_a_recent_connection_only_connects() {
    let mut app = Fixture::new(&[(&"long name ".repeat(6), "")]);
    app.ui.state_mut().profiles[0].last_connected = Some(1);
    app.settle();
    let recent = app.ui.get_all_by_role(egui::Role::Button).last().unwrap();
    recent.click();
    recent.click();
    app.settle();
    assert_eq!(app.connections(), 1);
    assert_eq!(app.saved().len(), 1);
    assert!(app.ui.state().editor.is_none() && app.ui.state().selected.is_none());
}

#[test]
fn holding_enter_saves_without_connecting() {
    let mut app = Fixture::new(&[("Web", "")]);
    app.click("Web");
    app.click("Edit");
    for repeat in [false, true, true] {
        app.ui.event(Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        });
        app.settle();
    }
    assert!(app.ui.state().editor.is_none());
    assert_eq!(app.connections(), 0);
}

#[test]
fn delete_works_on_a_focused_row() {
    let mut app = Fixture::new(&[("Web", "")]);
    app.ui.get_by_label("Web").focus();
    app.settle();
    app.press(Key::Delete);
    assert!(app.ui.state().confirming);
}

#[test]
fn share_options_keep_their_names() {
    let mut app = Fixture::new(&[]);
    app.click("New connection");
    for name in ["Clipboard", "Drives", "Printers"] {
        app.ui.get_by_role_and_label(egui::Role::CheckBox, name);
    }
}

#[test]
fn search_reveals_collapsed_groups_without_reopening_them() {
    let mut app = Fixture::new(&[("Web", "Lab")]);
    app.click("Lab (1)");
    assert!(app.ui.query_by_label("Web").is_none());
    app.fill("Search", "we");
    assert!(app.ui.query_by_label("Web").is_some());
    app.ui.state_mut().search.clear();
    app.ui.run();
    assert!(app.ui.query_by_label("Web").is_none());
}

#[test]
fn failed_connection_is_shown_and_not_recorded() {
    let mut app = Fixture::new(&[("Web", "")]);
    app.desktop.0.borrow_mut().failure = Some("no client".into());
    app.click("Web");
    app.click("Connect");
    assert!(app.ui.query_by_label("Web: no client").is_some());
    assert_eq!(app.saved()[0].last_connected, None);
}

#[test]
fn groups_ignore_case_and_ungrouped_comes_last() {
    let app = Fixture::new(&[("A", "prod"), ("B", "Prod"), ("C", ""), ("D", "zeta")]);
    let groups = app.ui.state().groups();
    let names: Vec<_> = groups.iter().map(|group| group.name.as_str()).collect();
    assert_eq!(names, ["prod", "zeta", "Ungrouped"]);
    assert_eq!(groups[0].profiles.len(), 2);
}

#[test]
fn formats_elapsed_time() {
    for (elapsed, expected) in [
        (59, "Just now"),
        (60, "1 minute ago"),
        (7200, "2 hours ago"),
        (86_400, "1 day ago"),
    ] {
        assert_eq!(time_ago(1_000_000, 1_000_000 - elapsed), expected);
    }
}

#[test]
fn keys_are_ignored_until_a_dialog_is_gone() {
    let mut app = Fixture::new(&[("Web", "")]);
    app.press(Key::ArrowDown);
    app.press(Key::Delete);
    app.ui.key_press(Key::Enter);
    app.ui.run_steps(3);
    assert!(!app.ui.state().confirming && app.ui.state().deleting.is_some());
    app.ui.key_press(Key::Enter);
    app.settle();
    assert_eq!(app.connections(), 0);
    app.press(Key::Enter);
    assert_eq!(app.connections(), 1);
}

#[test]
fn theme_can_change_while_a_dialog_is_open() {
    let mut app = Fixture::new(&[]);
    app.click("New connection");
    app.click("Use light theme");
    assert!(app.ui.state().editing);
    assert!(!app.ui.state().store.settings().unwrap().dark);
    assert!(app.ui.query_by_label("Use dark theme").is_some());
}

#[test]
fn focus_scrolls_a_hidden_row_into_view() {
    let names: Vec<_> = (0..40).map(|index| format!("Host {index:02}")).collect();
    let profiles: Vec<_> = names.iter().map(|name| (name.as_str(), "")).collect();
    let mut app = Fixture::new(&profiles);
    app.ui.get_by_label("Host 39").focus();
    app.settle();
    assert!(app.ui.get_by_label("Host 39").rect().bottom() < 900.0);
}

#[test]
fn wheel_scrolls_smoothly_and_settles() {
    let names: Vec<_> = (0..40).map(|index| format!("Host {index:02}")).collect();
    let profiles: Vec<_> = names.iter().map(|name| (name.as_str(), "")).collect();
    let mut app = Fixture::new(&profiles);
    app.ui.ctx.add_plugin(crate::motion::SmoothWheel::default());
    let top = |app: &Fixture| app.ui.get_by_label("Host 05").rect().top();
    let start = top(&app);
    app.ui.get_by_label("Host 05").hover();
    app.ui.event(Event::MouseWheel {
        source: egui::MouseWheelSource::Wheel,
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, -2.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    app.ui.run_steps(4);
    let early = start - top(&app);
    app.settle();
    let total = start - top(&app);
    assert!(early > 0.0 && early < total, "{early} {total}");
    assert!((total - 144.0).abs() < 2.0, "{total}");
}

#[test]
fn content_is_centered_on_the_window() {
    for (width, centered) in [(1920.0, true), (1200.0, true), (820.0, false)] {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 760.0));
        let area = window.with_min_x(GAP + SIDEBAR_WIDTH);
        let column = column(window, area);
        assert!(column.min > area.left() && column.max < area.right());
        assert_eq!(column.center() == window.center().x, centered);
    }
}

const HIDE: &str = "Hide Windows security warnings";

fn host(name: &str) -> Prompt {
    Prompt::Host(format!("{name}.example.com"))
}

#[test]
fn marked_connections_open_one_at_a_time() {
    let mut app = Fixture::with(&[("A", ""), ("B", ""), ("C", "")], |profile| {
        profile.auto_open = profile.name != "B";
    });
    assert_eq!(app.connections(), 0);
    app.launch_next();
    assert_eq!(app.hosts(), ["a.example.com"]);
    app.launch_next();
    assert_eq!(app.hosts(), ["a.example.com", "c.example.com"]);
    app.launch_next();
    assert_eq!(app.connections(), 2);
    assert!(app.saved()[2].last_connected.is_some());
}

#[test]
fn automatic_opening_waits_for_the_network() {
    let mut app = Fixture::with(&[("A", "")], |profile| profile.auto_open = true);
    app.desktop.0.borrow_mut().offline = true;
    app.launch_next();
    assert_eq!(app.connections(), 0);
    assert!(app.notice().0.contains("network"));
    app.desktop.0.borrow_mut().offline = false;
    app.launch_next();
    assert_eq!(app.connections(), 1);
}

#[test]
fn accounts_on_one_host_open_further_apart() {
    let mut app = Fixture::with(&[("A", ""), ("B", "")], |profile| {
        profile.auto_open = true;
        profile.host = "shared".into();
    });
    app.launch_next();
    app.launch_next();
    assert_eq!(app.connections(), 1);
    let wait = app.ui.state().startup.next - Instant::now();
    assert!(wait > Duration::from_secs(3), "{wait:?}");
}

#[test]
fn opening_by_hand_replaces_the_automatic_one() {
    let mut app = Fixture::with(&[("A", "")], |profile| profile.auto_open = true);
    app.click("A");
    app.click("Connect");
    app.launch_next();
    assert_eq!(app.connections(), 1);
}

#[test]
fn automatic_failures_are_reported_together() {
    let mut app = Fixture::with(&[("A", ""), ("B", "")], |profile| profile.auto_open = true);
    app.desktop.0.borrow_mut().failure = Some("no client".into());
    app.launch_next();
    app.launch_next();
    assert_eq!(app.notice(), ("A: no client\nB: no client", true));
}

#[test]
fn editor_marks_a_connection_to_open_at_start() {
    let mut app = Fixture::new(&[("A", "")]);
    app.click("A");
    app.click("Edit");
    app.click("Open when RemoteNest starts");
    app.click("Save");
    assert!(app.saved()[0].auto_open);
    assert_eq!(app.connections(), 0);
}

#[test]
fn settings_switch_windows_startup() {
    let mut app = Fixture::new(&[("A", "")]);
    app.click("Settings");
    app.click("Start with Windows");
    assert!(app.desktop.0.borrow().autostart);
    app.click("Start with Windows");
    assert!(!app.desktop.0.borrow().autostart);
    app.press(Key::Escape);
    assert!(app.ui.query_by_label("Start with Windows").is_none());
}

#[test]
fn hidden_warnings_come_back_exactly_as_they_were() {
    let mut app = Fixture::new(&[("A", ""), ("B", "")]);
    app.desktop.0.borrow_mut().prompts.insert(host("a"), 1);
    app.click("Settings");
    app.click(HIDE);
    assert_eq!(app.prompt(Prompt::Redirection), Some(1));
    assert_eq!(app.prompt(Prompt::FirstLaunch), Some(1));
    app.click("Done");
    for name in ["A", "B"] {
        app.click(name);
        app.ui.state_mut().last_launch = None;
        app.click("Connect");
    }
    assert_eq!(app.desktop.0.borrow().unverified, 2);
    assert_eq!(app.prompt(host("a")), Some(0xD));
    assert_eq!(app.prompt(host("b")), Some(0xC));
    app.click("Settings");
    app.click(HIDE);
    let expected = HashMap::from([(host("a"), 1)]);
    assert_eq!(app.desktop.0.borrow().prompts, expected);
    let settings = app.ui.state().store.settings().unwrap();
    assert!(!settings.hide_warnings && settings.changes.is_empty());
}

#[test]
fn warnings_hidden_by_someone_else_stay_hidden() {
    let mut app = Fixture::new(&[("A", "")]);
    let before = HashMap::from([(Prompt::Redirection, 1), (Prompt::FirstLaunch, 1)]);
    app.desktop.0.borrow_mut().prompts = before.clone();
    app.desktop.0.borrow_mut().declines = true;
    app.click("Settings");
    app.click(HIDE);
    assert!(app.ui.state().settings.hide_warnings);
    app.click(HIDE);
    assert!(!app.ui.state().settings.hide_warnings);
    assert_eq!(app.desktop.0.borrow().prompts, before);
}

#[test]
fn declined_approval_changes_nothing() {
    let mut app = Fixture::new(&[("A", "")]);
    app.desktop.0.borrow_mut().declines = true;
    app.click("Settings");
    app.click(HIDE);
    assert_eq!(app.notice(), ("declined", true));
    assert!(app.desktop.0.borrow().prompts.is_empty());
    let settings = app.ui.state().store.settings().unwrap();
    assert!(!settings.hide_warnings && settings.changes.is_empty());

    app.desktop.0.borrow_mut().declines = false;
    app.click(HIDE);
    app.desktop.0.borrow_mut().declines = true;
    app.click(HIDE);
    assert!(app.ui.state().settings.hide_warnings);
    assert_eq!(app.prompt(Prompt::Redirection), Some(1));
}

#[test]
fn warnings_restored_outside_the_app_verify_servers_again() {
    let mut app = Fixture::new(&[("A", "")]);
    app.click("Settings");
    app.click(HIDE);
    app.click("Done");
    app.desktop.0.borrow_mut().prompts.clear();
    app.click("A");
    app.click("Connect");
    assert_eq!(app.desktop.0.borrow().unverified, 0);
    assert!(app.desktop.0.borrow().prompts.is_empty());
}

#[test]
fn exported_connections_can_be_imported_once() {
    let mut app = Fixture::new(&[("A", "x"), ("B", "")]);
    let path = app.dir.path().join("export.json");
    app.desktop.0.borrow_mut().files = vec![path.clone()];
    app.click("Export");
    assert!(!app.notice().1, "{}", app.notice().0);
    let id = app.id("B");
    app.ui.state_mut().delete(id).unwrap();
    app.click("Home");
    app.click("Import");
    assert_eq!(
        app.notice(),
        ("Imported 1 connection, 1 already saved", false)
    );
    assert_eq!(app.saved().len(), 2);
    assert_ne!(app.id("B"), id);
    assert_eq!(app.ui.state().selected, Some(app.id("B")));
}

#[test]
fn import_reports_bad_files_and_keeps_the_good_ones() {
    let mut app = Fixture::new(&[]);
    let good = app.dir.path().join("desk.rdp");
    let bad = app.dir.path().join("bad.json");
    fs::write(&good, "full address:s:desk01").unwrap();
    fs::write(&bad, "{}").unwrap();
    app.desktop.0.borrow_mut().files = vec![bad, good];
    app.click("Import");
    let (text, is_error) = app.notice();
    assert!(is_error && text.contains("bad.json") && text.contains("Imported 1"));
    assert_eq!(app.saved()[0].host, "desk01");
}

#[test]
fn cancelled_dialogs_do_nothing() {
    let mut app = Fixture::new(&[("A", "")]);
    app.click("Import");
    app.click("Export");
    assert!(app.ui.state().notice.is_none() && app.ui.state().waiting.is_none());
}

#[test]
fn one_connection_exports_as_a_remote_desktop_file() {
    let mut app = Fixture::new(&[("A", "")]);
    let path = app.dir.path().join("a.rdp");
    app.desktop.0.borrow_mut().files = vec![path.clone()];
    let id = app.id("A");
    app.ui.state_mut().ask_export(Some(id));
    app.settle();
    let read = crate::transfer::read(&path).unwrap().profiles.remove(0);
    assert_eq!(read.host, "a.example.com");
}

#[test]
fn a_connection_opened_by_hand_also_delays_its_host() {
    let mut app = Fixture::with(&[("A", ""), ("B", "")], |profile| {
        profile.auto_open = true;
        profile.host = "shared".into();
    });
    app.click("A");
    app.click("Connect");
    app.launch_next();
    assert_eq!(app.connections(), 1);
}

#[test]
fn warnings_restored_outside_the_app_do_not_hide_again() {
    let mut app = Fixture::new(&[("A", "")]);
    app.click("Settings");
    app.click(HIDE);
    app.click("Done");
    app.click("A");
    app.click("Connect");
    let removed = app
        .desktop
        .0
        .borrow_mut()
        .prompts
        .remove(&Prompt::Redirection);
    assert_eq!(removed, Some(1));
    app.click("Settings");
    app.click("Done");
    assert!(app.desktop.0.borrow().prompts.is_empty());
    let hidden_again = HashMap::from([(Prompt::Redirection, 1)]);
    app.desktop.0.borrow_mut().prompts = hidden_again;
    app.ui.state_mut().last_launch = None;
    app.click("Connect");
    assert_eq!(app.desktop.0.borrow().unverified, 1);
}

#[test]
fn an_approved_change_can_be_undone_after_a_failed_save() {
    let mut app = Fixture::new(&[]);
    app.ui.state_mut().set_hide_warnings(true).unwrap();
    let blocker = app.dir.path().join("settings.json.tmp");
    fs::create_dir(&blocker).unwrap();
    app.settle();
    assert_eq!(app.prompt(Prompt::Redirection), Some(1));
    fs::remove_dir(&blocker).unwrap();
    assert!(app.ui.state().store.settings().unwrap().hide_warnings);
    app.click("Settings");
    app.click(HIDE);
    assert!(app.desktop.0.borrow().prompts.is_empty());
}

#[test]
fn import_keeps_variants_from_one_file() {
    let mut app = Fixture::new(&[]);
    let plain = Profile {
        name: "A".into(),
        host: "a".into(),
        ..Default::default()
    };
    let shared = Profile {
        drives: true,
        ..plain.clone()
    };
    let path = app.dir.path().join("two.json");
    fs::write(&path, crate::transfer::write(&[plain, shared]).unwrap()).unwrap();
    app.desktop.0.borrow_mut().files = vec![path.clone(), path];
    app.click("Import");
    assert_eq!(app.notice().0, "Imported 2 connections, 2 already saved");
}

#[test]
fn long_reports_are_shortened() {
    let mut app = Fixture::new(&[]);
    let missing = |index| app.dir.path().join(format!("{index}.json"));
    let files: Vec<_> = (0..20).map(missing).collect();
    app.desktop.0.borrow_mut().files = files;
    app.click("Import");
    let text = app.notice().0;
    assert!(text.starts_with("Imported 0") && text.ends_with("and 17 more"));
}

#[test]
fn saving_keeps_the_time_a_connection_opened() {
    let mut app = Fixture::new(&[("A", "")]);
    app.click("A");
    app.click("Edit");
    let id = app.id("A");
    app.ui.state_mut().open(id).unwrap();
    app.click("Save");
    assert!(app.saved()[0].last_connected.is_some());
}

#[test]
fn waiting_for_the_network_keeps_errors_visible() {
    let mut app = Fixture::with(&[("A", "")], |profile| profile.auto_open = true);
    app.desktop.0.borrow_mut().offline = true;
    app.ui.state_mut().notify("broken".into(), true);
    app.launch_next();
    assert_eq!(app.notice(), ("broken", true));
}

#[test]
fn buttons_behind_a_dialog_do_nothing() {
    let mut app = Fixture::new(&[("A", "")]);
    app.click("A");
    app.click("Edit");
    app.fill("Notes", "unsaved");
    for label in ["New connection", "Delete"] {
        app.ui.get_by_label(label).click_accesskit();
        app.settle();
    }
    assert_eq!(
        app.ui.state().editor.as_ref().unwrap().profile.notes,
        "unsaved"
    );
    assert!(!app.ui.state().confirming);
}

#[test]
fn keys_leave_the_selection_alone_while_a_menu_is_open() {
    let mut app = Fixture::new(&[("A", ""), ("B", "")]);
    app.ui.get_by_label("A").click_secondary();
    app.settle();
    app.press(Key::ArrowDown);
    assert_eq!(app.ui.state().selected, Some(app.id("A")));
    app.press(Key::Enter);
    assert_eq!(app.hosts(), ["a.example.com"]);
}

#[test]
fn focus_follows_a_recent_connection() {
    let mut app = Fixture::new(&[("A", ""), ("B", ""), ("C", "")]);
    for (profile, time) in app.ui.state_mut().profiles.iter_mut().zip([30, 20, 10]) {
        profile.last_connected = Some(time);
    }
    app.settle();
    let rows: Vec<_> = app.ui.get_all_by_label("C").collect();
    rows.last().unwrap().focus();
    app.settle();
    for _ in 0..2 {
        app.ui.state_mut().last_launch = None;
        app.press(Key::Enter);
    }
    assert_eq!(app.hosts(), ["c.example.com", "c.example.com"]);
}

#[test]
fn undo_stays_within_one_editor() {
    let mut app = Fixture::new(&[("A", ""), ("B", "")]);
    for (name, password) in [("A", "alpha"), ("B", "beta")] {
        let id = app.id(name);
        let passwords = &mut app.desktop.0.borrow_mut().passwords;
        passwords.insert(id, password.into());
    }
    app.click("A");
    app.click("Edit");
    app.click("Password");
    app.press(Key::Escape);
    app.click("B");
    app.click("Edit");
    app.click("Password");
    app.press_with_control(Key::Z);
    app.click("Name");
    app.press_with_control(Key::Z);
    let editor = app.ui.state().editor.as_ref().unwrap();
    assert_eq!((&*editor.password, &*editor.profile.name), ("beta", "B"));
}

#[test]
fn pasted_password_loses_its_line_break() {
    let mut app = Fixture::new(&[("A", "")]);
    app.click("A");
    app.click("Edit");
    app.click("Password");
    app.ui.event(Event::Paste(" se cret\n".into()));
    app.settle();
    app.click("Notes");
    app.ui.event(Event::Paste("one\n".into()));
    app.settle();
    app.click("Save");
    assert_eq!(app.desktop.0.borrow().passwords[&app.id("A")], " se cret");
    assert_eq!(app.saved()[0].notes, "one\n");
}

#[test]
fn automatic_opening_keeps_errors_visible() {
    let mut app = Fixture::with(&[("A", ""), ("B", "")], |profile| profile.auto_open = true);
    app.desktop.0.borrow_mut().failure = Some("no client".into());
    app.ui.state_mut().notify("broken".into(), true);
    app.launch_next();
    app.launch_next();
    assert_eq!(app.notice(), ("broken", true));
    app.ui.state_mut().notice.as_mut().unwrap().since = Instant::now().checked_sub(ERROR_TIME);
    app.settle();
    assert_eq!(app.notice(), ("A: no client\nB: no client", true));
}

#[test]
fn a_successful_automatic_launch_keeps_errors_visible() {
    let mut app = Fixture::with(&[("A", "")], |profile| profile.auto_open = true);
    app.ui.state_mut().notify("broken".into(), true);
    app.launch_next();
    assert_eq!(app.connections(), 1);
    assert_eq!(app.notice(), ("broken", true));
}

#[test]
fn errors_wait_until_they_are_drawn() {
    let mut app = Fixture::new(&[("A", "")]);
    app.ui.state_mut().notify("broken".into(), true);
    assert!(app.ui.state().notice.as_ref().unwrap().since.is_none());
    app.settle();
    assert!(app.ui.state().notice.as_ref().unwrap().since.is_some());
    assert!(app.ui.query_by_label("broken").is_some());
}

#[test]
fn expired_errors_do_not_hide_the_network_message() {
    let mut app = Fixture::with(&[("A", "")], |profile| profile.auto_open = true);
    app.desktop.0.borrow_mut().offline = true;
    app.ui.state_mut().notify("broken".into(), true);
    app.ui.state_mut().notice.as_mut().unwrap().since = Instant::now().checked_sub(ERROR_TIME);
    app.launch_next();
    assert!(app.notice().0.starts_with("Waiting for the network"));
}

#[test]
fn deleted_connections_are_not_waited_for() {
    let mut app = Fixture::with(&[("A", "")], |profile| profile.auto_open = true);
    app.desktop.0.borrow_mut().offline = true;
    let id = app.id("A");
    app.ui.state_mut().delete(id).unwrap();
    app.launch_next();
    assert_eq!(app.notice(), ("Deleted A", false));
}

#[test]
fn failing_to_save_the_time_is_not_a_failed_launch() {
    let mut app = Fixture::with(&[("A", ""), ("B", "")], |profile| profile.auto_open = true);
    fs::create_dir(app.dir.path().join("connections.json.tmp")).unwrap();
    app.launch_next();
    assert_eq!(app.connections(), 1);
    assert_eq!(app.notice(), ("Opened A", false));
    app.launch_next();
    assert!(
        app.notice()
            .0
            .starts_with("Could not save your connections")
    );
}

#[test]
fn exported_remote_desktop_files_are_recognized() {
    for (name, group) in [
        ("A", "Lab"),
        ("SQL: prod", ""),
        ("a/b", "Lab"),
        ("Web 1.", ""),
    ] {
        let mut app = Fixture::with(&[(name, group)], |profile| profile.host = "web".into());
        let path = app.dir.path().join(crate::transfer::file_name(name));
        app.desktop.0.borrow_mut().files = vec![path];
        let id = app.id(name);
        app.ui.state_mut().ask_export(Some(id));
        app.settle();
        app.ui.state_mut().ask_import();
        app.settle();
        assert_eq!(app.saved().len(), 1, "{name}");
    }
}

fn has_black_fill(shape: &Shape) -> bool {
    match shape {
        Shape::Vec(shapes) => shapes.iter().any(has_black_fill),
        Shape::Rect(rect) => {
            let [r, g, b, a] = rect.fill.to_array();
            a > 128 && r.max(g).max(b) < 40
        }
        _ => false,
    }
}

#[test]
fn number_fields_follow_the_light_theme_while_edited() {
    let mut app = Fixture::new(&[("A", "")]);
    app.ui.state_mut().settings.dark = false;
    app.settle();
    app.click("A");
    app.click("Edit");
    app.click("Window");
    for label in ["Port", "Width", "Height"] {
        app.click(label);
        assert!(app.ui.get_by_label(label).is_focused(), "{label}");
        let shapes = &app.ui.output().shapes;
        assert!(
            !shapes.iter().any(|clipped| has_black_fill(&clipped.shape)),
            "{label}"
        );
    }
}

#[test]
fn the_language_can_be_chosen() {
    let mut app = Fixture::new(&[]);
    app.click("Settings");
    app.click("Language");
    app.click("Deutsch");
    assert_eq!(app.desktop.0.borrow().language, Some(Language::German));
    let saved = app.ui.state().store.settings().unwrap();
    assert_eq!(saved.language, Some(Language::German));
}
