//! Page « Révélateur » : amplifie les mouvements et les variations de couleur invisibles à
//! l'œil (vibration d'une machine, respiration, pouls), par bande de fréquences.
//!
//! - **Aperçu en direct** : chaque réglage relance seul un calcul rapide sur une copie
//!   réduite du passage choisi (pas de bouton à cliquer) ; « Pleine qualité » calcule le
//!   résultat à garder ou à exporter.
//! - **Sujet** : tracé sur l'image puis suivi d'une image à l'autre, ou détecté par l'IA
//!   de détourage image par image. L'amplification reste sur le sujet même s'il bouge ;
//!   le reste peut rester tel quel, être assombri, passer en gris, ou être remplacé par
//!   une couleur (fond retiré).
//! - Le **spectre des mouvements** (du sujet, s'il y en a un) aide à choisir la bande :
//!   un pic marqué (machine qui tourne, battement) se lit en hertz et en tours par minute.

use crate::app::App;
use crate::video::magnify::{self, Mode, Outside, Params};
use crate::video::{presets, track, Clip};
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

/// Largeur des images de l'aperçu en direct (rapide).
const PREVIEW_WIDTH: u32 = 220;
/// Images au plus dans l'aperçu (passage long : début seulement).
const PREVIEW_FRAMES: usize = 300;
/// Délai sans changement avant de relancer l'aperçu (secondes).
const PREVIEW_DELAY: f64 = 0.25;

/// D'où vient le sujet.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Subject {
    /// Rectangle tracé sur l'image `frame`, suivi ensuite.
    Rect { frame: usize, rect: track::Rect },
    /// Détouré par l'IA, image par image.
    Ai,
}

/// Choix pour l'image hors du sujet (index de `OUTSIDE`).
const OUTSIDE: [&str; 4] = ["rev.out_keep", "rev.out_darken", "rev.out_gray", "rev.out_color"];

pub struct State {
    pub params: Params,
    outside: usize,
    outside_color: [u8; 3],
    subject: Option<Subject>,
    /// Tracé du sujet en cours (coin de départ en pixels de l'image).
    drawing: Option<(f32, f32)>,
    draw_mode: bool,
    /// Masques du sujet pour le passage (taille des images), et leur calcul en cours.
    masks: Option<Arc<Vec<image::GrayImage>>>,
    masks_rx: Option<Receiver<Result<Vec<image::GrayImage>, String>>>,
    masks_progress: Arc<AtomicU64>,
    /// Révision des masques (l'aperçu se refait quand elle change).
    masks_rev: u64,
    spectrum: Option<Vec<(f32, f32)>>,
    pulse: Option<Option<(f32, f32)>>,
    spectrum_key: Option<(u64, (usize, usize), u64)>,
    /// Aperçu en direct : réglages demandés, dernier changement, calcul en cours, résultat.
    preview_key: Option<PreviewKey>,
    preview_changed: f64,
    preview_rx: Option<(PreviewKey, Receiver<Clip>)>,
    preview: Option<(PreviewKey, Clip)>,
    /// Augmente à chaque nouvel aperçu (le lecteur refait son image).
    preview_rev: u64,
    preview_player: super::video::Player,
    /// Calcul en pleine qualité.
    progress: Arc<AtomicU64>,
    rx: Option<Receiver<Clip>>,
    result: Option<Clip>,
    result_rev: u64,
    player: super::video::Player,
    /// Ce que montre le lecteur de droite : 0 aperçu, 1 original, 2 pleine qualité.
    show: usize,
}

/// Ce dont dépend l'aperçu : il est refait quand l'un change.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PreviewKey {
    params: Params,
    outside: usize,
    color: [u8; 3],
    masks_rev: u64,
    span: (usize, usize),
    clip_rev: u64,
}

