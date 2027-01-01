//! The user's choices, kept in one small text file: %APPDATA%\SnowDesktop\settings.txt.
//! The file only exists once something was changed.

use std::path::PathBuf;
use std::{env, fs};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Amount {
    Light,
    Medium,
    Heavy,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub amount: Amount,
    pub wind: bool,
    pub snowmen: bool,
}

impl Settings {
    /// Whatever is missing or makes no sense gets its default.
    pub fn parse(text: &str) -> Self {
        let mut s = Settings { amount: Amount::Medium, wind: true, snowmen: true };
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match (key.trim(), value.trim()) {
                ("amount", "light") => s.amount = Amount::Light,
                ("amount", "heavy") => s.amount = Amount::Heavy,
                ("wind", v) => s.wind = v != "off",
                ("snowmen", v) => s.snowmen = v != "off",
                _ => {}
            }
        }
        s
    }

    fn text(&self) -> String {
        let amount = match self.amount {
            Amount::Light => "light",
            Amount::Medium => "medium",
            Amount::Heavy => "heavy",
        };
        let on = |b| if b { "on" } else { "off" };
        format!("amount={amount}\r\nwind={}\r\nsnowmen={}\r\n", on(self.wind), on(self.snowmen))
    }

    pub fn load() -> Self {
        Self::parse(&folder().and_then(|f| fs::read_to_string(f.join("settings.txt")).ok()).unwrap_or_default())
    }

    /// If this fails, the choice still counts until the app is closed.
    pub fn save(&self) {
        if let Some(f) = folder() {
            let _ = fs::create_dir_all(&f);
            let _ = fs::write(f.join("settings.txt"), self.text());
        }
    }
}

fn folder() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(PathBuf::from(env::var_os("HOME")?).join("Library/Application Support/SnowDesktop"));
    }
    Some(PathBuf::from(env::var_os("APPDATA")?).join("SnowDesktop"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_saving_and_a_damaged_file() {
        for amount in [Amount::Light, Amount::Medium, Amount::Heavy] {
            for (wind, snowmen) in [(true, false), (false, true)] {
                let s = Settings { amount, wind, snowmen };
                assert_eq!(Settings::parse(&s.text()), s);
            }
        }
        let default = Settings { amount: Amount::Medium, wind: true, snowmen: true };
        assert_eq!(Settings::parse(""), default);
        assert_eq!(Settings::parse("amount=lots\n==\nwind\n\u{0}snowmen=off\nfoo=bar"), default);
        assert_eq!(Settings::parse(" wind = off "), Settings { wind: false, ..default });
    }
}
