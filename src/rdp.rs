use crate::profile::{Audio, DEFAULT_PORT, MAX_SIDE, MIN_SIDE, Profile, Screen};
use rust_i18n::t;
use std::{collections::HashMap, net::Ipv6Addr};

pub fn build(profile: &Profile, verify_server: bool, ask_password: bool) -> String {
    let flag = |on: bool| u8::from(on).to_string();
    let mut lines = vec![("full address", 's', profile.address())];
    if !profile.username.is_empty() {
        lines.push(("username", 's', profile.username.clone()));
    }
    lines.extend([
        (
            "screen mode id",
            'i',
            if profile.screen == Screen::Window {
                "1".into()
            } else {
                "2".into()
            },
        ),
        (
            "use multimon",
            'i',
            flag(profile.screen == Screen::AllMonitors),
        ),
        ("redirectclipboard", 'i', flag(profile.clipboard)),
        ("redirectprinters", 'i', flag(profile.printers)),
        (
            "drivestoredirect",
            's',
            if profile.drives { "*" } else { "" }.into(),
        ),
        (
            "audiomode",
            'i',
            match profile.audio {
                Audio::Local => "0",
                Audio::Remote => "1",
                Audio::Off => "2",
            }
            .into(),
        ),
        ("redirectcomports", 'i', "0".into()),
        ("devicestoredirect", 's', String::new()),
        ("audiocapturemode", 'i', "0".into()),
        (
            "authentication level",
            'i',
            if verify_server { "2" } else { "0" }.into(),
        ),
        ("enablecredsspsupport", 'i', "1".into()),
        ("prompt for credentials", 'i', flag(ask_password)),
    ]);
    if profile.screen == Screen::Window {
        lines.extend([
            ("desktopwidth", 'i', profile.width.to_string()),
            ("desktopheight", 'i', profile.height.to_string()),
        ]);
    }
    lines
        .into_iter()
        .map(|(key, kind, value)| {
            let value = value.replace(char::is_control, "");
            format!("{key}:{kind}:{value}\r\n")
        })
        .collect()
}

pub fn parse(text: &str, name: &str) -> Result<Profile, String> {
    let values: HashMap<String, &str> = text
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().splitn(3, ':');
            let (key, kind, value) = (parts.next()?, parts.next()?, parts.next()?);
            (!kind.trim().eq_ignore_ascii_case("b"))
                .then(|| (key.trim().to_lowercase(), value.trim()))
        })
        .collect();
    let text = |key: &str| values.get(key).copied().unwrap_or_default();
    let number = |key: &str| text(key).parse::<u32>().ok();
    let flag = |key: &str, default: bool| number(key).map_or(default, |value| value != 0);

    if flag("remoteapplicationmode", false) {
        return Err(t!("import.remote_app").into());
    }
    if !text("gatewayhostname").is_empty() && matches!(number("gatewayusagemethod"), Some(1 | 2)) {
        return Err(t!("import.needs_gateway").into());
    }
    let address = match text("alternate full address") {
        "" => text("full address"),
        alternate => alternate,
    };
    let (host, port) = split_address(address).ok_or_else(|| t!("import.no_address"))?;
    let domain = text("domain");
    let username = match text("username") {
        user if user.is_empty() || domain.is_empty() || user.contains(['\\', '@']) => user.into(),
        user => format!(r"{domain}\{user}"),
    };
    let screen = if flag("use multimon", false) {
        Screen::AllMonitors
    } else if number("screen mode id") == Some(1) {
        Screen::Window
    } else {
        Screen::Full
    };
    let defaults = Profile::default();
    let side = |key: &str, default: u32| {
        number(key).map_or(default, |value| value.clamp(MIN_SIDE, MAX_SIDE))
    };
    Ok(Profile {
        name: name.into(),
        host,
        port: port
            .or_else(|| u16::try_from(number("server port")?).ok())
            .filter(|&port| port != 0)
            .unwrap_or(DEFAULT_PORT),
        username,
        screen,
        width: side("desktopwidth", defaults.width),
        height: side("desktopheight", defaults.height),
        clipboard: flag("redirectclipboard", defaults.clipboard),
        drives: text("drivestoredirect") == "*",
        printers: flag("redirectprinters", defaults.printers),
        audio: match number("audiomode") {
            Some(1) => Audio::Remote,
            Some(2) => Audio::Off,
            _ => Audio::Local,
        },
        ..defaults
    })
}

fn split_address(address: &str) -> Option<(String, Option<u16>)> {
    if address.parse::<Ipv6Addr>().is_ok() {
        return Some((format!("[{address}]"), None));
    }
    let start = if address.starts_with('[') {
        address.find(']')?
    } else {
        0
    };
    match address[start..].find(':') {
        Some(colon) => {
            let (host, port) = address.split_at(start + colon);
            Some((host.into(), Some(port[1..].parse().ok()?)))
        }
        None if address.is_empty() => None,
        None => Some((address.into(), None)),
    }
}

