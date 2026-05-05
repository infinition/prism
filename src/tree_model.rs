use std::collections::{HashMap, HashSet, BTreeMap};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DirEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub children: Vec<usize>, // indices into TreeModel.entries
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Unchecked,
    Checked,
    Partial,
}

pub struct TreeModel {
    pub entries: Vec<DirEntry>,
    pub root_indices: Vec<usize>,
    pub check_states: HashMap<usize, CheckState>,
    pub expanded: HashSet<usize>,
    parent_map: HashMap<usize, usize>,
    path_to_index: HashMap<PathBuf, usize>,
    pub loaded_dirs: HashSet<PathBuf>,
}

impl TreeModel {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            root_indices: Vec::new(),
            check_states: HashMap::new(),
            expanded: HashSet::new(),
            parent_map: HashMap::new(),
            path_to_index: HashMap::new(),
            loaded_dirs: HashSet::new(),
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.root_indices.clear();
        self.check_states.clear();
        self.expanded.clear();
        self.parent_map.clear();
        self.path_to_index.clear();
        self.loaded_dirs.clear();
    }

    pub fn load_directory(&mut self, dir: &Path) {
        self.clear();
        if !dir.is_dir() {
            return;
        }
        let idx = self.add_entry(dir, true);
        self.root_indices.push(idx);
        self.expanded.insert(idx);
        self.load_children(idx);
    }

    fn add_entry(&mut self, path: &Path, is_dir: bool) -> usize {
        if let Some(&idx) = self.path_to_index.get(path) {
            return idx;
        }
        let size = if !is_dir {
            std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
        } else {
            0
        };
        let name = path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        let idx = self.entries.len();
        self.entries.push(DirEntry {
            name,
            path: path.to_path_buf(),
            is_dir,
            size,
            children: Vec::new(),
        });
        self.path_to_index.insert(path.to_path_buf(), idx);
        idx
    }

    pub fn load_children(&mut self, parent_idx: usize) {
        let path = self.entries[parent_idx].path.clone();
        if self.loaded_dirs.contains(&path) {
            return;
        }
        self.loaded_dirs.insert(path.clone());

        let mut children_data: Vec<(String, PathBuf, bool)> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&path) {
            for entry in entries.flatten() {
                let p = entry.path();
                let is_dir = p.is_dir();
                let name = p.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();

                // Skip hidden/system dirs
                if is_dir && matches!(name.as_str(), ".git" | "__pycache__" | "node_modules" | ".idea" | ".vscode" | ".DS_Store" | "target" | ".next" | "dist" | "build") {
                    continue;
                }
                if name == ".DS_Store" || name == "thumbs.db" || name == "Thumbs.db" {
                    continue;
                }

                children_data.push((name, p, is_dir));
            }
        }

        // Sort: dirs first, then alphabetically
        children_data.sort_by(|a, b| {
            b.2.cmp(&a.2).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });

        let mut child_indices = Vec::new();
        for (_name, path, is_dir) in children_data {
            let child_idx = self.add_entry(&path, is_dir);
            self.parent_map.insert(child_idx, parent_idx);
            child_indices.push(child_idx);
        }
        self.entries[parent_idx].children = child_indices;
    }

    pub fn toggle_check(&mut self, idx: usize) {
        let current = self.check_state(idx);
        let new_state = if current == CheckState::Checked {
            CheckState::Unchecked
        } else {
            CheckState::Checked
        };
        self.set_check_recursive(idx, new_state);
        self.update_parent_check_state(idx);
    }

    pub fn check_state(&self, idx: usize) -> CheckState {
        self.check_states.get(&idx).copied().unwrap_or(CheckState::Unchecked)
    }

    fn set_check_recursive(&mut self, idx: usize, state: CheckState) {
        self.check_states.insert(idx, state);

        // Ensure children are loaded if it's a dir
        if self.entries[idx].is_dir {
            self.load_children(idx);
        }

        let children: Vec<usize> = self.entries[idx].children.clone();
        for child_idx in children {
            self.set_check_recursive(child_idx, state);
        }
    }

    fn update_parent_check_state(&mut self, idx: usize) {
        let parent_idx = match self.parent_map.get(&idx) {
            Some(&p) => p,
            None => return,
        };

        let children = &self.entries[parent_idx].children;
        if children.is_empty() {
            return;
        }

        let mut any_checked = false;
        let mut all_checked = true;

        for &child in children {
            match self.check_state(child) {
                CheckState::Checked => any_checked = true,
                CheckState::Partial => {
                    any_checked = true;
                    all_checked = false;
                }
                CheckState::Unchecked => all_checked = false,
            }
        }

        let new_state = if all_checked && any_checked {
            CheckState::Checked
        } else if any_checked {
            CheckState::Partial
        } else {
            CheckState::Unchecked
        };

        self.check_states.insert(parent_idx, new_state);
        self.update_parent_check_state(parent_idx);
    }

    pub fn checked_file_paths(&self) -> Vec<PathBuf> {
        let mut result = Vec::new();
        for (idx, state) in &self.check_states {
            if *state == CheckState::Checked && !self.entries[*idx].is_dir {
                result.push(self.entries[*idx].path.clone());
            }
        }
        result.sort();
        result
    }

    pub fn checked_paths(&self) -> Vec<PathBuf> {
        let mut result = Vec::new();
        for (idx, state) in &self.check_states {
            if *state == CheckState::Checked || *state == CheckState::Partial {
                result.push(self.entries[*idx].path.clone());
            }
        }
        result
    }

    pub fn extension_counts(&self) -> BTreeMap<String, u32> {
        let mut counts = BTreeMap::new();
        for (idx, state) in &self.check_states {
            if *state == CheckState::Checked && !self.entries[*idx].is_dir {
                if let Some(ext) = self.entries[*idx].path.extension() {
                    let ext_str = format!(".{}", ext.to_string_lossy());
                    *counts.entry(ext_str).or_insert(0) += 1;
                }
            }
        }
        counts
    }

    /// Uncheck all files matching a given extension (e.g. ".pdf")
    pub fn uncheck_by_extension(&mut self, ext: &str) {
        let to_uncheck: Vec<usize> = self.check_states.iter()
            .filter(|(idx, state)| {
                **state == CheckState::Checked
                    && !self.entries[**idx].is_dir
                    && self.entries[**idx].path.extension()
                        .map(|e| format!(".{}", e.to_string_lossy()) == ext)
                        .unwrap_or(false)
            })
            .map(|(idx, _)| *idx)
            .collect();

        for idx in &to_uncheck {
            self.check_states.insert(*idx, CheckState::Unchecked);
        }
        // Update parents for each unchecked file
        for idx in &to_uncheck {
            self.update_parent_check_state(*idx);
        }
    }
}
