//! Page « Éditeur » : palette d'outils (gauche), toile (centre), calques (droite), barre
//! d'options et menus de l'image (haut), barre d'état (bas). Raccourcis clavier.

use super::tools::Tool;
use crate::app::App;
use crate::filters::Filter;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};

/// Ce qu'on fait de la sélection (menu, barre de sélection, raccourcis : un seul endroit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelAction {
    Copy,
    Cut,
    Paste,
    Delete,
    /// Remplir avec la couleur principale.
    Fill,
    /// Changer la couleur (couleur principale) en gardant ombres et lumières.
    Recolor,
    ToLayer,
    Invert,
    Deselect,
}

impl SelAction {
    /// Actions de la barre de sélection : (action, icône, texte).
    const BAR: [(SelAction, &'static str, &'static str); 9] = [
        (SelAction::Copy, ph::COPY, "sel.copy"),
        (SelAction::Cut, ph::SCISSORS, "sel.cut"),
        (SelAction::Paste, ph::CLIPBOARD, "sel.paste"),
        (SelAction::Delete, ph::TRASH, "sel.delete"),
        (SelAction::Fill, ph::PAINT_BUCKET, "sel.fill"),
        (SelAction::Recolor, ph::PALETTE, "sel.recolor"),
        (SelAction::ToLayer, ph::STACK, "menu.selection_to_layer"),
        (SelAction::Invert, ph::SELECTION_INVERSE, "menu.invert_selection"),
        (SelAction::Deselect, ph::SELECTION_SLASH, "menu.deselect"),
    ];

    /// Utilisable maintenant ? (Coller : il faut un presse-papiers ; le reste : une sélection.)
    fn enabled(self, has_selection: bool, has_clip: bool) -> bool {
        match self {
            SelAction::Paste => has_clip,
            _ => has_selection,
        }
    }
}

/// Exécute une action sur la sélection du document affiché.
pub fn run_selection_action(app: &mut App, a: SelAction) {
    let lang = app.lang.clone();
    let color = app.tools.fg;
    let Some(ed) = app.editor.as_mut() else { return };
    match a {
        SelAction::Copy => {
            if let Some(clip) = ed.copy_selection() {
                app.clipboard = Some(clip);
                app.toasts.push(Tone::Success, lang.t("sel.copied"), String::new());
            }
        }
        SelAction::Cut => {
            if let Some(clip) = ed.cut_selection() {
                app.clipboard = Some(clip);
            }
        }
        SelAction::Paste => {
            if let Some(clip) = app.clipboard.as_ref() {
                ed.paste(clip, &lang.t("layers.pasted"));
                // Le calque collé se déplace tout de suite avec l'outil Déplacer.
                app.tools.tool = Tool::Move;
            }
        }
        SelAction::Delete => {
            ed.clear_selection_pixels();
        }
        SelAction::Fill => {
            ed.fill_selection(color);
        }
        SelAction::Recolor => {
            ed.recolor_selection(color);
        }
        SelAction::ToLayer => {
            ed.selection_to_layer(&lang.t("layers.cut_out"));
        }
        SelAction::Invert => {
            if let Some(m) = ed.selection.as_mut() {
                crate::selection::invert(m);
            }
            ed.revision += 1;
        }
        SelAction::Deselect => {
            ed.selection = None;
            ed.revision += 1;
        }
    }
}

/// Barre de l'outil Mesure : longueur de la dernière ligne, et étalonnage (« cette ligne
/// mesure 30 cm ») qui donne ensuite toutes les longueurs en unité réelle.
fn measure_bar(app: &mut App, ui: &mut egui::Ui) {
    use crate::measure::{self, Scale, UNITS};
    if app.tools.tool != Tool::Measure {
        return;
    }
    let lang = app.lang.clone();
    ui.horizontal_wrapped(|ui| {
        match app.canvas.measure {
            Some((a, b)) => {
                let text = measure::label(a, b, app.canvas.scale, app.tools.measure_unit);
                ui.label(Text::BodyStrong.rich(text).color(tk::TEXT_PRIMARY));
                ui.separator();
                ui.label(Text::Label.rich(lang.t("measure.reference")).color(tk::TEXT_SECONDARY));
                ui.add(egui::DragValue::new(&mut app.tools.measure_ref).range(0.001..=1_000_000.0).speed(0.1));
                let names: Vec<String> = UNITS.iter().map(|u| u.0.to_string()).collect();
                ui_kit::select(ui, "measure_unit", &mut app.tools.measure_unit, &names);
                if ui_kit::button(ui, &lang.t("measure.calibrate"), ButtonKind::Secondary).clicked() {
                    let (len, _) = measure::line(a, b);
                    app.canvas.scale = Scale::from_reference(len, app.tools.measure_ref, app.tools.measure_unit);
                }
            }
            None => {
                ui.label(Text::Caption.rich(lang.t("measure.help")).color(tk::TEXT_MUTED));
            }
        }
        if app.canvas.scale.is_some() && ui_kit::button(ui, &lang.t("measure.reset"), ButtonKind::Quiet).clicked() {
            app.canvas.scale = None;
        }
    });
    if app.canvas.scale.is_some() {
        ui.label(Text::Caption.rich(lang.t("measure.caveat")).color(tk::TEXT_MUTED));
    }
}

