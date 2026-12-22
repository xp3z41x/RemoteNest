use super::{Action, App, Desktop, now};
use crate::{
    language::{Language, plural},
    motion,
    preferences::{Outcome, Preferences},
    profile::Profile,
    store::Settings,
    theme::Look,
    transfer,
    warnings::{Change, HIDDEN, Prompt, requested_access},
    widgets,
};
use egui::Context;
use rust_i18n::t;
use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};
use uuid::Uuid;

const LAUNCH_GAP: Duration = Duration::from_secs(1);
const SAME_HOST_GAP: Duration = Duration::from_secs(5);
const NOTICE_LINES: usize = 4;
const NETWORK_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Startup {
    pub queue: VecDeque<Uuid>,
    pub next: Instant,
    deadline: Instant,
    online: bool,
    opened: HashMap<String, Instant>,
    failures: Vec<String>,
}

impl Startup {
    pub fn new(profiles: &[Profile]) -> Self {
        let now = Instant::now();
        let marked = profiles.iter().filter(|profile| profile.auto_open);
        Self {
            queue: marked.map(|profile| profile.id).collect(),
            next: now + LAUNCH_GAP,
            deadline: now + NETWORK_TIMEOUT,
            online: false,
            opened: HashMap::new(),
            failures: Vec::new(),
        }
    }
}

pub enum Waiting {
    Import(Receiver<Vec<PathBuf>>),
    Export(Option<Uuid>, Receiver<Vec<PathBuf>>),
    Approval(bool, Receiver<Result<(), String>>),
}

impl<D: Desktop> App<D> {
    pub fn advance(&mut self, context: &Context) {
        self.receive();
        self.open_at_start(context);
    }

    fn open_at_start(&mut self, context: &Context) {
        let profiles = &self.profiles;
        self.startup.queue.retain(|&id| {
            let mut marked = profiles.iter().filter(|profile| profile.auto_open);
            marked.any(|profile| profile.id == id)
        });
        let Some(&id) = self.startup.queue.front() else {
            if !self.startup.failures.is_empty() && !self.shows_error() {
                let failures = std::mem::take(&mut self.startup.failures);
                self.notify(shorten(failures), true);
            }
            return;
        };
        let now = Instant::now();
        if self.startup.next > now {
            context.request_repaint_after(self.startup.next - now);
            return;
        }
        if !self.startup.online {
            self.startup.online = now >= self.startup.deadline || self.desktop.network_ready();
            if !self.startup.online {
                if !self.shows_error() {
                    self.report(t!("notice.waiting_for_network"));
                }
                self.startup.next = now + LAUNCH_GAP;
                context.request_repaint_after(LAUNCH_GAP);
                return;
            }
        }
        if let Some(profile) = self.profile(id) {
            let host = profile.host.to_lowercase();
            if let Some(&opened) = self.startup.opened.get(&host)
                && opened + SAME_HOST_GAP > now
            {
                self.startup.next = opened + SAME_HOST_GAP;
                context.request_repaint_after(self.startup.next - now);
                return;
            }
            let kept = self.shows_error().then(|| self.notice.take()).flatten();
            if let Err(error) = self.open(id) {
                self.startup.failures.push(error);
            }
            self.notice = kept.or(self.notice.take());
            self.startup.next = now + LAUNCH_GAP;
        }
        self.startup.queue.pop_front();
        context.request_repaint();
    }

    pub(super) fn open(&mut self, id: Uuid) -> Result<(), String> {
        let Some(profile) = self.profile(id).cloned() else {
            return Ok(());
        };
        let host = profile.host.to_lowercase();
        self.startup.opened.insert(host.clone(), Instant::now());
        let hide_warnings = self.hides_warnings();
        if hide_warnings {
            let host = Prompt::Host(host);
            let trusted = self.desktop.prompt(&host).ok().flatten().unwrap_or(0);
            let _ = self.override_prompt(host, trusted | requested_access(&profile));
        }
        self.desktop
            .connect(&profile, !hide_warnings)
            .map_err(|error| t!("notice.about", name = profile.name, error = error))?;
        self.report(t!("notice.opened", name = profile.name));
        self.commit(|profiles| {
            if let Some(profile) = profiles.iter_mut().find(|profile| profile.id == id) {
                profile.last_connected = Some(now());
            }
        })
    }

    pub(super) fn update_settings(
        &mut self,
        change: impl FnOnce(&mut Settings),
    ) -> Result<(), String> {
        let mut settings = self.settings.clone();
        change(&mut settings);
        self.store
            .save_settings(&settings)
            .map_err(|error| t!("error.save_settings", error = error))?;
        self.settings = settings;
        Ok(())
    }

    fn redirection_hidden(&self) -> bool {
        matches!(self.desktop.prompt(&Prompt::Redirection), Ok(Some(HIDDEN)))
    }

