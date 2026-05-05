use crate::python_imports::PythonImportAnalyzer;
use crate::scanner::{self, ScanHandle, ScanResult};
use crate::spacesniffer::SpaceSnifferState;
use crate::theme;
use crate::tree_model::{CheckState, TreeModel};
use crate::utils::{self, aggregate_children, human_size, squarify_layout, truncate_str, dunce_normalize, shift_color, TREEMAP_COLORS};
use crate::watcher::LiveWatcher;
use egui::{self, Color32, CornerRadius, LayerId, Order, Pos2, Rect, RichText, Stroke, Vec2};
use egui::epaint::StrokeKind;
#[allow(unused_imports)]
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const HARD_FILE_CAP: u64 = 200_000;
const DEBOUNCE_MS: u128 = 300;

pub struct PrismApp {
    selected_path: String,
    tree_model: TreeModel,

    // Extensions
    extension_filter: HashSet<String>,
    extension_counts: Vec<(String, u32)>,

    // Analysis
    analysis_enabled: bool,
    scan_handle: Option<ScanHandle>,
    scan_result: Option<ScanResult>,
    analysis_status: String,
    want_size: bool,
    active_tab: AnalysisTab,

    // Python imports
    python_imports_enabled: bool,
    py_analyzer: PythonImportAnalyzer,

    // Live watcher
    live_enabled: bool,
    live_watcher: LiveWatcher,

    // Debounce
    last_change_time: Option<Instant>,
    pending_update: bool,
    last_scan_roots: Vec<PathBuf>,

    // Mode
    app_mode: AppMode,
    spacesniffer: SpaceSnifferState,

    // UI
    styled: bool,
}

#[derive(PartialEq, Clone, Copy)]
enum AppMode {
    FileSelector,
    SpaceSniffer,
}

#[derive(PartialEq, Clone, Copy)]
enum AnalysisTab {
    Structure,
    Graph,
    Treemap,
}

