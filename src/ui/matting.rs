//! Fenêtre « Détourage automatique » : téléchargement du modèle (une fois, avec accord et
//! barre de progression), puis détourage du calque actif en arrière-plan. Le résultat
//! devient un calque détouré (l'original reste, masqué, dessous) ou une sélection du sujet
//! à affiner avec les outils classiques.

use crate::app::App;
use crate::matting::{self, U2NETP};
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

/// Ce que devient le masque calculé.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Layer,
    Selection,
}

#[derive(Default)]
pub struct MattingState {
    pub open: bool,
    progress: Arc<AtomicU64>,
    download_rx: Option<Receiver<Result<(), String>>>,
    /// Calcul en cours : ce que devient le masque, document concerné (`Editor::uid`), résultat.
    run_rx: Option<(Output, u64, Receiver<Result<image::GrayImage, String>>)>,
}

pub fn poll(app: &mut App, ctx: &egui::Context) {
    if let Some(r) = app.matting.download_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        app.matting.download_rx = None;
        match r {
            Ok(()) => {
                app.toasts.push(Tone::Success, app.lang.t("matting.downloaded"), String::new());
            }
            Err(e) => {
                app.toasts.push(Tone::Error, app.lang.t("matting.download_failed"), e);
            }
        }
    }
    if let Some(r) = app.matting.run_rx.as_ref().and_then(|(_, _, rx)| rx.try_recv().ok()) {
        let (out, uid) = app.matting.run_rx.take().map(|(o, u, _)| (o, u)).unwrap_or((Output::Layer, 0));
        match r {
            // Résultat pour l'image affichée seulement (un autre onglet a pu être choisi).
            Ok(mask) if app.editor.as_ref().is_some_and(|e| e.uid == uid) => apply(app, mask, out),
            Ok(_) => {
                app.toasts.push(Tone::Warning, app.lang.t("matting.other_image"), String::new());
            }
            Err(e) => {
                app.toasts.push(Tone::Error, app.lang.t("matting.failed"), e);
            }
        }
    }
    if app.matting.download_rx.is_some() || app.matting.run_rx.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(150));
    }
}

/// Masque (taille du calque actif) appliqué : nouveau calque détouré, ou sélection.
fn apply(app: &mut App, mask: image::GrayImage, out: Output) {
    let name = app.lang.t("layers.cut_out");
    let Some(ed) = app.editor.as_mut() else { return };
    let Some(i) = ed.active_index() else { return };
    let l = ed.doc.layers[i].clone();
    let img = l.render((ed.doc.width, ed.doc.height));
    if mask.dimensions() != img.dimensions() {
        return; // calque changé pendant le calcul
    }
    match out {
        Output::Layer => {
            let mut cut = crate::doc::Layer::raster(&name, matting::apply_mask(&img, &mask));
            cut.x = l.x;
            cut.y = l.y;
            ed.add_layer(cut);
            // L'original reste dessous, masqué : rien n'est perdu.
            ed.doc.layers[i].visible = false;
            ed.touched();
        }
        Output::Selection => {
            // Masque ramené à la toile (position du calque).
            let (w, h) = (ed.doc.width, ed.doc.height);
            let sel = image::GrayImage::from_fn(w, h, |x, y| {
                let (lx, ly) = (x as i32 - l.x, y as i32 - l.y);
                if lx >= 0 && ly >= 0 && (lx as u32) < mask.width() && (ly as u32) < mask.height() {
                    *mask.get_pixel(lx as u32, ly as u32)
                } else {
                    image::Luma([0])
                }
            });
            ed.selection = Some(sel);
            ed.revision += 1;
        }
    }
    app.matting.open = false;
}

fn start_run(app: &mut App, out: Output) {
    let Some(ed) = app.editor.as_ref() else { return };
    let uid = ed.uid;
    let Some(l) = ed.active_layer() else { return };
    let img = l.render((ed.doc.width, ed.doc.height)).as_ref().clone();
    let path = matting::model_path(&app.work_dir, &U2NETP);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let r = matting::Matter::load(&path, &U2NETP).and_then(|m| m.mask(&img));
        let _ = tx.send(r);
    });
    app.matting.run_rx = Some((out, uid, rx));
}

pub fn window(app: &mut App, ctx: &egui::Context) {
    if !app.matting.open {
        return;
    }
    let lang = app.lang.clone();
    let installed = matting::installed(&app.work_dir, &U2NETP);
    let downloading = app.matting.download_rx.is_some();
    let running = app.matting.run_rx.is_some();
    let mut open = true;
    let (mut download, mut run) = (false, None);
    ui_kit::dialog(
        ctx,
        "matting",
        ph::SCISSORS,
        &lang.t("matting.title"),
        &mut open,
        |ui| {
            ui.set_max_width(460.0);
            ui.add(egui::Label::new(Text::Body.rich(lang.t("matting.intro")).color(tk::TEXT_SECONDARY)).wrap());
            if !installed {
                ui.add_space(tk::SPACE_2);
                ui.add(egui::Label::new(Text::Body.rich(lang.tf("matting.need_model", &[("size", &format!("{:.1} MB", U2NETP.size as f64 / 1e6))])).color(tk::TEXT_PRIMARY)).wrap());
                if downloading {
                    let done = app.matting.progress.load(Ordering::Relaxed) as f32 / U2NETP.size as f32;
                    ui.add(egui::ProgressBar::new(done.clamp(0.0, 1.0)).show_percentage());
                }
            }
            if running {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(Text::Caption.rich(lang.t("matting.running")).color(tk::TEXT_MUTED));
                });
            }
            ui.add(egui::Label::new(Text::Caption.rich(lang.t("matting.privacy")).color(tk::TEXT_MUTED)).wrap());
        },
        |ui| {
            if !installed {
                ui.add_enabled_ui(!downloading, |ui| {
                    if ui_kit::button_icon(ui, ph::DOWNLOAD_SIMPLE, &lang.t("matting.download"), ButtonKind::Primary).clicked() {
                        download = true;
                    }
                });
            } else {
                ui.add_enabled_ui(!running, |ui| {
                    if ui_kit::button_icon(ui, ph::SCISSORS, &lang.t("matting.make_layer"), ButtonKind::Primary).clicked() {
                        run = Some(Output::Layer);
                    }
                    if ui_kit::button_icon(ui, ph::SELECTION, &lang.t("matting.make_selection"), ButtonKind::Secondary).clicked() {
                        run = Some(Output::Selection);
                    }
                });
            }
        },
    );
    if download {
        let (dir, ua, progress) = (app.work_dir.clone(), crate::app::user_agent(), app.matting.progress.clone());
        progress.store(0, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(matting::download(&dir, &U2NETP, &ua, progress));
        });
        app.matting.download_rx = Some(rx);
    }
    if let Some(out) = run {
        start_run(app, out);
    }
    app.matting.open = open;
}