/// Barre de sélection : visible dès qu'il y a une sélection ou quelque chose à coller.
fn selection_bar(app: &mut App, ui: &mut egui::Ui) {
    let has_selection = app.editor.as_ref().is_some_and(|e| e.selection.is_some());
    let has_clip = app.clipboard.is_some();
    if !has_selection && !has_clip {
        return;
    }
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(Text::Label.rich(app.lang.t("sel.label")).color(tk::TEXT_SECONDARY));
        for (a, icon, key) in SelAction::BAR {
            ui.add_enabled_ui(a.enabled(has_selection, has_clip), |ui| {
                if ui_kit::icon_button(ui, icon, &app.lang.t(key)).clicked() {
                    chosen = Some(a);
                }
            });
        }
        if has_selection {
            let eye = if app.tools.show_selection { ph::EYE } else { ph::EYE_SLASH };
            if super::toggle_icon(ui, app.tools.show_selection, eye, &app.lang.t("sel.show")).clicked() {
                app.tools.show_selection = !app.tools.show_selection;
            }
        }
    });
    if let Some(a) = chosen {
        run_selection_action(app, a);
    }
}

pub fn show(app: &mut App, ctx: &egui::Context, _now: f64) {
    if app.editor.is_none() {
        ui_kit::content(ctx, false, |ui| empty(app, ui));
        return;
    }
    shortcuts(app, ctx);
    egui::SidePanel::left("tools_palette").resizable(false).exact_width(48.0).frame(egui::Frame::new().fill(tk::BG_WINDOW).inner_margin(egui::Margin::same(6))).show(ctx, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| super::tools::palette(app, ui));
    });
    egui::SidePanel::right("layers_panel").resizable(true).default_width(270.0).width_range(220.0..=420.0).frame(egui::Frame::new().fill(tk::BG_WINDOW).inner_margin(egui::Margin::same(10))).show(ctx, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| super::layers::panel(app, ui));
    });
    egui::TopBottomPanel::top("tool_options").frame(egui::Frame::new().fill(tk::BG_WINDOW).inner_margin(egui::Margin::symmetric(10, 6))).show(ctx, |ui| {
        ui.horizontal_wrapped(|ui| {
            menus(app, ui);
            ui.separator();
            super::tools::options(app, ui);
        });
        selection_bar(app, ui);
        measure_bar(app, ui);
    });
    egui::TopBottomPanel::bottom("canvas_status").frame(egui::Frame::new().fill(tk::BG_WINDOW).inner_margin(egui::Margin::symmetric(10, 4))).show(ctx, |ui| status(app, ui));
    egui::CentralPanel::default().frame(egui::Frame::new().fill(tk::BG_PANEL)).show(ctx, |ui| super::canvas::show(app, ui));
}

/// Aucun document : ouvrir, créer, ou déposer un fichier.
fn empty(app: &mut App, ui: &mut egui::Ui) {
    ui.add_space(tk::SPACE_6);
    ui.label(Text::Title.rich(app.lang.t("empty.title")).color(tk::TEXT_PRIMARY));
    ui.label(Text::Body.rich(app.lang.t("empty.text")).color(tk::TEXT_SECONDARY));
    ui.add_space(tk::SPACE_3);
    ui.horizontal(|ui| {
        if ui_kit::button_icon(ui, ph::FOLDER_OPEN, &app.lang.t("file.open"), ButtonKind::Primary).clicked() {
            app.browse_open();
        }
        if ui_kit::button_icon(ui, ph::FILE_PLUS, &app.lang.t("file.new"), ButtonKind::Secondary).clicked() {
            app.dialogs.new_doc = true;
        }
    });
    ui.add_space(tk::SPACE_3);
    if let ui_kit::DropResult::Dropped(files) = ui_kit::drop_zone(ui, 160.0) {
        if let Some(f) = files.first() {
            app.open_path(f);
        }
    }
}

