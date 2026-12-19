//! Page « Révélateur » : amplifie les mouvements et les variations de couleur invisibles à
//! l'œil (vibration d'une machine, respiration, pouls), par bande de fréquences.
//!
//! Le spectre des mouvements du clip aide à choisir la bande : un pic marqué (machine qui
//! tourne, battement) se lit directement en hertz. Le calcul tourne en arrière-plan ; le
//! résultat se lit à côté de l'original, s'exporte, ou remplace le clip.

use crate::app::App;
use crate::video::magnify::{self, Mode, Params};
use crate::video::Clip;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

pub struct State {
    pub params: Params,
    spectrum: Option<Vec<(f32, f32)>>,
    pulse: Option<Option<(f32, f32)>>,
    progress: Arc<AtomicU64>,
    rx: Option<Receiver<Clip>>,
    result: Option<Clip>,
    result_rev: u64,
    player: super::video::Player,
    /// Montrer le résultat (sinon l'original) dans le lecteur.
    show_result: bool,
}

impl Default for State {
    fn default() -> Self {
        State { params: Params::PULSE, spectrum: None, pulse: None, progress: Arc::new(AtomicU64::new(0)), rx: None, result: None, result_rev: 0, player: Default::default(), show_result: true }
    }
}

pub fn running(app: &App) -> bool {
    app.video.revealer.rx.is_some()
}

pub fn poll(app: &mut App) {
    let st = &mut app.video.revealer;
    if let Some(c) = st.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        st.result = Some(c);
        st.result_rev += 1;
        st.rx = None;
        st.show_result = true;
    }
}

fn start(app: &mut App) {
    let Some(clip) = app.video.clip.clone() else { return };
    let (p, progress) = (app.video.revealer.params, app.video.revealer.progress.clone());
    progress.store(0, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let out = magnify::magnify(&clip, &p, &|f| progress.store((f * 1000.0) as u64, Ordering::Relaxed));
        let _ = tx.send(out);
    });
    app.video.revealer.rx = Some(rx);
}

