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
                label(ui, "opt.size");
                ui.add(egui::Slider::new(&mut t.brush.size, 1.0..=400.0).logarithmic(true).suffix(" px"));
                label(ui, "opt.hardness");
                ui.add(egui::Slider::new(&mut t.brush.hardness, 0.0..=1.0));
                label(ui, "opt.opacity");
                ui.add(egui::Slider::new(&mut t.brush.opacity, 0.01..=1.0));
            }
            Tool::Fill | Tool::Wand => {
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
