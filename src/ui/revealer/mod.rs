//! Page « Révélateur » (studio) : amplifie les mouvements et les variations de couleur
//! invisibles à l'œil (pouls, respiration, vibration d'une machine).
//!
//! Le studio guide en quatre étapes, à gauche, avec un grand lecteur à droite :
//! 1. **Quoi révéler** : réglage tout prêt (battement de cœur, respiration, moteur…).
//! 2. **Sujet** : visage ou personne (IA), objet désigné par des clics (IA), rectangle ;
//!    affiné au pinceau (ajouter / retirer). Rien n'est amplifié hors du sujet.
//! 3. **Isoler** : sujet immobilisé (stabilisation), scintillement de la lumière retiré,
//!    bande verrouillée sur le rythme cardiaque mesuré, fond gardé / assombri / gris /
//!    remplacé par une couleur.
//! 4. **Résultat** : pouls mesuré (onde, battements par minute au fil du temps, indice
//!    d'oxygène relatif et expérimental), aperçu en direct, pleine qualité, export.
//!
//! Les réglages fins (bande, gain, niveaux, spectre) restent dans « Avancé ». Chaque
//! changement relance seul un aperçu rapide sur une copie réduite du passage.

mod charts;
mod subject;

use crate::app::App;
use crate::video::magnify::{self, Mode, Outside, Params};
use crate::video::{isolate, presets, pulse, Clip};
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use subject::{Source, Tool};

/// Largeur des images de l'aperçu en direct (rapide).
const PREVIEW_WIDTH: u32 = 220;
/// Images au plus dans l'aperçu (passage long : début seulement).
const PREVIEW_FRAMES: usize = 300;
/// Délai sans changement avant de relancer l'aperçu (secondes).
const PREVIEW_DELAY: f64 = 0.25;
/// Demi-largeur de la bande verrouillée sur le rythme cardiaque (Hz, ± 9 battements/min).
const HEART_LOCK_HZ: f32 = 0.15;
/// Largeur de la colonne des étapes.
const STEPS_WIDTH: f32 = 340.0;

/// Choix pour l'image hors du sujet (index de `OUTSIDE`).
const OUTSIDE: [&str; 4] = ["rev.out_keep", "rev.out_darken", "rev.out_gray", "rev.out_color"];
/// Vues du lecteur.
const VIEWS: [&str; 3] = ["rev.original", "rev.preview", "rev.amplified"];
const VIEW_ORIGINAL: usize = 0;
const VIEW_PREVIEW: usize = 1;
const VIEW_FULL: usize = 2;

/// Mesures du passage : spectre des mouvements et pouls.
#[derive(Clone, Default)]
struct Measure {
    spectrum: Vec<(f32, f32)>,
    pulse: Option<pulse::Pulse>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct MeasureKey {
    clip_rev: u64,
    span: (usize, usize),
    subject_rev: u64,
    light: bool,
}

/// Ce dont dépend l'aperçu : il est refait quand l'un change.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PreviewKey {
    params: Params,
    outside: usize,
    color: [u8; 3],
    subject_rev: u64,
    opts: isolate::Options,
    span: (usize, usize),
    clip_rev: u64,
}

pub struct State {
    pub params: Params,
    /// Réglage tout prêt choisi (index de `presets::ALL`).
    preset: Option<usize>,
    outside: usize,
    outside_color: [u8; 3],
    opts: isolate::Options,
    /// Bande verrouillée sur le rythme cardiaque mesuré.
    lock_heart: bool,
    subject: subject::State,
    measure: Option<Measure>,
    measure_key: Option<MeasureKey>,
    measure_rx: Option<(MeasureKey, Receiver<Measure>)>,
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
    show: usize,
}