impl Default for State {
    fn default() -> Self {
        State {
            params: Params::PULSE,
            outside: 0,
            outside_color: [0, 177, 64],
            subject: None,
            drawing: None,
            draw_mode: false,
            masks: None,
            masks_rx: None,
            masks_progress: Arc::new(AtomicU64::new(0)),
            masks_rev: 0,
            spectrum: None,
            pulse: None,
            spectrum_key: None,
            preview_key: None,
            preview_changed: 0.0,
            preview_rx: None,
            preview: None,
            preview_rev: 0,
            preview_player: Default::default(),
            progress: Arc::new(AtomicU64::new(0)),
            rx: None,
            result: None,
            result_rev: 0,
            player: Default::default(),
            show: 0,
        }
    }
}

impl State {
    fn outside(&self) -> Outside {
        match self.outside {
            1 => Outside::Darken,
            2 => Outside::Gray,
            3 => Outside::Color(self.outside_color),
            _ => Outside::Keep,
        }
    }
}

pub fn running(app: &App) -> bool {
    let st = &app.video.revealer;
    st.rx.is_some() || st.preview_rx.is_some() || st.masks_rx.is_some()
}

/// Résultat en pleine qualité (export).
pub fn result(app: &App) -> Option<&Clip> {
    app.video.revealer.result.as_ref()
}

pub fn poll(app: &mut App) {
    let st = &mut app.video.revealer;
    if let Some(c) = st.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        st.result = Some(c);
        st.result_rev += 1;
        st.rx = None;
        st.show = 2;
    }
    if let Some(c) = st.preview_rx.as_ref().and_then(|(_, rx)| rx.try_recv().ok()) {
        if let Some((key, _)) = st.preview_rx.take() {
            st.preview = Some((key, c));
            st.preview_rev += 1;
        }
    }
    if let Some(r) = st.masks_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        st.masks_rx = None;
        match r {
            Ok(m) => {
                st.masks = Some(Arc::new(m));
                st.masks_rev += 1;
            }
            Err(e) => {
                app.toasts.push(Tone::Error, app.lang.t("rev.subject_failed"), e);
            }
        }
    }
}

/// Passage choisi dans le lecteur de la vidéo (tout le clip sinon).
fn span(app: &App) -> Option<(usize, usize)> {
    app.video.clip.as_ref().map(|c| app.video.player.span(c.len()))
}

/// Calcule les masques du sujet pour le passage (en arrière-plan).
fn start_masks(app: &mut App) {
    let (Some(clip), Some((a, b)), Some(subject)) = (app.video.clip.clone(), span(app), app.video.revealer.subject) else { return };
    let part = clip.slice(a, b);
    let progress = app.video.revealer.masks_progress.clone();
    progress.store(0, Ordering::Relaxed);
    let model = crate::matting::model_path(&app.work_dir, &crate::matting::U2NETP);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (w, h) = part.size();
        let r = match subject {
            Subject::Rect { frame, rect } => {
                let path = track::track(&part, frame.saturating_sub(a).min(part.len().saturating_sub(1)), rect);
                let feather = (w.min(h) as f32 / 40.0).max(2.0);
                Ok(path.into_iter().map(|r| track::rect_mask(w, h, r, feather)).collect())
            }
            Subject::Ai => crate::matting::Matter::load(&model, &crate::matting::U2NETP).and_then(|m| {
                part.frames
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        progress.store(((i + 1) * 1000 / part.len().max(1)) as u64, Ordering::Relaxed);
                        m.mask(&f.image)
                    })
                    .collect()
            }),
        };
        let _ = tx.send(r);
    });
    let st = &mut app.video.revealer;
    st.masks_rx = Some(rx);
    st.masks = None;
}

/// Masques réduits à la taille de l'aperçu.
fn small_masks(masks: &[image::GrayImage], w: u32, h: u32, n: usize) -> Vec<image::GrayImage> {
    masks.iter().take(n).map(|m| image::imageops::resize(m, w, h, image::imageops::FilterType::Triangle)).collect()
}

