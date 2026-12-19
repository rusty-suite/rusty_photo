//! Fenêtre des paramètres (rouage de l'en-tête) : réglages généraux et « À propos ».

use super::info_row;
use crate::app::{App, LICENSE, REPOSITORY};
use rusty_ui::{self as ui_kit, tokens as tk, ButtonKind, Text, Tone};

pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.show_settings {
        return;
    }
    let title = app.lang.t("settings.title");
    let info = app.app_info();
    let mut open = true;
    let mut check_updates = app.settings.common.check_updates;
    let lang = app.lang.clone();
    let (checking, mut check_now) = (app.checking_update(), false);
    let model = crate::matting::installed(&app.work_dir, &crate::matting::U2NETP);
    let (mut open_with, mut verb) = (crate::explorer::media_type(&lang).is_registered(), crate::explorer::open_verb(&lang).is_registered());
    let (open_with_before, verb_before) = (open_with, verb);
    let mut make_default = false;
    ui_kit::dialog(
        ctx,
        "settings",
        ui_kit::icons::GEAR,
        &title,
        &mut open,
        |ui| {
            ui.spacing_mut().item_spacing.y = tk::SPACE_3;
            ui_kit::setting_row(ui, &lang.t("settings.check_updates"), Some(&lang.t("settings.check_updates_help")), |ui| {
                let text = lang.t(if check_updates { "settings.on" } else { "settings.off" });
                ui_kit::slider2(ui, &mut check_updates, &text);
            });
            ui.add_enabled_ui(!checking, |ui| {
                if ui_kit::button_icon(ui, ui_kit::icons::UPDATE, &lang.t("kit.update_check_now"), ui_kit::ButtonKind::Secondary).clicked() {
                    check_now = true;
                }
            });
            ui.label(Text::Caption.rich(lang.t(if model { "settings.model_installed" } else { "settings.model_missing" })).color(tk::TEXT_MUTED));
            ui.separator();
            ui.label(Text::Heading.rich(lang.t("explorer.title")).color(tk::TEXT_PRIMARY));
            ui_kit::setting_row(ui, &lang.t("explorer.open_with"), Some(&lang.t("explorer.open_with_help")), |ui| {
                let text = lang.t(if open_with { "settings.on" } else { "settings.off" });
                ui_kit::slider2(ui, &mut open_with, &text);
            });
            ui_kit::setting_row(ui, &lang.t("explorer.verb"), Some(&lang.t("explorer.verb_help")), |ui| {
                let text = lang.t(if verb { "settings.on" } else { "settings.off" });
                ui_kit::slider2(ui, &mut verb, &text);
            });
            if ui_kit::button(ui, &lang.t("explorer.make_default"), ButtonKind::Secondary).on_hover_text(lang.t("explorer.make_default_help")).clicked() {
                make_default = true;
            }
            ui.separator();
            ui.label(Text::Heading.rich(lang.t("settings.about")).color(tk::TEXT_PRIMARY));
            ui.label(Text::BodyStrong.rich(&info.name).color(tk::TEXT_PRIMARY));
            ui.label(Text::Body.rich(&info.description).color(tk::TEXT_SECONDARY));
            egui::Grid::new("about_grid").num_columns(2).spacing([tk::SPACE_4, tk::SPACE_1]).show(ui, |ui| {
                info_row(ui, &lang.t("settings.version"), &info.version);
                info_row(ui, &lang.t("settings.license"), LICENSE);
                info_row(ui, &lang.t("settings.repository"), REPOSITORY);
                info_row(ui, &lang.t("settings.model"), "U²-Net (Apache-2.0)");
            });
        },
        |_| {},
    );
    if check_updates != app.settings.common.check_updates {
        app.settings.common.check_updates = check_updates;
        app.save_settings();
    }
    if check_now {
        app.start_update_check(true);
    }
    if open_with != open_with_before {
        report(app, crate::explorer::set_open_with(&lang, open_with));
    }
    if verb != verb_before {
        report(app, crate::explorer::set_verb(&lang, verb));
    }
    if make_default {
        request_default(app);
    }
    app.show_settings = open;
}

fn report(app: &mut App, r: Result<(), String>) {
    match r {
        Ok(()) => {
            app.toasts.push(Tone::Success, app.lang.t("explorer.saved"), String::new());
        }
        Err(e) => {
            app.toasts.push(Tone::Error, app.lang.t("explorer.failed"), e);
        }
    }
}

fn request_default(app: &mut App) {
    match crate::explorer::request_default(&app.lang) {
        Ok(rusty_core::shell::DefaultRequest::SettingsOpened) => {
            app.toasts.push(Tone::Info, app.lang.t("explorer.settings_opened"), app.lang.t("explorer.settings_opened_text"));
        }
        Ok(rusty_core::shell::DefaultRequest::Done) => {
            app.toasts.push(Tone::Success, app.lang.t("explorer.default_done"), String::new());
        }
        Err(e) => {
            app.toasts.push(Tone::Error, app.lang.t("explorer.failed"), e);
        }
    }
}

/// Une seule fois, au premier lancement de la version installée : proposer d'ouvrir les
/// images et vidéos avec Rusty Photo. Rien n'est inscrit sans réponse ; jamais pendant le
/// développement (aucune écriture dans l'explorateur depuis une version de travail).
pub fn explorer_question(app: &mut App, ctx: &egui::Context) {
    if app.settings.explorer_asked || cfg!(debug_assertions) {
        return;
    }
    let lang = app.lang.clone();
    let (mut open, mut choice) = (true, 0);
    ui_kit::dialog(
        ctx,
        "explorer_question",
        ui_kit::icons::phosphor::IMAGE,
        &lang.t("explorer.question_title"),
        &mut open,
        |ui| {
            ui.set_max_width(460.0);
            ui.add(egui::Label::new(Text::Body.rich(lang.t("explorer.question_text")).color(tk::TEXT_SECONDARY)).wrap());
        },
        |ui| {
            if ui_kit::button(ui, &lang.t("explorer.question_yes"), ButtonKind::Primary).clicked() {
                choice = 1;
            }
            if ui_kit::button(ui, &lang.t("explorer.make_default"), ButtonKind::Secondary).clicked() {
                choice = 2;
            }
            if ui_kit::button(ui, &lang.t("explorer.question_no"), ButtonKind::Quiet).clicked() {
                choice = 3;
            }
        },
    );
    match choice {
        1 => {
            let r = crate::explorer::set_open_with(&lang, true).and(crate::explorer::set_verb(&lang, true));
            report(app, r);
        }
        2 => {
            let _ = crate::explorer::set_verb(&lang, true);
            request_default(app);
        }
        _ => {}
    }
    if choice != 0 || !open {
        app.settings.explorer_asked = true;
        app.save_settings();
    }
}