impl Default for State {
    fn default() -> Self {
        State {
            params: Params::PULSE,
            preset: None,
            outside: 0,
            outside_color: [0, 177, 64],
            opts: isolate::Options::default(),
            lock_heart: true,
            subject: Default::default(),
            measure: None,
            measure_key: None,
            measure_rx: None,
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
            show: VIEW_PREVIEW,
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

    /// Réglage tout prêt « battement de cœur » (couleur ou mouvement) choisi.
    fn heart(&self) -> bool {
        self.preset.is_some_and(|i| matches!(presets::ALL[i].key, "preset.heart_color" | "preset.pulse_motion"))
    }

    fn bpm(&self) -> Option<f64> {
        self.measure.as_ref().and_then(|m| m.pulse.as_ref()).map(|p| p.bpm)
    }

    /// Réglages réellement appliqués : bande resserrée sur le pouls mesuré si demandé.
    fn effective(&self, fps: f32) -> Params {
        let mut p = self.params;
        if self.heart() && self.lock_heart {
            if let Some(bpm) = self.bpm() {
                let f = (bpm / 60.0) as f32;
                p.low_hz = (f - HEART_LOCK_HZ).max(0.3);
                p.high_hz = (f + HEART_LOCK_HZ).min(fps / 2.0 - 0.01).max(p.low_hz + 0.05);
            }
        }
        p
    }

    /// Étape en cours (indicateur du haut).
    fn step(&self) -> usize {
        if self.preset.is_none() {
            0
        } else if self.subject.busy() || self.subject.waiting_for_user() || (self.subject.source != Source::Whole && self.subject.subject.is_none()) {
            1
        } else if self.preview.is_none() {
            2
        } else {
            3
        }
    }
}

pub fn running(app: &App) -> bool {
    let st = &app.video.revealer;
    st.rx.is_some() || st.preview_rx.is_some() || st.subject.busy() || st.measure_rx.is_some() || app.ai.busy()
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
        st.show = VIEW_FULL;
    }
    if let Some(c) = st.preview_rx.as_ref().and_then(|(_, rx)| rx.try_recv().ok()) {
        if let Some((key, _)) = st.preview_rx.take() {
            st.preview = Some((key, c));
            st.preview_rev += 1;
        }
    }
    if let Some(m) = st.measure_rx.as_ref().and_then(|(_, rx)| rx.try_recv().ok()) {
        if let Some((key, _)) = st.measure_rx.take() {
            if st.measure_key == Some(key) {
                st.measure = Some(m);
            }
        }
    }
    if let Some(e) = subject::poll(&mut st.subject) {
        app.toasts.push(Tone::Error, app.lang.t("rev.subject_failed"), e);
    }
}

/// Passage choisi dans le lecteur de la vidéo (tout le clip sinon).
fn span(app: &App) -> Option<(usize, usize)> {
    app.video.clip.as_ref().map(|c| app.video.player.span(c.len()))
}

/// Sujet à jour (calcul relancé si la source, le passage ou la vidéo ont changé).
fn update_subject(app: &mut App) {
    let (Some(clip), Some(sp)) = (app.video.clip.clone(), span(app)) else { return };
    let source = app.video.revealer.subject.source;
    let ready = subject::models_ready(&mut app.ai, &app.work_dir, source);
    let env = subject::Env { work_dir: app.work_dir.clone(), device: app.settings.ai_device, clip_rev: app.video.revision };
    subject::update(&mut app.video.revealer.subject, &clip, sp, &env, ready);
}

/// Spectre et pouls du passage, mesurés sur le sujet (en arrière-plan).
fn update_measure(app: &mut App) {
    let (Some(clip), Some((a, b))) = (app.video.clip.as_ref(), span(app)) else { return };
    let st = &mut app.video.revealer;
    let key = MeasureKey { clip_rev: app.video.revision, span: (a, b), subject_rev: st.subject.rev, light: st.opts.light };
    if st.measure_key == Some(key) || st.measure_rx.is_some() || st.subject.busy() {
        return;
    }
    st.measure_key = Some(key);
    let part = clip.slice(a, b);
    let masks = st.subject.subject.as_ref().filter(|s| s.masks.len() == part.len()).map(|s| isolate::final_masks(s, st.subject.strokes.as_ref()));
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (w, h) = part.size();
        // Spectre : seulement le sujet (le reste mis à zéro).
        let mut only = part.clone();
        if let Some(masks) = masks.as_ref() {
            for (f, m) in only.frames.iter_mut().zip(masks) {
                let mut img = f.image.as_ref().clone();
                for (px, mv) in img.pixels_mut().zip(m.pixels()) {
                    if mv[0] < 128 {
                        *px = image::Rgba([0, 0, 0, 255]);
                    }
                }
                f.image = Arc::new(img);
            }
        }
        let spectrum = magnify::motion_spectrum(&only);
        let whole = vec![image::GrayImage::from_pixel(w, h, image::Luma([255])); if masks.is_some() { 0 } else { part.len() }];
        let subject_masks = masks.as_deref().unwrap_or(&whole);
        let reference = masks.as_ref().filter(|_| key.light).map(|m| pulse::background_of(m));
        let pulse = pulse::analyze(&part, subject_masks, reference.as_deref());
        let _ = tx.send(Measure { spectrum, pulse });
    });
    st.measure_rx = Some((key, rx));
}

