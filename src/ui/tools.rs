//! Outils de l'éditeur : palette (colonne de gauche) et barre d'options de l'outil actif.

use crate::app::App;
use crate::paint::Brush;
use crate::selection::Op;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, Text};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Déplacer le calque actif, ou la forme cliquée d'un calque vectoriel.
    #[default]
    Move,
    RectSelect,
    EllipseSelect,
    Lasso,
    /// Lignes de découpe : un clic par angle, la forme fermée devient la sélection.
    PolyLasso,
    Wand,
    /// Toute la couleur cliquée, partout dans l'image (dans la tolérance).
    ColorSelect,
    Brush,
    Eraser,
    Fill,
    Gradient,
    Picker,
    Rect,
    Ellipse,
    Line,
    /// Crayon vectoriel : tracé à main levée lissé en courbes.
    Pencil,
    /// Ligne brisée : un clic par point, double-clic ou Entrée pour finir.
    Polyline,
    Text,
    Crop,
    /// Mesure : longueur et angle d'une ligne, en unité réelle après étalonnage.
    Measure,
    /// Déplacer la vue.
    Hand,
}

impl Tool {
    pub const ALL: [(Tool, &'static str, &'static str); 21] = [
        (Tool::Move, ph::ARROWS_OUT_CARDINAL, "tool.move"),
        (Tool::RectSelect, ph::SELECTION, "tool.rect_select"),
        (Tool::EllipseSelect, ph::CIRCLE_DASHED, "tool.ellipse_select"),
        (Tool::Lasso, ph::LASSO, "tool.lasso"),
        (Tool::PolyLasso, ph::PEN_NIB, "tool.poly_lasso"),
        (Tool::Wand, ph::MAGIC_WAND, "tool.wand"),
        (Tool::ColorSelect, ph::EYEDROPPER_SAMPLE, "tool.color_select"),
        (Tool::Brush, ph::PAINT_BRUSH, "tool.brush"),
        (Tool::Eraser, ph::ERASER, "tool.eraser"),
        (Tool::Fill, ph::PAINT_BUCKET, "tool.fill"),
        (Tool::Gradient, ph::GRADIENT, "tool.gradient"),
        (Tool::Picker, ph::EYEDROPPER, "tool.picker"),
        (Tool::Rect, ph::RECTANGLE, "tool.rect"),
        (Tool::Ellipse, ph::CIRCLE, "tool.ellipse"),
        (Tool::Line, ph::LINE_SEGMENT, "tool.line"),
        (Tool::Pencil, ph::PENCIL_SIMPLE, "tool.pencil"),
        (Tool::Polyline, ph::POLYGON, "tool.polyline"),
        (Tool::Text, ph::TEXT_T, "tool.text"),
        (Tool::Crop, ph::CROP, "tool.crop"),
        (Tool::Measure, ph::RULER, "tool.measure"),
        (Tool::Hand, ph::HAND, "tool.hand"),
    ];

    pub fn is_selection(self) -> bool {
        matches!(self, Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso | Tool::PolyLasso | Tool::Wand | Tool::ColorSelect)
    }
}

/// Réglages des outils (gardés d'un document à l'autre pendant la session).
pub struct ToolState {
    pub tool: Tool,
    pub brush: Brush,
    /// Couleur de premier plan (pinceau, contour, texte) et d'arrière-plan (remplissage,
    /// fin du dégradé).
    pub fg: [u8; 4],
    pub bg: [u8; 4],
    /// Tolérance de la baguette magique et du pot de peinture (0 à 255).
    pub tolerance: u8,
    pub contiguous: bool,
    pub sel_op: Op,
    /// Adoucissement des bords des nouvelles sélections (pixels).
    pub feather: f32,
    /// Zone sélectionnée teintée sur l'image (en plus du contour animé).
    pub show_selection: bool,
    /// Fond derrière l'image (éditeur et enquête) et sa couleur s'il est personnalisé.
    pub backdrop: super::canvas::Backdrop,
    pub backdrop_color: [u8; 3],
    /// Formes : remplir, contour, épaisseur, rayon des coins.
    pub shape_fill: bool,
    pub shape_stroke: bool,
    pub stroke_width: f32,
    pub corner_radius: f32,
    /// Mesure : longueur réelle de la ligne de référence et son unité (`measure::UNITS`).
    pub measure_ref: f32,
    pub measure_unit: usize,
    /// Texte : contenu, taille, gras.
    pub text: String,
    pub text_size: f32,
    pub text_bold: bool,
}

impl Default for ToolState {
    fn default() -> Self {
        ToolState {
            tool: Tool::Move,
            brush: Brush::default(),
            fg: [20, 20, 20, 255],
            bg: [255, 255, 255, 255],
            tolerance: 32,
            contiguous: true,
            sel_op: Op::Replace,
            feather: 0.0,
            show_selection: true,
            backdrop: Default::default(),
            backdrop_color: [255, 0, 255],
            shape_fill: true,
            shape_stroke: true,
            stroke_width: 3.0,
            corner_radius: 0.0,
            measure_ref: 10.0,
            measure_unit: 1,
            text: String::from("Text"),
            text_size: 48.0,
            text_bold: false,
        }
    }
}

