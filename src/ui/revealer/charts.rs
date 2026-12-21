//! Petits graphiques du révélateur : spectre des mouvements, onde du pouls, battements
//! par minute et indice d'oxygène au fil du temps.

use crate::video::magnify::Params;
use rusty_ui::tokens as tk;

/// Courbe `(x, y)` avec ses bornes en légende ; `cursor` : position x verticale marquée
/// (instant affiché dans le lecteur). Renvoie le x cliqué.
pub fn line(ui: &mut egui::Ui, points: &[(f32, f32)], height: f32, color: egui::Color32, unit: &str, cursor: Option<f32>) -> Option<f32> {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, tk::BG_WINDOW);
    if points.len() < 2 {
        return None;
    }
    let (x0, x1) = (points[0].0, points[points.len() - 1].0);
    let (mut y0, mut y1) = points.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    if y1 - y0 < 1e-6 {
        y0 -= 1.0;
        y1 += 1.0;
    }
    let inner = rect.shrink2(egui::vec2(4.0, 10.0));
    let sx = |x: f32| inner.left() + inner.width() * ((x - x0) / (x1 - x0).max(1e-6));
    let sy = |y: f32| inner.bottom() - inner.height() * ((y - y0) / (y1 - y0));
    let pts: Vec<egui::Pos2> = points.iter().map(|&(x, y)| egui::pos2(sx(x), sy(y))).collect();
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, color)));
    let font = egui::FontId::proportional(10.0);
    if !unit.is_empty() {
        painter.text(rect.right_top() + egui::vec2(-4.0, 2.0), egui::Align2::RIGHT_TOP, format!("{y1:.0} {unit}"), font.clone(), tk::TEXT_MUTED);
        painter.text(rect.right_bottom() + egui::vec2(-4.0, -2.0), egui::Align2::RIGHT_BOTTOM, format!("{y0:.0} {unit}"), font, tk::TEXT_MUTED);
    }
    if let Some(c) = cursor.filter(|c| (x0..=x1).contains(c)) {
        painter.line_segment([egui::pos2(sx(c), rect.top()), egui::pos2(sx(c), rect.bottom())], egui::Stroke::new(1.0, tk::TEXT_PRIMARY));
    }
    resp.interact_pointer_pos().filter(|_| resp.clicked()).map(|p| x0 + (p.x - inner.left()) / inner.width() * (x1 - x0))
}

/// Spectre des mouvements (puissance par fréquence), bande choisie surlignée. Un clic
/// centre la bande sur la fréquence cliquée.
pub fn spectrum(ui: &mut egui::Ui, spec: &[(f32, f32)], p: &mut Params) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 100.0), egui::Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, tk::BG_WINDOW);
    let Some(&(fmax, _)) = spec.last() else { return };
    let max = spec.iter().map(|s| s.1).fold(1e-9, f32::max);
    let x = |f: f32| rect.left() + rect.width() * (f / fmax).clamp(0.0, 1.0);
    let band = egui::Rect::from_x_y_ranges(x(p.low_hz)..=x(p.high_hz), rect.y_range());
    painter.rect_filled(band, 0.0, tk::ACCENT_TEAL.gamma_multiply(0.18));
    let pts: Vec<egui::Pos2> = spec.iter().map(|&(f, v)| egui::pos2(x(f), rect.bottom() - rect.height() * 0.9 * (v / max).sqrt())).collect();
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, tk::ACCENT_TEAL)));
    painter.text(rect.right_bottom() - egui::vec2(4.0, 4.0), egui::Align2::RIGHT_BOTTOM, format!("{fmax:.1} Hz"), egui::FontId::proportional(11.0), tk::TEXT_MUTED);
    if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
        let f = (pos.x - rect.left()) / rect.width() * fmax;
        let half = ((p.high_hz - p.low_hz) / 2.0).max(0.05);
        p.low_hz = (f - half).max(0.02);
        p.high_hz = (f + half).min(fmax);
    }
}
