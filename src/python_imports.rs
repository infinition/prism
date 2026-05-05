use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const STDLIB: &[&str] = &[
    "sys", "os", "re", "json", "math", "time", "datetime", "pathlib",
    "collections", "functools", "itertools", "typing", "abc", "io",
    "threading", "subprocess", "shutil", "copy", "hashlib", "base64",
    "logging", "unittest", "argparse", "textwrap", "string", "enum",
    "dataclasses", "contextlib", "traceback", "inspect", "struct",
    "socket", "http", "urllib", "email", "html", "xml", "csv",
    "sqlite3", "zlib", "gzip", "zipfile", "tarfile", "tempfile",
    "glob", "fnmatch", "stat", "signal", "ctypes", "platform",
    "pprint", "dis", "ast", "token", "tokenize", "pickle",
    "shelve", "dbm", "queue", "heapq", "bisect", "array",
    "weakref", "types", "operator", "decimal", "fractions",
    "random", "statistics", "secrets", "uuid", "codecs",
    "configparser", "warnings", "atexit", "gc",
];

pub struct PythonImportAnalyzer {
    cache: HashMap<PathBuf, HashSet<String>>,
    selected_files: HashSet<PathBuf>,
    import_re: Regex,
    from_re: Regex,
}

impl PythonImportAnalyzer {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
            selected_files: HashSet::new(),
            import_re: Regex::new(r"^import\s+([a-zA-Z0-9_][a-zA-Z0-9_.]*)")
                .expect("import regex"),
            from_re: Regex::new(r"^from\s+([a-zA-Z0-9_][a-zA-Z0-9_.]*)\s+import")
                .expect("from regex"),
        }
    }

    pub fn update(&mut self, py_files: &[PathBuf]) {
        let now: HashSet<PathBuf> = py_files.iter().cloned().collect();
        let added: Vec<PathBuf> = now.difference(&self.selected_files).cloned().collect();
        let removed: Vec<PathBuf> = self.selected_files.difference(&now).cloned().collect();

        for fp in &added {
            let mods = self.extract_modules(fp);
            self.cache.insert(fp.clone(), mods);
        }
        for fp in &removed {
            self.cache.remove(fp);
        }
        self.selected_files = now;
    }

    pub fn clear(&mut self) {
        self.cache.clear();
        self.selected_files.clear();
    }

    pub fn all_modules(&self) -> Vec<String> {
        let mut all = HashSet::new();
        for mods in self.cache.values() {
            all.extend(mods.iter().cloned());
        }
        let mut sorted: Vec<String> = all.into_iter().collect();
        sorted.sort();
        sorted
    }

    pub fn pip_command(&self) -> String {
        let mods = self.all_modules();
        if mods.is_empty() {
            String::new()
        } else {
            format!("pip install {}", mods.join(" "))
        }
    }

    fn extract_modules(&self, file_path: &PathBuf) -> HashSet<String> {
        let mut mods = HashSet::new();
        let content = match std::fs::read_to_string(file_path) {
            Ok(c) => c,
            Err(_) => return mods,
        };

        let stdlib: HashSet<&str> = STDLIB.iter().copied().collect();

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let m = self.import_re.captures(trimmed)
                .or_else(|| self.from_re.captures(trimmed));
            if let Some(caps) = m {
                if let Some(module) = caps.get(1) {
                    let root_mod = module.as_str().split('.').next().unwrap_or("");
                    if !root_mod.is_empty() && !stdlib.contains(root_mod) {
                        mods.insert(root_mod.to_string());
                    }
                }
            }
        }
        mods
    }
}