/// Relance l'aperçu en direct quand les réglages ont changé et sont stables.
fn update_preview(app: &mut App, now: f64) {
    let (Some(clip), Some(sp)) = (app.video.clip.as_ref(), span(app)) else { return };
    let st = &mut app.video.revealer;
    let params = st.effective(clip.fps());
    let key = PreviewKey { params, outside: st.outside, color: st.outside_color, subject_rev: st.subject.rev, opts: st.opts, span: sp, clip_rev: app.video.revision };
    if st.preview_key != Some(key) {
        st.preview_key = Some(key);
        st.preview_changed = now;
    }
    let done = st.preview.as_ref().is_some_and(|(k, _)| *k == key) || st.preview_rx.as_ref().is_some_and(|(k, _)| *k == key);
    if done || st.preview_rx.is_some() || now - st.preview_changed < PREVIEW_DELAY || st.subject.busy() {
        return;
    }
    // Copie réduite du passage (début seulement s'il est long).
    let (a, b) = sp;
    let b = b.min(a + PREVIEW_FRAMES - 1);
    let (w, h) = clip.size();
    let pw = w.clamp(1, PREVIEW_WIDTH);
    let ph = ((h as u64 * pw as u64) / w.max(1) as u64).max(1) as u32;
    let mut part = clip.slice(a, b);
    for f in &mut part.frames {
        f.image = Arc::new(image::imageops::resize(f.image.as_ref(), pw, ph, image::imageops::FilterType::Triangle));
    }
    let sub = st.subject.subject.as_ref().map(|s| isolate::scaled(s, pw, ph, part.len()));
    let strokes = st.subject.strokes.as_ref().map(|s| isolate::scaled_strokes(s, pw, ph));
    let (outside, opts) = (st.outside(), st.opts);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (ready, masks) = isolate::prepare(&part, sub.as_ref(), strokes.as_ref(), opts);
        let _ = tx.send(magnify::magnify_masked(&ready, &params, masks.as_deref(), outside, &|_| {}));
    });
    st.preview_rx = Some((key, rx));
}

/// Calcul en pleine qualité du passage choisi.
fn start(app: &mut App) {
    let (Some(clip), Some((a, b))) = (app.video.clip.clone(), span(app)) else { return };
    let st = &app.video.revealer;
    let params = st.effective(clip.fps());
    let (outside, opts, progress) = (st.outside(), st.opts, st.progress.clone());
    let (sub, strokes) = (st.subject.subject.clone(), st.subject.strokes.clone());
    progress.store(0, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let part = clip.slice(a, b);
        let (ready, masks) = isolate::prepare(&part, sub.as_deref(), strokes.as_ref(), opts);
        let out = magnify::magnify_masked(&ready, &params, masks.as_deref(), outside, &|f| progress.store((f * 1000.0) as u64, Ordering::Relaxed));
        let _ = tx.send(out);
    });
    app.video.revealer.rx = Some(rx);
}

/// Titre d'étape numéroté.
fn step_title(ui: &mut egui::Ui, n: usize, title: &str, current: usize) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
        let color = if n <= current { tk::ACCENT_TEAL } else { tk::TEXT_MUTED };
        ui.painter().circle_filled(r.center(), 11.0, color.gamma_multiply(if n == current { 1.0 } else { 0.35 }));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, (n + 1).to_string(), egui::FontId::proportional(12.0), tk::TEXT_PRIMARY);
        ui.label(Text::Heading.rich(title).color(tk::TEXT_PRIMARY));
    });
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if super::video::empty_or_loading(app, ui) {
        return;
    }
    super::video::header(app, ui);
    let lang = app.lang.clone();
    let now = ui.input(|i| i.time);
    update_subject(app);
    update_measure(app);
    update_preview(app, now);
    let Some(clip) = app.video.clip.clone() else { return };
    let fps = clip.fps();
    let current = app.video.revealer.step();
    let labels = [lang.t("rev.step_what"), lang.t("rev.step_subject"), lang.t("rev.step_isolate"), lang.t("rev.step_result")];
    ui_kit::steps_indicator(ui, &labels.iter().map(String::as_str).collect::<Vec<_>>(), current);
    ui.add_space(tk::SPACE_2);
    let mut action = None;
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(STEPS_WIDTH, height), egui::Layout::top_down(egui::Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("rev_steps").show(ui, |ui| {
                ui.set_width(STEPS_WIDTH - 12.0);
                step_what(app, ui, fps, current);
                step_subject(app, ui, current, &mut action);
                step_isolate(app, ui, current);
                step_result(app, ui, fps, current, &mut action);
                advanced(app, ui, fps);
            });
        });
        ui.separator();
        ui.vertical(|ui| viewer(app, ui, &clip, height));
    });
    match action {
        Some(Act::Full) => start(app),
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
    Keep,
}

