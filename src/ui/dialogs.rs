//! Fenêtres : nouveau document, export, filtre (aperçu en direct), redimensionnement,
//! fermeture avec modifications non enregistrées.

use crate::app::App;
use crate::filters::Filter;
use crate::io::Export;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text};

/// Côté de l'aperçu d'un filtre (image réduite : calcul instantané).
const PREVIEW: u32 = 420;

#[derive(Default)]
pub struct Dialogs {
    pub new_doc: bool,
    new_size: Option<(u32, u32, bool)>,
    pub export: bool,
    export_format: usize,
    /// Filtre en cours de réglage, son aperçu et la version des réglages affichée.
    filter: Option<(Filter, Option<egui::TextureHandle>, Option<Filter>)>,
    resize: Option<(u32, u32, bool)>,
    /// Rotation libre en cours de réglage (degrés).
    rotate: Option<f32>,
    /// Une étape d'annulation déjà créée pour le réglage glissé en cours (panneau des calques).
    pub layer_edit_recorded: bool,
}

impl Dialogs {
    pub fn open_filter(&mut self, f: Filter) {
        self.filter = Some((f, None, None));
    }

    pub fn open_resize(&mut self, w: u32, h: u32) {
        self.resize = Some((w, h, true));
    }

    pub fn open_rotate(&mut self) {
        self.rotate = Some(0.0);
    }

    /// Fenêtres qui modifient le document affiché (filtre avec aperçu, taille) : fermées
    /// quand on change d'image, pour ne jamais s'appliquer à une autre.
    pub fn close_document_dialogs(&mut self) {
        self.filter = None;
        self.resize = None;
        self.rotate = None;
    }
}

/// Enregistre le projet (calques gardés) : à son emplacement, sinon « Enregistrer sous ».
pub fn save_project(app: &mut App) {
    let Some(ed) = app.editor.as_ref() else { return };
    let current = ed.path.clone().filter(|p| p.extension().is_some_and(|e| e == crate::project::EXTENSION));
    let path = match current {
        Some(p) => Some(p),
        None => {
            let stem = ed.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "image".into());
            app.file_dialog().set_file_name(format!("{stem}.{}", crate::project::EXTENSION)).add_filter("Rusty Photo", &[crate::project::EXTENSION]).save_file()
        }
    };
    if let Some(p) = path {
        app.save_to(&p, Export::Project);
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    new_doc(app, ctx);
    export(app, ctx);
    filter(app, ctx);
    resize(app, ctx);
    rotate(app, ctx);
}

/// Rotation libre : angle au degré près (glisser, taper, ou boutons ±90°).
fn rotate(app: &mut App, ctx: &egui::Context) {
    let Some(mut angle) = app.dialogs.rotate else { return };
    let lang = app.lang.clone();
    let (mut open, mut ok) = (true, false);
    ui_kit::dialog(
        ctx,
        "rotate",
        ph::ARROW_CLOCKWISE,
        &lang.t("rotate.title"),
        &mut open,
        |ui| {
            ui.horizontal(|ui| {
                ui.label(Text::Label.rich(lang.t("rotate.angle")).color(tk::TEXT_SECONDARY));
                ui.add(egui::Slider::new(&mut angle, -180.0..=180.0).suffix("°").step_by(0.1));
            });
            ui.label(Text::Caption.rich(lang.t("rotate.help")).color(tk::TEXT_MUTED));
        },
        |ui| {
            if ui_kit::button(ui, &lang.t("rotate.apply"), ButtonKind::Primary).clicked() {
                ok = true;
            }
        },
    );
    if ok {
        if let Some(ed) = app.editor.as_mut() {
            ed.rotate_free(angle);
        }
        app.canvas.fit = true;
    }
    app.dialogs.rotate = (open && !ok).then_some(angle);
}

fn new_doc(app: &mut App, ctx: &egui::Context) {
    if !app.dialogs.new_doc {
        return;
    }
    let lang = app.lang.clone();
    let (mut w, mut h, mut transparent) = app.dialogs.new_size.unwrap_or((1920, 1080, false));
    let (mut open, mut ok) = (true, false);
    ui_kit::dialog(
        ctx,
        "new_doc",
        ph::FILE_PLUS,
        &lang.t("new.title"),
        &mut open,
        |ui| {
            ui.horizontal(|ui| {
                ui.label(Text::Label.rich(lang.t("new.size")).color(tk::TEXT_SECONDARY));
                ui.add(egui::DragValue::new(&mut w).range(1..=20000).suffix(" px"));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut h).range(1..=20000).suffix(" px"));
            });
            ui.horizontal_wrapped(|ui| {
                for (label, pw, ph_) in [("HD", 1280, 720), ("Full HD", 1920, 1080), ("4K", 3840, 2160), ("A4 300 dpi", 2480, 3508), ("1:1", 1080, 1080)] {
                    if ui.small_button(label).clicked() {
                        (w, h) = (pw, ph_);
                    }
                }
            });
            ui.checkbox(&mut transparent, Text::Label.rich(lang.t("new.transparent")));
        },
        |ui| {
            if ui_kit::button(ui, &lang.t("new.create"), ButtonKind::Primary).clicked() {
                ok = true;
            }
        },
    );
    app.dialogs.new_size = Some((w, h, transparent));
    if ok {
        app.new_document(w, h, transparent);
    }
    app.dialogs.new_doc = open && !ok;
}

