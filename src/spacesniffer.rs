use crate::scanner::{self, ScanHandle, ScanResult};
use crate::theme;
use crate::utils::{self, aggregate_children, human_size, squarify_layout, truncate_str, TREEMAP_COLORS};
use crate::watcher::LiveWatcher;
use egui::{self, Color32, CornerRadius, LayerId, Order, Pos2, Rect, RichText, Stroke, Vec2};
use egui::epaint::StrokeKind;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const HARD_FILE_CAP: u64 = 500_000;
const BLINK_DURATION_MS: u128 = 800;
const CHANGE_BLINK_MS: u128 = 2000;
const MAX_CHILDREN_DISPLAY: usize = 500;

pub const TAG_COLORS: [Color32; 4] = [
    Color32::from_rgb(0xFF, 0x47, 0x57), // Red
    Color32::from_rgb(0x36, 0xC2, 0x75), // Green
    Color32::from_rgb(0x42, 0xA5, 0xF5), // Blue
    Color32::from_rgb(0xFF, 0xCC, 0x02), // Yellow
];

// -- Filter --

#[derive(Clone, Debug)]
enum FilterExpr {
    Glob(String),
    SizeGt(u64),
    SizeLt(u64),
    Tag(u8),
    Not(Box<FilterExpr>),
}

impl FilterExpr {
    fn matches(&self, name: &str, size: u64, tag: Option<u8>) -> bool {
        match self {
            FilterExpr::Glob(pattern) => glob_match(pattern, name),
            FilterExpr::SizeGt(min) => size > *min,
            FilterExpr::SizeLt(max) => size < *max,
            FilterExpr::Tag(t) => tag == Some(*t),
            FilterExpr::Not(inner) => !inner.matches(name, size, tag),
        }
    }
}

fn glob_match(pattern: &str, name: &str) -> bool {
    let p = pattern.to_lowercase();
    let n = name.to_lowercase();
    if p.starts_with('*') && !p[1..].contains('*') {
        n.ends_with(&p[1..])
    } else if p.ends_with('*') && !p[..p.len()-1].contains('*') {
        n.starts_with(&p[..p.len()-1])
    } else if p.contains('*') {
        let parts: Vec<&str> = p.split('*').collect();
        if parts.len() == 2 {
            n.starts_with(parts[0]) && n.ends_with(parts[1])
        } else {
            n.contains(&p.replace('*', ""))
        }
    } else {
        n.contains(&p)
    }
}

fn parse_filter(text: &str) -> Vec<FilterExpr> {
    let mut exprs = Vec::new();
    for token in text.split_whitespace() {
        if let Some(rest) = token.strip_prefix('!') {
            let inner = parse_single_token(rest);
            if let Some(e) = inner { exprs.push(FilterExpr::Not(Box::new(e))); }
        } else if let Some(e) = parse_single_token(token) {
            exprs.push(e);
        }
    }
    exprs
}

fn parse_single_token(token: &str) -> Option<FilterExpr> {
    if let Some(rest) = token.strip_prefix('>') {
        utils::parse_size(rest).map(FilterExpr::SizeGt)
    } else if let Some(rest) = token.strip_prefix('<') {
        utils::parse_size(rest).map(FilterExpr::SizeLt)
    } else if token.eq_ignore_ascii_case(":red") { Some(FilterExpr::Tag(0)) }
    else if token.eq_ignore_ascii_case(":green") { Some(FilterExpr::Tag(1)) }
    else if token.eq_ignore_ascii_case(":blue") { Some(FilterExpr::Tag(2)) }
    else if token.eq_ignore_ascii_case(":yellow") { Some(FilterExpr::Tag(3)) }
    else if token.contains('*') || token.contains('.') { Some(FilterExpr::Glob(token.to_string())) }
    else if !token.is_empty() { Some(FilterExpr::Glob(format!("*{}*", token))) }
    else { None }
}

// -- Main State --

pub struct SpaceSnifferState {
    pub scan_path: String,
    scan_handle: Option<ScanHandle>,
    scan_result: Option<ScanResult>,

    current_view: PathBuf,
    view_stack: Vec<PathBuf>,
    forward_stack: Vec<PathBuf>,

    block_first_seen: HashMap<PathBuf, Instant>,
    changed_paths: HashMap<PathBuf, Instant>,

    filter_text: String,
    filter_exprs: Vec<FilterExpr>,

