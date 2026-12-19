//! Page « Enquête vidéo » : analyse image par image lancée en arrière-plan, courbes de la
//! différence entre images et du bruit, images dupliquées, coupures, rythme irrégulier,
//! carte du mouvement et métadonnées. Un clic sur une trouvaille amène le lecteur à
//! l'image concernée ; une image peut partir vers l'enquête image.

use crate::app::App;
use crate::video::analysis::{self, Report};
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text};
use std::sync::mpsc::{self, Receiver};

#[derive(Default)]
pub struct State {
    report: Option<Report>,
    rx: Option<Receiver<(Report, image::RgbaImage)>>,
    motion: Option<(image::RgbaImage, Option<egui::TextureHandle>)>,
}

pub fn running(app: &App) -> bool {
    app.video.investigation.rx.is_some()
}

pub fn poll(app: &mut App) {
    let st = &mut app.video.investigation;
    if let Some((r, map)) = st.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        st.report = Some(r);
        st.motion = Some((map, None));
        st.rx = None;
    }
}

fn start(app: &mut App) {
    let Some(clip) = app.video.clip.clone() else { return };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send((analysis::analyze(&clip), analysis::motion_map(&clip)));
    });
    app.video.investigation.rx = Some(rx);
}

/// Petite courbe (valeurs ≥ 0) avec les images signalées en couleur. Renvoie l'image
/// cliquée.
fn curve(ui: &mut egui::Ui, values: &[f32], marks: &[(usize, egui::Color32)], current: usize) -> Option<usize> {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 90.0), egui::Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, tk::BG_WINDOW);
    if values.len() < 2 {
        return None;
    }
    let max = values.iter().copied().fold(1e-6, f32::max);
    let x = |i: usize| rect.left() + rect.width() * i as f32 / (values.len() - 1) as f32;
    let pts: Vec<egui::Pos2> = values.iter().enumerate().map(|(i, v)| egui::pos2(x(i), rect.bottom() - rect.height() * 0.9 * v / max)).collect();
    p.add(egui::Shape::line(pts, egui::Stroke::new(1.5, tk::ACCENT_TEAL)));
    for &(i, c) in marks {
        p.line_segment([egui::pos2(x(i.min(values.len() - 1)), rect.top()), egui::pos2(x(i.min(values.len() - 1)), rect.bottom())], egui::Stroke::new(1.5, c));
    }
    let cx = x(current.min(values.len() - 1));
    p.line_segment([egui::pos2(cx, rect.top()), egui::pos2(cx, rect.bottom())], egui::Stroke::new(1.0, tk::TEXT_PRIMARY));
    resp.interact_pointer_pos().filter(|_| resp.clicked()).map(|pos| (((pos.x - rect.left()) / rect.width()) * (values.len() - 1) as f32).round() as usize)
}

