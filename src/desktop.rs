use crate::{
    autostart,
    credentials::{self, Credential, Lifetime},
    dialogs::{self, Owner},
    language::Language,
    launch::Launcher,
    profile::Profile,
    warnings::{self, Prompt},
};
use egui::Context;
use rust_i18n::t;
use std::{
    io,
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
    thread,
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, HWND},
    NetworkManagement::IpHelper::GetNetworkConnectivityHint,
    Networking::WinSock::{
        NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintNone,
        NetworkConnectivityLevelHintUnknown,
    },
};

pub trait Desktop {
    fn connect(&self, profile: &Profile, verify_server: bool) -> Result<(), String>;
    fn password(&self, id: Uuid) -> io::Result<Option<String>>;
    fn set_password(&self, profile: &Profile, password: Option<&str>) -> io::Result<()>;
    fn network_ready(&self) -> bool;
    fn language(&self) -> Language;
    fn set_language(&self, language: Language);
    fn autostart(&self) -> io::Result<bool>;
    fn set_autostart(&self, on: bool) -> io::Result<()>;
    fn prompt(&self, prompt: &Prompt) -> io::Result<Option<u32>>;
    fn set_prompt(&self, prompt: &Prompt, value: Option<u32>) -> io::Result<()>;
    fn set_redirection_prompt(&self, value: Option<u32>) -> Receiver<Result<(), String>>;
    fn choose_files(&self) -> Receiver<Vec<PathBuf>>;
    fn choose_destination(&self, name: &str) -> Receiver<Vec<PathBuf>>;
}

pub struct Windows {
    launcher: Launcher,
    window: Owner,
    context: Context,
}

impl Windows {
    pub fn new(window: Owner, context: Context) -> Self {
        Self {
            launcher: Launcher::system(),
            window,
            context,
        }
    }
}

impl Desktop for Windows {
    fn connect(&self, profile: &Profile, verify_server: bool) -> Result<(), String> {
        let password = self
            .password(profile.id)
            .map_err(|error| t!("error.password_read", error = error))?;
        self.launcher
            .connect(profile, password.as_deref(), verify_server)
    }

    fn password(&self, id: Uuid) -> io::Result<Option<String>> {
        Ok(credentials::read(&target(id))?.map(|credential| credential.password()))
    }

    fn set_password(&self, profile: &Profile, password: Option<&str>) -> io::Result<()> {
        let target = target(profile.id);
        match password {
            Some(password) => credentials::write(
                &target,
                &Credential::new(&profile.username, password, Lifetime::Permanent),
            ),
            None => credentials::delete(&target),
        }
    }

    fn network_ready(&self) -> bool {
        let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
        let code = unsafe { GetNetworkConnectivityHint(&mut hint) };
        let offline = [
            NetworkConnectivityLevelHintUnknown,
            NetworkConnectivityLevelHintNone,
        ];
        code != ERROR_SUCCESS || !offline.contains(&hint.ConnectivityLevel)
    }

    fn language(&self) -> Language {
        Language::of_windows()
    }

    fn set_language(&self, language: Language) {
        language.activate();
    }

    fn autostart(&self) -> io::Result<bool> {
        autostart::is_enabled(autostart::ROOT)
    }

    fn set_autostart(&self, on: bool) -> io::Result<()> {
        autostart::set(autostart::ROOT, on)
    }

    fn prompt(&self, prompt: &Prompt) -> io::Result<Option<u32>> {
        warnings::read(prompt)
    }

    fn set_prompt(&self, prompt: &Prompt, value: Option<u32>) -> io::Result<()> {
        warnings::write(prompt, value)
    }

    fn set_redirection_prompt(&self, value: Option<u32>) -> Receiver<Result<(), String>> {
        let (sender, receiver) = channel();
        let (window, context) = (self.window, self.context.clone());
        thread::spawn(move || {
            let _ = sender.send(warnings::write_as_administrator(window.0 as HWND, value));
            context.request_repaint();
        });
        receiver
    }

    fn choose_files(&self) -> Receiver<Vec<PathBuf>> {
        dialogs::open(self.window, &self.context)
    }

    fn choose_destination(&self, name: &str) -> Receiver<Vec<PathBuf>> {
        dialogs::save(self.window, &self.context, name)
    }
}

fn target(id: Uuid) -> String {
    format!("RemoteNest/{id}")
}