    color_tags: HashMap<PathBuf, u8>,

    want_size: bool,
    context_menu_target: Option<PathBuf>,
    context_menu_pos: Pos2,  // fixed position where right-click happened
    selected_path: Option<PathBuf>,
}

impl SpaceSnifferState {
    pub fn new() -> Self {
        Self {
            scan_path: String::new(),
            scan_handle: None,
            scan_result: None,
            current_view: PathBuf::new(),
            view_stack: Vec::new(),
            forward_stack: Vec::new(),
            block_first_seen: HashMap::new(),
            changed_paths: HashMap::new(),
            filter_text: String::new(),
            filter_exprs: Vec::new(),
            color_tags: HashMap::new(),
            want_size: true,
            context_menu_target: None,
            context_menu_pos: Pos2::ZERO,
            selected_path: None,
        }
    }

    pub fn start_scan(&mut self) {
        let path = PathBuf::from(&self.scan_path);
        if !path.exists() { return; }
        if let Some(h) = &self.scan_handle { h.stop(); }
        self.scan_result = None;
        self.block_first_seen.clear();
        self.view_stack.clear();
        self.forward_stack.clear();
        self.current_view = path.clone();
        self.scan_handle = Some(scanner::start_scan(vec![path], HARD_FILE_CAP));
    }

    fn poll_scan(&mut self) {
        let (finished, progress) = if let Some(h) = &self.scan_handle {
            let p = h.progress();
            if p > 0 {
                if let Some(snap) = h.snapshot() {
                    self.scan_result = Some(snap);
                }
            }
            (h.is_finished(), p)
        } else { return; };

        if finished {
            if let Some(h) = &self.scan_handle {
                if let Some(snap) = h.snapshot() {
                    self.scan_result = Some(snap);
                }
            }
            self.scan_handle = None;
        }
    }

    fn navigate_into(&mut self, path: PathBuf) {
        self.view_stack.push(self.current_view.clone());
        self.forward_stack.clear();
        self.current_view = path;
    }

    fn navigate_back(&mut self) {
        if let Some(prev) = self.view_stack.pop() {
            self.forward_stack.push(self.current_view.clone());
            self.current_view = prev;
        }
    }

    fn navigate_forward(&mut self) {
        if let Some(next) = self.forward_stack.pop() {
            self.view_stack.push(self.current_view.clone());
            self.current_view = next;
        }
    }

    fn is_scanning(&self) -> bool { self.scan_handle.is_some() }

