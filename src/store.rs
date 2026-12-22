use crate::{canvas::Rendering, language::Language, profile::Profile, warnings::Change};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const CONNECTIONS: &str = "connections.json";
const SETTINGS: &str = "settings.json";
const DAMAGED_SETTINGS: &str = "settings.json.bad";

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark: bool,
    pub rendering: Rendering,
    pub language: Option<Language>,
    pub hide_warnings: bool,
    pub changes: Vec<Change>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: true,
            rendering: Rendering::default(),
            language: None,
            hide_warnings: false,
            changes: Vec::new(),
        }
    }
}

pub struct Store {
    dir: PathBuf,
    _lock: File,
}

pub enum Opened {
    Ready(Store, Vec<Profile>),
    AlreadyRunning,
}

impl Store {
    pub fn open(dir: &Path) -> io::Result<Opened> {
        fs::create_dir_all(dir)?;
        let lock = File::create(dir.join("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Ok(Opened::AlreadyRunning),
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
        let mut profiles: Vec<Profile> = match fs::read(dir.join(CONNECTIONS)) {
            Ok(bytes) => parse(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let mut seen = HashSet::new();
        for profile in &mut profiles {
            if !seen.insert(profile.id) {
                profile.id = Uuid::new_v4();
            }
        }
        let store = Self {
            dir: dir.to_owned(),
            _lock: lock,
        };
        Ok(Opened::Ready(store, profiles))
    }

    pub fn save(&self, profiles: &[Profile]) -> io::Result<()> {
        self.write(CONNECTIONS, &serde_json::to_vec_pretty(profiles)?)
    }

    pub fn settings(&self) -> io::Result<Settings> {
        let path = self.dir.join(SETTINGS);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Settings::default());
            }
            Err(error) => return Err(error),
        };
        if let Ok(settings) = parse(&bytes) {
            return Ok(settings);
        }
        fs::rename(path, self.dir.join(DAMAGED_SETTINGS))?;
        Ok(Settings::default())
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        self.write(SETTINGS, &serde_json::to_vec_pretty(settings)?)
    }

    fn write(&self, name: &str, content: &[u8]) -> io::Result<()> {
        let temp = self.dir.join(format!("{name}.tmp"));
        let mut file = File::create(&temp)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, self.dir.join(name))
    }
}

fn parse<T: DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warnings::Prompt;

    fn ready(dir: &Path) -> (Store, Vec<Profile>) {
        match Store::open(dir).unwrap() {
            Opened::Ready(store, profiles) => (store, profiles),
            Opened::AlreadyRunning => panic!("store is locked"),
        }
    }

    #[test]
    fn round_trips_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let profile = Profile {
            name: "Produção".into(),
            host: "web01".into(),
            ..Default::default()
        };
        let (store, profiles) = ready(dir.path());
        assert!(profiles.is_empty());
        store.save(std::slice::from_ref(&profile)).unwrap();
        store.save(std::slice::from_ref(&profile)).unwrap();
        drop(store);
        assert_eq!(ready(dir.path()).1, [profile]);
    }

    #[test]
    fn remembers_settings_and_tolerates_damage() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = ready(dir.path());
        assert!(store.settings().unwrap().dark);
        let settings = Settings {
            dark: false,
            rendering: Rendering::Cpu,
            language: Some(Language::BrazilianPortuguese),
            hide_warnings: true,
            changes: vec![Change {
                prompt: Prompt::Host("web01".into()),
                before: None,
                after: 0xC,
            }],
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.settings().unwrap().changes, settings.changes);
        assert!(store.settings().unwrap().hide_warnings);
        assert_eq!(store.settings().unwrap().language, settings.language);
        assert!(!store.settings().unwrap().dark);
        fs::write(dir.path().join(SETTINGS), "?").unwrap();
        assert!(store.settings().unwrap().dark);
        let kept = fs::read_to_string(dir.path().join(DAMAGED_SETTINGS)).unwrap();
        assert_eq!(kept, "?");
    }

    #[test]
    fn settings_that_cannot_be_read_are_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = ready(dir.path());
        fs::create_dir(dir.path().join(SETTINGS)).unwrap();
        assert!(store.settings().is_err());
    }

    #[test]
    fn accepts_a_byte_order_mark() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(CONNECTIONS), "\u{FEFF}[]").unwrap();
        fs::write(dir.path().join(SETTINGS), "\u{FEFF}{\"dark\":false}").unwrap();
        let (store, profiles) = ready(dir.path());
        assert!(profiles.is_empty());
        assert!(!store.settings().unwrap().dark);
    }

    #[test]
    fn repeated_ids_are_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = ready(dir.path());
        let first = Profile::default();
        store.save(&[first.clone(), first.clone()]).unwrap();
        drop(store);
        let profiles = ready(dir.path()).1;
        assert_eq!(profiles[0].id, first.id);
        assert_ne!(profiles[1].id, first.id);
    }

    #[test]
    fn allows_one_instance_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let _first = ready(dir.path());
        assert!(matches!(
            Store::open(dir.path()).unwrap(),
            Opened::AlreadyRunning
        ));
    }

    #[test]
    fn unreadable_data_is_an_error_and_stays_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        fs::write(&path, "{broken").unwrap();
        assert!(Store::open(dir.path()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "{broken");
    }
}
