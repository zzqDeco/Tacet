//! Workspace folder project tree scanner & zero-dependency external disk change stamp tracker.
//!
//! Avoids pulling transitive OS watcher crates (preserving strict `cargo-deny` supply-chain
//! compliance) by combining bounded directory scanning with deterministic `fs::metadata` stamps.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_SCAN_DEPTH: usize = 6;
const MAX_INDEXED_FILES: usize = 2000;

/// Returns `true` when `path` has a score file extension supported by Tacet.
pub fn is_supported_score_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "tacet"
            | "musicxml"
            | "xml"
            | "mxl"
            | "mid"
            | "midi"
            | "abc"
            | "gp"
            | "gp3"
            | "gp4"
            | "gp5"
    )
}

/// Lightweight metadata fingerprint captured from disk when opening, saving, or reloading a score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskFileStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
}

impl DiskFileStamp {
    /// Captures `(modified, len)` for `path` if it exists on disk.
    pub fn capture(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Self {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
}

/// External disk change conflict recorded on a dirty or deleted file-backed tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskConflictKind {
    /// The file changed on disk while the user holds unsaved local edits.
    ModifiedOnDisk,
    /// The file was deleted or moved on disk while open in Tacet.
    DeletedOnDisk,
}

/// Flattened visible node rendered inside the collapsible Sidebar workspace folder tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceTreeNode {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub is_expanded: bool,
}

/// Open score project directory with deterministic file index (for `⌘P`) and collapsible tree.
#[derive(Debug, Clone)]
pub struct WorkspaceFolderState {
    pub root: PathBuf,
    pub root_name: String,
    pub collapsed_dirs: HashSet<PathBuf>,
    pub all_score_files: Vec<PathBuf>,
    pub visible_tree: Vec<WorkspaceTreeNode>,
    pub root_mtime: Option<SystemTime>,
}

fn should_skip_dir_name(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "target" | "node_modules" | "__pycache__" | "dist")
}

impl WorkspaceFolderState {
    /// Scans `root` recursively (bounded to depth 6 / 2000 files), pruning empty folders.
    pub fn open(root: PathBuf) -> Option<Self> {
        let canonical = fs::canonicalize(&root).unwrap_or(root);
        if !canonical.is_dir() {
            return None;
        }
        let root_name = canonical
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Workspace")
            .to_owned();
        let mut state = Self {
            root: canonical,
            root_name,
            collapsed_dirs: HashSet::new(),
            all_score_files: Vec::new(),
            visible_tree: Vec::new(),
            root_mtime: None,
        };
        state.refresh();
        Some(state)
    }

    /// Re-scans `self.root` from disk and rebuilds `all_score_files` and `visible_tree`.
    pub fn refresh(&mut self) {
        self.all_score_files.clear();
        self.visible_tree.clear();
        self.root_mtime = fs::metadata(&self.root)
            .ok()
            .and_then(|m| m.modified().ok());
        let mut file_budget = MAX_INDEXED_FILES;
        let _ = self.scan_dir(&self.root.clone(), 0, true, &mut file_budget);
    }

    /// Toggles expand/collapse state for directory `dir_path` and rebuilds `visible_tree`.
    pub fn toggle_dir(&mut self, dir_path: &Path) {
        if !self.collapsed_dirs.remove(dir_path) {
            self.collapsed_dirs.insert(dir_path.to_path_buf());
        }
        self.refresh();
    }

    /// Returns `true` if the root directory modification timestamp changed since last scan.
    pub fn root_mtime_changed(&self) -> bool {
        let cur = fs::metadata(&self.root)
            .ok()
            .and_then(|m| m.modified().ok());
        cur != self.root_mtime
    }

