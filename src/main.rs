#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// =============================================================================
// Rusty Photo : point d'entrée
//
// Éditeur d'images de la Rusty Suite : calques superposés et déplaçables, dessin
// vectoriel, filtres, détourage automatique (IA locale) et investigation (métadonnées,
// indices d'IA, points jaunes d'imprimante, motifs, injections de prompt).
// Avant l'interface : dossier de données portable, journal, réglages, contrôle de la
// dernière mise à jour (retour arrière automatique) et instance unique.
// =============================================================================

mod ai;
mod app;
mod archive;
mod doc;
mod editor;
mod explorer;
mod filters;
mod forensics;
mod io;
mod lang;
mod matting;
mod measure;
mod paint;
mod project;
mod selection;
mod tabs;
mod text;
mod ui;
mod vector;
mod video;

use rusty_core::{instance, journal, settings, update};

fn main() -> eframe::Result<()> {
    let work_dir = rusty_core::paths::data_dir(app::APP_ID);
    journal::init(app::APP_ID, app::VERSION, &work_dir);
    rusty_core::lang::install_local(lang::PACKS, &work_dir, app::VERSION);

    let settings: app::Settings = settings::load(&work_dir);
    let rolled_back = match update::startup(&work_dir, app::VERSION) {
        update::Startup::Relaunched => return Ok(()),
        update::Startup::RolledBack(v) => Some(v),
        update::Startup::Normal => None,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args_rx = match instance::start(app::APP_ID, &args) {
        instance::Instance::Primary(rx) => rx,
        instance::Instance::Secondary => return Ok(()),
    };
    update::mark_healthy_later(work_dir.clone());
    // Fichier passé en argument (« Ouvrir avec ») : ouvert au démarrage.
    let open = args.iter().map(std::path::PathBuf::from).find(|p| p.is_file());

    let lang = lang::load(&work_dir, &settings.common.language);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            // Linux (Wayland) : identifiant = nom du lanceur du paquet (.desktop).
            .with_app_id("rusty_photo")
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([900.0, 560.0])
            .with_title(app::APP_NAME)
            .with_drag_and_drop(true)
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/img/logo-app-256.png")).unwrap_or_default()),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(app::APP_NAME, options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, lang, work_dir, settings, args_rx, rolled_back, open)))))
}
