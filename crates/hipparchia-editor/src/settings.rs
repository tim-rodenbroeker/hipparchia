use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Plain-text persistent settings for the Hipparchia Editor.
///
/// Stored as a tiny `key=value` text file (`settings.txt`) so it can be read
/// or edited with any plain text editor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorSettings {
    /// User-chosen "My sketches" folder, remembered across sessions.
    pub my_sketches_dir: Option<PathBuf>,
    /// Optional explicit theme override (`Some(true)` = dark, `Some(false)` = light,
    /// `None` = follow system preference).
    pub dark_mode: Option<bool>,
}

impl EditorSettings {
    /// Default cross-platform settings file path:
    /// `<config_dir>/hipparchia-editor/settings.txt`.
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .or_else(dirs::data_local_dir)
            .unwrap_or_else(std::env::temp_dir)
            .join("hipparchia-editor")
            .join("settings.txt")
    }

    /// Loads settings from the default plain-text path, falling back to defaults.
    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    /// Parses plain `key=value` lines from `path`, ignoring blank lines and `#` comments.
    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse_text(&raw)
    }

    /// Saves settings to the default plain-text path.
    pub fn save(&self) -> io::Result<()> {
        self.save_to(&Self::default_path())
    }

    /// Writes settings as plain `key=value` text to `path`.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.to_text())
    }

    pub fn parse_text(raw: &str) -> Self {
        let mut settings = Self::default();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((key, value)) = trimmed.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            match key {
                "my_sketches_dir" if !value.is_empty() => {
                    settings.my_sketches_dir = Some(PathBuf::from(value));
                }
                "theme" => match value {
                    "dark" => settings.dark_mode = Some(true),
                    "light" => settings.dark_mode = Some(false),
                    _ => {}
                },
                _ => {}
            }
        }
        settings
    }

    pub fn to_text(&self) -> String {
        let mut out = String::from("# hipparchia-editor settings\n");
        if let Some(dir) = &self.my_sketches_dir {
            out.push_str(&format!("my_sketches_dir={}\n", dir.display()));
        }
        if let Some(dark) = self.dark_mode {
            out.push_str(&format!("theme={}\n", if dark { "dark" } else { "light" }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_plain_text_on_disk() {
        let temp = tempfile::tempdir().expect("tempdir");
        let file = temp.path().join("nested").join("settings.txt");

        assert_eq!(EditorSettings::load_from(&file), EditorSettings::default());

        let original = EditorSettings {
            my_sketches_dir: Some(temp.path().join("my-sketches")),
            dark_mode: Some(false),
        };
        original.save_to(&file).expect("save settings");

        let raw = fs::read_to_string(&file).expect("read plain text");
        assert!(raw.contains("my_sketches_dir="));
        assert!(raw.contains("theme=light"));

        let loaded = EditorSettings::load_from(&file);
        assert_eq!(loaded, original);
    }
}