impl PrismApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            selected_path: String::new(),
            tree_model: TreeModel::new(),
            extension_filter: HashSet::new(),
            extension_counts: Vec::new(),
            analysis_enabled: false,
            scan_handle: None,
            scan_result: None,
            analysis_status: "Analysis disabled.".to_string(),
            want_size: true,
            active_tab: AnalysisTab::Treemap,
            python_imports_enabled: false,
            py_analyzer: PythonImportAnalyzer::new(),
            live_enabled: false,
            live_watcher: LiveWatcher::new(500),
            last_change_time: None,
            pending_update: false,
            last_scan_roots: Vec::new(),
            app_mode: AppMode::FileSelector,
            spacesniffer: SpaceSnifferState::new(),
            styled: false,
        }
    }

    fn select_path(&mut self) {
        if let Some(path) = rfd::FileDialog::new().pick_folder() {
            self.apply_path(path.to_string_lossy().to_string());
        }
    }

    fn apply_path(&mut self, path: String) {
        let p = PathBuf::from(&path);
        if !p.is_dir() {
            return;
        }
        self.selected_path = path;
        self.tree_model.load_directory(&p);
        self.extension_filter.clear();
        self.extension_counts.clear();
        self.scan_handle = None;
        self.scan_result = None;
        self.last_scan_roots.clear();
        self.py_analyzer.clear();
        self.pending_update = false;
        if self.analysis_enabled {
            self.analysis_status = "Select some items to analyze.".to_string();
        } else {
            self.analysis_status = "Analysis disabled.".to_string();
        }

        if self.live_enabled {
            self.live_watcher.start(&[p]);
        }
    }

    fn on_check_changed(&mut self) {
        self.update_extensions();
        if self.python_imports_enabled {
            self.update_python_imports();
        }
        if self.analysis_enabled {
            self.last_change_time = Some(Instant::now());
            self.pending_update = true;
        }
    }

    fn check_debounce(&mut self) {
        if !self.pending_update {
            return;
        }
        if let Some(t) = self.last_change_time {
            if t.elapsed().as_millis() >= DEBOUNCE_MS {
                self.pending_update = false;
                self.last_change_time = None;
                self.smart_analysis_update();
            }
        }
    }

    /// Smart update: only re-scan if roots changed. Otherwise just re-render from cache.
    fn smart_analysis_update(&mut self) {
        let checked = self.tree_model.checked_paths();
        if checked.is_empty() {
            self.analysis_status = "Select some items to analyze.".to_string();
            return;
        }

        let new_roots = collapse_roots(&checked);

        // If roots haven't changed, we already have the data - just update status
        if new_roots == self.last_scan_roots && self.scan_result.is_some() {
            self.analysis_status = "Analysis updated (cached).".to_string();
            // No re-scan needed - the render functions filter by checked paths
            return;
        }

        // Roots changed - need a new scan
        if let Some(handle) = &self.scan_handle {
            handle.stop();
        }
        self.last_scan_roots = new_roots.clone();
        self.analysis_status = "Analyzing...".to_string();
        self.scan_handle = Some(scanner::start_scan(new_roots, HARD_FILE_CAP));
    }

    fn update_extensions(&mut self) {
        let counts = self.tree_model.extension_counts();
        let mut sorted: Vec<(String, u32)> = counts.into_iter().collect();
        sorted.sort_by(|a, b| b.1.cmp(&a.1));

        let new_exts: HashSet<String> = sorted.iter().map(|(e, _)| e.clone()).collect();
        self.extension_filter.retain(|e| new_exts.contains(e));
        for ext in &new_exts {
            if !self.extension_filter.contains(ext) {
                self.extension_filter.insert(ext.clone());
            }
        }
        self.extension_counts = sorted;
    }

    fn update_python_imports(&mut self) {
        let py_files: Vec<PathBuf> = self.tree_model.checked_file_paths()
            .into_iter()
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("py"))
            .collect();
        self.py_analyzer.update(&py_files);
    }

    fn toggle_extension_exclusion(&mut self, ext: &str) {
        if self.extension_filter.contains(ext) {
            self.extension_filter.remove(ext);
            self.tree_model.uncheck_by_extension(ext);
        } else {
            self.extension_filter.insert(ext.to_string());
        }
        self.update_extensions();
        if self.python_imports_enabled {
            self.update_python_imports();
        }
        if self.analysis_enabled {
            self.last_change_time = Some(Instant::now());
            self.pending_update = true;
        }
    }

    fn poll_scan(&mut self) {
        if let Some(handle) = &self.scan_handle {
            let progress = handle.progress();

            // Stream partial results while scanning
            if progress > 0 {
                if let Some(partial) = handle.snapshot() {
                    self.scan_result = Some(partial);
                }
                if !handle.is_finished() {
                    let pct = ((progress as f64 / HARD_FILE_CAP as f64) * 100.0).min(100.0) as u32;
                    self.analysis_status = format!("Scanning... {} files ({}%)", progress, pct);
                }
            }

            if handle.is_finished() {
                // Get final snapshot
                if let Some(final_result) = handle.snapshot() {
                    let truncated = final_result.truncated;
                    self.scan_result = Some(final_result);
                    self.analysis_status = if truncated {
                        "Analysis finished (truncated).".to_string()
                    } else {
                        "Analysis finished.".to_string()
                    };
                } else if let Some(err) = handle.take_error() {
                    self.analysis_status = format!("Error: {}", err);
                }
                self.scan_handle = None;
            }
        }
    }

    fn execute_export(&self) {
        let files = self.filtered_checked_files();
        if files.is_empty() {
            return;
        }

        let common_root = common_path(&files);
        let root_name = common_root.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| common_root.to_string_lossy().to_string());

        let tree_str = build_ascii_tree(&files, &common_root, &root_name);
        let mut content = String::new();
        for file_path in &files {
            let fname = file_path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            match std::fs::read_to_string(file_path) {
                Ok(text) => {
                    content.push_str(&format!("\n=== Content of {} ===\n", fname));
                    content.push_str(&text);
                    content.push('\n');
                }
                Err(e) => {
                    content.push_str(&format!("\n=== Unable to read {}: {} ===\n", fname, e));
                }
            }
        }

        let full_content = format!("=== Tree Structure ===\n\n{}\n=== File Contents ===\n{}", tree_str, content);

        if let Some(save_path) = rfd::FileDialog::new().add_filter("Text", &["txt"]).save_file() {
            if let Ok(()) = std::fs::write(&save_path, &full_content) {
                if let Ok(mut clipboard) = arboard::Clipboard::new() {
                    let _ = clipboard.set_text(&full_content);
                }
                let _ = open::that(&save_path);
            }
        }
    }

    fn filtered_checked_files(&self) -> Vec<PathBuf> {
        let files = self.tree_model.checked_file_paths();
        if self.extension_filter.is_empty() {
            return files;
        }
        files.into_iter()
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| self.extension_filter.contains(&format!(".{}", e)))
                    .unwrap_or(true)
            })
            .collect()
    }

}