/// Menus « Image », « Sélection », « Filtres » et détourage.
fn menus(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.lang.clone();
    ui.menu_button(Text::Label.rich(lang.t("menu.image")), |ui| {
        let ed = app.editor.as_mut().unwrap();
        if ui.button(lang.t("menu.rotate_cw")).clicked() {
            ed.rotate90(true);
            app.canvas.fit = true;
            ui.close_menu();
        }
        if ui.button(lang.t("menu.rotate_ccw")).clicked() {
            ed.rotate90(false);
            app.canvas.fit = true;
            ui.close_menu();
        }
        if ui.button(lang.t("menu.flip_h")).clicked() {
            ed.flip(true);
            ui.close_menu();
        }
        if ui.button(lang.t("menu.flip_v")).clicked() {
            ed.flip(false);
            ui.close_menu();
        }
        if ui.button(lang.t("menu.rotate_free")).clicked() {
            app.dialogs.open_rotate();
            ui.close_menu();
        }
        if ui.button(lang.t("menu.resize")).clicked() {
            app.dialogs.open_resize(ed.doc.width, ed.doc.height);
            ui.close_menu();
        }
        if ui.button(lang.t("menu.flatten")).clicked() {
            ed.flatten(&lang.t("layers.background"));
            ui.close_menu();
        }
    });
    ui.menu_button(Text::Label.rich(lang.t("menu.selection")), |ui| {
        let ed = app.editor.as_mut().unwrap();
        let (w, h) = (ed.doc.width, ed.doc.height);
        if ui.button(lang.t("menu.select_all")).clicked() {
            ed.selection = Some(crate::selection::rect(w, h, 0.0, 0.0, w as f32, h as f32));
            ed.revision += 1;
            ui.close_menu();
        }
        let has_selection = ed.selection.is_some();
        let has_clip = app.clipboard.is_some();
        let mut chosen = None;
        for (a, _, key) in SelAction::BAR {
            if ui.add_enabled(a.enabled(has_selection, has_clip), egui::Button::new(lang.t(key))).clicked() {
                chosen = Some(a);
                ui.close_menu();
            }
        }
        let ed = app.editor.as_mut().unwrap();
        if ui.add_enabled(has_selection, egui::Button::new(lang.t("menu.crop_to_selection"))).clicked() {
            ed.crop_to_selection();
            app.canvas.fit = true;
            ui.close_menu();
        }
        if let Some(a) = chosen {
            run_selection_action(app, a);
        }
    });
    ui.menu_button(Text::Label.rich(lang.t("menu.filters")), |ui| {
        for f in Filter::ALL {
            if ui.button(lang.t(f.key())).clicked() {
                app.dialogs.open_filter(f);
                ui.close_menu();
            }
        }
    });
    if ui_kit::button_icon(ui, ph::SCISSORS, &lang.t("matting.button"), ButtonKind::Secondary).on_hover_text(lang.t("matting.tip")).clicked() {
        app.matting.open = true;
    }
}

/// Barre d'état : taille de l'image, position du pointeur, zoom.
fn status(app: &mut App, ui: &mut egui::Ui) {
    let ed = app.editor.as_ref().unwrap();
    ui.horizontal(|ui| {
        let mut parts = vec![format!("{} × {} px", ed.doc.width, ed.doc.height)];
        if let Some((x, y)) = app.canvas.pointer {
            parts.push(format!("x {x}  y {y}"));
        }
        parts.push(format!("{:.0} %", app.canvas.zoom * 100.0));
        if let Some((_, _, w, h)) = ed.selection.as_ref().and_then(crate::selection::bounds) {
            parts.push(app.lang.tf("status.selection", &[("w", &w.to_string()), ("h", &h.to_string())]));
        }
        ui.label(Text::Caption.rich(parts.join("   ·   ")).color(tk::TEXT_SECONDARY));
        let lang = app.lang.clone();
        super::tools::backdrop_picker(ui, &lang, &mut app.tools);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(app.lang.t("view.fit")).clicked() {
                app.canvas.fit = true;
            }
            if ui.small_button("100 %").clicked() {
                app.canvas.zoom = 1.0;
            }
        });
    });
}