/// Relance l'aperçu en direct quand les réglages ont changé et sont stables.
fn update_preview(app: &mut App, now: f64) {
    let (Some(clip), Some(sp)) = (app.video.clip.as_ref(), span(app)) else { return };
    let st = &mut app.video.revealer;
    let key = PreviewKey { params: st.params, outside: st.outside, color: st.outside_color, masks_rev: st.masks_rev, span: sp, clip_rev: app.video.revision };
    if st.preview_key != Some(key) {
        st.preview_key = Some(key);
        st.preview_changed = now;
    }
    let done = st.preview.as_ref().is_some_and(|(k, _)| *k == key) || st.preview_rx.as_ref().is_some_and(|(k, _)| *k == key);
    if done || st.preview_rx.is_some() || now - st.preview_changed < PREVIEW_DELAY || st.masks_rx.is_some() {
        return;
    }
    // Copie réduite du passage (début seulement s'il est long).
    let (a, b) = sp;
    let b = b.min(a + PREVIEW_FRAMES - 1);
    let (w, h) = clip.size();
    let pw = w.min(PREVIEW_WIDTH).max(1);
    let ph = ((h as u64 * pw as u64) / w.max(1) as u64).max(1) as u32;
    let mut part = clip.slice(a, b);
    for f in &mut part.frames {
        f.image = Arc::new(image::imageops::resize(f.image.as_ref(), pw, ph, image::imageops::FilterType::Triangle));
    }
    let masks = st.masks.as_ref().map(|m| small_masks(m, pw, ph, part.len()));
    let (p, outside) = (st.params, st.outside());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(magnify::magnify_masked(&part, &p, masks.as_deref(), outside, &|_| {}));
    });
    st.preview_rx = Some((key, rx));
}

/// Calcul en pleine qualité du passage choisi.
fn start(app: &mut App) {
    let (Some(clip), Some((a, b))) = (app.video.clip.clone(), span(app)) else { return };
    let st = &app.video.revealer;
    let (p, outside, masks, progress) = (st.params, st.outside(), st.masks.clone(), st.progress.clone());
    progress.store(0, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let part = clip.slice(a, b);
        let out = magnify::magnify_masked(&part, &p, masks.as_deref().map(|m| m.as_slice()), outside, &|f| progress.store((f * 1000.0) as u64, Ordering::Relaxed));
        let _ = tx.send(out);
    });
    app.video.revealer.rx = Some(rx);
}