    fn hides_warnings(&mut self) -> bool {
        if !self.settings.hide_warnings {
            return false;
        }
        match self.desktop.prompt(&Prompt::Redirection) {
            Ok(Some(HIDDEN)) => return true,
            Ok(_) if self.waiting.is_none() => {
                let _ = self.finish_hiding(false);
            }
            _ => {}
        }
        false
    }

    fn remember(&mut self, prompt: Prompt, current: Option<u32>, after: u32) -> Result<(), String> {
        self.update_settings(|settings| {
            settings.hide_warnings |= prompt == Prompt::Redirection;
            let known = settings.changes.iter().position(|c| c.prompt == prompt);
            let known = known.map(|index| settings.changes.remove(index));
            let before = match known {
                Some(change) if Some(change.after) == current => change.before,
                _ => current,
            };
            settings.changes.push(Change {
                prompt,
                before,
                after,
            });
        })
    }

    fn override_prompt(&mut self, prompt: Prompt, after: u32) -> Result<(), String> {
        let current = self.desktop.prompt(&prompt).map_err(warning_error)?;
        if current == Some(after) {
            return Ok(());
        }
        self.remember(prompt.clone(), current, after)?;
        self.desktop
            .set_prompt(&prompt, Some(after))
            .map_err(warning_error)
    }

    fn hide_warnings(&mut self, on: bool) -> Result<(), String> {
        if self.waiting.is_some() {
            return Ok(());
        }
        let current = self
            .desktop
            .prompt(&Prompt::Redirection)
            .map_err(warning_error)?;
        let wanted = if on {
            Some(HIDDEN)
        } else {
            let mut changes = self.settings.changes.iter();
            changes
                .find(|change| {
                    change.prompt == Prompt::Redirection && Some(change.after) == current
                })
                .map_or(current, |change| change.before)
        };
        if wanted == current {
            return self.finish_hiding(on);
        }
        if on {
            self.remember(Prompt::Redirection, current, HIDDEN)?;
        }
        let reply = self.desktop.set_redirection_prompt(wanted);
        self.waiting = Some(Waiting::Approval(on, reply));
        Ok(())
    }

    fn finish_hiding(&mut self, on: bool) -> Result<(), String> {
        if on {
            self.update_settings(|settings| settings.hide_warnings = true)?;
            return self.override_prompt(Prompt::FirstLaunch, HIDDEN);
        }
        let mut kept = Vec::new();
        let mut failure = None;
        for change in self.settings.changes.clone() {
            if change.prompt == Prompt::Redirection {
                continue;
            }
            let restored = self.desktop.prompt(&change.prompt).and_then(|current| {
                if current == Some(change.after) {
                    self.desktop.set_prompt(&change.prompt, change.before)
                } else {
                    Ok(())
                }
            });
            if let Err(error) = restored {
                failure = Some(warning_error(error));
                kept.push(change);
            }
        }
        self.update_settings(|settings| {
            settings.hide_warnings = false;
            settings.changes = kept;
        })?;
        failure.map_or(Ok(()), Err)
    }