/// Étape 1 : réglages tout prêts.
fn step_what(app: &mut App, ui: &mut egui::Ui, fps: f32, current: usize) {
    let lang = app.lang.clone();
    let st = &mut app.video.revealer;
    ui_kit::card(ui, |ui| {
        step_title(ui, 0, &lang.t("rev.step_what"), current);
        ui.horizontal_wrapped(|ui| {
            for (i, preset) in presets::ALL.iter().enumerate() {
                let fits = presets::fits(&preset.params, fps);
                let tip = if fits {
                    lang.tf("rev.preset_band", &[("low", &format!("{:.2}", preset.params.low_hz)), ("high", &format!("{:.1}", preset.params.high_hz))])
                } else {
                    // Trop rapide pour la caméra : le mouvement apparaîtra replié.
                    let mid = (preset.params.low_hz + preset.params.high_hz) / 2.0;
                    lang.tf("rev.preset_too_fast", &[("fps", &format!("{:.0}", presets::needed_fps(&preset.params))), ("have", &format!("{fps:.0}")), ("real", &format!("{mid:.0}")), ("seen", &format!("{:.1}", presets::aliased(mid, fps)))])
                };
                let kind = if st.preset == Some(i) { ButtonKind::Primary } else if fits { ButtonKind::Secondary } else { ButtonKind::Quiet };
                if ui_kit::button(ui, &lang.t(preset.key), kind).on_hover_text(tip).clicked() {
                    let gray = st.params.grayscale;
                    st.params = Params { grayscale: gray, ..preset.params };
                    st.preset = Some(i);
                    // Battement de cœur : le visage est le meilleur sujet.
                    if st.heart() && st.subject.source == Source::Whole {
                        st.subject.set_source(Source::Face);
                    }
                }
            }
        });
        if st.heart() {
            ui.add(egui::Label::new(Text::Caption.rich(lang.t("rev.heart_tip")).color(tk::TEXT_MUTED)).wrap());
        }
    });
}

/// Étape 2 : sujet (source, outils, pinceau).
fn step_subject(app: &mut App, ui: &mut egui::Ui, current: usize, _action: &mut Option<Act>) {
    let lang = app.lang.clone();
    let work_dir = app.work_dir.clone();
    let (st, downloads) = (&mut app.video.revealer, &mut app.ai);
    ui_kit::card(ui, |ui| {
        step_title(ui, 1, &lang.t("rev.step_subject"), current);
        ui.horizontal_wrapped(|ui| {
            for s in Source::ALL {
                if ui.selectable_label(st.subject.source == s, Text::Label.rich(lang.t(s.key()))).clicked() {
                    st.subject.set_source(s);
                    if matches!(s, Source::Click | Source::Rect) {
                        st.show = VIEW_ORIGINAL;
                    }
                }
            }
        });
        let source = st.subject.source;
        if let Some(f) = source.feature() {
            downloads.panel(ui, &lang, &work_dir, f);
        }
        let hint = match source {
            Source::Whole => "rev.src_whole_tip",
            Source::Face => "rev.src_face_tip",
            Source::Person => "rev.src_person_tip",
            Source::Click => "rev.src_click_tip",
            Source::Rect => "rev.src_rect_tip",
        };
        ui.add(egui::Label::new(Text::Caption.rich(lang.t(hint)).color(tk::TEXT_MUTED)).wrap());
        if source == Source::Click && !st.subject.clicks.is_empty() {
            ui.horizontal(|ui| {
                if ui_kit::button_icon(ui, ph::ARROW_COUNTER_CLOCKWISE, &lang.t("rev.click_undo"), ButtonKind::Quiet).clicked() {
                    st.subject.clicks.pop();
                }
                if ui_kit::button(ui, &lang.t("rev.click_clear"), ButtonKind::Quiet).clicked() {
                    st.subject.clicks.clear();
                }
            });
        }
        if st.subject.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                let done = st.subject.progress.load(Ordering::Relaxed) as f32 / 1000.0;
                ui.add(egui::ProgressBar::new(done).show_percentage().desired_width(160.0));
            });
        }
        // Pinceau : affiner le sujet trouvé.
        if st.subject.subject.is_some() {
            ui.separator();
            ui.label(Text::Label.rich(lang.t("rev.refine")).color(tk::TEXT_SECONDARY));
            ui.horizontal_wrapped(|ui| {
                for (tool, icon, key) in [(Tool::Add, ph::PLUS_CIRCLE, "rev.brush_add"), (Tool::Remove, ph::MINUS_CIRCLE, "rev.brush_remove")] {
                    let on = st.subject.tool == tool;
                    if ui_kit::button_icon(ui, icon, &lang.t(key), if on { ButtonKind::Primary } else { ButtonKind::Secondary }).clicked() {
                        st.subject.tool = if on { Tool::View } else { tool };
                        st.show = VIEW_ORIGINAL;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(Text::Caption.rich(lang.t("rev.brush_size")).color(tk::TEXT_MUTED));
                ui.add(egui::Slider::new(&mut st.subject.brush, 2.0..=80.0).suffix(" px"));
            });
            if st.subject.strokes.is_some() && ui_kit::button(ui, &lang.t("rev.brush_clear"), ButtonKind::Quiet).clicked() {
                st.subject.strokes = None;
                st.subject.rev += 1;
                st.subject.overlay = None;
            }
        }
    });
}

