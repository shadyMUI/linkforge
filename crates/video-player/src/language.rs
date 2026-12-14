//! Languages of the mirror window, its bar and its notices.
//!
//! The window follows the language of the system until the user picks one in
//! the LinkForge settings.

use std::sync::atomic::{AtomicU8, Ordering};

/// One language of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// English, also used when the system language is not in this list.
    English,
    /// Italian.
    Italian,
    /// German.
    German,
    /// Spanish.
    Spanish,
    /// French.
    French,
}

/// Every language, in the order of its number in [`CHOICE`].
const ALL: [Language; 5] = [
    Language::English,
    Language::Italian,
    Language::German,
    Language::Spanish,
    Language::French,
];

/// The language picked by the user as an index in [`ALL`] plus one, or 0 to
/// follow the system.
static CHOICE: AtomicU8 = AtomicU8::new(0);

impl Language {
    /// The language of a code such as `de`, `de-AT` or `de_DE.UTF-8`.
    pub fn from_code(code: &str) -> Option<Self> {
        let primary = code.split(['-', '_', '.']).next()?;
        Some(match primary.to_ascii_lowercase().as_str() {
            "en" => Self::English,
            "it" => Self::Italian,
            "de" => Self::German,
            "es" => Self::Spanish,
            "fr" => Self::French,
            _ => return None,
        })
    }

    /// The language to show now: the user's choice, else the system one.
    pub fn current() -> Self {
        let choice = usize::from(CHOICE.load(Ordering::Relaxed));
        choice
            .checked_sub(1)
            .and_then(|index| ALL.get(index).copied())
            .unwrap_or_else(system)
    }

    /// Use this language from now on; `None` follows the system again.
    pub fn choose(language: Option<Self>) {
        let choice = language
            .and_then(|wanted| ALL.iter().position(|known| *known == wanted))
            .map_or(0, |index| index as u8 + 1);
        CHOICE.store(choice, Ordering::Relaxed);
    }
}

/// The language Windows shows its own interface in.
#[cfg(windows)]
fn system() -> Language {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;

    // SAFETY: the function takes no arguments and only reads a user setting.
    let language = unsafe { GetUserDefaultUILanguage() };
    // The low ten bits of a `LANGID` are the language without its region.
    match language & 0x3ff {
        0x10 => Language::Italian,
        0x07 => Language::German,
        0x0a => Language::Spanish,
        0x0c => Language::French,
        _ => Language::English,
    }
}

/// The language of the environment, in the order gettext reads it.
#[cfg(not(windows))]
fn system() -> Language {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .and_then(|value| Language::from_code(&value))
        .unwrap_or(Language::English)
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn codes_ignore_the_region() {
        assert_eq!(Language::from_code("de"), Some(Language::German));
        assert_eq!(Language::from_code("es-MX"), Some(Language::Spanish));
        assert_eq!(Language::from_code("fr_CA.UTF-8"), Some(Language::French));
        assert_eq!(Language::from_code("C.UTF-8"), None);
        assert_eq!(Language::from_code(""), None);
    }

    #[test]
    fn a_choice_wins_until_it_is_taken_back() {
        let system = Language::current();
        Language::choose(Some(Language::French));
        assert_eq!(Language::current(), Language::French);
        Language::choose(None);
        assert_eq!(Language::current(), system);
    }
}