impl eframe::App for PrismApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.styled {
            theme::setup_style(ctx);
            self.styled = true;
        }

        self.poll_scan();
        self.check_debounce();

        if self.pending_update || self.live_enabled || self.scan_handle.is_some() {
            ctx.request_repaint();
        }

        // --- TOP ---
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                // Mode switcher
                let fs_text = if self.app_mode == AppMode::FileSelector {
                    RichText::new("File Selector").color(Color32::WHITE).strong().size(13.0)
                } else {
                    RichText::new("File Selector").color(theme::TEXT_SECONDARY).size(13.0)
                };
                let ss_text = if self.app_mode == AppMode::SpaceSniffer {
                    RichText::new("SpaceSniffer").color(Color32::WHITE).strong().size(13.0)
                } else {
                    RichText::new("SpaceSniffer").color(theme::TEXT_SECONDARY).size(13.0)
                };
                let fs_fill = if self.app_mode == AppMode::FileSelector { theme::ACCENT } else { theme::BG_WIDGET };
                let ss_fill = if self.app_mode == AppMode::SpaceSniffer { theme::ACCENT } else { theme::BG_WIDGET };

                if ui.add(egui::Button::new(fs_text).fill(fs_fill).corner_radius(CornerRadius::same(6)).min_size(Vec2::new(110.0, 30.0))).clicked() {
                    self.app_mode = AppMode::FileSelector;
                }
                if ui.add(egui::Button::new(ss_text).fill(ss_fill).corner_radius(CornerRadius::same(6)).min_size(Vec2::new(110.0, 30.0))).clicked() {
                    self.app_mode = AppMode::SpaceSniffer;
                    if self.spacesniffer.scan_path.is_empty() {
                        self.spacesniffer.scan_path = self.selected_path.clone();
                    }
                }

                ui.separator();

                if self.app_mode == AppMode::FileSelector {
                    if ui.add(egui::Button::new(
                        RichText::new("Select Path").color(Color32::WHITE).strong().size(13.0)
                    ).fill(theme::ACCENT).corner_radius(CornerRadius::same(6)).min_size(Vec2::new(110.0, 30.0))).clicked() {
                        self.select_path();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(
                            RichText::new("Execute").color(Color32::WHITE).strong().size(13.0)
                        ).fill(theme::ACCENT).corner_radius(CornerRadius::same(6)).min_size(Vec2::new(100.0, 30.0))).clicked() {
                            self.execute_export();
                        }
                    });
                }
            });

            if self.app_mode == AppMode::FileSelector {
                ui.add_space(4.0);
                let mut path = self.selected_path.clone();
                let resp = ui.add_sized(
                    [ui.available_width(), 28.0],
                    egui::TextEdit::singleline(&mut path)
                        .hint_text("No path selected.")
                        .text_color(theme::TEXT_PRIMARY)
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && path != self.selected_path {
                    self.apply_path(path);
                } else {
                    self.selected_path = path;
                }
            }
            ui.add_space(4.0);
        });

        // --- BOTTOM: extensions ---
        egui::TopBottomPanel::bottom("extensions").show(ctx, |ui| {
            if !self.extension_counts.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new("Extensions (click to exclude):").color(theme::TEXT_PRIMARY).strong().size(14.0));
                ui.add_space(4.0);
                let max_count = self.extension_counts.first().map(|(_, c)| *c).unwrap_or(1);
                let ext_snapshot: Vec<(String, u32)> = self.extension_counts.clone();
                let mut toggled_ext: Option<String> = None;

                ui.horizontal_wrapped(|ui| {
                    for (ext, count) in &ext_snapshot {
                        let ratio = *count as f32 / max_count as f32;
                        let color = theme::color_for_ratio(ratio);
                        let enabled = self.extension_filter.contains(ext);

                        let label = format!("{} ({})", ext, count);
                        let (text_color, bg, stroke) = if enabled {
                            (theme::TEXT_PRIMARY, color.linear_multiply(0.3), Stroke::new(1.5, color))
                        } else {
                            (Color32::from_rgb(0x55, 0x55, 0x55), Color32::from_rgb(0x1a, 0x1a, 0x1a), Stroke::new(1.0, Color32::from_rgb(0x33, 0x33, 0x33)))
                        };

                        let text = if enabled {
                            RichText::new(&label).color(text_color).size(12.0)
                        } else {
                            RichText::new(&label).color(text_color).size(12.0).strikethrough()
                        };

                        if ui.add(egui::Button::new(text).fill(bg).stroke(stroke).corner_radius(CornerRadius::same(14))).clicked() {
                            toggled_ext = Some(ext.clone());
                        }
                    }
                });

                if let Some(ext) = toggled_ext {
                    self.toggle_extension_exclusion(&ext);
                }
                ui.add_space(4.0);
            }
        });

        // --- CENTRAL ---
        egui::CentralPanel::default().show(ctx, |ui| {
            // SpaceSniffer mode: full panel
            if self.app_mode == AppMode::SpaceSniffer {
                self.spacesniffer.show(ui, ctx, &self.live_watcher);
                return;
            }

            // FileSelector mode: left tree + right analysis
            let available = ui.available_size();
            let left_width = (available.x * 0.42).max(350.0);

            ui.horizontal(|ui| {
                // LEFT: tree
                ui.vertical(|ui| {
                    ui.set_width(left_width);
                    ui.set_min_height(available.y);
                    egui::ScrollArea::both().id_salt("file_tree").show(ui, |ui| {
                        let roots = self.tree_model.root_indices.clone();
                        let mut actions: Vec<TreeAction> = Vec::new();
                        for &root_idx in &roots {
                            render_tree_node(ui, &self.tree_model, root_idx, 0, &mut actions);
                        }
                        for action in actions {
                            match action {
                                TreeAction::ToggleCheck(idx) => {
                                    self.tree_model.toggle_check(idx);
                                    self.on_check_changed();
                                }
                                TreeAction::ToggleExpand(idx) => {
                                    if self.tree_model.expanded.contains(&idx) {
                                        self.tree_model.expanded.remove(&idx);
                                    } else {
                                        self.tree_model.load_children(idx);
                                        self.tree_model.expanded.insert(idx);
                                    }
                                }
                            }
                        }
                    });
                });

                ui.separator();

                // RIGHT: analysis
                ui.vertical(|ui| {
                    ui.set_min_width(350.0);

                    let mut analysis = self.analysis_enabled;
                    if ui.checkbox(&mut analysis, RichText::new("Enable data analysis").color(theme::TEXT_PRIMARY).strong()).changed() {
                        self.analysis_enabled = analysis;
                        if analysis { self.smart_analysis_update(); }
                        else {
                            self.scan_handle = None;
                            self.scan_result = None;
                            self.last_scan_roots.clear();
                            self.analysis_status = "Analysis disabled.".to_string();
                        }
                    }

                    if self.analysis_enabled {
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.active_tab, AnalysisTab::Structure, "Structure");
                            ui.selectable_value(&mut self.active_tab, AnalysisTab::Graph, "Graph");
                            ui.selectable_value(&mut self.active_tab, AnalysisTab::Treemap, "Treemap");
                            ui.add_space(16.0);
                            ui.radio_value(&mut self.want_size, true, "By size");
                            ui.radio_value(&mut self.want_size, false, "By count");
                        });
                        ui.add_space(4.0);

                        if self.scan_handle.is_some() {
                            let progress = self.scan_handle.as_ref()
                                .map(|h| (h.progress() as f32 / HARD_FILE_CAP as f32).min(1.0))
                                .unwrap_or(0.0);
                            ui.add(egui::ProgressBar::new(progress).text(&self.analysis_status).fill(theme::ACCENT));
                        } else {
                            ui.label(RichText::new(&self.analysis_status).color(theme::TEXT_SECONDARY));
                        }
                        ui.add_space(4.0);

                        if let Some(result) = &self.scan_result.clone() {
                            let selected_root = PathBuf::from(&self.selected_path);

                            match self.active_tab {
                                AnalysisTab::Structure => {
                                    render_structure(ui, result, &selected_root, self.want_size);
                                }
                                AnalysisTab::Graph => {
                                    render_bar_chart(ui, result, &selected_root, self.want_size);
                                }
                                AnalysisTab::Treemap => {
                                    render_treemap_nested(ui, result, &selected_root, self.want_size);
                                }
                            }
                        }
                    }

                    ui.add_space(8.0);

                    // Python imports (scrollable)
                    let mut py_enabled = self.python_imports_enabled;
                    if ui.checkbox(&mut py_enabled, "Analyze Python imports (.py)").changed() {
                        self.python_imports_enabled = py_enabled;
                        if py_enabled { self.update_python_imports(); }
                    }
                    if self.python_imports_enabled {
                        let modules = self.py_analyzer.all_modules();
                        if !modules.is_empty() {
                            egui::Frame::new()
                                .fill(theme::MODULE_BG)
                                .stroke(Stroke::new(1.0, theme::MODULE_BORDER))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(10.0)
                                .show(ui, |ui| {
                                    ui.label(RichText::new(format!("Detected modules ({}):", modules.len()))
                                        .color(theme::MODULE_TEXT).size(12.0).family(egui::FontFamily::Monospace));
                                    egui::ScrollArea::vertical().max_height(150.0).id_salt("py_scroll").show(ui, |ui| {
                                        for m in &modules {
                                            ui.label(RichText::new(format!("  \u{2022} {}", m))
                                                .color(theme::MODULE_TEXT).size(12.0).family(egui::FontFamily::Monospace));
                                        }
                                    });
                                });
                            if ui.add(egui::Button::new(
                                RichText::new("Copy pip install command").color(Color32::WHITE).strong()
                            ).fill(theme::GREEN).corner_radius(CornerRadius::same(6))).clicked() {
                                let cmd = self.py_analyzer.pip_command();
                                if let Ok(mut clipboard) = arboard::Clipboard::new() {
                                    let _ = clipboard.set_text(&cmd);
                                }
                            }
                        } else {
                            ui.label(RichText::new("No external Python modules detected.").color(theme::TEXT_SECONDARY));
                        }
                    }

                    ui.add_space(8.0);

                    // Live watcher
                    let mut live = self.live_enabled;
                    if ui.checkbox(&mut live, RichText::new("Realtime file activity (OSINT)").color(theme::TEXT_PRIMARY).strong()).changed() {
                        self.live_enabled = live;
                        if live {
                            let root = PathBuf::from(&self.selected_path);
                            if root.is_dir() { self.live_watcher.start(&[root]); }
                        } else { self.live_watcher.stop(); }
                    }
                    if self.live_enabled {
                        if ui.button("Clear activity").clicked() { self.live_watcher.clear(); }
                        let events = self.live_watcher.events();
                        if !events.is_empty() {
                            egui::Frame::new()
                                .fill(theme::LIVE_BG)
                                .stroke(Stroke::new(1.0, Color32::from_rgb(0x2a, 0x2f, 0x33)))
                                .corner_radius(CornerRadius::same(6))
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                                        egui::Grid::new("live_events").striped(true).min_col_width(60.0).show(ui, |ui| {
                                            ui.label(RichText::new("Age").strong().color(theme::CHART_TEXT));
                                            ui.label(RichText::new("Change").strong().color(theme::CHART_TEXT));
                                            ui.label(RichText::new("Name").strong().color(theme::CHART_TEXT));
                                            ui.label(RichText::new("Folder").strong().color(theme::CHART_TEXT));
                                            ui.end_row();
                                            for evt in events.iter().take(300) {
                                                let col = theme::live_color(&evt.kind);
                                                ui.label(RichText::new(evt.age_string()).color(col));
                                                ui.label(RichText::new(&evt.kind).color(col));
                                                ui.label(RichText::new(evt.file_name()).color(col));
                                                ui.label(RichText::new(truncate_str(&evt.folder(), 60)).color(theme::TEXT_SECONDARY));
                                                ui.end_row();
                                            }
                                        });
                                    });
                                });
                        } else {
                            ui.label(RichText::new("Watching for changes...").color(theme::TEXT_SECONDARY).italics());
                        }
                    }
                });
            });
        });
    }
}

