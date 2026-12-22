use egui::Context;
use rfd::FileDialog;
use rust_i18n::t;
use std::{
    num::NonZeroIsize,
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
    thread,
};
use wgpu::rwh::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};

#[derive(Clone, Copy)]
pub struct Owner(pub isize);

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(handle));
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

pub fn open(owner: Owner, context: &Context) -> Receiver<Vec<PathBuf>> {
    let dialog = FileDialog::new()
        .set_title(t!("files.import_title"))
        .add_filter(t!("files.importable"), &["json", "rdp"]);
    show(owner, context, dialog, |dialog| {
        dialog.pick_files().unwrap_or_default()
    })
}

pub fn save(owner: Owner, context: &Context, name: &str) -> Receiver<Vec<PathBuf>> {
    let (label, extension) = if name.ends_with(".rdp") {
        (t!("files.rdp"), "rdp")
    } else {
        (t!("files.connections"), "json")
    };
    let dialog = FileDialog::new()
        .set_title(t!("action.export"))
        .set_file_name(name)
        .add_filter(label, &[extension]);
    show(owner, context, dialog, |dialog| {
        dialog.save_file().into_iter().collect()
    })
}

fn show(
    owner: Owner,
    context: &Context,
    dialog: FileDialog,
    run: fn(FileDialog) -> Vec<PathBuf>,
) -> Receiver<Vec<PathBuf>> {
    let (sender, receiver) = channel();
    let dialog = dialog.set_parent(&owner);
    let context = context.clone();
    thread::spawn(move || {
        let _ = sender.send(run(dialog));
        context.request_repaint();
    });
    receiver
}