    fn receive(&mut self) {
        let Some(waiting) = self.waiting.take() else {
            return;
        };
        let result = match waiting {
            Waiting::Import(reply) => match reply.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.waiting = Some(Waiting::Import(reply));
                    return;
                }
                paths => self.import(&paths.unwrap_or_default()),
            },
            Waiting::Export(id, reply) => match reply.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.waiting = Some(Waiting::Export(id, reply));
                    return;
                }
                paths => paths
                    .unwrap_or_default()
                    .first()
                    .map_or(Ok(()), |path| self.export(id, path)),
            },
            Waiting::Approval(on, reply) => match reply.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.waiting = Some(Waiting::Approval(on, reply));
                    return;
                }
                Ok(Ok(())) => self.finish_hiding(on),
                Ok(Err(error)) => self.abandon_hiding(on).and(Err(error)),
                Err(TryRecvError::Disconnected) => self.abandon_hiding(on),
            },
        };
        self.refresh_preferences();
        if let Err(error) = result {
            self.notify(error, true);
        }
    }

    fn abandon_hiding(&mut self, on: bool) -> Result<(), String> {
        if !on || self.redirection_hidden() {
            return Ok(());
        }
        self.update_settings(|settings| {
            settings.hide_warnings = false;
            settings
                .changes
                .retain(|change| change.prompt != Prompt::Redirection);
        })
    }

    pub(super) fn ask_import(&mut self) {
        if self.waiting.is_none() {
            self.waiting = Some(Waiting::Import(self.desktop.choose_files()));
        }
    }

    pub(super) fn ask_export(&mut self, id: Option<Uuid>) {
        if self.waiting.is_some() {
            return;
        }
        let name = match id {
            Some(id) => match self.profile(id) {
                Some(profile) => transfer::file_name(&profile.name),
                None => return,
            },
            None => format!("{}.json", t!("files.export_name")),
        };
        let reply = self.desktop.choose_destination(&name);
        self.waiting = Some(Waiting::Export(id, reply));
    }

    fn import(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        let mut added: Vec<Profile> = Vec::new();
        let (mut known, mut problems) = (0, Vec::new());
        for path in paths {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            match transfer::read(path) {
                Ok(imported) => {
                    if imported.rejected > 0 {
                        let count = imported.rejected;
                        let key = plural("notice.skipped", count);
                        problems.push(t!(key, count = count, file = file).into());
                    }
                    let (repeated, fresh): (Vec<_>, Vec<_>) =
                        imported.profiles.into_iter().partition(|profile| {
                            let mut existing = self.profiles.iter().chain(&added);
                            existing
                                .any(|found| transfer::is_same(found, profile, imported.from_rdp))
                        });
                    known += repeated.len();
                    added.extend(fresh);
                }
                Err(error) => {
                    problems.push(t!("notice.about", name = file, error = error).into());
                }
            }
        }
        if paths.is_empty() {
            return Ok(());
        }
        if !added.is_empty() {
            self.commit(|profiles| profiles.extend(added.iter().cloned()))?;
            if let [only] = added.as_slice() {
                self.selected = Some(only.id);
                self.reveal_selected = true;
            }
        }
        let count = added.len();
        let mut summary = t!(plural("notice.imported", count), count = count).into_owned();
        if known > 0 {
            summary += ", ";
            summary += &t!(plural("notice.already_saved", known), count = known);
        }
        let is_error = !problems.is_empty();
        problems.insert(0, summary);
        self.notify(shorten(problems), is_error);
        Ok(())
    }

    fn export(&mut self, id: Option<Uuid>, path: &Path) -> Result<(), String> {
        let failed = |error: String| t!("error.export", error = error).into_owned();
        let (content, report) = match id {
            Some(id) => {
                let Some(profile) = self.profile(id) else {
                    return Ok(());
                };
                let content = crate::rdp::encode(&crate::rdp::build(profile, true, false));
                (content, t!("notice.exported_one", name = profile.name))
            }
            None => {
                let content =
                    transfer::write(&self.profiles).map_err(|error| failed(error.to_string()))?;
                let count = self.profiles.len();
                let report = t!(plural("notice.exported", count), count = count);
                (content.into_bytes(), report)
            }
        };
        fs::write(path, content).map_err(|error| failed(error.to_string()))?;
        self.report(report);
        Ok(())
    }

    pub(super) fn open_preferences(&mut self) {
        self.preferring = true;
        self.refresh_preferences();
    }

    fn refresh_preferences(&mut self) {
        let hide_warnings = self.hides_warnings();
        self.preferences = Preferences {
            autostart: self.desktop.autostart().unwrap_or(false),
            hide_warnings,
            hidden_elsewhere: self.redirection_hidden(),
            waiting: false,
        };
    }

    pub(super) fn set_autostart(&mut self, on: bool) -> Result<(), String> {
        let result = self.desktop.set_autostart(on);
        self.refresh_preferences();
        result.map_err(|error| t!("error.autostart", error = error).into())
    }

    pub(super) fn set_language(&mut self, language: Language) -> Result<(), String> {
        self.update_settings(|settings| settings.language = Some(language))?;
        self.desktop.set_language(language);
        Ok(())
    }

    pub(super) fn set_hide_warnings(&mut self, on: bool) -> Result<(), String> {
        let result = self.hide_warnings(on);
        self.refresh_preferences();
        result
    }

    pub(super) fn show_preferences(
        &mut self,
        context: &Context,
        look: &Look,
        action: &mut Option<Action>,
    ) {
        let preferences = Preferences {
            waiting: matches!(self.waiting, Some(Waiting::Approval(..))),
            ..self.preferences
        };
        let language = self.settings.language;
        let language = language.unwrap_or_else(|| self.desktop.language());
        let modal = motion::dialog(
            context,
            widgets::id("settings"),
            self.preferring,
            look.scrim,
            |ui| {
                widgets::panel(ui, &look.dialog, 26, |ui| {
                    preferences.show(
                        ui,
                        look,
                        self.settings.rendering,
                        self.renderer.as_deref(),
                        language,
                    )
                })
            },
        );
        self.preferences_shown = modal.is_some();
        let Some(modal) = modal.filter(|_| self.preferring) else {
            return;
        };
        let dismissed = modal.should_close();
        match modal.inner {
            Outcome::Autostart(on) => *action = Some(Action::Autostart(on)),
            Outcome::HideWarnings(on) => *action = Some(Action::HideWarnings(on)),
            Outcome::Language(language) => *action = Some(Action::Language(language)),
            Outcome::Render(rendering) => *action = Some(Action::Render(rendering)),
            Outcome::Close => self.preferring = false,
            Outcome::Open => self.preferring = !dismissed,
        }
    }
}

fn shorten(mut lines: Vec<String>) -> String {
    let hidden = lines.len().saturating_sub(NOTICE_LINES);
    if hidden > 0 {
        lines.truncate(NOTICE_LINES);
        lines.push(t!(plural("notice.more", hidden), count = hidden).into());
    }
    lines.join("\n")
}

fn warning_error(error: std::io::Error) -> String {
    t!("error.warnings", error = error).into()
}