/// Liste d'images cliquables (« image 12 »).
fn frame_links(ui: &mut egui::Ui, lang: &crate::lang::Lang, frames: &[usize], jump: &mut Option<usize>) {
    ui.horizontal_wrapped(|ui| {
        for &f in frames.iter().take(60) {
            if ui.link(lang.tf("vinv.frame", &[("n", &(f + 1).to_string())])).clicked() {
                *jump = Some(f);
            }
        }
        if frames.len() > 60 {
            ui.label(Text::Caption.rich(format!("+{}", frames.len() - 60)).color(tk::TEXT_MUTED));
        }
    });
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if super::video::empty_or_loading(app, ui) {
        return;
    }
    super::video::header(app, ui);
    let lang = app.lang.clone();
    ui.label(Text::Body.rich(lang.t("vinv.intro")).color(tk::TEXT_SECONDARY));
    let mut jump = None;
    let mut to_image_inv = false;
    ui.columns(2, |cols| {
        let rev = app.video.revision;
        if let Some(clip) = app.video.clip.as_ref() {
            super::video::player(&mut cols[1], "vinv", clip, rev, &mut app.video.player, 320.0);
        }
        if ui_kit::button_icon(&mut cols[1], ph::MAGNIFYING_GLASS, &lang.t("vinv.to_image"), ButtonKind::Secondary).on_hover_text(lang.t("vinv.to_image_tip")).clicked() {
            to_image_inv = true;
        }
        // Carte du mouvement sous le lecteur.
        if let Some((map, tex)) = app.video.investigation.motion.as_mut() {
            let t = tex.get_or_insert_with(|| {
                let ci = egui::ColorImage::from_rgba_unmultiplied([map.width() as usize, map.height() as usize], map.as_raw());
                cols[1].ctx().load_texture("vinv_motion", ci, egui::TextureOptions::LINEAR)
            });
            cols[1].label(Text::Heading.rich(lang.t("vinv.motion_map")).color(tk::TEXT_PRIMARY));
            cols[1].label(Text::Caption.rich(lang.t("vinv.motion_map_help")).color(tk::TEXT_MUTED));
            let size = t.size_vec2();
            let k = (cols[1].available_width() / size.x).min(1.0);
            cols[1].image((t.id(), size * k));
        }
        let ui = &mut cols[0];
        egui::ScrollArea::vertical().id_salt("vinv_left").show(ui, |ui| {
            let busy = app.video.investigation.rx.is_some();
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    if ui_kit::button_icon(ui, ph::MAGNIFYING_GLASS, &lang.t("vinv.analyze"), ButtonKind::Primary).clicked() {
                        start(app);
                    }
                });
                if busy {
                    ui.spinner();
                }
            });
            let current = app.video.player.frame;
            if let Some(r) = app.video.investigation.report.as_ref() {
                ui_kit::card(ui, |ui| {
                    ui.label(Text::Heading.rich(lang.t("vinv.differences")).color(tk::TEXT_PRIMARY));
                    ui.label(Text::Caption.rich(lang.t("vinv.differences_help")).color(tk::TEXT_MUTED));
                    let mut marks: Vec<(usize, egui::Color32)> = r.cuts.iter().map(|&c| (c.saturating_sub(1), tk::DANGER)).collect();
                    marks.extend(r.duplicates.iter().map(|&d| (d.saturating_sub(1), tk::WARNING)));
                    if let Some(f) = curve(ui, &r.differences, &marks, current) {
                        jump = Some(f);
                    }
                    let line = |ui: &mut egui::Ui, ok: bool, text: String| {
                        let (icon, color) = if ok { (ph::CHECK_CIRCLE, tk::SUCCESS) } else { (ph::WARNING, tk::WARNING) };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(ui_kit::icons::rich(icon, 16.0).color(color));
                            ui.add(egui::Label::new(Text::Body.rich(text).color(tk::TEXT_PRIMARY)).wrap());
                        });
                    };
                    line(ui, r.duplicates.is_empty(), lang.tf("vinv.duplicates", &[("count", &r.duplicates.len().to_string())]));
                    frame_links(ui, &lang, &r.duplicates, &mut jump);
                    line(ui, r.cuts.is_empty(), lang.tf("vinv.cuts", &[("count", &r.cuts.len().to_string())]));
                    frame_links(ui, &lang, &r.cuts, &mut jump);
                    line(ui, r.odd_timing.is_empty(), lang.tf("vinv.timing", &[("count", &r.odd_timing.len().to_string())]));
                    frame_links(ui, &lang, &r.odd_timing.iter().map(|t| t.0).collect::<Vec<_>>(), &mut jump);
                    ui.add_space(tk::SPACE_2);
                    ui.label(Text::Heading.rich(lang.t("vinv.noise")).color(tk::TEXT_PRIMARY));
                    ui.label(Text::Caption.rich(lang.t("vinv.noise_help")).color(tk::TEXT_MUTED));
                    let marks: Vec<(usize, egui::Color32)> = r.noise_jumps.iter().map(|&n| (n, tk::DANGER)).collect();
                    if let Some(f) = curve(ui, &r.noise, &marks, current) {
                        jump = Some(f);
                    }
                    line(ui, r.noise_jumps.is_empty(), lang.tf("vinv.noise_jumps", &[("count", &r.noise_jumps.len().to_string())]));
                    frame_links(ui, &lang, &r.noise_jumps, &mut jump);
                });
            }
            // Métadonnées du fichier vidéo (encodeur, date, appareil, lieu…).
            if !app.video.metadata.is_empty() {
                ui_kit::card(ui, |ui| {
                    ui.label(Text::Heading.rich(lang.t("vinv.metadata")).color(tk::TEXT_PRIMARY));
                    for (k, v) in &app.video.metadata {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(Text::Label.rich(k).color(tk::TEXT_SECONDARY));
                            ui.add(egui::Label::new(Text::Body.rich(v).color(tk::TEXT_PRIMARY)).wrap());
                        });
                    }
                });
            }
        });
    });
    if let Some(f) = jump {
        app.video.player.frame = f;
        app.video.player.playing = false;
    }
    if to_image_inv {
        if let Some(img) = app.video.clip.as_ref().and_then(|c| c.frames.get(app.video.player.frame)).map(|f| f.image.as_ref().clone()) {
            super::video::frame_to_editor(app, &img);
            app.section = crate::app::Section::Investigation;
        }
    }
}

#[cfg(test)]
pub fn start_for_tests(app: &mut App) {
    start(app);
}