    /// Recursively scans `dir`, returning `true` when at least one supported score file exists
    /// inside `dir` (used to prune empty directories cleanly from `visible_tree`).
    fn scan_dir(
        &mut self,
        dir: &Path,
        depth: usize,
        parent_visible: bool,
        file_budget: &mut usize,
    ) -> bool {
        if depth > MAX_SCAN_DEPTH || *file_budget == 0 {
            return false;
        }
        let Ok(read_dir) = fs::read_dir(dir) else {
            return false;
        };
        let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        for entry in read_dir.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if let Ok(ft) = entry.file_type() {
                if ft.is_dir() {
                    if !should_skip_dir_name(&name) {
                        subdirs.push((name, path));
                    }
                } else if ft.is_file() && is_supported_score_file(&path) {
                    files.push((name, path));
                }
            }
        }
        subdirs.sort_by_key(|a| a.0.to_lowercase());
        files.sort_by_key(|a| a.0.to_lowercase());

        let mut any_found = false;
        for (name, subdir_path) in subdirs {
            if *file_budget == 0 {
                break;
            }
            let is_expanded = !self.collapsed_dirs.contains(&subdir_path);
            let insert_pos = self.visible_tree.len();
            if parent_visible {
                self.visible_tree.push(WorkspaceTreeNode {
                    path: subdir_path.clone(),
                    name,
                    depth,
                    is_dir: true,
                    is_expanded,
                });
            }
            let child_has_scores = self.scan_dir(
                &subdir_path,
                depth + 1,
                parent_visible && is_expanded,
                file_budget,
            );
            if child_has_scores {
                any_found = true;
            } else if parent_visible {
                // Prune directories containing zero supported score files.
                self.visible_tree.truncate(insert_pos);
            }
        }

        for (name, file_path) in files {
            if *file_budget == 0 {
                break;
            }
            *file_budget -= 1;
            any_found = true;
            self.all_score_files.push(file_path.clone());
            if parent_visible {
                self.visible_tree.push(WorkspaceTreeNode {
                    path: file_path,
                    name,
                    depth,
                    is_dir: false,
                    is_expanded: false,
                });
            }
        }
        any_found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    #[test]
    fn workspace_scanner_indexes_scores_prunes_empty_and_ignored_dirs_and_collapses() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("tacet-ws-test-{stamp}"));
        fs::create_dir_all(root.join("movements")).unwrap();
        fs::create_dir_all(root.join("empty_dir")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();

        fs::write(root.join("movements/01_allegro.tacet"), "{}").unwrap();
        fs::write(root.join("movements/02_adagio.mxl"), "zip").unwrap();
        fs::write(root.join("sketch.abc"), "X:1\nK:C\nCDEF|").unwrap();
        fs::write(root.join("README.md"), "ignore me").unwrap();
        fs::write(root.join(".git/hidden.tacet"), "{}").unwrap();
        fs::write(root.join("target/build.tacet"), "{}").unwrap();

        let mut ws = WorkspaceFolderState::open(root.clone()).expect("open workspace folder");
        assert_eq!(ws.all_score_files.len(), 3);
        assert!(ws
            .visible_tree
            .iter()
            .any(|n| n.is_dir && n.name == "movements"));
        assert!(!ws.visible_tree.iter().any(|n| n.name == "empty_dir"));
        assert!(!ws.visible_tree.iter().any(|n| n.name == ".git"));
        assert!(!ws.visible_tree.iter().any(|n| n.name == "target"));
        assert!(!ws.visible_tree.iter().any(|n| n.name == "README.md"));

        // Collapsing `movements` hides its children in `visible_tree` while keeping all 3 in `all_score_files` for `⌘P`!
        let mov_path = ws.root.join("movements");
        ws.toggle_dir(&mov_path);
        assert_eq!(ws.all_score_files.len(), 3);
        assert!(ws
            .visible_tree
            .iter()
            .any(|n| n.is_dir && n.name == "movements" && !n.is_expanded));
        assert!(!ws
            .visible_tree
            .iter()
            .any(|n| !n.is_dir && n.name == "01_allegro.tacet"));

        // DiskFileStamp captures size & mtime accurately.
        let s1 = DiskFileStamp::capture(&ws.root.join("sketch.abc")).expect("capture stamp");
        assert!(s1.len > 0);
        fs::write(ws.root.join("sketch.abc"), "X:1\nK:G\nGABc|defg|").unwrap();
        let s2 = DiskFileStamp::capture(&ws.root.join("sketch.abc")).expect("capture stamp 2");
        assert_ne!(s1, s2);

        let _ = fs::remove_dir_all(&root);
    }
}