/// Spectre et pouls du passage, mesurés sur le sujet s'il y en a un (rectangle suivi).
fn update_spectrum(app: &mut App) {
    let (Some(clip), Some((a, b))) = (app.video.clip.as_ref(), span(app)) else { return };
    let st = &mut app.video.revealer;
    let key = (app.video.revision, (a, b), st.masks_rev);
    if st.spectrum_key == Some(key) {
        return;
    }
    st.spectrum_key = Some(key);
    let mut part = clip.slice(a, b);
    // Sujet : la mesure ne regarde que lui (image hors sujet mise à zéro).
    if let Some(masks) = st.masks.as_ref() {
        for (f, m) in part.frames.iter_mut().zip(masks.iter()) {
            if m.dimensions() == f.image.dimensions() {
                let mut img = f.image.as_ref().clone();
                for (px, mv) in img.pixels_mut().zip(m.pixels()) {
                    if mv[0] < 128 {
                        *px = image::Rgba([0, 0, 0, 255]);
                    }
                }
                f.image = Arc::new(img);
            }
        }
    }
    st.spectrum = Some(magnify::motion_spectrum(&part));
    st.pulse = Some(magnify::pulse_bpm(&part));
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
        let half = ((p.high_hz - p.low_hz) / 2.0).max(0.05);
        p.low_hz = (f - half).max(0.02);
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
    let now = ui.input(|i| i.time);
    update_spectrum(app);
    update_preview(app, now);
    let Some(clip) = app.video.clip.clone() else { return };
    let fps = clip.fps();
    let nyquist = fps / 2.0;
    let backdrop = (app.tools.backdrop, app.tools.backdrop_color);
    let mut action = None;
    let model = crate::matting::installed(&app.work_dir, &crate::matting::U2NETP);
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        let st = &mut app.video.revealer;
        egui::ScrollArea::vertical().id_salt("rev_left").show(ui, |ui| {
            // Réglages tout prêts.
            ui_kit::card(ui, |ui| {
                ui.label(Text::Heading.rich(lang.t("rev.presets")).color(tk::TEXT_PRIMARY));
                ui.horizontal_wrapped(|ui| {
                    for preset in presets::ALL {
                        let fits = presets::fits(&preset.params, fps);
                        let tip = if fits {
                            lang.tf("rev.preset_band", &[("low", &format!("{:.2}", preset.params.low_hz)), ("high", &format!("{:.1}", preset.params.high_hz))])
                        } else {
                            // Trop rapide pour la caméra : le mouvement apparaîtra replié.
                            let mid = (preset.params.low_hz + preset.params.high_hz) / 2.0;
                            lang.tf("rev.preset_too_fast", &[("fps", &format!("{:.0}", presets::needed_fps(&preset.params))), ("have", &format!("{fps:.0}")), ("real", &format!("{mid:.0}")), ("seen", &format!("{:.1}", presets::aliased(mid, fps)))])
                        };
                        let kind = if fits { ButtonKind::Secondary } else { ButtonKind::Quiet };
                        if ui_kit::button(ui, &lang.t(preset.key), kind).on_hover_text(tip).clicked() {
                            let gray = st.params.grayscale;
                            st.params = Params { grayscale: gray, ..preset.params };
                        }
                    }
                });
                ui.label(Text::Caption.rich(lang.tf("rev.nyquist", &[("max", &format!("{nyquist:.1}")), ("fps", &format!("{fps:.1}"))])).color(tk::TEXT_MUTED));
            });
            // Réglages fins : chacun met à jour l'aperçu tout seul.
            ui_kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.mode")).color(tk::TEXT_SECONDARY));
                    ui.selectable_value(&mut st.params.mode, Mode::Color, Text::Label.rich(lang.t("rev.mode_color")));
                    ui.selectable_value(&mut st.params.mode, Mode::Motion, Text::Label.rich(lang.t("rev.mode_motion")));
                    ui.checkbox(&mut st.params.grayscale, Text::Label.rich(lang.t("rev.grayscale")));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.band")).color(tk::TEXT_SECONDARY));
                    ui.add(egui::DragValue::new(&mut st.params.low_hz).range(0.01..=nyquist.max(0.02)).speed(0.02).suffix(" Hz"));
                    ui.label("–");
                    ui.add(egui::DragValue::new(&mut st.params.high_hz).range(0.02..=nyquist.max(0.03)).speed(0.02).suffix(" Hz"));
                    ui.label(Text::Caption.rich(format!("({:.0}–{:.0} /min)", st.params.low_hz * 60.0, st.params.high_hz * 60.0)).color(tk::TEXT_MUTED));
                    if st.params.low_hz >= st.params.high_hz {
                        st.params.low_hz = st.params.high_hz * 0.8;
                    }
                });
                if st.params.high_hz > nyquist {
                    ui.label(Text::Caption.rich(lang.tf("rev.aliasing", &[("fps", &format!("{:.0}", presets::needed_fps(&st.params)))])).color(tk::WARNING));
                }
                ui.horizontal(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.amplify")).color(tk::TEXT_SECONDARY));
                    ui.add(egui::Slider::new(&mut st.params.amplify, 1.0..=500.0).logarithmic(true).suffix(" ×"));
                });
                ui.horizontal(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.levels")).color(tk::TEXT_SECONDARY));
                    ui.add(egui::Slider::new(&mut st.params.levels, 1..=6));
                });
            });
            // Sujet.
            ui_kit::card(ui, |ui| {
                ui.label(Text::Heading.rich(lang.t("rev.subject")).color(tk::TEXT_PRIMARY));
                ui.label(Text::Caption.rich(lang.t("rev.subject_help")).color(tk::TEXT_MUTED));
                ui.horizontal_wrapped(|ui| {
                    let label = if st.draw_mode { lang.t("rev.subject_drawing") } else { lang.t("rev.subject_draw") };
                    if ui_kit::button_icon(ui, ph::SELECTION, &label, ButtonKind::Secondary).clicked() {
                        st.draw_mode = !st.draw_mode;
                    }
                    ui.add_enabled_ui(model, |ui| {
                        if ui_kit::button_icon(ui, ph::MAGIC_WAND, &lang.t("rev.subject_ai"), ButtonKind::Secondary).on_hover_text(lang.t(if model { "rev.subject_ai_tip" } else { "rev.subject_ai_missing" })).clicked() {
                            action = Some(Act::SubjectAi);
                        }
                    });
                    if st.subject.is_some() && ui_kit::button(ui, &lang.t("rev.subject_clear"), ButtonKind::Quiet).clicked() {
                        action = Some(Act::ClearSubject);
                    }
                });
                if st.masks_rx.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let done = st.masks_progress.load(Ordering::Relaxed) as f32 / 1000.0;
                        ui.add(egui::ProgressBar::new(done).show_percentage().desired_width(160.0));
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(Text::Label.rich(lang.t("rev.outside")).color(tk::TEXT_SECONDARY));
                    let labels: Vec<String> = OUTSIDE.iter().map(|k| lang.t(k)).collect();
                    ui_kit::select(ui, "rev_outside", &mut st.outside, &labels);
                    if st.outside == 3 {
                        let mut c = [st.outside_color[0], st.outside_color[1], st.outside_color[2], 255];
                        super::tools::color_fields(ui, "rev_out", &mut c, &lang.t("rev.out_color"));
                        st.outside_color = [c[0], c[1], c[2]];
                    }
                });
            });
            // Spectre et pouls.
            ui_kit::card(ui, |ui| {
                ui.label(Text::Heading.rich(lang.t("rev.spectrum")).color(tk::TEXT_PRIMARY));
                ui.label(Text::Caption.rich(lang.t("rev.spectrum_help")).color(tk::TEXT_MUTED));
                if let Some(spec) = st.spectrum.as_ref() {
                    spectrum_plot(ui, spec, &mut st.params);
                    if let Some((f, strength)) = magnify::dominant(spec, 0.05, nyquist) {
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
            // Pleine qualité, garder.
            let busy = st.rx.is_some();
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    if ui_kit::button_icon(ui, ph::WAVEFORM, &lang.t("rev.run"), ButtonKind::Primary).on_hover_text(lang.t("rev.run_tip")).clicked() {
                        action = Some(Act::Full);
                    }
                });
                if busy {
                    let done = st.progress.load(Ordering::Relaxed) as f32 / 1000.0;
                    ui.add(egui::ProgressBar::new(done).show_percentage().desired_width(160.0));
                }
                if st.result.is_some() && ui_kit::button_icon(ui, ph::CHECK, &lang.t("rev.keep"), ButtonKind::Secondary).on_hover_text(lang.t("rev.keep_tip")).clicked() {
                    action = Some(Act::Keep);
                }
            });
        });
        // Lecteur : aperçu en direct, original ou pleine qualité ; tracé du sujet.
        let ui = &mut cols[1];
        let st = &mut app.video.revealer;
        ui.horizontal(|ui| {
            for (i, key) in ["rev.preview", "rev.original", "rev.amplified"].iter().enumerate() {
                let enabled = i != 2 || st.result.is_some();
                ui.add_enabled_ui(enabled, |ui| {
                    ui.selectable_value(&mut st.show, i, Text::Label.rich(lang.t(key)));
                });
            }
            if st.preview_rx.is_some() {
                ui.spinner();
            }
        });
        let (sa, _) = app.video.player.span(clip.len());
        let rect = match (st.show, &st.preview, &st.result) {
            (0, Some((_, prev)), _) => super::video::player(ui, "rev_preview", prev, st.preview_rev, &mut st.preview_player, 380.0, None, backdrop),
            (2, _, Some(r)) => super::video::player(ui, "rev_result", r, st.result_rev + 1_000_000, &mut st.player, 380.0, None, backdrop),
            _ => super::video::player(ui, "rev_original", &clip, app.video.revision, &mut app.video.player, 380.0, None, backdrop),
        };
        // Tracé du sujet sur l'image affichée (coordonnées ramenées à l'image d'origine).
        let (w, h) = clip.size();
        if st.draw_mode && rect.is_positive() {
            let resp = ui.interact(rect, ui.id().with("rev_subject_draw"), egui::Sense::drag());
            let to_img = |p: egui::Pos2| (((p.x - rect.left()) / rect.width() * w as f32).clamp(0.0, w as f32), ((p.y - rect.top()) / rect.height() * h as f32).clamp(0.0, h as f32));
            if resp.drag_started() {
                st.drawing = resp.interact_pointer_pos().map(to_img);
            }
            if let (Some(a), Some(p)) = (st.drawing, resp.interact_pointer_pos()) {
                let b = to_img(p);
                let r = egui::Rect::from_two_pos(rect.min + egui::vec2(a.0 / w as f32 * rect.width(), a.1 / h as f32 * rect.height()), p);
                ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(2.0, tk::WARNING), egui::StrokeKind::Middle);
                if resp.drag_stopped() {
                    let (x0, y0, x1, y1) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
                    if x1 - x0 > 4.0 && y1 - y0 > 4.0 {
                        let frame = if st.show == 1 { app.video.player.frame } else { sa };
                        st.subject = Some(Subject::Rect { frame, rect: (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32) });
                        action = Some(Act::Masks);
                    }
                    st.drawing = None;
                    st.draw_mode = false;
                }
            }
        }
        // Sujet suivi : son cadre sur l'image originale.
        if st.show == 1 {
            if let Some(m) = st.masks.as_ref().and_then(|m| m.get(app.video.player.frame.saturating_sub(sa))) {
                if let Some((bx, by, bw, bh)) = crate::selection::bounds(m) {
                    let k = rect.width() / w as f32;
                    let r = egui::Rect::from_min_size(rect.min + egui::vec2(bx as f32 * k, by as f32 * k), egui::vec2(bw as f32 * k, bh as f32 * k));
                    ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(2.0, tk::ACCENT_TEAL), egui::StrokeKind::Outside);
                }
            }
        }
        super::video::export_row(app, ui, super::video::ExportSource::Revealed);
    });
    match action {
        Some(Act::Full) => start(app),
        Some(Act::Masks) => start_masks(app),
        Some(Act::SubjectAi) => {
            app.video.revealer.subject = Some(Subject::Ai);
            start_masks(app);
        }
        Some(Act::ClearSubject) => {
            let st = &mut app.video.revealer;
            st.subject = None;
            st.masks = None;
            st.masks_rev += 1;
        }
        Some(Act::Keep) => {
            if let Some(r) = app.video.revealer.result.take() {
                let (path, meta) = (app.video.path.clone(), app.video.metadata.clone());
                super::video::set_clip(app, r, path, meta, false);
                app.toasts.push(Tone::Success, lang.t("rev.kept"), String::new());
            }
        }
        None => {}
    }
}

#[derive(Clone, Copy)]
enum Act {
    Full,
    Masks,
    SubjectAi,
    ClearSubject,
    Keep,
}

#[cfg(test)]
pub fn start_for_tests(app: &mut App) {
    start(app);
}

#[cfg(test)]
pub fn has_result(app: &App) -> bool {
    app.video.revealer.result.is_some()
}

#[cfg(test)]
pub fn has_preview(app: &App) -> bool {
    app.video.revealer.preview.is_some()
}

/// Sujet rectangle posé directement (tests : le tracé à la souris est vérifié à part).
#[cfg(test)]
pub fn set_subject_for_tests(app: &mut App, rect: track::Rect) {
    app.video.revealer.subject = Some(Subject::Rect { frame: 0, rect });
    start_masks(app);
}

#[cfg(test)]
pub fn has_masks(app: &App) -> bool {
    app.video.revealer.masks.is_some()
}
