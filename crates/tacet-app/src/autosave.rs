//! Crash-safe periodic autosave snapshots and startup recovery for dirty editor tabs.

use std::fs;
use std::path::{Path, PathBuf};

use tacet_format::{from_tacet_str, to_tacet_string};
use tacet_ir::ScoreDocument;

/// Manages `.tacet` recovery files under an OS-appropriate autosave directory.
#[derive(Debug, Clone)]
pub struct AutosaveManager {
    dir: PathBuf,
    enabled: bool,
}

impl AutosaveManager {
    pub fn default_dir() -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var_os("HOME").map(PathBuf::from)?;
            Some(
                home.join("Library")
                    .join("Application Support")
                    .join("Tacet")
                    .join("autosave"),
            )
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
                return Some(appdata.join("Tacet").join("autosave"));
            }
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
            Some(home.join(".tacet").join("autosave"))
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            if let Some(state) = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from) {
                return Some(state.join("tacet").join("autosave"));
            }
            let home = std::env::var_os("HOME").map(PathBuf::from)?;
            Some(
                home.join(".local")
                    .join("state")
                    .join("tacet")
                    .join("autosave"),
            )
        }
    }

    pub fn new(enabled: bool) -> Self {
        let dir =
            Self::default_dir().unwrap_or_else(|| std::env::temp_dir().join("tacet-autosave"));
        Self { dir, enabled }
    }

    pub fn with_dir(dir: PathBuf) -> Self {
        Self { dir, enabled: true }
    }

    fn snapshot_path(&self, tab_id: u64) -> PathBuf {
        self.dir.join(format!("tab-{tab_id}.tacet"))
    }

    /// Returns `true` when an autosave recovery snapshot exists on disk for `tab_id`.
    pub fn has_snapshot(&self, tab_id: u64) -> bool {
        self.enabled && self.snapshot_path(tab_id).is_file()
    }

    /// Loads a previously written recovery snapshot for `tab_id` if present and valid.
    pub fn load_snapshot(&self, tab_id: u64) -> Option<ScoreDocument> {
        if !self.enabled {
            return None;
        }
        let raw = fs::read_to_string(self.snapshot_path(tab_id)).ok()?;
        from_tacet_str(&raw).ok()
    }

    /// Removes any stale `tab-<N>.tacet` snapshots whose IDs are not in `keep_ids`.
    pub fn retain_only(&self, keep_ids: &std::collections::HashSet<u64>) {
        if !self.enabled || !self.dir.exists() {
            return;
        }
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("tacet") {
                continue;
            }
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if let Some(id_str) = stem.strip_prefix("tab-") {
                if let Ok(id) = id_str.parse::<u64>() {
                    if !keep_ids.contains(&id) {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }
    }

    /// Writes a canonical `.tacet` recovery snapshot atomically (write temp + rename).
    pub fn save_snapshot(&self, tab_id: u64, doc: &ScoreDocument) -> std::io::Result<()> {
        if !self.enabled {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let content = to_tacet_string(doc)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        let tmp = self.dir.join(format!("tab-{tab_id}.tacet.tmp"));
        let target = self.snapshot_path(tab_id);
        fs::write(&tmp, content)?;
        fs::rename(tmp, target)?;
        Ok(())
    }

    /// Removes a tab's recovery snapshot after explicit save or clean tab close.
    pub fn remove_snapshot(&self, tab_id: u64) {
        if !self.enabled {
            return;
        }
        let _ = fs::remove_file(self.snapshot_path(tab_id));
    }

    /// Clears all snapshots on clean application exit.
    #[allow(dead_code)]
    pub fn clear_all(&self) {
        if !self.enabled || !self.dir.exists() {
            return;
        }
        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                if entry.path().extension().and_then(|s| s.to_str()) == Some("tacet") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    /// Loads any orphaned crash-recovery `.tacet` documents left behind from an unexpected exit.
    pub fn recover_orphaned(&self) -> Vec<(PathBuf, ScoreDocument)> {
        if !self.enabled || !self.dir.exists() {
            return Vec::new();
        }
        let mut recovered = Vec::new();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return recovered;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("tacet"))
            .collect();
        paths.sort();
        for path in paths {
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Ok(doc) = from_tacet_str(&raw) {
                    recovered.push((path, doc));
                }
            }
        }
        recovered
    }

    #[allow(dead_code)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn autosave_writes_recovers_and_removes_cleanly() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("tacet-autosave-test-{stamp}"));
        let mgr = AutosaveManager::with_dir(dir.clone());

        let doc = ScoreDocument::sample_ode_to_joy();
        mgr.save_snapshot(42, &doc).expect("save snapshot");
        let recovered = mgr.recover_orphaned();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].1.meta.title, doc.meta.title);

        mgr.remove_snapshot(42);
        assert!(mgr.recover_orphaned().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