/// Palette d'outils (une colonne d'icônes), puis les deux couleurs.
pub fn palette(app: &mut App, ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing.y = tk::SPACE_1;
    for (tool, icon, key) in Tool::ALL {
        let selected = app.tools.tool == tool;
        if super::toggle_icon(ui, selected, icon, &app.lang.t(key)).clicked() {
            app.tools.tool = tool;
            app.canvas.cancel_gesture();
        }
    }
    ui.add_space(tk::SPACE_3);
    color_swatch(ui, &mut app.tools.fg, &app.lang.t("tool.fg_color"));
    color_swatch(ui, &mut app.tools.bg, &app.lang.t("tool.bg_color"));
    if ui_kit::icon_button(ui, ph::ARROWS_DOWN_UP, &app.lang.t("tool.swap_colors")).clicked() {
        std::mem::swap(&mut app.tools.fg, &mut app.tools.bg);
    }
}

/// Carré de couleur modifiable (sélecteur avec transparence).
pub fn color_swatch(ui: &mut egui::Ui, color: &mut [u8; 4], tip: &str) {
    let mut c = egui::Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
    let r = egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::OnlyBlend).on_hover_text(tip);
    if r.changed() {
        *color = c.to_srgba_unmultiplied();
    }
}

/// Couleur précise : carré (sélecteur), valeurs R, V, B, opacité, et code `#RRGGBB`
/// (ou `#RRGGBBAA`) qu'on peut taper ou coller.
pub fn color_fields(ui: &mut egui::Ui, id: &str, color: &mut [u8; 4], tip: &str) {
    color_swatch(ui, color, tip);
    for (k, name) in ["R", "G", "B", "A"].iter().enumerate() {
        ui.add(egui::DragValue::new(&mut color[k]).range(0..=255).prefix(format!("{name} ")).speed(1.0));
    }
    // Texte du code gardé pendant la saisie ; appliqué dès qu'il est valide.
    let key = egui::Id::new(("hex_color", id));
    let current = to_hex(*color);
    let mut text = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| current.clone());
    let edit = ui.add(egui::TextEdit::singleline(&mut text).desired_width(78.0).font(egui::TextStyle::Monospace));
    if edit.changed() {
        if let Some(c) = parse_hex(&text) {
            *color = c;
        }
    }
    if edit.has_focus() {
        ui.data_mut(|d| d.insert_temp(key, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(key));
    }
}

/// `#RRGGBB` (opacité ajoutée seulement si la couleur est transparente).
pub fn to_hex(c: [u8; 4]) -> String {
    if c[3] == 255 {
        format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3])
    }
}

/// Lit `#RGB`, `#RRGGBB` ou `#RRGGBBAA` (le `#` est facultatif).
pub fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let h = s.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        3 => {
            let d = |i: usize| u8::from_str_radix(h.get(i..i + 1)?, 16).ok().map(|v| v * 17);
            Some([d(0)?, d(1)?, d(2)?, 255])
        }
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

/// Choix du fond derrière l'image (damier, noir, blanc, gris ou couleur).
pub fn backdrop_picker(ui: &mut egui::Ui, lang: &crate::lang::Lang, t: &mut ToolState) {
    use super::canvas::Backdrop;
    ui.label(Text::Caption.rich(lang.t("bg.label")).color(tk::TEXT_SECONDARY));
    let labels: Vec<String> = Backdrop::ALL.iter().map(|(_, k)| lang.t(k)).collect();
    let mut idx = Backdrop::ALL.iter().position(|(b, _)| *b == t.backdrop).unwrap_or(0);
    if ui_kit::select(ui, "backdrop", &mut idx, &labels) {
        t.backdrop = Backdrop::ALL[idx].0;
    }
    if t.backdrop == Backdrop::Custom {
        let mut c = [t.backdrop_color[0], t.backdrop_color[1], t.backdrop_color[2], 255];
        color_swatch(ui, &mut c, &lang.t("bg.custom"));
        t.backdrop_color = [c[0], c[1], c[2]];
    }
}