// ============================================================
// Tree rendering
// ============================================================

enum TreeAction { ToggleCheck(usize), ToggleExpand(usize) }

fn render_tree_node(ui: &mut egui::Ui, model: &TreeModel, idx: usize, depth: usize, actions: &mut Vec<TreeAction>) {
    let entry = &model.entries[idx];
    let check = model.check_state(idx);
    let is_expanded = model.expanded.contains(&idx);

    ui.horizontal(|ui| {
        ui.add_space(depth as f32 * 18.0);
        if entry.is_dir {
            let arrow = if is_expanded { "\u{25BC}" } else { "\u{25B6}" };
            if ui.small_button(arrow).clicked() { actions.push(TreeAction::ToggleExpand(idx)); }
        } else { ui.add_space(20.0); }

        let (check_text, check_color) = match check {
            CheckState::Checked => ("\u{2611}", theme::ACCENT),
            CheckState::Partial => ("\u{25A3}", Color32::from_rgb(0x80, 0x90, 0xff)),
            CheckState::Unchecked => ("\u{2610}", theme::TEXT_SECONDARY),
        };
        if ui.add(egui::Label::new(RichText::new(check_text).color(check_color).size(16.0)).sense(egui::Sense::click())).clicked() {
            actions.push(TreeAction::ToggleCheck(idx));
        }

        let icon = if entry.is_dir { "\u{1F4C1}" } else { "\u{1F4C4}" };
        let name_color = if check == CheckState::Checked { Color32::WHITE } else { theme::TEXT_PRIMARY };
        ui.label(RichText::new(format!("{} {}", icon, entry.name)).color(name_color));

        if !entry.is_dir && entry.size > 0 {
            ui.label(RichText::new(human_size(entry.size)).color(theme::TEXT_SECONDARY).size(11.0));
        }
    });

    if entry.is_dir && is_expanded {
        let children = model.entries[idx].children.clone();
        for child_idx in children { render_tree_node(ui, model, child_idx, depth + 1, actions); }
    }
}

