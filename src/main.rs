#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod canvas;
mod credentials;
mod desktop;
mod dialogs;
mod editor;
mod glass;
mod language;
mod launch;
mod motion;
mod parallel;
mod preferences;
mod profile;
mod raster;
mod rdp;
mod registry;
mod shell;
mod store;
mod theme;
mod title_bar;
mod transfer;
mod warnings;
mod widgets;
mod window_frame;

use app::App;
use desktop::Windows;
use dialogs::Owner;
use egui::ViewportBuilder;
use language::Language;
use registry::wide;
use rust_i18n::t;
use std::{path::PathBuf, ptr};
use store::{Opened, Store};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, MB_ICONERROR, MessageBoxW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

rust_i18n::i18n!("locales", fallback = "en");

const TITLE: &str = "RemoteNest";
const WINIT_WINDOW_CLASS: &str = "Window Class";

fn main() {
    if let Err(error) = run() {
        let (title, text) = (wide(TITLE), wide(&error));
        unsafe { MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    Language::of_windows().activate();
    let dir = data_dir()?;
    let opened = Store::open(&dir).map_err(|error| {
        let text = t!("error.open_connections", folder = dir.display());
        format!("{text}\n\n{error}")
    })?;
    let Opened::Ready(store, profiles) = opened else {
        focus_running_window();
        return Ok(());
    };

    let settings = store.settings().map_err(|error| {
        let text = t!("error.open_settings", folder = dir.display());
        format!(
            "{text}

{error}"
        )
    })?;
    if let Some(language) = settings.language {
        language.activate();
    }

    let builder = ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([1200.0, 760.0])
        .with_min_inner_size([820.0, 560.0])
        .with_decorations(false);
    shell::run(builder, move |context, window| {
        theme::install(context);
        context.add_plugin(motion::SmoothWheel::default());
        let desktop = Windows::new(Owner(window), context.clone());
        App::new(store, profiles, settings, desktop)
    })
}

fn data_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("REMOTENEST_DATA_DIR") {
        return Ok(dir.into());
    }
    std::env::var_os("APPDATA")
        .map(|dir| PathBuf::from(dir).join("RemoteNestApp"))
        .ok_or_else(|| t!("error.appdata").into())
}

fn focus_running_window() {
    let (class, title) = (wide(WINIT_WINDOW_CLASS), wide(TITLE));
    unsafe {
        let window = FindWindowW(class.as_ptr(), title.as_ptr());
        if !window.is_null() {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
    }
}
