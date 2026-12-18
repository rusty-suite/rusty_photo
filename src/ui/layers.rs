//! Panneau des calques (colonne de droite) et propriétés de la forme sélectionnée.

use crate::app::App;
use crate::doc::{Blend, Content};
use crate::vector::ShapeKind;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, Text};

pub fn panel(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.lang.clone();
    ui.label(Text::Heading.rich(lang.t("layers.title")).color(tk::TEXT_PRIMARY));
    // Actions sur les calques.
    ui.horizontal_wrapped(|ui| {
        let ed = app.editor.as_mut().unwrap();
        if ui_kit::icon_button(ui, ph::PLUS, &lang.t("layers.add")).clicked() {
            ed.add_empty_layer(&lang.t("layers.new"));
        }
        if ui_kit::icon_button(ui, ph::VECTOR_TWO, &lang.t("layers.add_vector")).clicked() {
            ed.add_layer(crate::doc::Layer::vector(&lang.t("layers.shapes")));
        }
        if ui_kit::icon_button(ui, ph::COPY, &lang.t("layers.duplicate")).clicked() {
            ed.duplicate_active(&lang.t("layers.copy_suffix"));
        }
        if ui_kit::icon_button(ui, ph::ARROW_UP, &lang.t("layers.up")).clicked() {
            ed.move_active(true);
        }
        if ui_kit::icon_button(ui, ph::ARROW_DOWN, &lang.t("layers.down")).clicked() {
            ed.move_active(false);
        }
        if ui_kit::icon_button(ui, ph::STACK_SIMPLE, &lang.t("layers.merge_down")).clicked() {
            ed.merge_down();
        }
        if ui_kit::icon_button(ui, ph::TRASH, &lang.t("layers.delete")).clicked() {
            ed.delete_active();
            app.canvas.selected_shape = None;
        }
    });
    if ui_kit::icon_button(ui, ph::IMAGE, &lang.t("layers.add_image")).on_hover_text(lang.t("layers.add_image_tip")).clicked() {
        app.browse_add_layers();
    }
    ui.separator();
    // Liste, du dessus vers le fond.
    let ed = app.editor.as_mut().unwrap();
    let mut select = None;
    let mut changed = false;
    egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
        for l in ed.doc.layers.iter_mut().rev() {
            let active = ed.active == Some(l.id);
            let fill = if active { tk::BG_RAISED } else { tk::BG_PANEL };
            egui::Frame::new().fill(fill).corner_radius(ui_kit::theme::radius(tk::RADIUS_MD)).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let eye = if l.visible { ph::EYE } else { ph::EYE_SLASH };
                    if ui.add(egui::Button::new(ui_kit::icons::rich(eye, 16.0)).frame(false)).on_hover_text(lang.t("layers.visible")).clicked() {
                        l.visible = !l.visible;
                        changed = true;
                    }
                    let kind = if matches!(l.content, Content::Vector(_)) { ph::VECTOR_TWO } else { ph::IMAGE };
                    ui.label(ui_kit::icons::rich(kind, 14.0).color(tk::TEXT_MUTED));
                    let name = ui.add(egui::Label::new(Text::Label.rich(&l.name).color(if active { tk::TEXT_PRIMARY } else { tk::TEXT_SECONDARY })).sense(egui::Sense::click()));
                    if name.clicked() {
                        select = Some(l.id);
                    }
                });
            });
        }
    });
    if let Some(id) = select {
        ed.active = Some(id);
        app.canvas.selected_shape = None;
    }
    if changed {
        ed.touched();
    }
    // Réglages du calque actif.
    if let Some(i) = ed.active_index() {
        ui.separator();
        let mut l = ed.doc.layers[i].clone();
        let before = (l.name.clone(), l.opacity, l.blend, l.x, l.y);
        ui.horizontal(|ui| {
            ui.label(Text::Label.rich(lang.t("layers.name")).color(tk::TEXT_SECONDARY));
            ui.add(egui::TextEdit::singleline(&mut l.name).desired_width(150.0));
        });
        ui.horizontal(|ui| {
            ui.label(Text::Label.rich(lang.t("layers.opacity")).color(tk::TEXT_SECONDARY));
            ui.add(egui::Slider::new(&mut l.opacity, 0.0..=1.0));
        });
        let labels: Vec<String> = Blend::ALL.iter().map(|b| lang.t(b.key())).collect();
        let mut idx = Blend::ALL.iter().position(|b| *b == l.blend).unwrap_or(0);
        ui.horizontal(|ui| {
            ui.label(Text::Label.rich(lang.t("layers.blend")).color(tk::TEXT_SECONDARY));
            ui_kit::select(ui, "layer_blend", &mut idx, &labels);
        });
        l.blend = Blend::ALL[idx];
        ui.horizontal(|ui| {
            ui.label(Text::Label.rich(lang.t("layers.position")).color(tk::TEXT_SECONDARY));
            ui.add(egui::DragValue::new(&mut l.x).prefix("x "));
            ui.add(egui::DragValue::new(&mut l.y).prefix("y "));
        });
        if (l.name.clone(), l.opacity, l.blend, l.x, l.y) != before {
            // Une seule étape d'annulation par réglage glissé : au premier changement.
            if !app.dialogs.layer_edit_recorded {
                ed.record();
                app.dialogs.layer_edit_recorded = true;
            }
            ed.doc.layers[i] = l;
            ed.touched();
        } else if !ui.ctx().input(|i| i.pointer.any_down()) {
            app.dialogs.layer_edit_recorded = false;
        }
    }
    shape_properties(app, ui);
}