// ============================================================
// Analysis views
// ============================================================

// aggregate_children, dunce_normalize etc. are in utils.rs

fn render_structure(ui: &mut egui::Ui, result: &ScanResult, selected_root: &Path, want_size: bool) {
    let aggregated = aggregate_children(result, selected_root, want_size);
    if aggregated.is_empty() {
        ui.label(RichText::new("No data to display.").color(theme::TEXT_SECONDARY));
        return;
    }
    let total: u64 = aggregated.iter().map(|(_, v, _)| *v).sum();
    let root_name = selected_root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let total_label = if want_size { human_size(total) } else { format!("{} file(s)", total) };

    egui::ScrollArea::vertical().id_salt("structure_scroll").show(ui, |ui| {
        egui::CollapsingHeader::new(
            RichText::new(format!("{} \u{2014} {}", root_name, total_label)).color(theme::TEXT_PRIMARY).strong().size(13.0)
        ).default_open(true).show(ui, |ui| {
            for (name, value, _) in aggregated.iter().take(300) {
                let val_str = if want_size { human_size(*value) } else { format!("{} file(s)", value) };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).color(theme::TEXT_PRIMARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(val_str).color(theme::CHART_VALUE));
                    });
                });
            }
        });
    });
}

fn render_bar_chart(ui: &mut egui::Ui, result: &ScanResult, selected_root: &Path, want_size: bool) {
    let aggregated = aggregate_children(result, selected_root, want_size);
    if aggregated.is_empty() {
        ui.label(RichText::new("No data to display.").color(theme::TEXT_SECONDARY));
        return;
    }
    let max_value = aggregated.iter().map(|(_, v, _)| *v).max().unwrap_or(1) as f32;
    let title = if want_size { "Top elements by size" } else { "Top elements by file count" };

    egui::ScrollArea::vertical().id_salt("chart_scroll").show(ui, |ui| {
        ui.label(RichText::new(title).color(theme::CHART_TEXT).strong().size(13.0));
        ui.add_space(8.0);
        let available_width = ui.available_width();
        for (name, value, _) in aggregated.iter().take(200) {
            let ratio = *value as f32 / max_value;
            let bar_width = (ratio * (available_width - 160.0)).max(0.0);
            let val_str = if want_size { human_size(*value) } else { value.to_string() };
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(available_width, 22.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 4.0, theme::CHART_BAR_BG);
                ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(bar_width, rect.height())), 4.0, theme::ACCENT);
                ui.painter().text(rect.min + Vec2::new(8.0, rect.height() / 2.0), egui::Align2::LEFT_CENTER, &truncate_str(name, 45), egui::FontId::proportional(11.0), theme::CHART_TEXT);
                ui.painter().text(rect.max - Vec2::new(8.0, rect.height() / 2.0), egui::Align2::RIGHT_CENTER, &val_str, egui::FontId::proportional(10.0), theme::CHART_VALUE);
            });
        }
    });
}

