//! What the program remembers between runs (`~/.config/gcompanion/config.json`).

use std::path::PathBuf;

use dsp::PedalboardSettings;
use serde::{Deserialize, Serialize};

/// Smallest and largest sound buffer, frames.
pub const MIN_BUFFER: u32 = 32;
pub const MAX_BUFFER: u32 = 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The guitarist's name, shown in the recorder.
    pub name: String,
    /// The sound card input the guitar is plugged into (JACK port), `None` = the first.
    pub input: Option<String>,
    /// The recorder's project joined last: joined again by itself when it is found.
    pub last_session: Option<String>,
    /// The pedals: order, which are on, their knobs.
    pub pedals: PedalboardSettings,
    /// MIDI channel (0-15) and controller of the wah pedal, `None` = not assigned yet.
    pub wah_pedal: Option<(u8, u8)>,
    /// Sound buffer asked of PipeWire, frames: small = little delay between the strings
    /// and the headphones. Doubled by itself when the computer cannot keep up.
    pub buffer: u32,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            name: String::new(),
            input: None,
            last_session: None,
            pedals: PedalboardSettings::default(),
            wah_pedal: None,
            buffer: 128,
        }
    }
}

impl Config {
    fn path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .map(|h| h.join(".config"))
            })?;
        Some(base.join("gcompanion").join("config.json"))
    }

    /// The saved configuration, or the defaults; the name defaults to the computer's.
    pub fn load() -> Config {
        let mut c: Config = Config::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        c.pedals = c.pedals.clamped();
        c.wah_pedal = c.wah_pedal.filter(|&(ch, cc)| ch < 16 && cc < 128);
        c.buffer = c.buffer.clamp(MIN_BUFFER, MAX_BUFFER).next_power_of_two();
        if c.name.trim().is_empty() {
            c.name = host_name();
        }
        c
    }

    /// Saves the configuration; the program works on without it.
    pub fn save(&self) {
        let Some(path) = Config::path() else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }
}

fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "gitara".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsp::Pedal;

    #[test]
    fn missing_values_get_defaults_and_pedals_survive_a_save() {
        let c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(c, Config::default());
        let mut c = Config::default();
        c.pedals.on[Pedal::Fuzz.index()] = true;
        c.pedals.order.swap(0, 8);
        c.pedals.fuzz.drive = 0.9;
        c.wah_pedal = Some((0, 11));
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), c);
        // A knob missing from an older file keeps its default.
        let c: Config = serde_json::from_str(r#"{"pedals":{"fuzz":{"drive":0.2}}}"#).unwrap();
        assert_eq!(c.pedals.fuzz.drive, 0.2);
        assert_eq!(c.pedals.fuzz.tone, 0.5);
        assert_eq!(c.pedals.order, Pedal::ALL);
    }
}
