use crate::scanner::ScanResult;
use egui::{Color32, Pos2, Rect, Vec2};
use std::path::{Path, PathBuf};

pub const TREEMAP_COLORS: &[Color32] = &[
    Color32::from_rgb(0x8B, 0x6C, 0x42),
    Color32::from_rgb(0x6B, 0x8E, 0x5A),
    Color32::from_rgb(0x5A, 0x7B, 0x8E),
    Color32::from_rgb(0x8E, 0x6B, 0x7B),
    Color32::from_rgb(0x7B, 0x8E, 0x5A),
    Color32::from_rgb(0x5A, 0x6B, 0x8E),
    Color32::from_rgb(0x8E, 0x7B, 0x5A),
    Color32::from_rgb(0x6B, 0x5A, 0x8E),
    Color32::from_rgb(0x5A, 0x8E, 0x7B),
    Color32::from_rgb(0x8E, 0x5A, 0x6B),
];

pub fn dunce_normalize(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s.starts_with(r"\\?\") { PathBuf::from(&s[4..]) } else { p.to_path_buf() }
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB", "PB"];
    if bytes == 0 { return "0 B".to_string(); }
    let i = (bytes as f64).log(1024.0).floor() as usize;
    let i = i.min(UNITS.len() - 1);
    let size = bytes as f64 / 1024_f64.powi(i as i32);
    if size >= 100.0 { format!("{:.0} {}", size, UNITS[i]) }
    else if size >= 10.0 { format!("{:.1} {}", size, UNITS[i]) }
    else { format!("{:.2} {}", size, UNITS[i]) }
}

pub fn truncate_str(s: &str, max: usize) -> String {
    if s.chars().count() > max { format!("{}...", s.chars().take(max).collect::<String>()) }
    else { s.to_string() }
}

pub fn shift_color(base: Color32, idx: usize) -> Color32 {
    let shifts: &[(i16, i16, i16)] = &[
        (0, 0, 0), (20, -10, 10), (-10, 20, -10), (10, 10, -20),
        (-20, 10, 20), (15, -20, 5), (-5, 15, -15), (25, 5, -10),
    ];
    let (dr, dg, db) = shifts[idx % shifts.len()];
    Color32::from_rgb(
        (base.r() as i16 + dr).clamp(30, 220) as u8,
        (base.g() as i16 + dg).clamp(30, 220) as u8,
        (base.b() as i16 + db).clamp(30, 220) as u8,
    )
}

pub fn aggregate_children(
    result: &ScanResult,
    parent_dir: &Path,
    want_size: bool,
) -> Vec<(String, u64, PathBuf)> {
    let canonical = parent_dir.canonicalize().unwrap_or_else(|_| parent_dir.to_path_buf());
    let normalized = dunce_normalize(parent_dir);
    let canon_norm = dunce_normalize(&canonical);

    let child_data = result.dir_children.iter()
        .find(|(k, _)| {
            let kn = dunce_normalize(k);
            kn == normalized || kn == canon_norm
        })
        .map(|(_, v)| v);

    let mut items: Vec<(String, u64, PathBuf)> = Vec::new();
    if let Some(children) = child_data {
        for (child_path, (size, count)) in children {
            let name = child_path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| child_path.to_string_lossy().to_string());
            let value = if want_size { *size } else { *count };
            if value > 0 {
                items.push((name, value, child_path.clone()));
            }
        }
    }
    items.sort_by(|a, b| b.1.cmp(&a.1));
    items
}

pub fn squarify_layout(areas: &[f64], bounds: Rect, total: f64) -> Vec<Rect> {
    let n = areas.len();
    if n == 0 { return Vec::new(); }
    if total <= 0.0 { return vec![Rect::NOTHING; n]; }

    let rect_area = (bounds.width() * bounds.height()) as f64;
    let scale = rect_area / total;
    let scaled: Vec<f64> = areas.iter().map(|a| a * scale).collect();

    let mut result = vec![Rect::NOTHING; n];
    let mut remaining = bounds;
    let mut i = 0;

    while i < n {
        let is_wide = remaining.width() >= remaining.height();
        let side = if is_wide { remaining.height() } else { remaining.width() } as f64;
        if side <= 0.0 { break; }

        let mut row: Vec<usize> = Vec::new();
        let mut row_area = 0.0;
        let mut best_worst = f64::MAX;

        while i + row.len() < n {
            let idx = i + row.len();
            let new_area = row_area + scaled[idx];
            let mut test = row.clone();
            test.push(idx);
            let worst = worst_aspect(&test, &scaled, new_area, side);
            if worst <= best_worst {
                best_worst = worst;
                row.push(idx);
                row_area = new_area;
            } else { break; }
        }
        if row.is_empty() { break; }

        let row_len = if side > 0.0 { row_area / side } else { 0.0 };
        let mut offset = 0.0;
        for &idx in &row {
            let item_len = if row_area > 0.0 { scaled[idx] / row_len } else { 0.0 };
            let r = if is_wide {
                Rect::from_min_size(Pos2::new(remaining.min.x, remaining.min.y + offset as f32), Vec2::new(row_len as f32, item_len as f32))
            } else {
                Rect::from_min_size(Pos2::new(remaining.min.x + offset as f32, remaining.min.y), Vec2::new(item_len as f32, row_len as f32))
            };
            result[idx] = r.intersect(remaining);
            offset += item_len;
        }

        remaining = if is_wide {
            Rect::from_min_max(Pos2::new(remaining.min.x + row_len as f32, remaining.min.y), remaining.max)
        } else {
            Rect::from_min_max(Pos2::new(remaining.min.x, remaining.min.y + row_len as f32), remaining.max)
        };
        i += row.len();
    }
    result
}

fn worst_aspect(row: &[usize], areas: &[f64], row_area: f64, side: f64) -> f64 {
    if row.is_empty() || side <= 0.0 || row_area <= 0.0 { return f64::MAX; }
    let s2 = side * side;
    let mut worst = 0.0_f64;
    for &idx in row {
        let a = areas[idx];
        if a <= 0.0 { continue; }
        worst = worst.max(((s2 * a) / (row_area * row_area)).max((row_area * row_area) / (s2 * a)));
    }
    worst
}

pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    let (num_str, mult) = if s.ends_with("tb") { (&s[..s.len()-2], 1u64 << 40) }
        else if s.ends_with("gb") { (&s[..s.len()-2], 1u64 << 30) }
        else if s.ends_with("mb") { (&s[..s.len()-2], 1u64 << 20) }
        else if s.ends_with("kb") { (&s[..s.len()-2], 1u64 << 10) }
        else if s.ends_with("b") { (&s[..s.len()-1], 1u64) }
        else { (s.as_str(), 1u64) };
    num_str.trim().parse::<f64>().ok().map(|n| (n * mult as f64) as u64)
}
