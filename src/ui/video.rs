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

/// Lecture : image affichée, passage joué en boucle, zoom, plein écran.
#[derive(Default)]
pub struct Player {
    pub frame: usize,
    pub playing: bool,
    /// (instant de démarrage en secondes, image de départ).
    started: Option<(f64, usize)>,
    /// Passage choisi (premier et dernier numéro d'image) : joué en boucle, et utilisé par
    /// la découpe, l'analyse et le révélateur. `None` : tout le clip.
    pub range: Option<(usize, usize)>,
    pub zoom: rusty_ui::ZoomState,
    /// Vue agrandie à toute la fenêtre.
    pub fullscreen: bool,
    /// Rotation de l'affichage seulement (quarts de tour horaires) : la vidéo n'est pas
    /// modifiée (pour la tourner vraiment : éditeur vidéo).
    pub rotation: u8,
    /// Texture affichée : image, révision du clip, vue d'enquête appliquée, rotation.
    texture: Option<(egui::TextureHandle, usize, u64, Option<crate::forensics::views::View>, u8)>,
}

impl Player {
    /// Passage choisi, borné au clip (tout le clip par défaut).
    pub fn span(&self, len: usize) -> (usize, usize) {
        let last = len.saturating_sub(1);
        match self.range {
            Some((a, b)) => (a.min(last), b.min(last).max(a.min(last))),
            None => (0, last),
        }
    }

    /// Point de l'écran → pixel de l'image d'origine (`size`), compte tenu de la rotation
    /// de l'affichage. `rect` : rectangle rendu par `player`.
    pub fn to_image(&self, rect: egui::Rect, pos: egui::Pos2, size: (u32, u32)) -> egui::Pos2 {
        let (u, v) = (((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0), ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0));
        // (u, v) relatifs à l'image tournée ; on défait la rotation.
        let (x, y) = match self.rotation % 4 {
            1 => (v, 1.0 - u),
            2 => (1.0 - u, 1.0 - v),
            3 => (1.0 - v, u),
            _ => (u, v),
        };
        egui::pos2(x * size.0 as f32, y * size.1 as f32)
    }

    /// Pixel de l'image d'origine → point de l'écran (inverse de `to_image`).
    pub fn to_screen(&self, rect: egui::Rect, p: egui::Pos2, size: (u32, u32)) -> egui::Pos2 {
        let (x, y) = (p.x / size.0.max(1) as f32, p.y / size.1.max(1) as f32);
        let (u, v) = match self.rotation % 4 {
            1 => (1.0 - y, x),
            2 => (1.0 - x, 1.0 - y),
            3 => (y, 1.0 - x),
            _ => (x, y),
        };
        egui::pos2(rect.left() + u * rect.width(), rect.top() + v * rect.height())
    }
}

/// Image tournée de `quarters` quarts de tour horaires.
pub fn rotate_view(img: &image::RgbaImage, quarters: u8) -> image::RgbaImage {
    match quarters % 4 {
        1 => image::imageops::rotate90(img),
        2 => image::imageops::rotate180(img),
        3 => image::imageops::rotate270(img),
        _ => img.clone(),
    }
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
    pub speed: f32,
    /// Décodage d'une vidéo en cours : images lues, résultat.
    loading: Option<(PathBuf, Arc<AtomicU64>, Receiver<Result<video::ffmpeg::Video, String>>)>,
    /// FFmpeg : accord demandé pour cette vidéo, téléchargement en cours.
    ask_ffmpeg: Option<PathBuf>,
    ffmpeg_progress: Arc<AtomicU64>,
    ffmpeg_rx: Option<(PathBuf, Receiver<Result<(), String>>)>,
    /// Format d'export choisi (index dans `video::export::Format::ALL`).
    pub export_format: usize,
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

/// Fond derrière l'image du lecteur (choisi dans les outils).
pub type Backdrop = (super::canvas::Backdrop, [u8; 3]);

/// Lecteur : image courante (ou celle d'un autre clip, par exemple le résultat amplifié),
/// avec la vue d'enquête `view` appliquée à chaque image si elle est donnée ; zoom à la
/// molette, barre du passage en boucle et curseur de lecture, plein écran. Renvoie le
/// rectangle de l'image affichée (pour y dessiner des repères).
pub fn player(ui: &mut egui::Ui, id: &str, clip: &Clip, rev: u64, p: &mut Player, height: f32, view: Option<crate::forensics::views::View>, backdrop: Backdrop) -> egui::Rect {
    if clip.is_empty() {
        return egui::Rect::NOTHING;
    }
    advance(ui, clip, p);
    update_texture(ui, id, clip, rev, p, view);
    if p.fullscreen {
        // Plein écran : la vue occupe toute la fenêtre ; Échap ou le bouton la referme.
        let screen = ui.ctx().screen_rect();
        let mut rect = egui::Rect::NOTHING;
        egui::Area::new(egui::Id::new(("video_fullscreen", id))).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
            ui.set_min_size(screen.size());
            ui.painter().rect_filled(screen, 0.0, tk::BG_WINDOW);
            egui::Frame::new().inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                ui.set_width(screen.width() - 24.0);
                rect = view_and_controls(ui, clip, p, screen.height() - 110.0, backdrop);
            });
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            p.fullscreen = false;
        }
        ui.label(Text::Caption.rich("⛶").color(tk::TEXT_MUTED));
        return rect;
    }
    view_and_controls(ui, clip, p, height, backdrop)
}

