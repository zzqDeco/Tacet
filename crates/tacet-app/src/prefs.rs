//! Lightweight JSON user preferences persistence (locale, theme, dialect, sidebar, recent files).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tacet_i18n::Locale;

const MAX_RECENT_FILES: usize = 8;
const MAX_RECENT_FOLDERS: usize = 6;
const MAX_RECENT_SYNTH_TARGETS: usize = 6;

/// Persisted recently loaded file-based external synth patch (e.g. `.sf2` SoundFont or `.wasm` DSP).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecentSynthTarget {
    pub adapter_id: String,
    pub target: String,
    pub label: String,
}

/// Persisted studio preferences loaded on startup and updated on user toggles.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UserPreferences {
    pub locale: Option<Locale>,
    pub theme: String,
    pub authoring_mode: String,
    pub downstream_compensation: bool,
    pub sidebar_open: bool,
    pub recent_files: Vec<PathBuf>,
    pub recent_folders: Vec<PathBuf>,
    pub midi_input_port: Option<String>,
    pub midi_output_port: Option<String>,
    pub synth_adapter_id: Option<String>,
    pub synth_target: Option<String>,
    pub recent_synth_targets: Vec<RecentSynthTarget>,
    pub notation_view: String,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            locale: None,
            theme: "classic".to_owned(),
            authoring_mode: "lily".to_owned(),
            downstream_compensation: true,
            sidebar_open: false,
            recent_files: Vec::new(),
            recent_folders: Vec::new(),
            midi_input_port: None,
            midi_output_port: None,
            synth_adapter_id: None,
            synth_target: None,
            recent_synth_targets: Vec::new(),
            notation_view: "staff".to_owned(),
        }
    }
}

impl UserPreferences {
    /// Returns the OS-appropriate config file path.
    pub fn default_path() -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var_os("HOME").map(PathBuf::from)?;
            Some(
                home.join("Library")
                    .join("Application Support")
                    .join("Tacet")
                    .join("preferences.json"),
            )
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
                return Some(appdata.join("Tacet").join("preferences.json"));
            }
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
            Some(home.join(".tacet").join("preferences.json"))
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
                return Some(xdg.join("tacet").join("preferences.json"));
            }
            let home = std::env::var_os("HOME").map(PathBuf::from)?;
            Some(home.join(".config").join("tacet").join("preferences.json"))
        }
    }

    pub fn load() -> Self {
        let Some(path) = Self::default_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(path) = Self::default_path() {
            let _ = self.save_to(&path);
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(path, body)
    }

    /// Inserts `path` at the front of `recent_files`, deduplicating and capping at 8 entries.
    pub fn record_recent_file(&mut self, path: PathBuf) {
        let normalized = fs::canonicalize(&path).unwrap_or(path);
        self.recent_files.retain(|p| p != &normalized);
        self.recent_files.insert(0, normalized);
        self.recent_files.truncate(MAX_RECENT_FILES);
    }

    /// Inserts `folder` at the front of `recent_folders`, deduplicating and capping at 6 entries.
    pub fn record_recent_folder(&mut self, folder: PathBuf) {
        let normalized = fs::canonicalize(&folder).unwrap_or(folder);
        self.recent_folders.retain(|p| p != &normalized);
        self.recent_folders.insert(0, normalized);
        self.recent_folders.truncate(MAX_RECENT_FOLDERS);
    }

    /// Records a recently loaded file-based external synthesizer target (`.sf2`, `.wasm`, etc.).
    pub fn record_recent_synth_target(
        &mut self,
        adapter_id: String,
        target: String,
        label: String,
    ) {
        self.recent_synth_targets
            .retain(|entry| !(entry.adapter_id == adapter_id && entry.target == target));
        self.recent_synth_targets.insert(
            0,
            RecentSynthTarget {
                adapter_id,
                target,
                label,
            },
        );
        self.recent_synth_targets.truncate(MAX_RECENT_SYNTH_TARGETS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn preferences_roundtrip_and_recent_files_dedup_and_cap() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("tacet-prefs-test-{stamp}"));
        let path = dir.join("preferences.json");

        let mut prefs = UserPreferences {
            locale: Some(Locale::ZhCn),
            theme: "midnight".to_owned(),
            authoring_mode: "jianpu".to_owned(),
            downstream_compensation: false,
            sidebar_open: false,
            recent_files: Vec::new(),
            recent_folders: Vec::new(),
            midi_input_port: None,
            midi_output_port: None,
            synth_adapter_id: Some("macos-au".to_owned()),
            synth_target: Some("aumu:dls :appl".to_owned()),
            recent_synth_targets: vec![RecentSynthTarget {
                adapter_id: "sf2".to_owned(),
                target: "/tmp/grand.sf2".to_owned(),
                label: "grand.sf2".to_owned(),
            }],
            notation_view: "staff".to_owned(),
        };
        for i in 0..12 {
            prefs.record_recent_file(PathBuf::from(format!("/tmp/score-{i}.tacet")));
        }
        // Re-recording an existing entry promotes it to index 0 without duplicating.
        prefs.record_recent_file(PathBuf::from("/tmp/score-7.tacet"));
        assert_eq!(prefs.recent_files.len(), MAX_RECENT_FILES);
        assert_eq!(prefs.recent_files[0], PathBuf::from("/tmp/score-7.tacet"));

        prefs.save_to(&path).expect("save prefs");
        let loaded = UserPreferences::load_from(&path);
        assert_eq!(loaded, prefs);

        let _ = fs::remove_dir_all(&dir);
    }
}
