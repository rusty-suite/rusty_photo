//! État de Rusty Photo et châssis de la charte (menu latéral, barre d'outils, barre
//! d'état, fenêtres communes : langue, paramètres, mise à jour).

use crate::editor::Editor;
use crate::lang::{self, Lang};
use rusty_core::settings::CommonSettings;
use rusty_core::update::{self, Release, UpdateStatus};
use rusty_ui::rusty_logo::{Logo, LogoAnim};
use rusty_ui::{self as ui_kit, Tone};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Identifiant (dossier portable, journal, dépôt, mises à jour).
pub const APP_ID: &str = "rusty_photo";
pub const APP_NAME: &str = "Rusty Photo";
pub const LICENSE: &str = env!("CARGO_PKG_LICENSE");
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Agent HTTP générique (jamais d'information personnelle).
pub fn user_agent() -> String {
    format!("{APP_ID}/{VERSION}")
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Settings {
    #[serde(default)]
    pub common: CommonSettings,
    /// Dernier dossier utilisé dans les boîtes de dialogue.
    #[serde(default)]
    pub last_dir: Option<PathBuf>,
    /// Qualité JPEG proposée à l'export.
    #[serde(default = "default_quality")]
    pub jpeg_quality: u8,
    /// Question « ouvrir les images et vidéos avec Rusty Photo ? » déjà posée.
    #[serde(default)]
    pub explorer_asked: bool,
    /// Où exécuter les modèles d'IA (processeur, carte graphique ou automatique).
    #[serde(default)]
    pub ai_device: crate::ai::engine::Device,
}

fn default_quality() -> u8 {
    90
}

impl Default for Settings {
    fn default() -> Self {
        Settings { common: CommonSettings::default(), last_dir: None, jpeg_quality: 90, explorer_asked: false, ai_device: Default::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Éditeur d'images (onglets, calques, outils).
    Editor,
    VideoEditor,
    /// Enquête sur l'image affichée.
    Investigation,
    VideoInvestigation,
    /// Révélateur : amplification des mouvements et couleurs invisibles.
    Revealer,
}

pub const SECTIONS: [(Section, &str, &str); 5] = [
    (Section::Editor, "nav.editor", ui_kit::icons::phosphor::PAINT_BRUSH),
    (Section::VideoEditor, "nav.video_editor", ui_kit::icons::phosphor::FILM_STRIP),
    (Section::Investigation, "nav.investigation", ui_kit::icons::phosphor::MAGNIFYING_GLASS),
    (Section::VideoInvestigation, "nav.video_investigation", ui_kit::icons::phosphor::FILM_SLATE),
    (Section::Revealer, "nav.revealer", ui_kit::icons::phosphor::WAVEFORM),
];

pub struct App {
    pub lang: Lang,
    pub work_dir: PathBuf,
    pub settings: Settings,
    pub logo: Logo,
    pub toasts: ui_kit::Toasts,
    pub zones: ui_kit::Zones,
    pub show_language: bool,
    pub show_settings: bool,
    pub show_update: bool,
    pub online: Option<bool>,
    net_rx: Option<Receiver<bool>>,
    lang_rx: Option<Receiver<Result<usize, String>>>,
    pub update: Option<Release>,
    update_rx: Option<Receiver<UpdateStatus>>,
    update_manual: bool,
    pub install_rx: Option<Receiver<Result<(), String>>>,
    args_rx: Receiver<Vec<String>>,

    pub section: Section,
    /// Document affiché (onglet actif) ; les autres onglets sont rangés dans `tabs`.
    pub editor: Option<Editor>,
    /// Onglets, un par image ouverte (voir `tabs.rs`).
    pub tabs: Vec<crate::tabs::Tab>,
    /// Action de la barre d'onglets, appliquée après le dessin de l'image.
    pub tab_action: Option<crate::tabs::TabAction>,
    /// Fermeture de l'onglet affiché demandée alors qu'il a des modifications.
    pub confirm_tab: bool,
    /// Question de l'explorateur remise au prochain lancement (« Plus tard »).
    pub explorer_later: bool,
    /// Fichiers déposés alors qu'une image ou une vidéo est ouverte : on demande quoi en
    /// faire (vrai : vidéos).
    pub pending_drop: Option<(Vec<PathBuf>, bool)>,
    /// Presse-papiers de l'éditeur (Copier / Couper / Coller), commun à tous les onglets.
    pub clipboard: Option<crate::editor::Clip>,
    /// Octets du fichier ouvert (analyse des métadonnées et des données cachées).
    pub file_bytes: Option<std::sync::Arc<Vec<u8>>>,
    pub canvas: crate::ui::canvas::CanvasState,
    pub tools: crate::ui::tools::ToolState,
    pub dialogs: crate::ui::dialogs::Dialogs,
    pub investigation: crate::ui::investigation::InvestigationState,
    pub matting: crate::ui::matting::MattingState,
    /// Modèles d'IA : téléchargement à la demande.
    pub ai: crate::ui::ai_models::Downloads,
    /// Vidéo ouverte (éditeur vidéo, enquête vidéo, révélateur).
    pub video: crate::ui::video::VideoState,
    /// Fermeture demandée avec des modifications non enregistrées.
    pub confirm_close: bool,
    allow_close: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, lang: Lang, work_dir: PathBuf, settings: Settings, args_rx: Receiver<Vec<String>>, rolled_back: Option<String>, open: Option<PathBuf>) -> Self {
        ui_kit::install(&cc.egui_ctx);
        crate::ai::gpu::set_work_dir(&work_dir);
        let tr = lang.clone();
        ui_kit::set_texts(&cc.egui_ctx, ui_kit::KitTexts::from_lookup(|k| tr.t(k)));
        let mut logo = Logo::new(LogoAnim::Scan);
        logo.play_launch(0.0);
        let mut app = Self {
            lang,
            work_dir,
            settings,
            logo,
            toasts: ui_kit::Toasts::default(),
            zones: ui_kit::Zones::default(),
            show_language: false,
            show_settings: false,
            show_update: false,
            online: None,
            net_rx: Some(rusty_core::net::check_in_background(user_agent())),
            lang_rx: None,
            update: None,
            update_rx: None,
            update_manual: false,
            install_rx: None,
            args_rx,
            section: Section::Editor,
            editor: None,
            tabs: Vec::new(),
            tab_action: None,
            confirm_tab: false,
            clipboard: None,
            explorer_later: false,
            pending_drop: None,
            file_bytes: None,
            canvas: Default::default(),
            tools: Default::default(),
            dialogs: Default::default(),
            investigation: Default::default(),
            matting: Default::default(),
            ai: Default::default(),
            video: Default::default(),
            confirm_close: false,
            allow_close: false,
        };
        if let Some(v) = rolled_back {
            let text = app.lang.tf("kit.update_restored_text", &[("version", &v)]);
            app.toasts.push(Tone::Warning, app.lang.t("kit.update_restored"), text);
        }
        if let Some(p) = open {
            app.open_any(&p);
        }
        // Inscriptions de l'explorateur remises à jour (programme portable : il a pu
        // changer de dossier), sans ralentir l'ouverture.
        let tr = app.lang.clone();
        std::thread::spawn(move || crate::explorer::refresh(&tr));
        app
    }

    /// Ouvre un fichier reçu (explorateur, glisser-déposer) : vidéo dans l'éditeur vidéo,
    /// image dans un nouvel onglet de l'éditeur d'images.
    pub fn open_any(&mut self, path: &Path) {
        if crate::ui::video::is_video_file(path) {
            self.section = Section::VideoEditor;
            crate::ui::video::open(self, path);
        } else {
            self.section = Section::Editor;
            self.open_path(path);
        }
    }

    /// Application sans fenêtre ni réseau, pour les tests de l'interface (toile simulée).
    #[cfg(test)]
    pub fn for_tests(ctx: &egui::Context, work_dir: PathBuf) -> App {
        ui_kit::install(ctx);
        let lang = lang::load(&work_dir, "EN_en");
        let (_tx, args_rx) = mpsc::channel();
        App {
            lang,
            work_dir,
            // Jamais de question ni d'écriture dans l'explorateur pendant les tests.
            settings: Settings { explorer_asked: true, ..Settings::default() },
            logo: Logo::new(LogoAnim::Scan),
            toasts: ui_kit::Toasts::default(),
            zones: ui_kit::Zones::default(),
            show_language: false,
            show_settings: false,
            show_update: false,
            online: Some(false),
            net_rx: None,
            lang_rx: None,
            update: None,
            update_rx: None,
            update_manual: false,
            install_rx: None,
            args_rx,
            section: Section::Editor,
            editor: None,
            tabs: Vec::new(),
            tab_action: None,
            confirm_tab: false,
            clipboard: None,
            explorer_later: false,
            pending_drop: None,
            file_bytes: None,
            canvas: Default::default(),
            tools: Default::default(),
            dialogs: Default::default(),
            investigation: Default::default(),
            matting: Default::default(),
            ai: Default::default(),
            video: Default::default(),
            confirm_close: false,
            allow_close: false,
        }
    }

    pub fn save_settings(&self) {
        if let Err(e) = rusty_core::settings::save(&self.work_dir, &self.settings) {
            log::warn!("Réglages non enregistrés : {e}");
        }
    }

    pub fn reload_language(&mut self, ctx: &egui::Context) {
        self.lang = lang::load(&self.work_dir, &self.settings.common.language);
        let tr = self.lang.clone();
        ui_kit::set_texts(ctx, ui_kit::KitTexts::from_lookup(|k| tr.t(k)));
    }

    /// Boîte de dialogue de fichier, dans le dernier dossier utilisé.
    pub fn file_dialog(&self) -> rfd::FileDialog {
        let d = rfd::FileDialog::new();
        match self.settings.last_dir.as_ref().filter(|p| p.is_dir()) {
            Some(dir) => d.set_directory(dir),
            None => d,
        }
    }

    pub fn remember_dir(&mut self, file: &Path) {
        if let Some(dir) = file.parent() {
            self.settings.last_dir = Some(dir.to_path_buf());
            self.save_settings();
        }
    }

    /// Ouvre une image ou un projet dans un nouvel onglet (les autres restent ouverts).
    pub fn open_path(&mut self, path: &Path) {
        match crate::io::open(path) {
            Ok(doc) => {
                let bytes = std::fs::read(path).ok().map(std::sync::Arc::new);
                self.add_document(Editor::new(doc, Some(path.to_path_buf())), bytes);
                self.remember_dir(path);
                log::info!("Fichier ouvert");
            }
            Err(e) => {
                self.toasts.push(Tone::Error, self.lang.t("file.open_failed"), e);
            }
        }
    }

    pub fn browse_open(&mut self) {
        let filter_name = self.lang.t("file.images");
        // Plusieurs fichiers choisis : un onglet chacun.
        for p in self.file_dialog().add_filter(filter_name, crate::io::OPEN_EXTENSIONS).pick_files().unwrap_or_default() {
            self.open_path(&p);
        }
    }

    /// Ajoute une ou plusieurs images en calques superposés au document ouvert.
    pub fn browse_add_layers(&mut self) {
        let filter_name = self.lang.t("file.images");
        let Some(files) = self.file_dialog().add_filter(filter_name, crate::io::OPEN_EXTENSIONS).pick_files() else { return };
        self.add_files_as_layers(&files);
    }

    /// Nouveau document vierge.
    pub fn new_document(&mut self, w: u32, h: u32, transparent: bool) {
        let bg = if transparent { image::Rgba([0, 0, 0, 0]) } else { image::Rgba([255, 255, 255, 255]) };
        let doc = crate::doc::Document::blank(w, h, bg, &self.lang.t("layers.background"));
        self.add_document(Editor::new(doc, None), None);
    }

    /// Enregistre le document : projet `.rphoto` (calques gardés) ou image au format voulu.
    pub fn save_to(&mut self, path: &Path, format: crate::io::Export) -> bool {
        let Some(ed) = self.editor.as_mut() else { return false };
        match crate::io::save(&ed.doc, path, format) {
            Ok(()) => {
                if format == crate::io::Export::Project {
                    ed.path = Some(path.to_path_buf());
                    ed.dirty = false;
                }
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.toasts.push(Tone::Success, self.lang.t("file.saved"), name);
                self.remember_dir(path);
                true
            }
            Err(e) => {
                self.toasts.push(Tone::Error, self.lang.t("file.save_failed"), e);
                false
            }
        }
    }

    fn poll_kit(&mut self, ctx: &egui::Context) {
        if let Some(online) = self.net_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.net_rx = None;
            self.online = Some(online);
            if online {
                let (dir, ua) = (self.work_dir.clone(), user_agent());
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(rusty_core::lang::refresh_remote(APP_ID, lang::PACKS, &dir, &ua));
                });
                self.lang_rx = Some(rx);
                if self.settings.common.check_updates {
                    self.start_update_check(false);
                }
            }
        }
        if let Some(Ok(n)) = self.lang_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.lang_rx = None;
            if n > 0 {
                self.reload_language(ctx);
            }
        }
        if let Some(status) = self.update_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.update_rx = None;
            let manual = std::mem::take(&mut self.update_manual);
            match status {
                UpdateStatus::Available(release) => {
                    self.update = Some(release);
                    if manual {
                        self.show_update = true;
                    }
                }
                UpdateStatus::UpToDate => {
                    if manual {
                        self.toasts.push(Tone::Success, self.lang.t("kit.update_up_to_date"), String::new());
                    }
                }
                UpdateStatus::RateLimited => {
                self.toasts.push(Tone::Warning, self.lang.t("kit.update_rate_limited"), String::new());
            }
                UpdateStatus::Failed(e) => {
                    log::warn!("Vérification des mises à jour impossible : {e}");
                    if manual {
                        self.toasts.push(Tone::Error, self.lang.t("kit.update_failed"), e);
                    }
                }
            }
        }
        if let Some(result) = self.install_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.install_rx = None;
            match result {
                Ok(()) => {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).spawn();
                    }
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(e) => {
                    self.show_update = false;
                    self.toasts.push(Tone::Error, self.lang.t("kit.update_failed"), e);
                }
            }
        }
        // Second lancement : fichier transmis ouvert ici, fenêtre ramenée au premier plan.
        let forwarded: Vec<Vec<String>> = self.args_rx.try_iter().collect();
        if !forwarded.is_empty() {
            for p in forwarded.into_iter().flatten().map(PathBuf::from).filter(|p| p.is_file()) {
                self.open_any(&p);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    pub fn start_update_check(&mut self, manual: bool) {
        if self.update_rx.is_some() {
            return;
        }
        let (dir, ua) = (self.work_dir.clone(), user_agent());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let f = if manual { update::check_now } else { update::check_throttled };
            let _ = tx.send(f(&dir, APP_ID, APP_ID, VERSION, &ua));
        });
        self.update_rx = Some(rx);
        self.update_manual = manual;
    }

    pub fn checking_update(&self) -> bool {
        self.update_rx.is_some()
    }

    fn start_install(&mut self) {
        let Some(release) = self.update.clone() else { return };
        let (dir, ua) = (self.work_dir.clone(), user_agent());
        let checksum_text = self.lang.t("kit.update_checksum");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let r = update::install(&release, VERSION, &dir, &ua).map_err(|e| match e {
                update::UpdateError::Checksum => checksum_text,
                other => other.to_string(),
            });
            let _ = tx.send(r);
        });
        self.install_rx = Some(rx);
    }

    pub fn app_info(&self) -> ui_kit::AppInfo {
        ui_kit::AppInfo { name: APP_NAME.into(), description: self.lang.t("app.description"), version: VERSION.into() }
    }

    fn kit_windows(&mut self, ctx: &egui::Context) {
        let lang = self.lang.clone();
        let tr = |k: &str| lang.t(k);
        let langs: Vec<(String, String)> = rusty_core::lang::STEMS.iter().map(|s| (s.to_string(), rusty_core::lang::language_name(lang::PACKS, s))).collect();
        let folder = self.work_dir.join("lang").display().to_string();
        if let Some(stem) = ui_kit::language_window(ctx, &mut self.show_language, &tr, &lang.stem, &langs, &folder) {
            self.settings.common.language = stem;
            self.save_settings();
            self.reload_language(ctx);
        }
        crate::ui::settings::show(self, ctx);
        if let Some(v) = self.update.as_ref().map(|r| r.version.clone()) {
            let installing = self.install_rx.is_some();
            if ui_kit::update_window(ctx, &mut self.show_update, &tr, &v, installing) == ui_kit::UpdateChoice::Install && !installing {
                self.start_install();
            }
        }
    }

    /// Fichiers glissés sur la fenêtre : le premier s'ouvre (ou s'ajoute en calques si un
    /// document est déjà ouvert).
    fn handle_drop(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if files.is_empty() {
            return;
        }
        let video_page = matches!(self.section, Section::VideoEditor | Section::VideoInvestigation | Section::Revealer);
        // Vidéo (ou fichier déposé sur une page vidéo) : à ajouter ou à ouvrir à la place.
        if video_page || crate::ui::video::is_video_file(&files[0]) {
            if !video_page {
                self.section = Section::VideoEditor;
            }
            if self.video.clip.is_some() {
                self.pending_drop = Some((files, true));
            } else {
                crate::ui::video::open(self, &files[0]);
            }
            return;
        }
        // Images : sans image ouverte, chacune dans son onglet ; sinon on demande.
        if self.editor.is_none() {
            for f in &files {
                self.open_path(f);
            }
        } else {
            self.pending_drop = Some((files, false));
        }
    }

    /// Ajoute des images en calques au document affiché.
    pub fn add_files_as_layers(&mut self, files: &[PathBuf]) {
        for f in files {
            match crate::io::open(f) {
                Ok(doc) => {
                    let name = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let img = doc.composite();
                    if let Some(ed) = self.editor.as_mut() {
                        ed.add_image_layer(img, &name);
                    }
                }
                Err(e) => {
                    self.toasts.push(Tone::Error, self.lang.t("file.open_failed"), e);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Fermeture avec des modifications non enregistrées : question d'abord.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.show_first_dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }
        let now = ctx.input(|i| i.time);
        self.zones.begin_frame(ctx);
        self.poll_kit(ctx);
        self.handle_drop(ctx);
        crate::ui::matting::poll(self, ctx);
        crate::ui::ai_models::poll(self, ctx);
        crate::ui::investigation::poll(self, ctx);
        crate::ui::video::poll(self, ctx);

        let languages = self.lang.tf("kit.languages_count", &[("count", &rusty_core::lang::STEMS.len().to_string())]);
        let update_version = self.update.as_ref().map(|r| r.version.clone());
        let mut action = ui_kit::status_bar(ctx, &ui_kit::StatusInfo { online: self.online, languages: &languages, update: update_version.as_deref(), version: VERSION });
        let info = self.app_info();
        let labels: Vec<String> = SECTIONS.iter().map(|(_, key, _)| self.lang.t(key)).collect();
        let items: Vec<ui_kit::SidebarItem> = SECTIONS.iter().zip(&labels).map(|((_, _, icon), label)| ui_kit::SidebarItem { icon, label }).collect();
        let mut selected = SECTIONS.iter().position(|(s, _, _)| *s == self.section).unwrap_or(0);
        let collapsed_before = self.settings.common.sidebar_collapsed;
        let a = ui_kit::sidebar(ctx, &mut self.logo, &info, &items, &mut selected, &mut self.settings.common.sidebar_collapsed);
        if a != ui_kit::ChromeAction::None {
            action = a;
        }
        self.section = SECTIONS[selected.min(SECTIONS.len() - 1)].0;
        if self.settings.common.sidebar_collapsed != collapsed_before {
            self.save_settings();
        }
        let title = match self.editor.as_ref().and_then(|e| e.path.as_ref()) {
            Some(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            None => labels[selected.min(labels.len() - 1)].clone(),
        };
        let mut file_action = None;
        let a = ui_kit::toolbar(ctx, &title, |ui| file_action = crate::ui::file_toolbar(self, ui));
        if a != ui_kit::ChromeAction::None {
            action = a;
        }
        if let Some(fa) = file_action {
            crate::ui::run_file_action(self, fa);
        }
        match action {
            ui_kit::ChromeAction::Settings | ui_kit::ChromeAction::About => self.show_settings = true,
            ui_kit::ChromeAction::Language => self.show_language = true,
            ui_kit::ChromeAction::Update => self.show_update = true,
            ui_kit::ChromeAction::None => {}
        }

        // Barre d'onglets : dessinée en lecture seule, l'action est appliquée à la fin.
        if !self.tabs.is_empty() {
            let mut requested = None;
            egui::TopBottomPanel::top("doc_tabs").frame(egui::Frame::new().fill(ui_kit::tokens::BG_PANEL).inner_margin(egui::Margin::symmetric(8, 4))).show(ctx, |ui| {
                requested = crate::ui::tabs::bar(self, ui);
            });
            if requested.is_some() {
                self.tab_action = requested;
            }
        }
        match self.section {
            Section::Editor => crate::ui::editor_view::show(self, ctx, now),
            Section::Investigation => {
                ui_kit::content(ctx, false, |ui| crate::ui::investigation::show(self, ui));
            }
            Section::VideoEditor => {
                ui_kit::content(ctx, false, |ui| crate::ui::video_editor::show(self, ui));
            }
            Section::VideoInvestigation => {
                ui_kit::content(ctx, false, |ui| crate::ui::video_investigation::show(self, ui));
            }
            Section::Revealer => {
                ui_kit::content(ctx, false, |ui| crate::ui::revealer::show(self, ui));
            }
        }

        crate::ui::dialogs::show(self, ctx);
        crate::ui::matting::window(self, ctx);
        crate::ui::video::ffmpeg_window(self, ctx);
        crate::ui::settings::explorer_question(self, ctx);
        crate::ui::dialogs::drop_choice(self, ctx);
        self.kit_windows(ctx);
        self.toasts.show(ctx);
        self.zones.end_frame(ctx);
        // Actions différées : rien n'a changé de document pendant le dessin.
        if let Some(a) = self.tab_action.take() {
            self.apply_tab_action(a);
        }
        if self.confirm_tab {
            use crate::ui::dialogs::SaveAnswer;
            match crate::ui::dialogs::ask_save(self, ctx, "confirm_tab", "close.tab_text") {
                SaveAnswer::Saved | SaveAnswer::Discarded => {
                    self.confirm_tab = false;
                    if let Some(i) = self.active_tab() {
                        self.close_tab_now(i);
                    }
                }
                SaveAnswer::Cancel => self.confirm_tab = false,
                SaveAnswer::Pending => {}
            }
        }
        if self.confirm_close {
            use crate::ui::dialogs::SaveAnswer;
            match crate::ui::dialogs::ask_save(self, ctx, "confirm_close", "close.text") {
                // Image enregistrée : la question passe à la suivante, s'il en reste.
                SaveAnswer::Saved if self.show_first_dirty() => {}
                SaveAnswer::Saved | SaveAnswer::Discarded => {
                    self.confirm_close = false;
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                SaveAnswer::Cancel => self.confirm_close = false,
                SaveAnswer::Pending => {}
            }
        }
    }
}