// ============================================================
// TREEMAP - recursive nested SpaceSniffer style
// ============================================================

// TREEMAP_COLORS imported from utils

const HEADER_H: f32 = 18.0;
const MIN_BLOCK_PX: f32 = 8.0;
const MAX_DEPTH: usize = 4;

fn render_treemap_nested(
    ui: &mut egui::Ui,
    result: &ScanResult,
    root_dir: &Path,
    want_size: bool,
) {
    let available = ui.available_size();
    let map_h = (available.y - 10.0).max(200.0);
    let map_w = available.x.max(200.0);

    let (rect, _response) = ui.allocate_exact_size(Vec2::new(map_w, map_h), egui::Sense::hover());
    let painter = ui.painter_at(rect);

    // Dark background
    painter.rect_filled(rect, 4.0, theme::CHART_BG);

    // Get top-level children
    let children = aggregate_children(result, root_dir, want_size);
    if children.is_empty() {
        painter.text(
            rect.center(), egui::Align2::CENTER_CENTER,
            "No data to display.",
            egui::FontId::proportional(14.0), theme::TEXT_SECONDARY,
        );
        return;
    }

    let total: f64 = children.iter().map(|(_, v, _)| *v as f64).sum();
    if total <= 0.0 { return; }

    // Layout top-level
    let areas: Vec<f64> = children.iter().map(|(_, v, _)| *v as f64).collect();
    let rects = squarify_layout(&areas, rect, total);

    let mouse_pos = ui.input(|i| i.pointer.hover_pos());

    for (i, (name, value, path)) in children.iter().enumerate() {
        let r = rects[i];
        if r.width() < MIN_BLOCK_PX || r.height() < MIN_BLOCK_PX { continue; }

        let color = TREEMAP_COLORS[i % TREEMAP_COLORS.len()];
        draw_nested_block(
            &painter, result, &r, name, *value, path, color,
            want_size, total, 0, mouse_pos, ui.ctx(),
        );
    }
}

