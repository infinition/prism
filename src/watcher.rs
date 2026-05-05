use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct LiveEvent {
    pub path: PathBuf,
    pub kind: String,
    pub timestamp: Instant,
    pub is_dir: bool,
}

impl LiveEvent {
    pub fn age_string(&self) -> String {
        let secs = self.timestamp.elapsed().as_secs();
        if secs < 60 {
            format!("{}s", secs)
        } else if secs < 3600 {
            let m = secs / 60;
            let s = secs % 60;
            format!("{}m {:02}s", m, s)
        } else {
            let h = secs / 3600;
            let m = (secs % 3600) / 60;
            format!("{}h {:02}m", h, m)
        }
    }

    pub fn file_name(&self) -> String {
        self.path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.path.to_string_lossy().to_string())
    }

    pub fn folder(&self) -> String {
        self.path.parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    }
}

#[allow(dead_code)]
pub struct LiveWatcher {
    events: Arc<Mutex<VecDeque<LiveEvent>>>,
    _watcher: Option<RecommendedWatcher>,
    max_events: usize,
}

impl LiveWatcher {
    pub fn new(max_events: usize) -> Self {
        Self {
            events: Arc::new(Mutex::new(VecDeque::with_capacity(max_events))),
            _watcher: None,
            max_events,
        }
    }

    pub fn start(&mut self, roots: &[PathBuf]) {
        self.stop();
        let events = self.events.clone();
        let max = self.max_events;

        let mut watcher = match notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            if let Ok(event) = res {
                let kind_str = match event.kind {
                    EventKind::Create(_) => "created",
                    EventKind::Modify(_) => "modified",
                    EventKind::Remove(_) => "deleted",
                    _ => return,
                };
                for path in &event.paths {
                    let is_dir = path.is_dir();
                    let evt = LiveEvent {
                        path: path.clone(),
                        kind: kind_str.to_string(),
                        timestamp: Instant::now(),
                        is_dir,
                    };
                    if let Ok(mut events) = events.lock() {
                        events.push_front(evt);
                        while events.len() > max {
                            events.pop_back();
                        }
                    }
                }
            }
        }) {
            Ok(w) => w,
            Err(_) => return,
        };

        for root in roots {
            if root.is_dir() {
                let _ = watcher.watch(root, RecursiveMode::Recursive);
            }
        }
        self._watcher = Some(watcher);
    }

    pub fn stop(&mut self) {
        self._watcher = None;
    }

    pub fn clear(&self) {
        if let Ok(mut events) = self.events.lock() {
            events.clear();
        }
    }

    pub fn events(&self) -> Vec<LiveEvent> {
        self.events.lock()
            .map(|e| e.iter().cloned().collect())
            .unwrap_or_default()
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self._watcher.is_some()
    }
}