/// Étape 3 : isoler (stabilisation, lumière, rythme, fond).
fn step_isolate(app: &mut App, ui: &mut egui::Ui, current: usize) {
    let lang = app.lang.clone();
    let st = &mut app.video.revealer;
    let has_subject = st.subject.subject.is_some();
    ui_kit::card(ui, |ui| {
        step_title(ui, 2, &lang.t("rev.step_isolate"), current);
        ui.add_enabled_ui(has_subject, |ui| {
            ui.checkbox(&mut st.opts.stabilize, Text::Label.rich(lang.t("rev.stabilize"))).on_hover_text(lang.t("rev.stabilize_tip"));
            ui.checkbox(&mut st.opts.light, Text::Label.rich(lang.t("rev.light"))).on_hover_text(lang.t("rev.light_tip"));
        });
        if !has_subject {
            ui.label(Text::Caption.rich(lang.t("rev.need_subject")).color(tk::TEXT_MUTED));
        }
        if st.heart() {
            ui.checkbox(&mut st.lock_heart, Text::Label.rich(lang.t("rev.lock_heart"))).on_hover_text(lang.t("rev.lock_heart_tip"));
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
}

/// Étape 4 : pouls mesuré, pleine qualité, garder.
fn step_result(app: &mut App, ui: &mut egui::Ui, fps: f32, current: usize, action: &mut Option<Act>) {
    let lang = app.lang.clone();
    let (a, _) = app.video.player.span(app.video.clip.as_ref().map_or(0, |c| c.len()));
    let cursor = app.video.player.frame.saturating_sub(a) as f32 / fps.max(1.0);
    let st = &mut app.video.revealer;
    ui_kit::card(ui, |ui| {
        step_title(ui, 3, &lang.t("rev.step_result"), current);
        let pulse = st.measure.as_ref().and_then(|m| m.pulse.as_ref());
        match pulse {
            Some(p) => {
                ui.horizontal(|ui| {
                    ui.label(Text::Title.rich(format!("{:.0}", p.bpm)).color(tk::DANGER));
                    ui.label(Text::Body.rich(lang.t("rev.per_minute")).color(tk::TEXT_SECONDARY));
                    let (q, color) = if p.snr_db >= 3.0 {
                        ("rev.quality_good", tk::SUCCESS)
                    } else if p.snr_db >= 0.0 {
                        ("rev.quality_fair", tk::WARNING)
                    } else {
                        ("rev.quality_poor", tk::DANGER)
                    };
                    ui.label(Text::Caption.rich(lang.t(q)).color(color)).on_hover_text(lang.tf("rev.snr", &[("db", &format!("{:.1}", p.snr_db))]));
                });
                let wave: Vec<(f32, f32)> = p.wave.iter().enumerate().map(|(i, v)| (i as f32 / fps.max(1.0), *v)).collect();
                ui.label(Text::Caption.rich(lang.t("rev.wave")).color(tk::TEXT_MUTED));
                charts::line(ui, &wave, 50.0, tk::DANGER, "", Some(cursor));
                if p.track.len() > 1 {
                    ui.label(Text::Caption.rich(lang.t("rev.bpm_track")).color(tk::TEXT_MUTED));
                    charts::line(ui, &p.track, 60.0, tk::DANGER, "/min", Some(cursor));
                }
                if p.oxygen.len() > 1 {
                    ui.label(Text::Caption.rich(lang.t("rev.oxygen")).color(tk::TEXT_MUTED));
                    charts::line(ui, &p.oxygen, 60.0, tk::ACCENT_TEAL, "%", Some(cursor));
                    ui.add(egui::Label::new(Text::Caption.rich(lang.t("rev.oxygen_caveat")).color(tk::WARNING)).wrap());
                }
            }
            None if st.measure_rx.is_some() => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(Text::Caption.rich(lang.t("rev.measuring")).color(tk::TEXT_MUTED));
                });
            }
            None => {
                ui.add(egui::Label::new(Text::Caption.rich(lang.tf("rev.no_bpm", &[("seconds", &format!("{:.0}", pulse::MIN_SECONDS)), ("fps", &format!("{:.0}", 2.0 * pulse::HIGH_HZ + 1.0))])).color(tk::TEXT_MUTED)).wrap());
            }
        }
        ui.add_space(tk::SPACE_2);
        let busy = st.rx.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if ui_kit::button_icon(ui, ph::WAVEFORM, &lang.t("rev.run"), ButtonKind::Primary).on_hover_text(lang.t("rev.run_tip")).clicked() {
                    *action = Some(Act::Full);
                }
            });
            if busy {
                let done = st.progress.load(Ordering::Relaxed) as f32 / 1000.0;
                ui.add(egui::ProgressBar::new(done).show_percentage().desired_width(120.0));
            }
            if st.result.is_some() && ui_kit::button_icon(ui, ph::CHECK, &lang.t("rev.keep"), ButtonKind::Secondary).on_hover_text(lang.t("rev.keep_tip")).clicked() {
                *action = Some(Act::Keep);
            }
        });
    });
}

