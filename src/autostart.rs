use crate::registry;
use rust_i18n::t;
use std::io;
use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;

pub const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion";
const NAME: &str = "RemoteNestApp";
const MAX_COMMAND: usize = 260;

pub fn is_enabled(root: &str) -> io::Result<bool> {
    let (run, approved) = keys(root);
    let command = registry::read_text(HKEY_CURRENT_USER, &run, NAME)?;
    if !command.is_some_and(|found| found.eq_ignore_ascii_case(&own_command().unwrap_or_default()))
    {
        return Ok(false);
    }
    let state = registry::read_binary(HKEY_CURRENT_USER, &approved, NAME)?;
    Ok(state.is_none_or(|bytes| bytes.first().is_none_or(|flag| flag & 1 == 0)))
}

pub fn set(root: &str, on: bool) -> io::Result<()> {
    let (run, approved) = keys(root);
    if on {
        registry::write_text(HKEY_CURRENT_USER, &run, NAME, &own_command()?)?;
    } else {
        registry::delete(HKEY_CURRENT_USER, &run, NAME)?;
    }
    registry::delete(HKEY_CURRENT_USER, &approved, NAME)
}

fn keys(root: &str) -> (String, String) {
    (
        format!(r"{root}\Run"),
        format!(r"{root}\Explorer\StartupApproved\Run"),
    )
}

fn own_command() -> io::Result<String> {
    let command = format!("\"{}\"", std::env::current_exe()?.display());
    if command.encode_utf16().count() > MAX_COMMAND {
        return Err(io::Error::other(t!("error.autostart_path")));
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::testing::Scratch;
    use windows_sys::Win32::System::Registry::REG_BINARY;

    fn disable_in_task_manager(root: &str) {
        let state = [3u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        let (_, approved) = keys(root);
        registry::write(HKEY_CURRENT_USER, &approved, NAME, REG_BINARY, &state).unwrap();
    }

    #[test]
    fn turns_on_and_off() {
        let scratch = Scratch::new();
        assert!(!is_enabled(&scratch.0).unwrap());
        set(&scratch.0, true).unwrap();
        assert!(is_enabled(&scratch.0).unwrap());
        set(&scratch.0, false).unwrap();
        set(&scratch.0, false).unwrap();
        assert!(!is_enabled(&scratch.0).unwrap());
    }

    #[test]
    fn respects_task_manager_until_turned_on_again() {
        let scratch = Scratch::new();
        set(&scratch.0, true).unwrap();
        disable_in_task_manager(&scratch.0);
        assert!(!is_enabled(&scratch.0).unwrap());
        set(&scratch.0, true).unwrap();
        assert!(is_enabled(&scratch.0).unwrap());
    }

    #[test]
    fn another_copy_does_not_count() {
        let scratch = Scratch::new();
        let (run, _) = keys(&scratch.0);
        registry::write_text(HKEY_CURRENT_USER, &run, NAME, "\"C:\\old\\app.exe\"").unwrap();
        assert!(!is_enabled(&scratch.0).unwrap());
    }
}