pub fn encode(content: &str) -> Vec<u8> {
    std::iter::once(0xFEFF)
        .chain(content.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> Profile {
        Profile {
            name: "Server".into(),
            host: "web01".into(),
            ..Default::default()
        }
    }

    fn has(profile: &Profile, line: &str) -> bool {
        build(profile, true, false)
            .split("\r\n")
            .any(|found| found == line)
    }

    #[test]
    fn defaults_describe_a_full_screen_session() {
        let profile = profile();
        for line in [
            "full address:s:web01",
            "screen mode id:i:2",
            "use multimon:i:0",
            "redirectclipboard:i:1",
            "redirectprinters:i:0",
            "drivestoredirect:s:",
            "audiomode:i:0",
            "authentication level:i:2",
            "prompt for credentials:i:0",
            "redirectcomports:i:0",
            "devicestoredirect:s:",
        ] {
            assert!(has(&profile, line), "{line}");
        }
        let content = build(&profile, true, false);
        assert!(!content.contains("username"));
        assert!(!content.contains("desktopwidth"));
    }

    #[test]
    fn choices_are_written() {
        let profile = Profile {
            port: 3390,
            username: r"CORP\ana".into(),
            screen: Screen::Window,
            width: 1280,
            height: 720,
            clipboard: false,
            drives: true,
            printers: true,
            audio: Audio::Off,
            ..profile()
        };
        for line in [
            "full address:s:web01:3390",
            r"username:s:CORP\ana",
            "screen mode id:i:1",
            "desktopwidth:i:1280",
            "desktopheight:i:720",
            "redirectclipboard:i:0",
            "redirectprinters:i:1",
            "drivestoredirect:s:*",
            "audiomode:i:2",
        ] {
            assert!(has(&profile, line), "{line}");
        }
    }

    #[test]
    fn hidden_warnings_skip_the_certificate_check() {
        let content = build(&profile(), false, false);
        assert!(content.contains("authentication level:i:0\r\n"));
    }

    #[test]
    fn can_ask_for_a_password() {
        let content = build(&profile(), true, true);
        assert!(content.contains("prompt for credentials:i:1\r\n"));
    }

    #[test]
    fn what_is_written_can_be_read() {
        for (host, screen) in [
            ("web01", Screen::Full),
            ("[::1]", Screen::Window),
            ("10.0.0.5", Screen::AllMonitors),
        ] {
            let original = Profile {
                host: host.into(),
                port: 3390,
                username: r"CORP\ana".into(),
                screen,
                width: 1280,
                height: 720,
                clipboard: false,
                drives: true,
                printers: true,
                audio: Audio::Remote,
                ..profile()
            };
            let read = parse(&build(&original, true, false), "Server").unwrap();
            let expected = Profile {
                id: read.id,
                width: read.width,
                height: read.height,
                ..original
            };
            assert_eq!(read, expected);
            assert!(screen != Screen::Window || (read.width, read.height) == (1280, 720));
        }
    }

    #[test]
    fn reads_files_from_other_tools() {
        let text = "junk\nFull Address:s:db01:3391\nusername:s:ana\ndomain:s:CORP\nscreen mode id:i:1\ndesktopwidth:i:99999\ndrivestoredirect:s:C:\\;DynamicDrives;\npassword 51:b:0102\nalternate shell:s:a:b\n";
        let read = parse(text, "DB").unwrap();
        assert_eq!((&*read.host, read.port), ("db01", 3391));
        assert_eq!(read.username, r"CORP\ana");
        assert_eq!((read.screen, read.width), (Screen::Window, MAX_SIDE));
        assert!(read.clipboard && !read.drives && !read.printers);
    }

    #[test]
    fn refuses_files_it_cannot_represent() {
        for text in [
            "",
            "full address:s:",
            "full address:s:web01:port",
            "full address:s:a\nremoteapplicationmode:i:1",
            "full address:s:a\ngatewayhostname:s:gw\ngatewayusagemethod:i:1",
        ] {
            assert!(parse(text, "x").is_err(), "{text}");
        }
        for text in ["full address:s:fe80::1", "full address:s:[fe80::1]"] {
            assert_eq!(parse(text, "x").unwrap().host, "[fe80::1]");
        }
    }

    #[test]
    fn values_cannot_add_lines() {
        let profile = Profile {
            username: "ana\r\nalternate shell:s:evil.exe".into(),
            ..profile()
        };
        assert!(has(&profile, "username:s:anaalternate shell:s:evil.exe"));
    }

    #[test]
    fn encodes_as_utf16_with_a_byte_order_mark() {
        assert_eq!(encode("é"), [0xFF, 0xFE, 0xE9, 0x00]);
    }
}