/// Spectre des mouvements (puissance par fréquence), bande choisie surlignée. Un clic
/// centre la bande sur la fréquence cliquée.
fn spectrum_plot(ui: &mut egui::Ui, spec: &[(f32, f32)], p: &mut Params) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 110.0), egui::Sense::click());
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
        let half = ((p.high_hz - p.low_hz) / 2.0).max(0.1);
        p.low_hz = (f - half).max(0.05);
        p.high_hz = (f + half).min(fmax);
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if super::video::empty_or_loading(app, ui) {
        return;
    }
    super::video::header(app, ui);
    let lang = app.lang.clone();
    ui.label(Text::Body.rich(lang.t("rev.intro")).color(tk::TEXT_SECONDARY));
    let Some(clip) = app.video.clip.clone() else { return };
    let nyquist = clip.fps() / 2.0;
    let st = &mut app.video.revealer;
    if st.spectrum.is_none() {
        st.spectrum = Some(magnify::motion_spectrum(&clip));
        st.pulse = Some(magnify::pulse_bpm(&clip));
    }
    let mut action = None;
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        egui::ScrollArea::vertical().id_salt("rev_left").show(ui, |ui| {
            ui_kit::card(ui, |ui| {
                ui.label(Text::Heading.rich(lang.t("rev.presets")).color(tk::TEXT_PRIMARY));
                ui.horizontal_wrapped(|ui| {
                    for (preset, key) in [(Params::PULSE, "rev.pulse"), (Params::BREATHING, "rev.breathing"), (Params::VIBRATION, "rev.vibration")] {
                        if ui_kit::button(ui, &lang.t(key), ButtonKind::Secondary).clicked() {
                            st.params = preset;
                            st.params.high_hz = st.params.high_hz.min(nyquist);
                            st.params.low_hz = st.params.low_hz.min(st.params.high_hz * 0.9);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.mode")).color(tk::TEXT_SECONDARY));
                    ui.selectable_value(&mut st.params.mode, Mode::Color, Text::Label.rich(lang.t("rev.mode_color")));
                    ui.selectable_value(&mut st.params.mode, Mode::Motion, Text::Label.rich(lang.t("rev.mode_motion")));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.band")).color(tk::TEXT_SECONDARY));
                    ui.add(egui::DragValue::new(&mut st.params.low_hz).range(0.05..=nyquist).speed(0.05).suffix(" Hz"));
                    ui.label("–");
                    ui.add(egui::DragValue::new(&mut st.params.high_hz).range(0.1..=nyquist).speed(0.05).suffix(" Hz"));
                    if st.params.low_hz >= st.params.high_hz {
                        st.params.low_hz = st.params.high_hz * 0.8;
                    }
                });
                ui.label(Text::Caption.rich(lang.tf("rev.nyquist", &[("max", &format!("{nyquist:.1}"))])).color(tk::TEXT_MUTED));
                ui.horizontal(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.amplify")).color(tk::TEXT_SECONDARY));
                    ui.add(egui::Slider::new(&mut st.params.amplify, 1.0..=150.0).logarithmic(true).suffix(" ×"));
                });
                ui.horizontal(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.levels")).color(tk::TEXT_SECONDARY));
                    ui.add(egui::Slider::new(&mut st.params.levels, 1..=6));
                });
            });
            ui_kit::card(ui, |ui| {
                ui.label(Text::Heading.rich(lang.t("rev.spectrum")).color(tk::TEXT_PRIMARY));
                ui.label(Text::Caption.rich(lang.t("rev.spectrum_help")).color(tk::TEXT_MUTED));
                if let Some(spec) = st.spectrum.as_ref() {
                    spectrum_plot(ui, spec, &mut st.params);
                    if let Some((f, strength)) = magnify::dominant(spec, 0.1, nyquist) {
                        ui.label(Text::Body.rich(lang.tf("rev.peak", &[("hz", &format!("{f:.2}")), ("rpm", &format!("{:.0}", f * 60.0)), ("strength", &format!("{strength:.1}"))])).color(tk::TEXT_PRIMARY));
                    }
                }
                match st.pulse.flatten() {
                    Some((bpm, _)) => {
                        ui.label(Text::BodyStrong.rich(lang.tf("rev.bpm", &[("bpm", &format!("{bpm:.0}"))])).color(tk::DANGER));
                    }
                    None => {
                        ui.label(Text::Caption.rich(lang.t("rev.no_bpm")).color(tk::TEXT_MUTED));
                    }
                }
            });
            let busy = st.rx.is_some();
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    if ui_kit::button_icon(ui, ph::WAVEFORM, &lang.t("rev.run"), ButtonKind::Primary).clicked() {
                        action = Some(0);
                    }
                });
                if busy {
                    let done = st.progress.load(Ordering::Relaxed) as f32 / 1000.0;
                    ui.add(egui::ProgressBar::new(done).show_percentage().desired_width(160.0));
                }
            });
            if st.result.is_some() {
                ui.horizontal_wrapped(|ui| {
                    if ui_kit::button_icon(ui, ph::CHECK, &lang.t("rev.keep"), ButtonKind::Secondary).on_hover_text(lang.t("rev.keep_tip")).clicked() {
                        action = Some(1);
                    }
                    if ui_kit::button_icon(ui, ph::GIF, &lang.t("video.export_gif"), ButtonKind::Secondary).clicked() {
                        action = Some(2);
                    }
                });
            }
        });
        // Lecteur : résultat ou original.
        let ui = &mut cols[1];
        if st.result.is_some() {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.show_result, true, Text::Label.rich(lang.t("rev.amplified")));
                ui.selectable_value(&mut st.show_result, false, Text::Label.rich(lang.t("rev.original")));
            });
        }
        let (shown, rev) = match (&st.result, st.show_result) {
            (Some(r), true) => (r, st.result_rev + 1_000_000),
            _ => (&clip, app.video.revision),
        };
        super::video::player(ui, "revealer", shown, rev, &mut st.player, 420.0);
    });
    match action {
        Some(0) => start(app),
        Some(1) => {
            if let Some(r) = app.video.revealer.result.take() {
                let (path, meta) = (app.video.path.clone(), app.video.metadata.clone());
                super::video::set_clip(app, r, path, meta, false);
                app.toasts.push(Tone::Success, lang.t("rev.kept"), String::new());
            }
        }
        Some(2) => {
            let Some(path) = app.file_dialog().add_filter("GIF", &["gif"]).set_file_name(concat!("revealed", ".gif")).save_file() else { return };
            let res = app.video.revealer.result.as_ref().map(crate::video::encode_gif).unwrap_or(Err(String::new()));
            match res.and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
                Ok(()) => {
                    app.toasts.push(Tone::Success, lang.t("file.saved"), String::new());
                }
                Err(e) => {
                    app.toasts.push(Tone::Error, lang.t("file.save_failed"), e);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
pub fn start_for_tests(app: &mut App) {
    start(app);
}

#[cfg(test)]
pub fn has_result(app: &App) -> bool {
    app.video.revealer.result.is_some()
}
