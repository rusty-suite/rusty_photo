//! Vidéo ouverte et ce qui est commun aux pages vidéo (éditeur, enquête, révélateur) :
//! ouverture (images animées directement, vidéos par FFmpeg après accord pour le
//! télécharger), lecteur avec barre de temps, envoi d'une image vers l'éditeur d'images.
//!
//! Une seule vidéo ouverte à la fois. Le décodage, l'analyse et l'amplification tournent
//! en arrière-plan : la fenêtre reste réactive et rien ne bloque la fermeture.

use crate::app::App;
use crate::video::{self, Clip};
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

/// Largeur maximale des images décodées (mémoire : une vidéo est gardée entière).
pub const DECODE_WIDTH: u32 = 640;

/// Lecture : image affichée, lecture en cours, et repère de temps du démarrage.
#[derive(Default)]
pub struct Player {
    pub frame: usize,
    pub playing: bool,
    /// (instant de démarrage en secondes, image de départ).
    started: Option<(f64, usize)>,
    texture: Option<(egui::TextureHandle, usize, u64)>,
}

#[derive(Default)]
pub struct VideoState {
    pub clip: Option<Clip>,
    pub path: Option<PathBuf>,
    pub metadata: Vec<(String, String)>,
    pub truncated: bool,
    /// Change à chaque nouveau clip (textures et résultats à recalculer).
    pub revision: u64,
    pub player: Player,
    /// Bornes de découpe (images gardées) en cours de réglage.
    pub trim: (usize, usize),
    pub speed: f32,
    /// Décodage d'une vidéo en cours : images lues, résultat.
    loading: Option<(PathBuf, Arc<AtomicU64>, Receiver<Result<video::ffmpeg::Video, String>>)>,
    /// FFmpeg : accord demandé pour cette vidéo, téléchargement en cours.
    ask_ffmpeg: Option<PathBuf>,
    ffmpeg_progress: Arc<AtomicU64>,
    ffmpeg_rx: Option<(PathBuf, Receiver<Result<(), String>>)>,
    /// Le prochain clip ouvert s'ajoute à la suite du clip ouvert (au lieu de le remplacer).
    pub append_next: bool,
    pub investigation: super::video_investigation::State,
    pub revealer: super::revealer::State,
}

impl VideoState {
    pub fn busy_loading(&self) -> bool {
        self.loading.is_some() || self.ffmpeg_rx.is_some()
    }
}

/// Le fichier est-il une vidéo (lue par FFmpeg) plutôt qu'une image animée ?
pub fn is_video_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| video::ffmpeg::EXTENSIONS.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

/// Clip reçu : ajouté à la suite si demandé (et qu'un clip est ouvert), sinon il remplace.
fn receive_clip(app: &mut App, clip: Clip, path: Option<PathBuf>, metadata: Vec<(String, String)>, truncated: bool) {
    if std::mem::take(&mut app.video.append_next) {
        if let Some(mut cur) = app.video.clip.take() {
            cur.append(clip);
            let (p, m) = (app.video.path.clone(), app.video.metadata.clone());
            set_clip(app, cur, p, m, false);
            return;
        }
    }
    set_clip(app, clip, path, metadata, truncated);
}

/// Ouvre `path` et l'ajoute à la suite de la vidéo ouverte.
pub fn open_append(app: &mut App, path: &Path) {
    app.video.append_next = true;
    open(app, path);
}

/// Remplace le clip ouvert.
pub fn set_clip(app: &mut App, clip: Clip, path: Option<PathBuf>, metadata: Vec<(String, String)>, truncated: bool) {
    let v = &mut app.video;
    v.trim = (0, clip.len().saturating_sub(1));
    v.speed = 1.0;
    v.clip = Some(clip);
    v.path = path;
    v.metadata = metadata;
    v.truncated = truncated;
    v.revision += 1;
    v.player = Player::default();
    v.investigation = Default::default();
    v.revealer = Default::default();
}

/// Ouvre une image animée ou une vidéo (FFmpeg demandé d'abord s'il manque).
pub fn open(app: &mut App, path: &Path) {
    if is_video_file(path) {
        if !video::ffmpeg::installed(&app.work_dir) {
            app.video.ask_ffmpeg = Some(path.to_path_buf());
            return;
        }
        start_decode(app, path.to_path_buf());
        return;
    }
    match video::open(path) {
        Ok(clip) => receive_clip(app, clip, Some(path.to_path_buf()), Vec::new(), false),
        Err(e) => {
            app.toasts.push(Tone::Error, app.lang.t("file.open_failed"), e);
        }
    }
}

fn start_decode(app: &mut App, path: PathBuf) {
    let (dir, count) = (app.work_dir.clone(), Arc::new(AtomicU64::new(0)));
    let (tx, rx) = mpsc::channel();
    let (c, file) = (count.clone(), path.clone());
    std::thread::spawn(move || {
        let _ = tx.send(video::ffmpeg::open(&dir, &file, DECODE_WIDTH, &|n| c.store(n as u64, Ordering::Relaxed)));
    });
    app.video.loading = Some((path, count, rx));
}

