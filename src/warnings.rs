use crate::{
    profile::Profile,
    registry::{self, wide},
};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::{io, mem::size_of, path::Path, ptr};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, HWND, WAIT_OBJECT_0},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
            Threading::WaitForSingleObject,
        },
        UI::{
            Shell::{
                SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    w,
};

pub const HIDDEN: u32 = 1;
const POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services\Client";
const POLICY_VALUE: &str = "RedirectionWarningDialogVersion";
const CLIENT: &str = r"Software\Microsoft\Terminal Server Client";
const DEVICES: &str = r"Software\Microsoft\Terminal Server Client\LocalDevices";
const APPROVAL_TIMEOUT: u32 = 30_000;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prompt {
    Redirection,
    FirstLaunch,
    Host(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub prompt: Prompt,
    pub before: Option<u32>,
    pub after: u32,
}

impl Prompt {
    fn location(&self) -> (HKEY, &str, &str) {
        match self {
            Self::Redirection => (HKEY_LOCAL_MACHINE, POLICY, POLICY_VALUE),
            Self::FirstLaunch => (HKEY_CURRENT_USER, CLIENT, "RdpLaunchConsentAccepted"),
            Self::Host(host) => (HKEY_CURRENT_USER, DEVICES, host),
        }
    }
}

pub fn read(prompt: &Prompt) -> io::Result<Option<u32>> {
    let (root, path, name) = prompt.location();
    registry::read_number(root, path, name)
}

pub fn write(prompt: &Prompt, value: Option<u32>) -> io::Result<()> {
    let (root, path, name) = prompt.location();
    match value {
        Some(value) => registry::write_number(root, path, name, value),
        None => registry::delete(root, path, name),
    }
}

pub fn requested_access(profile: &Profile) -> u32 {
    const CREDENTIALS: u32 = 0x8;
    [
        (profile.drives, 0x1),
        (profile.clipboard, 0x4),
        (profile.printers, 0x40),
    ]
    .into_iter()
    .filter_map(|(on, bit)| on.then_some(bit))
    .fold(CREDENTIALS, |mask, bit| mask | bit)
}

pub fn write_as_administrator(owner: HWND, value: Option<u32>) -> Result<(), String> {
    let target = format!(r#""HKLM\{POLICY}" /v {POLICY_VALUE}"#);
    let arguments = match value {
        Some(value) => format!("add {target} /t REG_DWORD /d {value} /f /reg:64"),
        None => format!("delete {target} /f /reg:64"),
    };
    run_as_administrator(owner, &arguments).map_err(|error| {
        if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
            t!("error.approval").into_owned()
        } else {
            t!("error.warnings", error = error).into()
        }
    })?;
    match read(&Prompt::Redirection) {
        Ok(found) if found == value => Ok(()),
        _ => Err(t!("error.warnings_refused").into()),
    }
}

fn run_as_administrator(owner: HWND, arguments: &str) -> io::Result<()> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let program = Path::new(&root).join(r"System32\reg.exe");
    let program = wide(&program.to_string_lossy());
    let arguments = wide(arguments);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd: owner,
        lpVerb: w!("runas"),
        lpFile: program.as_ptr(),
        lpParameters: arguments.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    unsafe {
        let initialized = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let started = ShellExecuteExW(&mut info) != 0;
        let error = io::Error::last_os_error();
        let finished = started && !info.hProcess.is_null() && {
            let waited = WaitForSingleObject(info.hProcess, APPROVAL_TIMEOUT);
            CloseHandle(info.hProcess);
            waited == WAIT_OBJECT_0
        };
        if initialized {
            CoUninitialize();
        }
        if !started {
            Err(error)
        } else if finished {
            Ok(())
        } else {
            Err(io::ErrorKind::TimedOut.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_for_what_the_connection_shares() {
        let mut profile = Profile {
            clipboard: false,
            ..Default::default()
        };
        assert_eq!(requested_access(&profile), 0x8);
        profile.clipboard = true;
        assert_eq!(requested_access(&profile), 0xC);
        profile.drives = true;
        profile.printers = true;
        assert_eq!(requested_access(&profile), 0x4D);
    }
}
