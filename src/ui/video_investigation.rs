//! Page « Enquête vidéo » : analyse image par image lancée en arrière-plan, courbes de la
//! différence entre images et du bruit, images dupliquées, coupures, rythme irrégulier,
//! carte du mouvement et métadonnées. Un clic sur une trouvaille amène le lecteur à
//! l'image concernée ; une image peut partir vers l'enquête image.
//!
//! Les vues d'enquête (bruit, niveau d'erreur JPEG, contours, spectre…) s'appliquent à la
//! vidéo pendant la lecture, image par image ; la vidéo filtrée et les mesures (CSV)
//! s'exportent.

use crate::app::App;
use crate::video::analysis::{self, Report};
use crate::forensics::views::View;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};
use std::sync::mpsc::{self, Receiver};

#[derive(Default)]
pub struct State {
    report: Option<Report>,
    rx: Option<Receiver<(Report, image::RgbaImage)>>,
    motion: Option<(image::RgbaImage, Option<egui::TextureHandle>)>,
    /// Vue d'enquête appliquée à chaque image pendant la lecture (`None` : vidéo d'origine).
    view: Option<View>,
}

/// Mesures image par image en CSV (tableur) : numéro, durée, différence avec l'image
/// précédente, bruit, et repères (répétée, coupure, saut de bruit).
pub fn report_csv(clip: &crate::video::Clip, r: &Report) -> String {
    let mut out = String::from("frame;time_s;duration_ms;difference;noise;duplicate;cut;noise_jump\n");
    let mut t = 0u64;
    for (i, f) in clip.frames.iter().enumerate() {
        let diff = if i == 0 { 0.0 } else { r.differences.get(i - 1).copied().unwrap_or(0.0) };
        let noise = r.noise.get(i).copied().unwrap_or(0.0);
        out.push_str(&format!(
            "{};{:.3};{};{:.5};{:.5};{};{};{}\n",
            i + 1,
            t as f64 / 1000.0,
            f.delay_ms,
            diff,
            noise,
            r.duplicates.contains(&i) as u8,
            r.cuts.contains(&i) as u8,
            r.noise_jumps.contains(&i) as u8
        ));
        t += f.delay_ms as u64;
    }
    out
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
    let backdrop = (app.tools.backdrop, app.tools.backdrop_color);
    ui.columns(2, |cols| {
        let rev = app.video.revision;
        // Vue d'enquête animée : appliquée à l'image en cours de lecture.
        cols[1].horizontal_wrapped(|ui| {
            ui.label(Text::Label.rich(lang.t("view.label")).color(tk::TEXT_SECONDARY));
            let mut labels = vec![lang.t("view.original")];
            labels.extend(View::ALL.iter().map(|v| lang.t(v.key())));
            let st = &mut app.video.investigation;
            let mut idx = st.view.and_then(|v| View::ALL.iter().position(|x| std::mem::discriminant(x) == std::mem::discriminant(&v))).map_or(0, |i| i + 1);
            if ui_kit::select(ui, "vinv_view", &mut idx, &labels) {
                st.view = if idx == 0 { None } else { Some(View::ALL[idx - 1]) };
            }
            super::tools::backdrop_picker(ui, &lang, &mut app.tools);
        });
        if let Some(v) = app.video.investigation.view {
            cols[1].label(Text::Caption.rich(lang.t(&format!("{}_help", v.key()))).color(tk::TEXT_MUTED));
        }
        if let Some(clip) = app.video.clip.as_ref() {
            super::video::player(&mut cols[1], "vinv", clip, rev, &mut app.video.player, 320.0, app.video.investigation.view, backdrop);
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
    // Export : vidéo (filtrée si une vue est choisie) et mesures.
    let src = match app.video.investigation.view {
        Some(v) => super::video::ExportSource::Filtered(v),
        None => super::video::ExportSource::Clip,
    };
    super::video::export_row(app, ui, src);
    if app.video.investigation.report.is_some() && ui_kit::button_icon(ui, ph::TABLE, &lang.t("vinv.export_csv"), ButtonKind::Secondary).clicked() {
        if let Some(path) = app.file_dialog().add_filter("CSV", &["csv"]).set_file_name(concat!("measures", ".csv")).save_file() {
            let csv = match (app.video.clip.as_ref(), app.video.investigation.report.as_ref()) {
                (Some(c), Some(r)) => report_csv(c, r),
                _ => String::new(),
            };
            match std::fs::write(&path, csv) {
                Ok(()) => {
                    app.toasts.push(Tone::Success, lang.t("file.saved"), path.display().to_string());
                }
                Err(e) => {
                    app.toasts.push(Tone::Error, lang.t("file.save_failed"), e.to_string());
                }
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_has_one_line_per_frame_with_marks() {
        let frames = (0..4).map(|i| crate::video::Frame { image: std::sync::Arc::new(image::RgbaImage::from_pixel(8, 8, image::Rgba([i * 40, 0, 0, 255]))), delay_ms: 40 }).collect();
        let clip = crate::video::Clip { frames };
        let r = Report { differences: vec![0.1, 0.0, 0.3], duplicates: vec![2], cuts: vec![3], noise: vec![0.01; 4], ..Default::default() };
        let csv = report_csv(&clip, &r);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 5, "en-tête + 4 images");
        assert_eq!(lines[3], "3;0.080;40;0.00000;0.01000;1;0;0", "image 3 répétée");
        assert!(lines[4].ends_with(";0;1;0"), "image 4 : coupure");
    }
}