    pub fn show(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, watcher: &LiveWatcher) {
        self.poll_scan();

        // Integrate watcher events
        for evt in watcher.events().iter().take(50) {
            self.changed_paths.insert(evt.path.clone(), Instant::now());
        }
        // Cleanup old change blinks
        self.changed_paths.retain(|_, t| t.elapsed().as_millis() < CHANGE_BLINK_MS);

        if self.is_scanning() {
            ctx.request_repaint();
        }

        // === TOP BAR: path + scan + navigation ===
        ui.horizontal(|ui| {
            // Back / Forward
            let can_back = !self.view_stack.is_empty();
            let can_fwd = !self.forward_stack.is_empty();

            if ui.add_enabled(can_back, egui::Button::new("\u{2190} Back")).clicked() {
                self.navigate_back();
            }
            if ui.add_enabled(can_fwd, egui::Button::new("Forward \u{2192}")).clicked() {
                self.navigate_forward();
            }

            // Path input
            let resp = ui.add_sized(
                [ui.available_width() - 200.0, 24.0],
                egui::TextEdit::singleline(&mut self.scan_path)
                    .hint_text("Enter path (e.g. C:\\)")
                    .text_color(theme::TEXT_PRIMARY)
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.start_scan();
            }

            // Scan button
            let scan_label = if self.is_scanning() { "Stop" } else { "Scan" };
            let scan_btn = egui::Button::new(RichText::new(scan_label).color(Color32::WHITE).strong())
                .fill(if self.is_scanning() { Color32::from_rgb(0xff, 0x47, 0x57) } else { theme::ACCENT })
                .corner_radius(CornerRadius::same(6));
            if ui.add(scan_btn).clicked() {
                if self.is_scanning() {
                    if let Some(h) = &self.scan_handle { h.stop(); }
                    self.scan_handle = None;
                } else {
                    self.start_scan();
                }
            }

            // Size / Count toggle
            ui.radio_value(&mut self.want_size, true, "Size");
            ui.radio_value(&mut self.want_size, false, "Count");
        });

        // === BREADCRUMBS ===
        ui.horizontal(|ui| {
            let root = PathBuf::from(&self.scan_path);
            let crumbs = build_breadcrumbs(&root, &self.current_view);

            for (i, crumb) in crumbs.iter().enumerate() {
                if i > 0 { ui.label(RichText::new(" > ").color(theme::TEXT_SECONDARY)); }
                let name = crumb.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| crumb.to_string_lossy().to_string());
                let is_current = *crumb == self.current_view;
                let text = if is_current {
                    RichText::new(&name).color(Color32::WHITE).strong()
                } else {
                    RichText::new(&name).color(theme::ACCENT).underline()
                };
                if ui.add(egui::Label::new(text).sense(egui::Sense::click())).clicked() && !is_current {
                    let target = crumb.clone();
                    self.view_stack.push(self.current_view.clone());
                    self.forward_stack.clear();
                    self.current_view = target;
                }
            }

            // Status
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.is_scanning() {
                    let p = self.scan_handle.as_ref().map(|h| h.progress()).unwrap_or(0);
                    ui.label(RichText::new(format!("Scanning... {} files", p)).color(Color32::from_rgb(0xff, 0xcc, 0x02)));
                } else if self.scan_result.is_some() {
                    ui.label(RichText::new("Ready").color(theme::GREEN));
                }
            });
        });

        // === FILTER BAR ===
        ui.horizontal(|ui| {
            ui.label(RichText::new("Filter:").color(theme::TEXT_SECONDARY));
            let resp = ui.add_sized(
                [ui.available_width() - 30.0, 20.0],
                egui::TextEdit::singleline(&mut self.filter_text)
                    .hint_text("*.jpg  >100mb  :red  !*.tmp")
                    .text_color(theme::TEXT_PRIMARY)
            );
            if resp.changed() {
                self.filter_exprs = parse_filter(&self.filter_text);
            }
            if ui.small_button("\u{2715}").clicked() {
                self.filter_text.clear();
                self.filter_exprs.clear();
            }
        });

        ui.add_space(2.0);

        // === TREEMAP ===
        if let Some(result) = &self.scan_result.clone() {
            let available = ui.available_size();
            let map_w = available.x.max(200.0);
            let map_h = (available.y - 4.0).max(200.0);

            let (rect, response) = ui.allocate_exact_size(Vec2::new(map_w, map_h), egui::Sense::click());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 2.0, theme::CHART_BG);

            let mut children = aggregate_children(&result, &self.current_view, self.want_size);
            if children.is_empty() {
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, "No data to display.", egui::FontId::proportional(14.0), theme::TEXT_SECONDARY);
            } else {
                // Apply filter
                if !self.filter_exprs.is_empty() {
                    children.retain(|(name, size, path)| {
                        let tag = self.color_tags.get(path).copied();
                        self.filter_exprs.iter().all(|f| f.matches(name, *size, tag))
                    });
                }

                // Cap children
                let _others_count = if children.len() > MAX_CHILDREN_DISPLAY {
                    let rest = children.split_off(MAX_CHILDREN_DISPLAY);
                    let others_val: u64 = rest.iter().map(|(_, v, _)| *v).sum();
                    if others_val > 0 {
                        let label = format!("[{} others]", rest.len());
                        children.push((label, others_val, PathBuf::new()));
                    }
                    rest.len()
                } else { 0 };

                let total: f64 = children.iter().map(|(_, v, _)| *v as f64).sum();
                if total > 0.0 {
                    let areas: Vec<f64> = children.iter().map(|(_, v, _)| *v as f64).collect();
                    let rects = squarify_layout(&areas, rect, total);

                    let mouse_pos = ui.input(|i| i.pointer.hover_pos());
                    let right_clicked = ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary));
                    let left_clicked = response.clicked();

                    let now = Instant::now();
                    let mut nav_target: Option<PathBuf> = None;
                    let mut ctx_target: Option<PathBuf> = None;

                    for (i, (name, value, path)) in children.iter().enumerate() {
                        let r = rects[i];
                        if r.width() < 4.0 || r.height() < 4.0 { continue; }

                        let base_color = TREEMAP_COLORS[i % TREEMAP_COLORS.len()];
                        let is_hovered = mouse_pos.map(|p| r.contains(p)).unwrap_or(false);
                        let is_dir = !path.as_os_str().is_empty() && path.is_dir();
                        let is_selected = self.selected_path.as_ref() == Some(path);

                        // Blink factor for new blocks
                        let blink = if !path.as_os_str().is_empty() {
                            let first_seen = self.block_first_seen.entry(path.clone()).or_insert(now);
                            blink_factor(*first_seen)
                        } else { 1.0 };

                        // Change blink
                        let change_blink = self.changed_paths.get(path)
                            .map(|t| change_blink_factor(*t))
                            .unwrap_or(1.0);

                        let brightness = blink * change_blink * if is_hovered { 1.3 } else { 1.0 };
                        let fill = base_color.linear_multiply(brightness.min(1.8) * 0.7);

                        // Draw block
                        painter.rect_filled(r, 2.0, fill);

                        // Selected highlight
                        if is_selected {
                            painter.rect_stroke(r, 2.0, Stroke::new(2.5, Color32::WHITE), StrokeKind::Inside);
                        } else {
                            let border = Color32::from_rgb(
                                (base_color.r() as f32 * 0.35) as u8,
                                (base_color.g() as f32 * 0.35) as u8,
                                (base_color.b() as f32 * 0.35) as u8,
                            );
                            painter.rect_stroke(r, 2.0, Stroke::new(1.0, border), StrokeKind::Inside);
                        }

                        // Tag dot
                        if let Some(tag) = self.color_tags.get(path) {
                            let dot_pos = Pos2::new(r.max.x - 8.0, r.min.y + 8.0);
                            painter.circle_filled(dot_pos, 5.0, TAG_COLORS[*tag as usize]);
                        }

                        // Labels
                        let inner = r.shrink(4.0);
                        if inner.width() > 20.0 && inner.height() > 12.0 {
                            let icon = if is_dir { "\u{1F4C1} " } else { "" };
                            let max_chars = (inner.width() / 7.0) as usize;
                            let display_name = truncate_str(&format!("{}{}", icon, name), max_chars.max(2));

                            painter.text(inner.min + Vec2::new(2.0, 2.0), egui::Align2::LEFT_TOP, &display_name,
                                egui::FontId::proportional(11.0), Color32::WHITE);

                            if inner.height() > 26.0 {
                                let val_str = if self.want_size { human_size(*value) } else { format!("{}", value) };
                                painter.text(inner.min + Vec2::new(2.0, 15.0), egui::Align2::LEFT_TOP, &val_str,
                                    egui::FontId::proportional(10.0), Color32::from_rgba_premultiplied(255, 255, 255, 170));
                            }
                        }

                        // Tooltip (compact) - suppress when context menu open
                        if is_hovered && !path.as_os_str().is_empty() && self.context_menu_target.is_none() {
                            let val_str = if self.want_size { human_size(*value) } else { format!("{} files", value) };
                            let pct = (*value as f64 / total * 100.0) as u32;
                            let short_name = path.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| name.to_string());
                            let tip = format!("{} \u{2014} {} ({}%)", short_name, val_str, pct);
                            egui::show_tooltip_at_pointer(
                                ctx, LayerId::new(Order::Tooltip, egui::Id::new("ss_layer")),
                                egui::Id::new("ss_tip"),
                                |ui: &mut egui::Ui| {
                                    ui.label(RichText::new(tip).color(theme::TEXT_PRIMARY).size(12.0));
                                },
                            );
                        }

                        // Clicks
                        if is_hovered && !path.as_os_str().is_empty() {
                            if left_clicked {
                                if is_dir {
                                    nav_target = Some(path.clone());
                                } else {
                                    self.selected_path = Some(path.clone());
                                }
                            }
                            if right_clicked {
                                ctx_target = Some(path.clone());
                            }
                        }
                    }

                    // Apply navigation
                    if let Some(target) = nav_target {
                        self.navigate_into(target);
                    }

                    // Context menu - save position at click time
                    if let Some(target) = ctx_target {
                        self.context_menu_target = Some(target);
                        self.context_menu_pos = ui.input(|i| i.pointer.hover_pos().unwrap_or(Pos2::ZERO));
                    }
                }
            }

            // Render context menu at FIXED position (where right-click happened)
            if self.context_menu_target.is_some() {
                let target = self.context_menu_target.clone().unwrap();
                let mut close_menu = false;
                let menu_pos = self.context_menu_pos;

                let area_resp = egui::Area::new(egui::Id::new("ss_ctx_menu"))
                    .order(Order::Foreground)
                    .fixed_pos(menu_pos)
                    .interactable(true)
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(0x30, 0x30, 0x30))
                            .stroke(Stroke::new(1.0, Color32::from_rgb(0x66, 0x66, 0x66)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.set_min_width(160.0);

                                let name = target.file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                ui.label(RichText::new(truncate_str(&name, 30)).color(Color32::WHITE).strong().size(12.0));
                                ui.separator();

                                if ui.button("\u{1F4C2}  Open").clicked() {
                                    let _ = open::that(&target);
                                    close_menu = true;
                                }
                                if ui.button("\u{1F4C1}  Show in Explorer").clicked() {
                                    if let Some(parent) = target.parent() {
                                        let _ = open::that(parent);
                                    }
                                    close_menu = true;
                                }
                                if ui.button("\u{1F4CB}  Copy path").clicked() {
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        let _ = cb.set_text(target.to_string_lossy().to_string());
                                    }
                                    close_menu = true;
                                }
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Tag:").color(theme::TEXT_SECONDARY).size(11.0));
                                    for (i, color) in TAG_COLORS.iter().enumerate() {
                                        let btn = egui::Button::new("  ").fill(*color)
                                            .corner_radius(CornerRadius::same(3))
                                            .min_size(Vec2::new(24.0, 20.0));
                                        if ui.add(btn).clicked() {
                                            self.color_tags.insert(target.clone(), i as u8);
                                            close_menu = true;
                                        }
                                    }
                                    if ui.small_button("\u{2715}").clicked() {
                                        self.color_tags.remove(&target);
                                        close_menu = true;
                                    }
                                });
                            });
                    });

                // Close menu: on action, or click outside the menu area
                let menu_rect = area_resp.response.rect;
                let clicked_outside = ui.input(|i| {
                    i.pointer.button_clicked(egui::PointerButton::Primary)
                        && i.pointer.hover_pos().map(|p| !menu_rect.contains(p)).unwrap_or(true)
                });
                if close_menu || clicked_outside {
                    self.context_menu_target = None;
                }
            }
        } else if !self.scan_path.is_empty() && !self.is_scanning() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("Enter a path and click Scan to analyze disk space.").color(theme::TEXT_SECONDARY).size(14.0));
            });
        } else if self.scan_path.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("Enter a path (e.g. C:\\) and click Scan").color(theme::TEXT_SECONDARY).size(14.0));
            });
        }

        // Keyboard shortcuts
        if ui.input(|i| i.key_pressed(egui::Key::Backspace)) && !ui.memory(|m| m.has_focus(egui::Id::new("ss_filter"))) {
            self.navigate_back();
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.filter_text.clear();
            self.filter_exprs.clear();
        }

        // Request repaint during blink animations
        if !self.block_first_seen.is_empty() {
            let any_animating = self.block_first_seen.values().any(|t| t.elapsed().as_millis() < BLINK_DURATION_MS);
            if any_animating { ctx.request_repaint(); }
        }
        if !self.changed_paths.is_empty() { ctx.request_repaint(); }
    }
}

fn blink_factor(first_seen: Instant) -> f32 {
    let age = first_seen.elapsed().as_millis();
    if age >= BLINK_DURATION_MS { return 1.0; }
    let t = age as f32 / BLINK_DURATION_MS as f32;
    0.6 + 0.8 * (1.0 - (t * std::f32::consts::PI * 2.0).cos()) * (1.0 - t)
}

fn change_blink_factor(changed_at: Instant) -> f32 {
    let age = changed_at.elapsed().as_millis();
    if age >= CHANGE_BLINK_MS { return 1.0; }
    let t = age as f32 / CHANGE_BLINK_MS as f32;
    1.0 + 0.5 * (1.0 - t) * (t * std::f32::consts::PI * 4.0).cos().abs()
}

fn build_breadcrumbs(root: &Path, current: &Path) -> Vec<PathBuf> {
    let mut crumbs = Vec::new();
    let mut p = current.to_path_buf();
    loop {
        crumbs.push(p.clone());
        if p == root || p.parent().is_none() { break; }
        p = p.parent().unwrap().to_path_buf();
        if !p.starts_with(root) && !root.starts_with(&p) { break; }
    }
    crumbs.reverse();
    crumbs
}