fn export(app: &mut App, ctx: &egui::Context) {
    if !app.dialogs.export {
        return;
    }
    let lang = app.lang.clone();
    let labels: Vec<String> = Export::ALL.iter().map(|f| f.label().to_owned()).collect();
    let mut idx = app.dialogs.export_format.min(Export::ALL.len() - 1);
    let mut quality = app.settings.jpeg_quality;
    let (mut open, mut ok) = (true, false);
    ui_kit::dialog(
        ctx,
        "export",
        ph::EXPORT,
        &lang.t("export.title"),
        &mut open,
        |ui| {
            ui.horizontal(|ui| {
                ui.label(Text::Label.rich(lang.t("export.format")).color(tk::TEXT_SECONDARY));
                ui_kit::select(ui, "export_format", &mut idx, &labels);
            });
            let f = Export::ALL[idx];
            if matches!(f, Export::Jpeg { .. }) {
                ui.horizontal(|ui| {
                    ui.label(Text::Label.rich(lang.t("export.quality")).color(tk::TEXT_SECONDARY));
                    ui.add(egui::Slider::new(&mut quality, 10..=100));
                });
            }
            let note = match f {
                Export::Project => "export.note_project",
                Export::Svg => "export.note_svg",
                Export::Ico => "export.note_ico",
                f if !f.keeps_alpha() => "export.note_no_alpha",
                _ => "export.note_flat",
            };
            ui.label(Text::Caption.rich(lang.t(note)).color(tk::TEXT_MUTED));
        },
        |ui| {
            if ui_kit::button(ui, &lang.t("export.choose"), ButtonKind::Primary).clicked() {
                ok = true;
            }
        },
    );
    app.dialogs.export_format = idx;
    if quality != app.settings.jpeg_quality {
        app.settings.jpeg_quality = quality;
        app.save_settings();
    }
    if ok {
        let mut f = Export::ALL[idx];
        if let Export::Jpeg { quality: q } = &mut f {
            *q = quality;
        }
        let stem = app.editor.as_ref().and_then(|e| e.path.as_ref()).and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "image".into());
        let path = app.file_dialog().set_file_name(format!("{stem}.{}", f.extension())).add_filter(f.label(), &[f.extension()]).save_file();
        if let Some(p) = path {
            app.save_to(&p, f);
        }
    }
    app.dialogs.export = open && !ok;
}

/// Image du calque actif, réduite pour l'aperçu.
fn preview_source(app: &App) -> Option<image::RgbaImage> {
    let ed = app.editor.as_ref()?;
    let l = ed.active_layer()?;
    let img = l.render((ed.doc.width, ed.doc.height));
    Some(image::imageops::thumbnail(img.as_ref(), PREVIEW, PREVIEW))
}

fn filter(app: &mut App, ctx: &egui::Context) {
    let Some((mut f, mut tex, shown)) = app.dialogs.filter.take() else { return };
    let lang = app.lang.clone();
    // Aperçu recalculé quand un réglage change.
    if shown != Some(f) {
        if let Some(src) = preview_source(app) {
            let out = f.apply(&src);
            let ci = egui::ColorImage::from_rgba_unmultiplied([out.width() as usize, out.height() as usize], out.as_raw());
            match tex.as_mut() {
                Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
                None => tex = Some(ctx.load_texture("filter_preview", ci, egui::TextureOptions::LINEAR)),
            }
        }
    }
    let applied = f;
    let (mut open, mut ok) = (true, false);
    let has_sel = app.editor.as_ref().is_some_and(|e| e.selection.is_some());
    ui_kit::dialog(
        ctx,
        "filter",
        ph::SLIDERS_HORIZONTAL,
        &lang.t(f.key()),
        &mut open,
        |ui| {
            if let Some(t) = &tex {
                let size = t.size_vec2();
                ui.image((t.id(), size));
            }
            for (key, v, min, max) in f.params() {
                ui.horizontal(|ui| {
                    ui.label(Text::Label.rich(lang.t(key)).color(tk::TEXT_SECONDARY));
                    ui.add(egui::Slider::new(v, min..=max));
                });
            }
            if has_sel {
                ui.label(Text::Caption.rich(lang.t("filter.selection_only")).color(tk::TEXT_MUTED));
            }
        },
        |ui| {
            if ui_kit::button(ui, &lang.t("filter.apply"), ButtonKind::Primary).clicked() {
                ok = true;
            }
        },
    );
    if ok {
        if let Some(ed) = app.editor.as_mut() {
            ed.apply_filter(f);
        }
        return;
    }
    if open {
        app.dialogs.filter = Some((f, tex, Some(applied)));
    }
}