/// Barre d'options de l'outil actif.
pub fn options(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.lang.clone();
    let t = &mut app.tools;
    let label = |ui: &mut egui::Ui, key: &str| {
        ui.label(Text::Label.rich(lang.t(key)).color(tk::TEXT_SECONDARY));
    };
    ui.horizontal_wrapped(|ui| {
        match t.tool {
            Tool::Brush | Tool::Eraser => {
                if t.tool == Tool::Brush {
                    label(ui, "opt.color");
                    color_fields(ui, "fg", &mut t.fg, &lang.t("tool.fg_color"));
                }
                label(ui, "opt.size");
                // Curseur et valeur tapée (pixels), du plus fin au plus gros.
                ui.add(egui::Slider::new(&mut t.brush.size, 1.0..=400.0).logarithmic(true).suffix(" px"));
                label(ui, "opt.hardness");
                ui.add(egui::Slider::new(&mut t.brush.hardness, 0.0..=1.0));
                label(ui, "opt.opacity");
                ui.add(egui::Slider::new(&mut t.brush.opacity, 0.01..=1.0));
            }
            Tool::Fill | Tool::Gradient | Tool::Text => {
                label(ui, "opt.color");
                color_fields(ui, "fg", &mut t.fg, &lang.t("tool.fg_color"));
                if t.tool == Tool::Gradient {
                    label(ui, "opt.color2");
                    color_fields(ui, "bg", &mut t.bg, &lang.t("tool.bg_color"));
                }
                if t.tool == Tool::Fill {
                    label(ui, "opt.tolerance");
                    ui.add(egui::Slider::new(&mut t.tolerance, 0..=255));
                    ui.checkbox(&mut t.contiguous, Text::Label.rich(lang.t("opt.contiguous")));
                }
            }
            Tool::Wand => {
                label(ui, "opt.tolerance");
                ui.add(egui::Slider::new(&mut t.tolerance, 0..=255));
                ui.checkbox(&mut t.contiguous, Text::Label.rich(lang.t("opt.contiguous")));
            }
            Tool::ColorSelect => {
                label(ui, "opt.tolerance");
                ui.add(egui::Slider::new(&mut t.tolerance, 0..=255));
            }
            _ => {}
        }
        if t.tool.is_selection() {
            label(ui, "opt.mode");
            let ops = [(Op::Replace, "opt.sel_replace"), (Op::Add, "opt.sel_add"), (Op::Subtract, "opt.sel_subtract"), (Op::Intersect, "opt.sel_intersect")];
            for (op, key) in ops {
                ui.selectable_value(&mut t.sel_op, op, Text::Label.rich(lang.t(key)));
            }
            label(ui, "opt.feather");
            ui.add(egui::Slider::new(&mut t.feather, 0.0..=50.0).suffix(" px"));
        }
        if matches!(t.tool, Tool::Rect | Tool::Ellipse | Tool::Line | Tool::Pencil | Tool::Polyline) {
            label(ui, "opt.stroke_color");
            color_fields(ui, "fg", &mut t.fg, &lang.t("tool.fg_color"));
            if t.tool != Tool::Line {
                label(ui, "opt.fill_color");
                color_fields(ui, "bg", &mut t.bg, &lang.t("tool.bg_color"));
            }
            if t.tool != Tool::Line {
                ui.checkbox(&mut t.shape_fill, Text::Label.rich(lang.t("opt.fill")));
            }
            ui.checkbox(&mut t.shape_stroke, Text::Label.rich(lang.t("opt.stroke")));
            label(ui, "opt.width");
            ui.add(egui::Slider::new(&mut t.stroke_width, 0.5..=100.0).logarithmic(true).suffix(" px"));
            if t.tool == Tool::Rect {
                label(ui, "opt.radius");
                ui.add(egui::Slider::new(&mut t.corner_radius, 0.0..=200.0).suffix(" px"));
            }
        }
        if t.tool == Tool::Text {
            label(ui, "opt.text");
            ui.add(egui::TextEdit::singleline(&mut t.text).desired_width(220.0));
            label(ui, "opt.size");
            ui.add(egui::Slider::new(&mut t.text_size, 6.0..=400.0).logarithmic(true).suffix(" px"));
            ui.checkbox(&mut t.text_bold, Text::Label.rich(lang.t("opt.bold")));
        }
        if t.tool == Tool::PolyLasso {
            ui.label(Text::Caption.rich(lang.t("opt.poly_lasso_help")).color(tk::TEXT_MUTED));
        }
        if t.tool == Tool::ColorSelect {
            ui.label(Text::Caption.rich(lang.t("opt.color_select_help")).color(tk::TEXT_MUTED));
        }
        if t.tool == Tool::Polyline {
            ui.label(Text::Caption.rich(lang.t("opt.polyline_help")).color(tk::TEXT_MUTED));
        }
        if t.tool == Tool::Crop {
            ui.label(Text::Caption.rich(lang.t("opt.crop_help")).color(tk::TEXT_MUTED));
        }
        if t.tool == Tool::Move {
            ui.label(Text::Caption.rich(lang.t("opt.move_help")).color(tk::TEXT_MUTED));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours() {
        assert_eq!(parse_hex("#FF8000"), Some([255, 128, 0, 255]));
        assert_eq!(parse_hex("ff800080"), Some([255, 128, 0, 128]));
        assert_eq!(parse_hex("#f80"), Some([255, 136, 0, 255]));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#GG0000"), None);
        assert_eq!(to_hex([255, 128, 0, 255]), "#FF8000");
        assert_eq!(to_hex([255, 128, 0, 128]), "#FF800080");
        assert_eq!(parse_hex(&to_hex([1, 2, 3, 4])), Some([1, 2, 3, 4]));
    }
}
