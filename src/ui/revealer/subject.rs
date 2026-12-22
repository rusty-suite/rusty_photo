//! Étape « Sujet » du révélateur : d'où vient le sujet (visage, personne, clic, rectangle),
//! son calcul en arrière-plan, et les outils du lecteur (tracé, clics, pinceau).
//!
//! Le sujet est calculé pour le passage choisi ; il est refait de lui-même quand la
//! source, le passage, la vidéo ou le moteur changent. Les retouches au pinceau sont
//! gardées à part (repère de l'image de référence) et suivent le sujet.

use crate::ai::engine::Device;
use crate::ai::face::FaceDetector;
use crate::ai::modnet::Modnet;
use crate::ai::sam::{Click, Embedding, Sam};
use crate::ai::{self, Feature};
use crate::video::isolate::{self, Strokes, Subject};
use crate::video::{track, Clip};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

/// D'où vient le sujet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Toute l'image (pas de sujet).
    Whole,
    /// Visage détecté et suivi (idéal pour le pouls).
    Face,
    /// Personne détourée par l'IA.
    Person,
    /// Objet désigné par des clics (IA).
    Click,
    /// Rectangle tracé puis suivi.
    Rect,
}

impl Source {
    pub const ALL: [Source; 5] = [Source::Whole, Source::Face, Source::Person, Source::Click, Source::Rect];

    pub fn key(self) -> &'static str {
        match self {
            Source::Whole => "rev.src_whole",
            Source::Face => "rev.src_face",
            Source::Person => "rev.src_person",
            Source::Click => "rev.src_click",
            Source::Rect => "rev.src_rect",
        }
    }

    /// Modèles d'IA nécessaires.
    pub fn feature(self) -> Option<Feature> {
        match self {
            Source::Face => Some(Feature::Face),
            Source::Person => Some(Feature::Person),
            Source::Click => Some(Feature::Click),
            Source::Whole | Source::Rect => None,
        }
    }
}

/// Outil actif sur le lecteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Rien (zoom et déplacement de la vue).
    View,
    Rect,
    Click,
    /// Pinceau : ajouter au sujet.
    Add,
    /// Pinceau : retirer du sujet.
    Remove,
}

/// Ce dont dépend le sujet calculé : il est refait quand l'un change.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    source: Source,
    clip_rev: u64,
    span: (usize, usize),
    rect: Option<(usize, track::Rect)>,
    clicks: Vec<Click>,
    click_frame: usize,
    device: Device,
    /// Modèles présents (un téléchargement terminé relance le calcul).
    ready: bool,
}

type Job = Receiver<Result<Option<Subject>, String>>;
/// MobileSAM chargé (gardé entre deux clics) et le moteur pour lequel il l'a été.
type SamCache = Arc<Mutex<Option<(Device, Arc<Sam>)>>>;

pub struct State {
    pub source: Source,
    pub tool: Tool,
    /// Rayon du pinceau (pixels de l'image).
    pub brush: f32,
    /// Rectangle tracé : (image d'origine, rectangle).
    pub rect: Option<(usize, track::Rect)>,
    /// Clics (pixels de l'image) sur l'image `click_frame`.
    pub clicks: Vec<Click>,
    pub click_frame: usize,
    /// Sujet du passage (indices relatifs au début du passage).
    pub subject: Option<Arc<Subject>>,
    pub strokes: Option<Strokes>,
    /// Change à chaque nouveau sujet ou retouche (aperçu, mesure et calque à refaire).
    pub rev: u64,
    key: Option<Key>,
    job: Option<(Key, Job)>,
    pub progress: Arc<AtomicU64>,
    /// Modèles chargés gardés entre deux calculs (un clic doit répondre vite).
    sam: SamCache,
    embedding: Arc<Mutex<Option<(u64, usize, Embedding)>>>,
    /// Tracé en cours (coin de départ, pixels de l'image).
    pub drawing: Option<egui::Pos2>,
    /// Calque coloré du sujet sur l'image : (texture, image, révision, rotation).
    pub overlay: Option<(egui::TextureHandle, usize, u64, u8)>,
}