/// Propriétés de la forme sélectionnée (calque vectoriel actif).
fn shape_properties(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.lang.clone();
    let Some(si) = app.canvas.selected_shape else { return };
    let ed = app.editor.as_mut().unwrap();
    let Some(i) = ed.active_index() else { return };
    let Content::Vector(shapes) = &ed.doc.layers[i].content else { return };
    let Some(mut s) = shapes.get(si).cloned() else {
        app.canvas.selected_shape = None;
        return;
    };
    let before = s.clone();
    let mut delete = false;
    ui.separator();
    ui.label(Text::Heading.rich(lang.t("shape.title")).color(tk::TEXT_PRIMARY));
    let label = |ui: &mut egui::Ui, k: &str| {
        ui.label(Text::Label.rich(lang.t(k)).color(tk::TEXT_SECONDARY));
    };
    ui.horizontal(|ui| {
        let mut has_fill = s.fill.is_some();
        ui.checkbox(&mut has_fill, Text::Label.rich(lang.t("opt.fill")));
        match (has_fill, s.fill.as_mut()) {
            (true, Some(c)) => super::tools::color_swatch(ui, c, &lang.t("opt.fill")),
            (true, None) => s.fill = Some([255, 255, 255, 255]),
            (false, _) => s.fill = None,
        }
    });
    if !matches!(s.kind, ShapeKind::Text { .. }) {
        ui.horizontal(|ui| {
            let mut has_stroke = s.stroke.is_some();
            ui.checkbox(&mut has_stroke, Text::Label.rich(lang.t("opt.stroke")));
            match (has_stroke, s.stroke.as_mut()) {
                (true, Some((c, w))) => {
                    super::tools::color_swatch(ui, c, &lang.t("opt.stroke"));
                    ui.add(egui::DragValue::new(w).range(0.1..=200.0).speed(0.2).suffix(" px"));
                }
                (true, None) => s.stroke = Some(([0, 0, 0, 255], 2.0)),
                (false, _) => s.stroke = None,
            }
        });
    }
    ui.horizontal(|ui| {
        label(ui, "shape.rotation");
        ui.add(egui::Slider::new(&mut s.rotation, -180.0..=180.0).suffix("°"));
    });
    match &mut s.kind {
        ShapeKind::Rect { w, h, radius } => {
            ui.horizontal(|ui| {
                label(ui, "shape.size");
                ui.add(egui::DragValue::new(w).range(1.0..=100_000.0));
                ui.add(egui::DragValue::new(h).range(1.0..=100_000.0));
            });
            ui.horizontal(|ui| {
                label(ui, "opt.radius");
                ui.add(egui::DragValue::new(radius).range(0.0..=10_000.0));
            });
        }
        ShapeKind::Ellipse { w, h } => {
            ui.horizontal(|ui| {
                label(ui, "shape.size");
                ui.add(egui::DragValue::new(w).range(1.0..=100_000.0));
                ui.add(egui::DragValue::new(h).range(1.0..=100_000.0));
            });
        }
        ShapeKind::Text { text, size, bold } => {
            ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(200.0));
            ui.horizontal(|ui| {
                label(ui, "opt.size");
                ui.add(egui::DragValue::new(size).range(4.0..=2000.0));
                ui.checkbox(bold, Text::Label.rich(lang.t("opt.bold")));
            });
        }
        _ => {}
    }
    if ui_kit::button_icon(ui, ph::TRASH, &lang.t("shape.delete"), ui_kit::ButtonKind::Destructive).clicked() {
        delete = true;
    }
    if s != before || delete {
        // Une étape d'annulation par réglage (pas une par image pendant un glisser).
        if delete || !app.dialogs.layer_edit_recorded {
            ed.record();
            app.dialogs.layer_edit_recorded = !delete;
        } else {
            ed.touched();
        }
        if let Content::Vector(shapes) = &mut ed.doc.layers[i].content {
            if delete {
                shapes.remove(si);
                app.canvas.selected_shape = None;
            } else {
                shapes[si] = s;
            }
        }
    }
}