fn draw_nested_block(
    painter: &egui::Painter,
    result: &ScanResult,
    bounds: &Rect,
    name: &str,
    value: u64,
    path: &Path,
    color: Color32,
    want_size: bool,
    parent_total: f64,
    depth: usize,
    mouse_pos: Option<Pos2>,
    ctx: &egui::Context,
) {
    let is_hovered_exact = mouse_pos.map(|p| bounds.contains(p)).unwrap_or(false);

    // Border + fill
    let darken = 1.0 - (depth as f32 * 0.12).min(0.5);
    let fill = color.linear_multiply(darken * if is_hovered_exact { 1.15 } else { 1.0 });
    let border_color = Color32::from_rgb(
        (color.r() as f32 * 0.4) as u8,
        (color.g() as f32 * 0.4) as u8,
        (color.b() as f32 * 0.4) as u8,
    );

    painter.rect_filled(*bounds, 1.0, fill);
    painter.rect_stroke(*bounds, 1.0, Stroke::new(1.0 + (depth == 0) as u8 as f32, border_color), StrokeKind::Inside);

    // Header bar at top
    let header_h = if bounds.height() > HEADER_H + 10.0 { HEADER_H } else { bounds.height().min(14.0) };
    let header_rect = Rect::from_min_size(bounds.min, Vec2::new(bounds.width(), header_h));

    // Darker header background
    let header_bg = Color32::from_rgb(
        (color.r() as f32 * 0.55 * darken) as u8,
        (color.g() as f32 * 0.55 * darken) as u8,
        (color.b() as f32 * 0.55 * darken) as u8,
    );
    painter.rect_filled(header_rect, 0.0, header_bg);

    // Header text: "name - size"
    if header_rect.width() > 20.0 {
        let val_str = if want_size { human_size(value) } else { format!("{}", value) };
        let max_chars = (header_rect.width() / 7.0) as usize;

        let label = if max_chars > name.len() + 8 {
            format!("{} - {}", name, val_str)
        } else {
            truncate_str(name, max_chars.max(2))
        };

        painter.text(
            header_rect.min + Vec2::new(3.0, 1.0),
            egui::Align2::LEFT_TOP,
            &label,
            egui::FontId::proportional((10.0 + (depth == 0) as u8 as f32).min(12.0)),
            Color32::WHITE,
        );
    }

    // Tooltip on deepest hovered block
    if is_hovered_exact {
        let val_str = if want_size { human_size(value) } else { format!("{} files", value) };
        let pct = if parent_total > 0.0 { format!("{}%", (value as f64 / parent_total * 100.0) as u32) } else { String::new() };
        let full_path = path.to_string_lossy();
        let tip = format!("{}\n{} ({})\n{}", name, val_str, pct, full_path);

        egui::show_tooltip_at_pointer(
            ctx,
            LayerId::new(Order::Tooltip, egui::Id::new("treemap_layer")),
            egui::Id::new("treemap_tip"),
            |ui: &mut egui::Ui| {
                ui.label(RichText::new(tip).color(theme::TEXT_PRIMARY).size(11.0).family(egui::FontFamily::Monospace));
            },
        );
    }

    // Content area below header: recursively subdivide if dir
    let content_rect = Rect::from_min_max(
        Pos2::new(bounds.min.x + 1.0, bounds.min.y + header_h),
        Pos2::new(bounds.max.x - 1.0, bounds.max.y - 1.0),
    );

    if content_rect.width() < MIN_BLOCK_PX * 2.0 || content_rect.height() < MIN_BLOCK_PX || depth >= MAX_DEPTH {
        return;
    }

    if !path.is_dir() {
        return;
    }

    // Get sub-children
    let sub_children = aggregate_children(result, path, want_size);
    if sub_children.is_empty() {
        return;
    }

    let sub_total: f64 = sub_children.iter().map(|(_, v, _)| *v as f64).sum();
    if sub_total <= 0.0 { return; }

    let sub_areas: Vec<f64> = sub_children.iter().map(|(_, v, _)| *v as f64).collect();
    let sub_rects = squarify_layout(&sub_areas, content_rect, sub_total);

    // Vary color for children
    for (j, (sub_name, sub_value, sub_path)) in sub_children.iter().enumerate() {
        let sub_rect = sub_rects[j];
        if sub_rect.width() < MIN_BLOCK_PX || sub_rect.height() < MIN_BLOCK_PX { continue; }

        // Shift hue for children
        let child_color = shift_color(color, j);

        draw_nested_block(
            painter, result, &sub_rect, sub_name, *sub_value, sub_path, child_color,
            want_size, sub_total, depth + 1, mouse_pos, ctx,
        );
    }
}