impl Default for State {
    fn default() -> Self {
        State {
            source: Source::Whole,
            tool: Tool::View,
            brush: 12.0,
            rect: None,
            clicks: Vec::new(),
            click_frame: 0,
            subject: None,
            strokes: None,
            rev: 0,
            key: None,
            job: None,
            progress: Arc::new(AtomicU64::new(0)),
            sam: Default::default(),
            embedding: Default::default(),
            drawing: None,
            overlay: None,
        }
    }
}

impl State {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Source choisie : outil adapté sélectionné, sujet précédent oublié.
    pub fn set_source(&mut self, s: Source) {
        if s != self.source {
            self.source = s;
            self.tool = match s {
                Source::Click => Tool::Click,
                Source::Rect => Tool::Rect,
                _ => Tool::View,
            };
            self.rect = None;
            self.clicks.clear();
            self.strokes = None;
        }
    }

    /// Le sujet attend une action de l'utilisateur (tracé, clic).
    pub fn waiting_for_user(&self) -> bool {
        match self.source {
            Source::Rect => self.rect.is_none(),
            Source::Click => self.clicks.is_empty(),
            _ => false,
        }
    }

    /// Touche de pinceau en `p` (pixels de l'image) sur l'image `i` du passage.
    pub fn paint(&mut self, i: usize, p: egui::Pos2, size: (u32, u32)) {
        let Some(subject) = self.subject.as_ref() else { return };
        let (dx, dy) = isolate::offset_from_reference(subject, i.min(subject.masks.len().saturating_sub(1)));
        let strokes = self.strokes.get_or_insert_with(|| Strokes::new(size.0, size.1));
        strokes.dab(p.x - dx, p.y - dy, self.brush, self.tool == Tool::Add);
        self.rev += 1;
    }
}

/// Fichiers des modèles et réglages lus dans l'application.
#[derive(Clone)]
pub struct Env {
    pub work_dir: PathBuf,
    pub device: Device,
    pub clip_rev: u64,
}

/// Résultats arrivés.
pub fn poll(st: &mut State) -> Option<String> {
    let r = st.job.as_ref().and_then(|(_, rx)| rx.try_recv().ok())?;
    let (key, _) = st.job.take()?;
    match r {
        Ok(s) => {
            // Résultat pour la demande en cours seulement (sinon il sera refait).
            if st.key.as_ref() == Some(&key) {
                st.subject = s.map(Arc::new);
                st.rev += 1;
                st.overlay = None;
            }
            None
        }
        Err(e) => Some(e),
    }
}