/// Réglages fins : mode, bande, gain, niveaux, spectre.
fn advanced(app: &mut App, ui: &mut egui::Ui, fps: f32) {
    let lang = app.lang.clone();
    let nyquist = fps / 2.0;
    let st = &mut app.video.revealer;
    egui::CollapsingHeader::new(Text::Heading.rich(lang.t("rev.advanced"))).id_salt("rev_advanced").show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(Text::Label.rich(lang.t("rev.mode")).color(tk::TEXT_SECONDARY));
            ui.selectable_value(&mut st.params.mode, Mode::Color, Text::Label.rich(lang.t("rev.mode_color")));
            ui.selectable_value(&mut st.params.mode, Mode::Motion, Text::Label.rich(lang.t("rev.mode_motion")));
        });
        ui.checkbox(&mut st.params.grayscale, Text::Label.rich(lang.t("rev.grayscale")));
        let locked = st.heart() && st.lock_heart && st.bpm().is_some();
        ui.add_enabled_ui(!locked, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(Text::Label.rich(lang.t("rev.band")).color(tk::TEXT_SECONDARY));
                ui.add(egui::DragValue::new(&mut st.params.low_hz).range(0.01..=nyquist.max(0.02)).speed(0.02).suffix(" Hz"));
                ui.label("–");
                ui.add(egui::DragValue::new(&mut st.params.high_hz).range(0.02..=nyquist.max(0.03)).speed(0.02).suffix(" Hz"));
            });
        });
        let eff = st.effective(fps);
        ui.label(Text::Caption.rich(format!("{:.2}–{:.2} Hz  ({:.0}–{:.0} /min)", eff.low_hz, eff.high_hz, eff.low_hz * 60.0, eff.high_hz * 60.0)).color(tk::TEXT_MUTED));
        if st.params.low_hz >= st.params.high_hz {
            st.params.low_hz = st.params.high_hz * 0.8;
        }
        if st.params.high_hz > nyquist {
            ui.label(Text::Caption.rich(lang.tf("rev.aliasing", &[("fps", &format!("{:.0}", presets::needed_fps(&st.params)))])).color(tk::WARNING));
        }
        ui.label(Text::Caption.rich(lang.tf("rev.nyquist", &[("max", &format!("{nyquist:.1}")), ("fps", &format!("{fps:.1}"))])).color(tk::TEXT_MUTED));
        ui.horizontal(|ui| {
            ui.label(Text::Label.rich(lang.t("rev.amplify")).color(tk::TEXT_SECONDARY));
            ui.add(egui::Slider::new(&mut st.params.amplify, 1.0..=500.0).logarithmic(true).suffix(" ×"));
        });
        ui.horizontal(|ui| {
            ui.label(Text::Label.rich(lang.t("rev.levels")).color(tk::TEXT_SECONDARY));
            ui.add(egui::Slider::new(&mut st.params.levels, 1..=6));
        });
        ui.label(Text::Label.rich(lang.t("rev.spectrum")).color(tk::TEXT_SECONDARY));
        ui.add(egui::Label::new(Text::Caption.rich(lang.t("rev.spectrum_help")).color(tk::TEXT_MUTED)).wrap());
        if let Some(spec) = st.measure.as_ref().map(|m| m.spectrum.clone()) {
            charts::spectrum(ui, &spec, &mut st.params);
            if let Some((f, strength)) = magnify::dominant(&spec, 0.05, nyquist) {
                ui.label(Text::Body.rich(lang.tf("rev.peak", &[("hz", &format!("{f:.2}")), ("rpm", &format!("{:.0}", f * 60.0)), ("strength", &format!("{strength:.1}"))])).color(tk::TEXT_PRIMARY));
            }
        }
    });
}