pub fn browse(app: &mut App) {
    let mut exts: Vec<&str> = video::ANIMATED_EXTENSIONS.to_vec();
    exts.extend(video::ffmpeg::EXTENSIONS);
    let name = app.lang.t("video.files");
    if let Some(p) = app.file_dialog().add_filter(name, &exts).pick_file() {
        app.remember_dir(&p);
        open(app, &p);
    }
}

/// Suite d'images numérotées (image001.png, image002.png…), lue à 25 images/s.
pub fn browse_sequence(app: &mut App) {
    let name = app.lang.t("file.images");
    let Some(files) = app.file_dialog().add_filter(name, crate::io::OPEN_EXTENSIONS).pick_files() else { return };
    if let Some(f) = files.first() {
        app.remember_dir(f);
    }
    match video::open_sequence(&files, 25.0) {
        Ok(clip) => set_clip(app, clip, files.first().cloned(), Vec::new(), false),
        Err(e) => {
            app.toasts.push(Tone::Error, app.lang.t("file.open_failed"), e);
        }
    }
}

/// Résultats arrivés (décodage, téléchargement de FFmpeg, analyses).
pub fn poll(app: &mut App, ctx: &egui::Context) {
    if let Some(r) = app.video.loading.as_ref().and_then(|(_, _, rx)| rx.try_recv().ok()) {
        let path = app.video.loading.take().map(|(p, _, _)| p);
        match r {
            Ok(v) => {
                receive_clip(app, v.clip, path, v.metadata, v.truncated);
                if app.video.truncated {
                    app.toasts.push(Tone::Warning, app.lang.tf("video.truncated", &[("max", &video::ffmpeg::MAX_FRAMES.to_string())]), String::new());
                }
            }
            Err(e) => {
                app.toasts.push(Tone::Error, app.lang.t("file.open_failed"), e);
            }
        }
    }
    if let Some(r) = app.video.ffmpeg_rx.as_ref().and_then(|(_, rx)| rx.try_recv().ok()) {
        let path = app.video.ffmpeg_rx.take().map(|(p, _)| p);
        match r {
            Ok(()) => {
                app.video.ask_ffmpeg = None;
                app.toasts.push(Tone::Success, app.lang.t("video.ffmpeg_ready"), String::new());
                if let Some(p) = path {
                    start_decode(app, p);
                }
            }
            Err(e) => {
                app.toasts.push(Tone::Error, app.lang.t("video.ffmpeg_failed"), e);
            }
        }
    }
    super::video_investigation::poll(app);
    super::revealer::poll(app);
    if app.video.busy_loading() || app.video.player.playing || super::revealer::running(app) || super::video_investigation::running(app) {
        ctx.request_repaint_after(std::time::Duration::from_millis(30));
    }
}

/// Fenêtre d'accord pour télécharger FFmpeg (une seule fois, comme le modèle de détourage).
pub fn ffmpeg_window(app: &mut App, ctx: &egui::Context) {
    let Some(path) = app.video.ask_ffmpeg.clone() else { return };
    let lang = app.lang.clone();
    let downloading = app.video.ffmpeg_rx.is_some();
    let size_mb = format!("{:.0}", video::ffmpeg::PACKAGE.size as f64 / 1_048_576.0);
    let (mut open, mut go) = (true, false);
    ui_kit::dialog(
        ctx,
        "ffmpeg",
        ph::FILM_STRIP,
        &lang.t("video.ffmpeg_title"),
        &mut open,
        |ui| {
            ui.set_max_width(480.0);
            ui.add(egui::Label::new(Text::Body.rich(lang.tf("video.ffmpeg_text", &[("size", &size_mb)])).color(tk::TEXT_SECONDARY)).wrap());
            ui.label(Text::Caption.rich(video::ffmpeg::PACKAGE.file).color(tk::TEXT_MUTED));
            if downloading {
                let done = app.video.ffmpeg_progress.load(Ordering::Relaxed) as f32 / video::ffmpeg::PACKAGE.size as f32;
                ui.add(egui::ProgressBar::new(done.min(1.0)).show_percentage());
            }
        },
        |ui| {
            ui.add_enabled_ui(!downloading, |ui| {
                if ui_kit::button_icon(ui, ph::DOWNLOAD_SIMPLE, &lang.t("video.ffmpeg_download"), ButtonKind::Primary).clicked() {
                    go = true;
                }
            });
        },
    );
    if go {
        let (dir, progress) = (app.work_dir.clone(), app.video.ffmpeg_progress.clone());
        progress.store(0, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(video::ffmpeg::install(&dir, progress));
        });
        app.video.ffmpeg_rx = Some((path, rx));
    }
    // Fenêtre fermée : rien n'est téléchargé, ou le téléchargement déjà lancé se termine et
    // la vidéo s'ouvre ensuite.
    if !open {
        app.video.ask_ffmpeg = None;
    }
}