/// Raccourcis : Ctrl+Z / Ctrl+Y, Ctrl+A / Ctrl+D, Suppr, Ctrl+S, Ctrl+O, Ctrl+0, lettres
/// des outils (B pinceau, E gomme, V déplacer, M sélection, W baguette, T texte…).
fn shortcuts(app: &mut App, ctx: &egui::Context) {
    if ctx.wants_keyboard_input() {
        return;
    }
    let (cmd, shift) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
    let pressed = |k: egui::Key| ctx.input(|i| i.key_pressed(k));
    let ed = app.editor.as_mut().unwrap();
    if cmd && pressed(egui::Key::Z) {
        if shift {
            ed.redo();
        } else {
            ed.undo();
        }
    }
    if cmd && pressed(egui::Key::Y) {
        ed.redo();
    }
    if cmd && pressed(egui::Key::A) {
        let (w, h) = (ed.doc.width, ed.doc.height);
        ed.selection = Some(crate::selection::rect(w, h, 0.0, 0.0, w as f32, h as f32));
        ed.revision += 1;
    }
    if cmd && pressed(egui::Key::D) {
        ed.selection = None;
        ed.revision += 1;
    }
    // Copier / Couper / Coller : egui les transmet comme événements (Ctrl+C, X, V).
    let (copy, cut, paste) = ctx.input(|i| {
        let ev = |f: &dyn Fn(&egui::Event) -> bool| i.events.iter().any(f);
        (
            ev(&|e| matches!(e, egui::Event::Copy)),
            ev(&|e| matches!(e, egui::Event::Cut)),
            ev(&|e| matches!(e, egui::Event::Paste(_))) || (i.modifiers.command && i.key_pressed(egui::Key::V)),
        )
    });
    // Ctrl+W ferme l'image affichée (jamais le programme) ; Ctrl+Tab passe à la suivante.
    if cmd && pressed(egui::Key::W) {
        app.tab_action = app.active_tab().map(crate::tabs::TabAction::Close);
    }
    if cmd && pressed(egui::Key::Tab) {
        app.tab_action = Some(crate::tabs::TabAction::Next);
    }
    for (on, a) in [(copy, SelAction::Copy), (cut, SelAction::Cut), (paste, SelAction::Paste)] {
        if on {
            run_selection_action(app, a);
        }
    }
    let Some(ed) = app.editor.as_mut() else { return };
    if pressed(egui::Key::Delete) {
        // Forme sélectionnée d'abord, sinon pixels de la sélection.
        let deleted_shape = match (app.canvas.selected_shape, ed.active_index()) {
            (Some(si), Some(i)) => {
                ed.record();
                if let crate::doc::Content::Vector(shapes) = &mut ed.doc.layers[i].content {
                    if si < shapes.len() {
                        shapes.remove(si);
                    }
                }
                true
            }
            _ => false,
        };
        if deleted_shape {
            app.canvas.selected_shape = None;
        } else {
            ed.clear_selection_pixels();
        }
    }
    if cmd && pressed(egui::Key::S) {
        super::dialogs::save_project(app);
    }
    if cmd && pressed(egui::Key::O) {
        app.browse_open();
    }
    if cmd && pressed(egui::Key::Num0) {
        app.canvas.fit = true;
    }
    if !cmd {
        let keys = [
            (egui::Key::V, Tool::Move),
            (egui::Key::M, Tool::RectSelect),
            (egui::Key::L, Tool::Lasso),
            (egui::Key::W, Tool::Wand),
            (egui::Key::K, Tool::PolyLasso),
            (egui::Key::J, Tool::ColorSelect),
            (egui::Key::B, Tool::Brush),
            (egui::Key::E, Tool::Eraser),
            (egui::Key::G, Tool::Fill),
            (egui::Key::I, Tool::Picker),
            (egui::Key::U, Tool::Rect),
            (egui::Key::P, Tool::Pencil),
            (egui::Key::T, Tool::Text),
            (egui::Key::C, Tool::Crop),
            (egui::Key::R, Tool::Measure),
            (egui::Key::H, Tool::Hand),
        ];
        for (k, t) in keys {
            if pressed(k) {
                app.tools.tool = t;
                app.canvas.cancel_gesture();
            }
        }
    }
}
