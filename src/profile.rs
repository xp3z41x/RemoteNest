use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::net::Ipv6Addr;
use uuid::Uuid;

pub const DEFAULT_PORT: u16 = 3389;
pub const MIN_SIDE: u32 = 200;
pub const MAX_SIDE: u32 = 8192;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    #[default]
    Full,
    AllMonitors,
    Window,
}

impl Screen {
    pub const ALL: [Self; 3] = [Self::Full, Self::AllMonitors, Self::Window];

    pub fn label(self) -> String {
        match self {
            Self::Full => t!("screen.full"),
            Self::AllMonitors => t!("screen.all_monitors"),
            Self::Window => t!("screen.window"),
        }
        .into()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audio {
    #[default]
    Local,
    Remote,
    Off,
}

impl Audio {
    pub const ALL: [Self; 3] = [Self::Local, Self::Remote, Self::Off];

    pub fn label(self) -> String {
        match self {
            Self::Local => t!("audio.local"),
            Self::Remote => t!("audio.remote"),
            Self::Off => t!("audio.off"),
        }
        .into()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub group: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub screen: Screen,
    pub width: u32,
    pub height: u32,
    pub clipboard: bool,
    pub drives: bool,
    pub printers: bool,
    pub audio: Audio,
    pub notes: String,
    pub auto_open: bool,
    pub last_connected: Option<u64>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            group: String::new(),
            host: String::new(),
            port: DEFAULT_PORT,
            username: String::new(),
            screen: Screen::default(),
            width: 1920,
            height: 1080,
            clipboard: true,
            drives: false,
            printers: false,
            audio: Audio::default(),
            notes: String::new(),
            auto_open: false,
            last_connected: None,
        }
    }
}

impl Profile {
    pub fn duplicate(&self) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: t!("value.copy", name = self.name).into(),
            auto_open: false,
            last_connected: None,
            ..self.clone()
        }
    }

    pub fn normalize(&mut self) {
        for field in [
            &mut self.name,
            &mut self.group,
            &mut self.host,
            &mut self.username,
        ] {
            *field = field.trim().to_owned();
        }
        self.name.retain(|c| !c.is_control());
        self.group.retain(|c| !c.is_control());
        if self.host.parse::<Ipv6Addr>().is_ok() {
            self.host = format!("[{}]", self.host);
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.is_empty() {
            return Err(t!("invalid.no_name").into());
        }
        if self.host.is_empty() {
            return Err(t!("invalid.no_host").into());
        }
        if !is_valid_host(&self.host) {
            return Err(t!("invalid.host").into());
        }
        if self.port == 0 {
            return Err(t!("invalid.port").into());
        }
        let sides = MIN_SIDE..=MAX_SIDE;
        if !sides.contains(&self.width) || !sides.contains(&self.height) {
            return Err(t!("invalid.window").into());
        }
        Ok(())
    }

    pub fn address(&self) -> String {
        if self.port == DEFAULT_PORT {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        [&self.name, &self.host, &self.group]
            .iter()
            .any(|field| field.to_lowercase().contains(&query))
    }
}

fn is_valid_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return inner.parse::<Ipv6Addr>().is_ok();
    }
    !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(host: &str) -> Profile {
        let mut profile = Profile {
            name: "Server".into(),
            host: host.into(),
            ..Default::default()
        };
        profile.normalize();
        profile
    }

    #[test]
    fn accepts_names_and_addresses() {
        for host in ["web01", " db.example.com ", "10.0.0.5", "fe80::1", "[::1]"] {
            assert_eq!(profile(host).validate(), Ok(()), "{host}");
        }
    }

    #[test]
    fn rejects_unusable_hosts() {
        for host in ["", "web 01", "web01:3390", "a\nb", "/v:x", "[nope]", "-x"] {
            assert!(profile(host).validate().is_err(), "{host}");
        }
    }

    #[test]
    fn address_includes_only_custom_ports() {
        let mut profile = profile("::1");
        assert_eq!(profile.address(), "[::1]");
        profile.port = 3390;
        assert_eq!(profile.address(), "[::1]:3390");
    }

    #[test]
    fn duplicate_gets_its_own_identity() {
        let mut original = profile("web01");
        original.last_connected = Some(1);
        original.auto_open = true;
        let copy = original.duplicate();
        assert_ne!(copy.id, original.id);
        assert_eq!(copy.name, "Server (copy)");
        assert_eq!(copy.host, original.host);
        assert_eq!(copy.last_connected, None);
        assert!(!copy.auto_open);
    }

    #[test]
    fn search_covers_name_host_and_group() {
        let mut profile = profile("web01.example.com");
        profile.group = "Production".into();
        for query in ["", "SERV", "example", " prod "] {
            assert!(profile.matches(query), "{query}");
        }
        assert!(!profile.matches("staging"));
    }
}
