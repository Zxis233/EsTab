use estab_protocol::{PRIMARY, SECONDARY};
use serde::Deserialize;
use std::{collections::HashMap, fs, io, path::Path};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Button {
    #[default]
    Primary,
    Secondary,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    eraser_button: Button,
    default_shortcut: Option<String>,
    #[serde(default)]
    shortcuts: HashMap<String, String>,
}

pub struct Profiles {
    pub eraser: u8,
    pub shortcut_button: u8,
    fallback: Option<Chord>,
    apps: HashMap<String, Chord>,
}

impl Profiles {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        let config = match path {
            Some(path) => toml::from_str(&fs::read_to_string(path)?).map_err(invalid)?,
            None => Config {
                default_shortcut: Some("Ctrl+Z".to_owned()),
                ..Config::default()
            },
        };
        let (eraser, shortcut_button) = match config.eraser_button {
            Button::Primary => (PRIMARY, SECONDARY),
            Button::Secondary => (SECONDARY, PRIMARY),
        };
        let apps = config
            .shortcuts
            .into_iter()
            .map(|(name, chord)| {
                Chord::parse(&chord).map(|shortcut| (name.to_ascii_lowercase(), shortcut))
            })
            .collect::<io::Result<_>>()?;
        let fallback = config
            .default_shortcut
            .as_deref()
            .map(Chord::parse)
            .transpose()?;
        Ok(Self {
            eraser,
            shortcut_button,
            fallback,
            apps,
        })
    }

    pub fn shortcut_for(&self, app: Option<&str>) -> Option<&Chord> {
        app.and_then(|name| self.apps.get(&name.to_ascii_lowercase()))
            .or(self.fallback.as_ref())
    }
}

#[derive(Debug)]
pub struct Chord {
    pub text: String,
    pub modifiers: Vec<u16>,
    pub key: u16,
}

impl Chord {
    fn parse(text: &str) -> io::Result<Self> {
        let mut parts: Vec<_> = text
            .split('+')
            .map(|part| part.trim().to_ascii_uppercase())
            .collect();
        let key = parts
            .pop()
            .and_then(|part| key_code(&part))
            .ok_or_else(|| invalid(text))?;
        let mut modifiers = Vec::new();
        for part in parts {
            let modifier = match part.as_str() {
                "CTRL" => VK_CONTROL,
                "ALT" => VK_MENU,
                "SHIFT" => VK_SHIFT,
                _ => return Err(invalid(text)),
            };
            if modifiers.contains(&modifier) {
                return Err(invalid(text));
            }
            modifiers.push(modifier);
        }
        Ok(Self {
            text: text.to_owned(),
            modifiers,
            key,
        })
    }
}

fn key_code(key: &str) -> Option<u16> {
    Some(match key {
        "SPACE" => VK_SPACE,
        "ENTER" => VK_RETURN,
        "ESC" => VK_ESCAPE,
        "TAB" => VK_TAB,
        "BACKSPACE" => VK_BACK,
        "DELETE" => VK_DELETE,
        "PAGEUP" => VK_PRIOR,
        "PAGEDOWN" => VK_NEXT,
        "HOME" => VK_HOME,
        "END" => VK_END,
        "LEFT" => VK_LEFT,
        "UP" => VK_UP,
        "RIGHT" => VK_RIGHT,
        "DOWN" => VK_DOWN,
        _ => {
            let bytes = key.as_bytes();
            if bytes.len() == 1 && bytes[0].is_ascii_alphanumeric() {
                return Some(u16::from(bytes[0]));
            }
            let number = key.strip_prefix('F')?.parse::<u16>().ok()?;
            if !(1..=12).contains(&number) {
                return None;
            }
            VK_F1 + number - 1
        }
    })
}

fn invalid(reason: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("配置无效 ({reason})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_app_profile_overrides_default() {
        let mut profiles = Profiles::load(None).unwrap();
        profiles
            .apps
            .insert("mspaint.exe".into(), Chord::parse("Shift+F4").unwrap());
        assert_eq!(
            profiles.shortcut_for(Some("MSPaint.exe")).unwrap().text,
            "Shift+F4"
        );
        assert_eq!(
            profiles.shortcut_for(Some("other.exe")).unwrap().text,
            "Ctrl+Z"
        );
        assert!(Chord::parse("Ctrl+Ctrl+Z").is_err());
    }
}