/// Grand lecteur : original (avec le sujet et les outils), aperçu, pleine qualité.
fn viewer(app: &mut App, ui: &mut egui::Ui, clip: &Clip, height: f32) {
    let lang = app.lang.clone();
    let backdrop = (app.tools.backdrop, app.tools.backdrop_color);
    let st = &mut app.video.revealer;
    ui.horizontal(|ui| {
        for (i, key) in VIEWS.iter().enumerate() {
            let enabled = i != VIEW_FULL || st.result.is_some();
            ui.add_enabled_ui(enabled, |ui| {
                ui.selectable_value(&mut st.show, i, Text::Label.rich(lang.t(key)));
            });
        }
        if st.preview_rx.is_some() {
            ui.spinner();
        }
    });
    let tool = if st.show == VIEW_ORIGINAL { st.subject.tool } else { Tool::View };
    let hint = match tool {
        Tool::View => None,
        Tool::Rect => Some("rev.hint_rect"),
        Tool::Click => Some("rev.hint_click"),
        Tool::Add | Tool::Remove => Some("rev.hint_brush"),
    };
    if let Some(h) = hint {
        ui.label(Text::Caption.rich(lang.t(h)).color(tk::ACCENT_TEAL));
    }
    let player_h = (height - 150.0).max(220.0);
    let rect = match (st.show, &st.preview, &st.result) {
        (VIEW_PREVIEW, Some((_, prev)), _) => super::video::player(ui, "rev_preview", prev, st.preview_rev, &mut st.preview_player, player_h, None, backdrop),
        (VIEW_FULL, _, Some(r)) => super::video::player(ui, "rev_result", r, st.result_rev + 1_000_000, &mut st.player, player_h, None, backdrop),
        _ => super::video::player(ui, "rev_original", clip, app.video.revision, &mut app.video.player, player_h, None, backdrop),
    };
    if st.show == VIEW_ORIGINAL || (st.show == VIEW_PREVIEW && st.preview.is_none()) {
        original_tools(app, ui, clip, rect, tool);
    }
    super::video::export_row(app, ui, super::video::ExportSource::Revealed);
}