/// Lance le calcul du sujet si la demande a changé (et qu'aucun calcul ne tourne).
pub fn update(st: &mut State, clip: &Clip, span: (usize, usize), env: &Env, ready: bool) {
    let key = Key { source: st.source, clip_rev: env.clip_rev, span, rect: st.rect, clicks: st.clicks.clone(), click_frame: st.click_frame, device: env.device, ready };
    if st.key.as_ref() == Some(&key) {
        return;
    }
    if st.source == Source::Whole || st.waiting_for_user() || !ready {
        if st.subject.is_some() {
            st.subject = None;
            st.rev += 1;
        }
        st.key = Some(key);
        return;
    }
    if st.job.is_some() {
        return; // le calcul en cours finit, puis la nouvelle demande part
    }
    st.key = Some(key.clone());
    let part = clip.slice(span.0, span.1);
    let (env, progress, sam, emb) = (env.clone(), st.progress.clone(), st.sam.clone(), st.embedding.clone());
    progress.store(0, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    let k = key.clone();
    let full = clip.clone();
    std::thread::spawn(move || {
        let _ = tx.send(compute(&full, &part, span.0, &k, &env, &progress, &sam, &emb));
    });
    st.job = Some((key, rx));
}

fn model(env: &Env, m: &ai::Model) -> PathBuf {
    ai::model_path(&env.work_dir, m)
}

#[allow(clippy::too_many_arguments)]
fn compute(full: &Clip, part: &Clip, start: usize, key: &Key, env: &Env, progress: &AtomicU64, sam: &Mutex<Option<(Device, Arc<Sam>)>>, emb: &Mutex<Option<(u64, usize, Embedding)>>) -> Result<Option<Subject>, String> {
    let n = part.len().max(1);
    let step = |i: usize| progress.store(((i + 1) * 1000 / n) as u64, Ordering::Relaxed);
    match key.source {
        Source::Whole => Ok(None),
        Source::Rect => Ok(key.rect.map(|(f, r)| isolate::from_rect(part, f.saturating_sub(start).min(n - 1), r))),
        Source::Face => {
            let d = FaceDetector::load(&model(env, &ai::FACE), env.device)?;
            let faces = part
                .frames
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    step(i);
                    d.detect(&f.image).map(|v| v.into_iter().map(|f| f.rect).collect())
                })
                .collect::<Result<Vec<Vec<egui::Rect>>, String>>()?;
            Ok(isolate::from_faces(part, &faces))
        }
        Source::Person => {
            let m = Modnet::load(&model(env, &ai::MODNET), env.device)?;
            // Processeur : une image clé toutes les 0,5 s (environ 1 s de calcul par image) ;
            // carte graphique : toutes les images.
            let every = if m.label() == "CPU" { ((part.fps() / 2.0).round() as usize).max(1) } else { 1 };
            let keys = (0..part.len())
                .step_by(every)
                .map(|i| {
                    step(i);
                    m.mask(&part.frames[i].image).map(|mask| (i, mask))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(isolate::from_keyframes(part, &keys))
        }
        Source::Click => {
            let sam = load_sam(env, sam)?;
            let frame = key.click_frame.min(full.len().saturating_sub(1));
            let embedding = {
                let mut cache = emb.lock().map_err(|e| e.to_string())?;
                match cache.as_ref() {
                    Some((rev, f, e)) if *rev == env.clip_rev && *f == frame => e.clone(),
                    _ => {
                        let e = sam.encode(&full.frames[frame].image)?;
                        *cache = Some((env.clip_rev, frame, e.clone()));
                        e
                    }
                }
            };
            let mask = sam.mask(&embedding, &key.clicks)?;
            Ok(isolate::from_mask(part, frame.saturating_sub(start).min(n - 1), &mask))
        }
    }
}

fn load_sam(env: &Env, cache: &Mutex<Option<(Device, Arc<Sam>)>>) -> Result<Arc<Sam>, String> {
    let mut c = cache.lock().map_err(|e| e.to_string())?;
    if let Some((d, s)) = c.as_ref() {
        if *d == env.device {
            return Ok(s.clone());
        }
    }
    let s = Arc::new(Sam::load(&model(env, &ai::SAM_ENCODER), &model(env, &ai::SAM_DECODER), env.device)?);
    *c = Some((env.device, s.clone()));
    Ok(s)
}

/// Modèles de la source présents ?
pub fn models_ready(downloads: &mut super::super::ai_models::Downloads, work_dir: &Path, s: Source) -> bool {
    s.feature().is_none_or(|f| downloads.installed(work_dir, f))
}

/// Calque coloré du sujet (image `i` du passage) : sujet teinté, fond transparent.
pub fn overlay_image(subject: &Subject, strokes: Option<&Strokes>, i: usize) -> image::RgbaImage {
    let m = isolate::frame_mask(subject, strokes, i.min(subject.masks.len().saturating_sub(1)));
    let [r, g, b, _] = rusty_ui::tokens::ACCENT_TEAL.to_array();
    image::RgbaImage::from_fn(m.width(), m.height(), |x, y| image::Rgba([r, g, b, (m.get_pixel(x, y)[0] as u32 * 110 / 255) as u8]))
}
