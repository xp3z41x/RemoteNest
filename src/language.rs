use rust_i18n::{locale, set_locale};
use serde::{Deserialize, Serialize};
use std::ptr;
use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "de")]
    German,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "it")]
    Italian,
    #[serde(rename = "pt-BR")]
    BrazilianPortuguese,
    #[serde(rename = "pt-PT")]
    Portuguese,
}

impl Language {
    pub const ALL: [Self; 7] = [
        Self::German,
        Self::English,
        Self::Spanish,
        Self::French,
        Self::Italian,
        Self::BrazilianPortuguese,
        Self::Portuguese,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::German => "de",
            Self::English => "en",
            Self::Spanish => "es",
            Self::French => "fr",
            Self::Italian => "it",
            Self::BrazilianPortuguese => "pt-BR",
            Self::Portuguese => "pt-PT",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::German => "Deutsch",
            Self::English => "English",
            Self::Spanish => "Español",
            Self::French => "Français",
            Self::Italian => "Italiano",
            Self::BrazilianPortuguese => "Português (Brasil)",
            Self::Portuguese => "Português (Portugal)",
        }
    }

    pub fn activate(self) {
        set_locale(self.code());
    }

    pub fn of_windows() -> Self {
        let names = windows_languages();
        names
            .iter()
            .find_map(|name| Self::from_tag(name))
            .unwrap_or(Self::English)
    }

    fn from_tag(tag: &str) -> Option<Self> {
        let tag = tag.to_ascii_lowercase();
        let base = tag.split('-').next().unwrap_or_default();
        match base {
            "pt" if tag == "pt-br" => Some(Self::BrazilianPortuguese),
            "pt" => Some(Self::Portuguese),
            _ => Self::ALL
                .into_iter()
                .find(|language| language.code() == base),
        }
    }
}

pub fn plural(key: &str, count: usize) -> String {
    let form = if is_one(&locale(), count) {
        "one"
    } else {
        "other"
    };
    format!("{key}.{form}")
}

fn is_one(locale: &str, count: usize) -> bool {
    count == 1 || count == 0 && matches!(locale, "fr" | "pt-BR")
}

fn windows_languages() -> Vec<String> {
    let (mut count, mut size) = (0, 0);
    let flags = MUI_LANGUAGE_NAME;
    unsafe {
        if GetUserPreferredUILanguages(flags, &mut count, ptr::null_mut(), &mut size) == 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u16; size as usize];
        if GetUserPreferredUILanguages(flags, &mut count, buffer.as_mut_ptr(), &mut size) == 0 {
            return Vec::new();
        }
        buffer
            .split(|&unit| unit == 0)
            .filter(|name| !name.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::_rust_i18n_backend;
    use std::collections::{BTreeMap, BTreeSet};

    fn texts(language: Language) -> BTreeMap<String, String> {
        let texts = _rust_i18n_backend().messages_for_locale(language.code());
        let texts = texts.unwrap_or_default().into_iter();
        texts
            .filter(|(key, _)| key != "_version")
            .map(|(key, text)| (key.into_owned(), text.into_owned()))
            .collect()
    }

    fn gaps(text: &str) -> BTreeSet<&str> {
        let parts = text.split("%{").skip(1);
        parts.filter_map(|part| part.split('}').next()).collect()
    }

    #[test]
    fn every_language_has_every_text() {
        let english = texts(Language::English);
        assert!(english.len() > 100);
        for language in Language::ALL {
            let found = texts(language);
            let keys = |texts: &BTreeMap<_, _>| texts.keys().cloned().collect::<BTreeSet<String>>();
            assert_eq!(keys(&found), keys(&english), "{language:?}");
            for (key, text) in &found {
                assert_eq!(gaps(text), gaps(&english[key]), "{language:?} {key}");
                assert!(!text.trim().is_empty(), "{language:?} {key}");
            }
        }
    }

    #[test]
    fn code_and_files_use_the_same_keys() {
        let mut used = BTreeSet::new();
        let mut folders = vec![std::path::PathBuf::from("src")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let code: String = std::fs::read_to_string(path).unwrap();
                let code: String = code.split_whitespace().collect();
                for part in code.split("t!(\"").skip(1) {
                    used.insert(part.split('"').next().unwrap().to_owned());
                }
                for part in code.split("plural(\"").skip(1) {
                    let key = part.split('"').next().unwrap();
                    used.extend(["one", "other"].map(|form| format!("{key}.{form}")));
                }
            }
        }
        used.retain(|key| key.contains('.') && !key.contains(['{', '\\', ')']));
        let known: BTreeSet<_> = texts(Language::English).into_keys().collect();
        assert_eq!(used, known);
    }

    #[test]
    fn windows_languages_are_matched() {
        for (tag, expected) in [
            ("pt-BR", Some(Language::BrazilianPortuguese)),
            ("pt-PT", Some(Language::Portuguese)),
            ("pt-AO", Some(Language::Portuguese)),
            ("de-AT", Some(Language::German)),
            ("es-419", Some(Language::Spanish)),
            ("EN-us", Some(Language::English)),
            ("ja-JP", None),
        ] {
            assert_eq!(Language::from_tag(tag), expected, "{tag}");
        }
        assert!(!windows_languages().is_empty());
    }

    #[test]
    fn plural_forms_follow_the_language() {
        assert!(is_one("en", 1) && !is_one("en", 0) && !is_one("fr", 2));
        assert!(is_one("fr", 0) && is_one("pt-BR", 0) && !is_one("pt-PT", 0));
    }
}