/// Sur l'original : sujet teinté, clics, tracé du rectangle et pinceau.
fn original_tools(app: &mut App, ui: &mut egui::Ui, clip: &Clip, rect: egui::Rect, tool: Tool) {
    if !rect.is_positive() {
        return;
    }
    let size = clip.size();
    let (a, _) = app.video.player.span(clip.len());
    let frame = app.video.player.frame;
    let rel = frame.saturating_sub(a);
    let player = &app.video.player;
    let st = &mut app.video.revealer.subject;
    // Calque du sujet (refait si l'image, le sujet ou la rotation changent).
    if let Some(subject) = st.subject.clone() {
        let key = (rel, st.rev, player.rotation);
        if st.overlay.as_ref().is_none_or(|(_, f, r, q)| (*f, *r, *q) != key) {
            let img = super::video::rotate_view(&subject::overlay_image(&subject, st.strokes.as_ref(), rel), player.rotation);
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            match st.overlay.as_mut() {
                Some((t, f, r, q)) => {
                    t.set(ci, egui::TextureOptions::LINEAR);
                    (*f, *r, *q) = key;
                }
                None => st.overlay = Some((ui.ctx().load_texture("rev_overlay", ci, egui::TextureOptions::LINEAR), key.0, key.1, key.2)),
            }
        }
        if let Some((t, ..)) = &st.overlay {
            ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
    }
    // Clics sur l'image où ils ont été posés.
    if frame == st.click_frame {
        for c in &st.clicks {
            let p = player.to_screen(rect, c.pos, size);
            let color = if c.subject { tk::SUCCESS } else { tk::DANGER };
            ui.painter().circle(p, 6.0, color.gamma_multiply(0.6), egui::Stroke::new(2.0, tk::TEXT_PRIMARY));
        }
    }
    let sense = match tool {
        Tool::View => return,
        Tool::Click => egui::Sense::click(),
        _ => egui::Sense::click_and_drag(),
    };
    let resp = ui.interact(rect, ui.id().with("rev_tools"), sense);
    let to_img = |p: egui::Pos2| player.to_image(rect, p, size);
    match tool {
        Tool::Click => {
            let pos = resp.interact_pointer_pos();
            for (clicked, subject_point) in [(resp.clicked(), true), (resp.secondary_clicked(), false)] {
                if let (true, Some(p)) = (clicked, pos) {
                    if st.click_frame != frame {
                        st.clicks.clear();
                        st.click_frame = frame;
                    }
                    st.clicks.push(crate::ai::sam::Click { pos: to_img(p), subject: subject_point });
                }
            }
        }
        Tool::Rect => {
            if resp.drag_started() {
                st.drawing = resp.interact_pointer_pos().map(to_img);
            }
            if let (Some(a0), Some(p)) = (st.drawing, resp.interact_pointer_pos()) {
                let r = egui::Rect::from_two_pos(player.to_screen(rect, a0, size), p);
                ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(2.0, tk::WARNING), egui::StrokeKind::Middle);
                if resp.drag_stopped() {
                    let r = egui::Rect::from_two_pos(a0, to_img(p));
                    if r.width() > 4.0 && r.height() > 4.0 {
                        st.rect = Some((frame, (r.min.x as u32, r.min.y as u32, r.width() as u32, r.height() as u32)));
                    }
                    st.drawing = None;
                }
            }
        }
        Tool::Add | Tool::Remove => {
            let scale = rect.width().max(rect.height()) / (size.0.max(size.1)) as f32;
            if let Some(h) = resp.hover_pos() {
                ui.painter().circle_stroke(h, st.brush * scale, egui::Stroke::new(1.5, if tool == Tool::Add { tk::SUCCESS } else { tk::DANGER }));
            }
            if resp.dragged() || resp.clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    st.paint(rel, to_img(p), size);
                }
            }
        }
        Tool::View => {}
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

#[cfg(test)]
pub fn has_preview(app: &App) -> bool {
    app.video.revealer.preview.is_some()
}

/// Sujet rectangle posé directement (tests : le tracé à la souris est vérifié à part).
#[cfg(test)]
pub fn set_subject_for_tests(app: &mut App, rect: crate::video::track::Rect) {
    let st = &mut app.video.revealer.subject;
    st.set_source(Source::Rect);
    st.rect = Some((0, rect));
}

/// Aperçu à jour des derniers réglages (tests).
#[cfg(test)]
pub fn preview_current(app: &App) -> bool {
    let st = &app.video.revealer;
    st.preview_rx.is_none() && st.preview.as_ref().is_some_and(|(k, _)| Some(*k) == st.preview_key) && !st.subject.busy()
}

/// Pouls mesuré (tests).
#[cfg(test)]
pub fn measured_bpm(app: &App) -> Option<f64> {
    app.video.revealer.bpm()
}

#[cfg(test)]
pub fn has_masks(app: &App) -> bool {
    app.video.revealer.subject.subject.is_some()
}

/// Options d'isolement et réglage « cœur » (tests).
#[cfg(test)]
pub fn set_isolation_for_tests(app: &mut App, stabilize: bool, light: bool, brush: bool) {
    let st = &mut app.video.revealer;
    st.opts = isolate::Options { stabilize, light };
    st.preset = presets::ALL.iter().position(|p| p.key == "preset.heart_color");
    if brush {
        let size = app.video.clip.as_ref().map_or((1, 1), |c| c.size());
        st.subject.tool = Tool::Add;
        st.subject.paint(0, egui::pos2(4.0, 4.0), size);
    }
}