/// Bandeau « aucune vidéo » avec le bouton d'ouverture (ou la progression du décodage).
pub fn empty_or_loading(app: &mut App, ui: &mut egui::Ui) -> bool {
    if let Some((_, count, _)) = &app.video.loading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(Text::Body.rich(app.lang.tf("video.loading", &[("count", &count.load(Ordering::Relaxed).to_string())])).color(tk::TEXT_SECONDARY));
        });
        return true;
    }
    if app.video.clip.is_some() {
        return false;
    }
    ui_kit::banner(ui, Tone::Info, &app.lang.t("video.none"), Some(&app.lang.t("video.none_text")));
    let (mut open_video, mut open_seq) = (false, false);
    ui.horizontal(|ui| {
        open_video = ui_kit::button_icon(ui, ph::FOLDER_OPEN, &app.lang.t("video.open"), ButtonKind::Primary).clicked();
        open_seq = ui_kit::button_icon(ui, ph::IMAGES, &app.lang.t("video.open_sequence"), ButtonKind::Secondary).clicked();
    });
    if open_video {
        browse(app);
    }
    if open_seq {
        browse_sequence(app);
    }
    true
}

/// Lecteur : image courante (ou celle d'un autre clip, par exemple le résultat amplifié),
/// lecture / pause, barre de temps. Renvoie le rectangle de l'image affichée.
pub fn player(ui: &mut egui::Ui, id: &str, clip: &Clip, rev: u64, p: &mut Player, max_height: f32) -> egui::Rect {
    if clip.is_empty() {
        return egui::Rect::NOTHING;
    }
    let now = ui.input(|i| i.time);
    if p.playing {
        let (t0, f0) = *p.started.get_or_insert((now, p.frame));
        let start_ms: u64 = clip.frames[..f0.min(clip.len())].iter().map(|f| f.delay_ms as u64).sum();
        p.frame = clip.frame_at(start_ms + ((now - t0) * 1000.0) as u64);
    } else {
        p.started = None;
    }
    p.frame = p.frame.min(clip.len() - 1);
    let stale = p.texture.as_ref().is_none_or(|(_, f, r)| *f != p.frame || *r != rev);
    if stale {
        let img = &clip.frames[p.frame].image;
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        match p.texture.as_mut() {
            Some((t, f, r)) => {
                t.set(ci, egui::TextureOptions::LINEAR);
                *f = p.frame;
                *r = rev;
            }
            None => p.texture = Some((ui.ctx().load_texture(format!("video_{id}"), ci, egui::TextureOptions::LINEAR), p.frame, rev)),
        }
    }
    let mut rect = egui::Rect::NOTHING;
    if let Some((t, _, _)) = &p.texture {
        let size = t.size_vec2();
        let k = (ui.available_width() / size.x).min(max_height / size.y).min(2.0);
        rect = ui.image((t.id(), size * k)).rect;
    }
    ui.horizontal(|ui| {
        let icon = if p.playing { ph::PAUSE } else { ph::PLAY };
        if ui_kit::icon_button(ui, icon, "").clicked() {
            p.playing = !p.playing;
        }
        let mut f = p.frame;
        let width = (ui.available_width() - 140.0).max(80.0);
        ui.spacing_mut().slider_width = width;
        if ui.add(egui::Slider::new(&mut f, 0..=clip.len() - 1).show_value(false)).changed() {
            p.frame = f;
            p.playing = false;
        }
        let t: u64 = clip.frames[..p.frame].iter().map(|f| f.delay_ms as u64).sum();
        ui.label(Text::Caption.rich(format!("{} / {}  ·  {:.1} s", p.frame + 1, clip.len(), t as f64 / 1000.0)).color(tk::TEXT_SECONDARY));
    });
    rect
}

/// Envoie une image du clip vers l'éditeur d'images (nouvel onglet).
pub fn frame_to_editor(app: &mut App, image: &image::RgbaImage) {
    let name = app.lang.t("layers.background");
    let doc = crate::doc::Document::from_image(image.clone(), &name);
    app.add_document(crate::editor::Editor::new(doc, None), None);
    app.section = crate::app::Section::Editor;
}

/// Ligne « Ouvrir une autre vidéo » et informations du clip.
pub fn header(app: &mut App, ui: &mut egui::Ui) {
    let Some(clip) = app.video.clip.as_ref() else { return };
    let (w, h) = clip.size();
    let info = format!("{w} × {h} px  ·  {} {}  ·  {:.1} {}  ·  {:.1} s", clip.len(), app.lang.t("video.frames"), clip.fps(), app.lang.t("video.fps"), clip.duration_ms() as f64 / 1000.0);
    let mut reopen = false;
    ui.horizontal_wrapped(|ui| {
        if ui_kit::button_icon(ui, ph::FOLDER_OPEN, &app.lang.t("video.open"), ButtonKind::Secondary).clicked() {
            reopen = true;
        }
        ui.label(Text::Caption.rich(info).color(tk::TEXT_SECONDARY));
    });
    if reopen {
        browse(app);
    }
}
