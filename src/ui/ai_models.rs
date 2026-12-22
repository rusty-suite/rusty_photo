//! Modèles d'IA dans l'interface : téléchargement à la demande (taille et licence
//! affichées, accord par un clic, progression), commun à toutes les pages qui en ont besoin.

use crate::ai::Feature;
use crate::app::App;
use crate::lang::Lang;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

/// Téléchargement en cours (un à la fois) et état connu des modèles.
#[derive(Default)]
pub struct Downloads {
    progress: Arc<AtomicU64>,
    rx: Option<(Feature, Receiver<Result<(), String>>)>,
    /// Fonctions dont les modèles sont vérifiés présents (évite de relire les fichiers à
    /// chaque image ; mis à jour à la fin d'un téléchargement).
    ready: Vec<Feature>,
    checked: Vec<Feature>,
}

impl Downloads {
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// Modèles de `f` présents et intacts (vérifiés une fois par lancement).
    pub fn installed(&mut self, work_dir: &Path, f: Feature) -> bool {
        if !self.checked.contains(&f) {
            self.checked.push(f);
            if f.installed(work_dir) {
                self.ready.push(f);
            }
        }
        self.ready.contains(&f)
    }

    /// Encadré « modèle nécessaire » : taille, licence, bouton de téléchargement et
    /// progression. Renvoie vrai si les modèles sont prêts (rien n'est alors affiché).
    pub fn panel(&mut self, ui: &mut egui::Ui, lang: &Lang, work_dir: &Path, f: Feature) -> bool {
        if self.installed(work_dir, f) {
            return true;
        }
        let size = format!("{:.0} MB", f.size() as f64 / 1e6);
        let licenses: Vec<&str> = f.models().iter().map(|m| m.license).collect();
        let mut go = false;
        egui::Frame::new().fill(tk::BG_RAISED).corner_radius(6.0).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.add(egui::Label::new(Text::Caption.rich(lang.tf("ai.needed", &[("name", &lang.t(feature_key(f))), ("size", &size), ("license", &licenses.join(", "))])).color(tk::TEXT_SECONDARY)).wrap());
            match &self.rx {
                Some((busy, _)) if *busy == f => {
                    let done = self.progress.load(Ordering::Relaxed) as f32 / f.size().max(1) as f32;
                    ui.add(egui::ProgressBar::new(done.clamp(0.0, 1.0)).show_percentage());
                }
                other => {
                    ui.add_enabled_ui(other.is_none(), |ui| {
                        go = ui_kit::button_icon(ui, ph::DOWNLOAD_SIMPLE, &lang.t("ai.download"), ButtonKind::Secondary).clicked();
                    });
                }
            }
            ui.label(Text::Caption.rich(lang.t("ai.local")).color(tk::TEXT_MUTED));
        });
        if go {
            self.start(work_dir, f);
        }
        false
    }

    fn start(&mut self, work_dir: &Path, f: Feature) {
        let (dir, ua, progress) = (work_dir.to_path_buf(), crate::app::user_agent(), self.progress.clone());
        progress.store(0, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f.download(&dir, &ua, progress));
        });
        self.rx = Some((f, rx));
    }
}

/// Nom affiché d'une fonction.
pub fn feature_key(f: Feature) -> &'static str {
    match f {
        Feature::Object => "ai.object",
        Feature::Person => "ai.person",
        Feature::Click => "ai.click",
        Feature::Face => "ai.face",
        Feature::Gpu => "ai.gpu",
    }
}

pub fn poll(app: &mut App, ctx: &egui::Context) {
    if app.ai.busy() {
        ctx.request_repaint_after(std::time::Duration::from_millis(150));
    }
    let Some(r) = app.ai.rx.as_ref().and_then(|(_, rx)| rx.try_recv().ok()) else { return };
    let Some((f, _)) = app.ai.rx.take() else { return };
    match r {
        Ok(()) => {
            app.ai.ready.push(f);
            app.toasts.push(Tone::Success, app.lang.tf("ai.downloaded", &[("name", &app.lang.t(feature_key(f)))]), String::new());
        }
        Err(e) => {
            app.toasts.push(Tone::Error, app.lang.t("ai.download_failed"), e);
        }
    }
}