// shift_color, squarify_layout, worst_aspect, human_size imported from utils

fn collapse_roots(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut sorted: Vec<PathBuf> = paths.to_vec();
    sorted.sort_by_key(|p| p.to_string_lossy().len());
    let mut roots = Vec::new();
    for p in sorted {
        if !roots.iter().any(|r: &PathBuf| p.starts_with(r) && p != *r) { roots.push(p); }
    }
    roots
}

fn common_path(paths: &[PathBuf]) -> PathBuf {
    if paths.is_empty() { return PathBuf::new(); }
    let mut common = paths[0].clone();
    for p in &paths[1..] {
        let mut nc = PathBuf::new();
        for (a, b) in common.components().zip(p.components()) {
            if a == b { nc.push(a); } else { break; }
        }
        common = nc;
    }
    common
}

fn build_ascii_tree(files: &[PathBuf], common_root: &Path, root_name: &str) -> String {
    let mut tree: BTreeMap<String, BTreeMap<String, ()>> = BTreeMap::new();
    for file in files {
        if let Ok(rel) = file.strip_prefix(common_root) {
            let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
            if !parts.is_empty() { tree.entry(parts.join("/")).or_default(); }
        }
    }
    let mut output = format!("{}/\n", root_name);
    let items: Vec<String> = tree.keys().cloned().collect();
    for (i, name) in items.iter().enumerate() {
        let prefix = if i == items.len() - 1 { "\u{2514}\u{2500}\u{2500} " } else { "\u{251C}\u{2500}\u{2500} " };
        output.push_str(&format!("{}{}\n", prefix, name));
    }
    output
}

// truncate_str imported from utils