/// Avance la lecture (boucle sur le passage choisi).
fn advance(ui: &egui::Ui, clip: &Clip, p: &mut Player) {
    let (start, end) = p.span(clip.len());
    p.frame = p.frame.clamp(start, end);
    if p.playing {
        let now = ui.input(|i| i.time);
        let (t0, f0) = *p.started.get_or_insert((now, p.frame));
        p.frame = clip.frame_at_in(start, end, f0, ((now - t0) * 1000.0) as u64);
    } else {
        p.started = None;
    }
}

/// Texture de l'image courante (vue d'enquête appliquée), refaite seulement si besoin.
fn update_texture(ui: &egui::Ui, id: &str, clip: &Clip, rev: u64, p: &mut Player, view: Option<crate::forensics::views::View>) {
    let stale = p.texture.as_ref().is_none_or(|(_, f, r, v, q)| *f != p.frame || *r != rev || *v != view || *q != p.rotation);
    if !stale {
        return;
    }
    let src = &clip.frames[p.frame].image;
    let filtered;
    let mut img: &image::RgbaImage = match view {
        Some(v) => {
            filtered = v.apply(src);
            &filtered
        }
        None => src,
    };
    let rotated;
    if !p.rotation.is_multiple_of(4) {
        rotated = rotate_view(img, p.rotation);
        img = &rotated;
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    match p.texture.as_mut() {
        Some((t, f, r, v, q)) => {
            t.set(ci, egui::TextureOptions::LINEAR);
            *f = p.frame;
            *r = rev;
            *v = view;
            *q = p.rotation;
        }
        None => p.texture = Some((ui.ctx().load_texture(format!("video_{id}"), ci, egui::TextureOptions::LINEAR), p.frame, rev, view, p.rotation)),
    }
}

/// Image zoomable, puis lecture / pause, barre du passage et du curseur, plein écran.
fn view_and_controls(ui: &mut egui::Ui, clip: &Clip, p: &mut Player, height: f32, backdrop: Backdrop) -> egui::Rect {
    let Some((tex, ..)) = &p.texture else { return egui::Rect::NOTHING };
    let (tid, size) = (tex.id(), tex.size_vec2());
    let (_, rect) = rusty_ui::zoomable_image(ui, tid, size, height.max(120.0), &mut p.zoom, |painter, r| super::canvas::paint_backdrop(painter, r, backdrop.0, backdrop.1));
    let last = clip.len() - 1;
    ui.horizontal(|ui| {
        let icon = if p.playing { ph::PAUSE } else { ph::PLAY };
        if ui_kit::icon_button(ui, icon, "").clicked() {
            p.playing = !p.playing;
        }
        let fs_icon = if p.fullscreen { ph::CORNERS_IN } else { ph::CORNERS_OUT };
        if ui_kit::icon_button(ui, fs_icon, "").clicked() {
            p.fullscreen = !p.fullscreen;
        }
        // Rotation de l'affichage (téléphone tenu de travers…), sans toucher à la vidéo.
        if ui_kit::icon_button(ui, ph::ARROW_CLOCKWISE, "").clicked() {
            p.rotation = (p.rotation + 1) % 4;
            p.zoom = Default::default();
        }
        if p.rotation != 0 {
            ui.label(Text::Caption.rich(format!("{}°", p.rotation as u32 * 90)).color(tk::TEXT_MUTED));
        }
        if p.range.is_some() && ui_kit::icon_button(ui, ph::ARROWS_HORIZONTAL, "").clicked() {
            p.range = None;
        }
        let t: u64 = clip.frames[..p.frame].iter().map(|f| f.delay_ms as u64).sum();
        let (start, end) = p.span(clip.len());
        ui.label(Text::Caption.rich(format!("{} / {}  ·  {:.2} s  ·  [{} – {}]", p.frame + 1, clip.len(), t as f64 / 1000.0, start + 1, end + 1)).color(tk::TEXT_SECONDARY));
    });
    // Barre : poignées du passage en boucle, curseur de lecture.
    let (start, end) = p.span(clip.len());
    let mut range = (start as f64, end as f64);
    let mut head = p.frame as f64;
    let (_, change) = rusty_ui::range_slider(ui, "video_range", &mut range, (0.0, last.max(1) as f64), 1.0, Some(&mut head));
    if change.range {
        let r = (range.0 as usize, range.1 as usize);
        p.range = if r == (0, last) { None } else { Some(r) };
        p.started = None;
    }
    if change.playhead {
        p.frame = head as usize;
        p.playing = false;
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_rotation_maps_points_both_ways() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 200.0));
        let size = (200, 100);
        for q in 0..4 {
            let p = Player { rotation: q, ..Default::default() };
            for pt in [egui::pos2(0.0, 0.0), egui::pos2(150.0, 25.0), egui::pos2(200.0, 100.0)] {
                let back = p.to_image(rect, p.to_screen(rect, pt, size), size);
                assert!((back - pt).length() < 1e-3, "{q} : {pt:?} → {back:?}");
            }
        }
        // Quart de tour horaire : le coin haut gauche de l'image passe en haut à droite.
        let p = Player { rotation: 1, ..Default::default() };
        assert_eq!(p.to_screen(rect, egui::pos2(0.0, 0.0), size), egui::pos2(110.0, 20.0));
        // Et l'image tournée a bien ce pixel à cet endroit.
        let mut img = image::RgbaImage::new(4, 2);
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        let r = rotate_view(&img, 1);
        assert_eq!(r.dimensions(), (2, 4));
        assert_eq!(r.get_pixel(1, 0)[0], 255);
    }
}