fn resize(app: &mut App, ctx: &egui::Context) {
    let Some((mut w, mut h, mut keep)) = app.dialogs.resize else { return };
    let lang = app.lang.clone();
    let Some((ow, oh)) = app.editor.as_ref().map(|e| (e.doc.width, e.doc.height)) else { return };
    let (mut open, mut ok) = (true, false);
    ui_kit::dialog(
        ctx,
        "resize",
        ph::ARROWS_OUT,
        &lang.t("resize.title"),
        &mut open,
        |ui| {
            ui.horizontal(|ui| {
                let (pw, ph_) = (w, h);
                ui.add(egui::DragValue::new(&mut w).range(1..=40000).suffix(" px"));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut h).range(1..=40000).suffix(" px"));
                // Proportions gardées : l'autre côté suit.
                if keep && w != pw {
                    h = ((w as f32 / ow as f32) * oh as f32).round().max(1.0) as u32;
                } else if keep && h != ph_ {
                    w = ((h as f32 / oh as f32) * ow as f32).round().max(1.0) as u32;
                }
            });
            ui.checkbox(&mut keep, Text::Label.rich(lang.t("resize.keep_ratio")));
        },
        |ui| {
            if ui_kit::button(ui, &lang.t("resize.apply"), ButtonKind::Primary).clicked() {
                ok = true;
            }
        },
    );
    if ok {
        if let Some(ed) = app.editor.as_mut() {
            ed.resize(w, h);
        }
        app.canvas.fit = true;
    }
    app.dialogs.resize = (open && !ok).then_some((w, h, keep));
}

/// Réponse à la question « Enregistrer les modifications ? ».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveAnswer {
    /// Pas encore répondu (ou enregistrement annulé dans la boîte de fichier).
    Pending,
    Saved,
    Discarded,
    Cancel,
}

/// Question posée pour le document affiché avant de le fermer (onglet) ou de quitter.
/// `id` distingue les deux fenêtres, `text_key` le texte affiché.
pub fn ask_save(app: &mut App, ctx: &egui::Context, id: &str, text_key: &str) -> SaveAnswer {
    let lang = app.lang.clone();
    let (mut open, mut choice) = (true, 0);
    ui_kit::dialog(
        ctx,
        id,
        ui_kit::icons::WARNING,
        &lang.t("close.title"),
        &mut open,
        |ui| {
            ui.label(Text::Body.rich(lang.t(text_key)).color(tk::TEXT_SECONDARY));
        },
        |ui| {
            if ui_kit::button(ui, &lang.t("close.save"), ButtonKind::Primary).clicked() {
                choice = 1;
            }
            if ui_kit::button(ui, &lang.t("close.discard"), ButtonKind::Destructive).clicked() {
                choice = 2;
            }
            if ui_kit::button(ui, &lang.t("close.cancel"), ButtonKind::Quiet).clicked() {
                choice = 3;
            }
        },
    );
    match choice {
        1 => {
            save_project(app);
            if app.editor.as_ref().is_some_and(|e| !e.dirty) {
                SaveAnswer::Saved
            } else {
                SaveAnswer::Pending
            }
        }
        2 => SaveAnswer::Discarded,
        3 => SaveAnswer::Cancel,
        _ if !open => SaveAnswer::Cancel,
        _ => SaveAnswer::Pending,
    }
}

/// Fichier déposé alors qu'une image (ou une vidéo) est ouverte : ouvrir à part ou ajouter
/// à ce qui est ouvert.
pub fn drop_choice(app: &mut App, ctx: &egui::Context) {
    let Some((files, video)) = app.pending_drop.clone() else { return };
    let lang = app.lang.clone();
    let names: Vec<String> = files.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
    let (mut open, mut choice) = (true, 0);
    let (title, add, separate) = if video {
        ("drop.video_title", "drop.video_append", "drop.video_replace")
    } else {
        ("drop.image_title", "drop.image_layers", "drop.image_tabs")
    };
    ui_kit::dialog(
        ctx,
        "drop_choice",
        ui_kit::icons::phosphor::FILE_PLUS,
        &lang.t(title),
        &mut open,
        |ui| {
            ui.set_max_width(460.0);
            for n in names.iter().take(8) {
                ui.label(Text::Body.rich(format!("• {n}")).color(tk::TEXT_PRIMARY));
            }
            if names.len() > 8 {
                ui.label(Text::Caption.rich(format!("+{}", names.len() - 8)).color(tk::TEXT_MUTED));
            }
        },
        |ui| {
            if ui_kit::button(ui, &lang.t(separate), ButtonKind::Primary).clicked() {
                choice = 1;
            }
            if ui_kit::button(ui, &lang.t(add), ButtonKind::Secondary).clicked() {
                choice = 2;
            }
            if ui_kit::button(ui, &lang.t("close.cancel"), ButtonKind::Quiet).clicked() {
                choice = 3;
            }
        },
    );
    if choice == 0 && open {
        return;
    }
    app.pending_drop = None;
    match (choice, video) {
        (1, false) => {
            for f in &files {
                app.open_path(f);
            }
        }
        (2, false) => app.add_files_as_layers(&files),
        (1, true) => super::video::open(app, &files[0]),
        (2, true) => super::video::open_append(app, &files[0]),
        _ => {}
    }
}

