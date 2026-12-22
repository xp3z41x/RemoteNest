use crate::{profile::Profile, rdp};
use rust_i18n::t;
use serde_json::Value;
use std::{fs, path::Path};

const MAX_FILE: u64 = 8 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct Imported {
    pub profiles: Vec<Profile>,
    pub rejected: usize,
    pub from_rdp: bool,
}

pub fn read(path: &Path) -> Result<Imported, String> {
    let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
    if size > MAX_FILE {
        return Err(t!("import.too_large").into());
    }
    let text = decode(&fs::read(path).map_err(|error| error.to_string())?);
    let is_rdp = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rdp"));
    if !is_rdp {
        return parse(&text);
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let profile = accept(rdp::parse(&text, &name)?)?;
    Ok(Imported {
        profiles: vec![profile],
        rejected: 0,
        from_rdp: true,
    })
}

pub fn write(profiles: &[Profile]) -> serde_json::Result<String> {
    let entries = profiles
        .iter()
        .map(|profile| {
            let mut entry = serde_json::to_value(profile)?;
            if let Value::Object(fields) = &mut entry {
                for local in ["id", "auto_open", "last_connected"] {
                    fields.remove(local);
                }
            }
            Ok(entry)
        })
        .collect::<serde_json::Result<Vec<_>>>()?;
    serde_json::to_string_pretty(&entries)
}

pub fn is_same(left: &Profile, right: &Profile, from_rdp: bool) -> bool {
    let same_label = if from_rdp {
        file_name(&left.name) == file_name(&right.name)
    } else {
        left.name == right.name && left.group.to_lowercase() == right.group.to_lowercase()
    };
    same_label
        && left.host.eq_ignore_ascii_case(&right.host)
        && left.port == right.port
        && left.username.to_lowercase() == right.username.to_lowercase()
}

pub fn file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(100)
        .collect();
    format!("{}.rdp", safe.trim_end_matches(['.', ' ']))
}

fn parse(text: &str) -> Result<Imported, String> {
    let entries: Vec<Value> = serde_json::from_str(text).map_err(|_| t!("import.not_a_list"))?;
    let mut imported = Imported::default();
    for entry in entries {
        let accepted = serde_json::from_value(entry)
            .map_err(|error| error.to_string())
            .and_then(accept);
        match accepted {
            Ok(profile) => imported.profiles.push(profile),
            Err(_) => imported.rejected += 1,
        }
    }
    Ok(imported)
}

fn accept(mut profile: Profile) -> Result<Profile, String> {
    let fresh = Profile::default();
    profile.id = fresh.id;
    profile.auto_open = false;
    profile.last_connected = None;
    profile.normalize();
    profile.validate()?;
    Ok(profile)
}

fn decode(bytes: &[u8]) -> String {
    let wide = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, _) = bytes.as_chunks::<2>();
        let units: Vec<_> = pairs.iter().map(|&pair| unit(pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [first, 0, ..] if *first != 0 => wide(bytes, u16::from_le_bytes),
        _ => std::str::from_utf8(bytes).map_or_else(
            |_| bytes.iter().copied().map(char::from).collect(),
            str::to_owned,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str) -> Profile {
        Profile {
            name: name.into(),
            group: "Produção".into(),
            host: "web01".into(),
            port: 3390,
            username: r"CORP\ana".into(),
            drives: true,
            notes: "First\nsecond".into(),
            auto_open: true,
            last_connected: Some(7),
            ..Default::default()
        }
    }

    #[test]
    fn exported_connections_come_back_as_new_ones() {
        let original = profile("Web");
        let text = write(std::slice::from_ref(&original)).unwrap();
        for local in ["\"id\"", "auto_open", "last_connected"] {
            assert!(!text.contains(local), "{local}");
        }
        let imported = parse(&text).unwrap().profiles.remove(0);
        assert_ne!(imported.id, original.id);
        let expected = Profile {
            id: imported.id,
            auto_open: false,
            last_connected: None,
            ..original.clone()
        };
        assert_eq!(imported, expected);
        assert!(is_same(&imported, &original, false));
    }

    #[test]
    fn imported_files_cannot_choose_identity_or_open_themselves() {
        let id = Profile::default().id;
        let text = format!(
            r#"[{{"id":"{id}","name":"A","host":"a","auto_open":true,"last_connected":9}}]"#
        );
        let imported = parse(&text).unwrap().profiles.remove(0);
        assert_ne!(imported.id, id);
        assert!(!imported.auto_open);
        assert_eq!(imported.last_connected, None);
    }

    #[test]
    fn unusable_entries_are_counted() {
        let text = r#"[{"name":"A","host":"a"},{"name":"B","host":"/v:x"},{},7,{"name":"C","host":"c","port":99999}]"#;
        let imported = parse(text).unwrap();
        assert_eq!((imported.profiles.len(), imported.rejected), (1, 4));
        for text in ["", "{}", "hello"] {
            assert!(parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn reads_every_common_encoding() {
        let text = "é:[]";
        let little: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let big: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        for bytes in [
            [&[0xFF, 0xFE][..], &little].concat(),
            [&[0xFE, 0xFF][..], &big].concat(),
            [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
            little,
            text.as_bytes().to_vec(),
            b"\xE9:[]".to_vec(),
        ] {
            assert_eq!(decode(&bytes), text);
        }
    }

    #[test]
    fn reads_rdp_files_by_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Front desk.RDP");
        fs::write(&path, rdp::encode("full address:s:desk01\r\n")).unwrap();
        let imported = read(&path).unwrap().profiles.remove(0);
        assert_eq!((&*imported.name, &*imported.host), ("Front desk", "desk01"));
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name(r"a/b:c\d. "), "a_b_c_d.rdp");
    }
}