/// Ce qu'on exporte depuis une page vidéo.
#[derive(Clone, Copy)]
pub enum ExportSource {
    /// Le clip ouvert (le passage choisi s'il y en a un).
    Clip,
    /// Le passage choisi, avec la vue d'enquête appliquée à chaque image.
    Filtered(crate::forensics::views::View),
    /// Le résultat du révélateur.
    Revealed,
}

/// Clip à exporter, prêt (vue appliquée s'il le faut).
fn export_clip(app: &App, src: ExportSource) -> Option<Clip> {
    let clip = app.video.clip.as_ref()?;
    let (a, b) = app.video.player.span(clip.len());
    match src {
        ExportSource::Clip => Some(clip.slice(a, b)),
        ExportSource::Filtered(v) => {
            let mut c = clip.slice(a, b);
            for f in &mut c.frames {
                f.image = Arc::new(v.apply(&f.image));
            }
            Some(c)
        }
        ExportSource::Revealed => super::revealer::result(app).cloned(),
    }
}

/// Choix du format et bouton « Exporter » (GIF, APNG, AVI, suites PNG ou JPEG).
pub fn export_row(app: &mut App, ui: &mut egui::Ui, src: ExportSource) {
    use crate::video::export::Format;
    let lang = app.lang.clone();
    let mut go = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(Text::Label.rich(lang.t("vexport.label")).color(tk::TEXT_SECONDARY));
        let labels: Vec<String> = Format::ALL.iter().map(|f| lang.t(f.key())).collect();
        ui_kit::select(ui, ("vexport", ui.id()), &mut app.video.export_format, &labels);
        go = ui_kit::button_icon(ui, ph::EXPORT, &lang.t("vexport.go"), ButtonKind::Primary).clicked();
    });
    if !go {
        return;
    }
    let format = Format::ALL[app.video.export_format.min(Format::ALL.len() - 1)];
    let Some(clip) = export_clip(app, src) else { return };
    let target = match format.extension() {
        Some(ext) => app.file_dialog().add_filter(ext.to_uppercase(), &[ext]).set_file_name(format!("{}.{ext}", lang.t("vexport.default_name"))).save_file(),
        None => app.file_dialog().pick_folder(),
    };
    let Some(path) = target else { return };
    match crate::video::export::export(&clip, format, &path) {
        Ok(n) => {
            app.toasts.push(Tone::Success, lang.tf("vexport.done", &[("count", &n.to_string())]), path.display().to_string());
        }
        Err(e) => {
            app.toasts.push(Tone::Error, lang.t("file.save_failed"), e);
        }
    }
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
