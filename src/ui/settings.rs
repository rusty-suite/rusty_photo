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
    let work_dir = app.work_dir.clone();
    let mut device = app.settings.ai_device;
    let gpu = crate::ai::engine::gpu_status();
    let (mut open_with, mut verb) = (crate::explorer::media_type(&lang).is_registered(), crate::explorer::open_verb(&lang).is_registered());
    let (open_with_before, verb_before) = (open_with, verb);
    let mut make_default = false;
    let downloads = &mut app.ai;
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
            ui.separator();
            ai_section(ui, &lang, downloads, &work_dir, &mut device, &gpu);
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
                let models: Vec<String> = crate::ai::Feature::ALL.iter().filter(|f| **f != crate::ai::Feature::Gpu).flat_map(|f| f.models()).map(|m| format!("{} ({})", m.file.trim_end_matches(".onnx"), m.license)).collect();
                info_row(ui, &lang.t("settings.model"), &models.join(", "));
            });
        },
        |_| {},
    );
    if device != app.settings.ai_device {
        app.settings.ai_device = device;
        app.save_settings();
    }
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

/// Intelligence artificielle : où calculer, et modèles présents ou à télécharger.
fn ai_section(ui: &mut egui::Ui, lang: &crate::lang::Lang, downloads: &mut crate::ui::ai_models::Downloads, work_dir: &std::path::Path, device: &mut crate::ai::engine::Device, gpu: &Result<String, String>) {
    use crate::ai::engine::Device;
    ui.label(Text::Heading.rich(lang.t("ai.title")).color(tk::TEXT_PRIMARY));
    ui_kit::setting_row(ui, &lang.t("ai.device"), Some(&lang.t("ai.device_help")), |ui| {
        let choices = [Device::Auto, Device::Cpu, Device::Gpu];
        let labels: Vec<String> = ["ai.device_auto", "ai.device_cpu", "ai.device_gpu"].iter().map(|k| lang.t(k)).collect();
        let mut i = choices.iter().position(|d| d == device).unwrap_or(0);
        ui_kit::select(ui, "ai_device", &mut i, &labels);
        *device = choices[i];
    });
    let (text, color) = match gpu {
        Ok(name) => (lang.tf("ai.gpu_ready", &[("name", name)]), tk::SUCCESS),
        Err(_) => (lang.t("ai.gpu_missing"), tk::TEXT_MUTED),
    };
    ui.add(egui::Label::new(Text::Caption.rich(text).color(color)).wrap());
    for f in crate::ai::Feature::ALL {
        ui.horizontal(|ui| {
            ui.label(Text::Label.rich(lang.t(crate::ui::ai_models::feature_key(f))).color(tk::TEXT_SECONDARY));
            if downloads.installed(work_dir, f) {
                ui.label(Text::Caption.rich(lang.t("ai.installed")).color(tk::SUCCESS));
            }
        });
        downloads.panel(ui, lang, work_dir, f);
    }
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
/// images et vidéos avec Rusty Photo. Chaque choix dit ce qu'il fait et ce qu'il ne
/// change pas ; « Plus tard » repose la question au prochain lancement. Rien n'est inscrit
/// sans réponse ; jamais pendant le développement (aucune écriture dans l'explorateur
/// depuis une version de travail).
pub fn explorer_question(app: &mut App, ctx: &egui::Context) {
    if app.settings.explorer_asked || app.explorer_later || cfg!(debug_assertions) {
        return;
    }
    let (open, choice) = question_dialog(app, ctx);
    let lang = app.lang.clone();
    match choice {
        Choice::OpenWith => {
            let r = crate::explorer::set_open_with(&lang, true).and(crate::explorer::set_verb(&lang, true));
            report(app, r);
        }
        Choice::Default => {
            let _ = crate::explorer::set_verb(&lang, true);
            request_default(app);
        }
        // Plus tard (ou fenêtre fermée) : rien d'inscrit, question reposée au prochain lancement.
        Choice::Later => app.explorer_later = true,
        Choice::Nothing | Choice::None => {}
    }
    if !open && choice == Choice::None {
        app.explorer_later = true;
    }
    if matches!(choice, Choice::OpenWith | Choice::Default | Choice::Nothing) {
        app.settings.explorer_asked = true;
        app.save_settings();
    }
}

/// Dessine la question ; renvoie (fenêtre encore ouverte, choix fait).
fn question_dialog(app: &App, ctx: &egui::Context) -> (bool, Choice) {
    let lang = app.lang.clone();
    let (mut open, mut choice, mut later) = (true, Choice::None, false);
    ui_kit::dialog(
        ctx,
        "explorer_question",
        ui_kit::icons::phosphor::IMAGE,
        &lang.t("explorer.question_title"),
        &mut open,
        |ui| {
            ui.set_max_width(520.0);
            ui.add(egui::Label::new(Text::Body.rich(lang.t("explorer.question_text")).color(tk::TEXT_SECONDARY)).wrap());
            ui.add_space(tk::SPACE_2);
            // Trois choix, chacun avec ce qu'il fait réellement.
            let options = [
                (Choice::OpenWith, ui_kit::icons::phosphor::LIST_PLUS, "explorer.choice_open_with", "explorer.choice_open_with_help", ButtonKind::Primary),
                (Choice::Default, ui_kit::icons::phosphor::CURSOR_CLICK, "explorer.choice_default", "explorer.choice_default_help", ButtonKind::Secondary),
                (Choice::Nothing, ui_kit::icons::phosphor::PROHIBIT, "explorer.choice_nothing", "explorer.choice_nothing_help", ButtonKind::Secondary),
            ];
            for (c, icon, label, help, kind) in options {
                ui_kit::card(ui, |ui| {
                    if ui_kit::button_icon(ui, icon, &lang.t(label), kind).clicked() {
                        choice = c;
                    }
                    ui.add(egui::Label::new(Text::Caption.rich(lang.t(help)).color(tk::TEXT_SECONDARY)).wrap());
                });
            }
        },
        |ui| {
            later = ui_kit::button(ui, &lang.t("explorer.question_later"), ButtonKind::Quiet).clicked();
        },
    );
    if later {
        choice = Choice::Later;
    }
    (open, choice)
}

/// Réponse à la question de l'explorateur.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    None,
    OpenWith,
    Default,
    Nothing,
    Later,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La question se dessine (elle n'apparaît jamais en version de travail, d'où ce test),
    /// sans aucune écriture dans l'explorateur.
    #[test]
    fn explorer_question_draws_its_three_choices() {
        let ctx = egui::Context::default();
        let app = App::for_tests(&ctx, std::env::temp_dir().join(format!("rusty_photo_q_{}", std::process::id())));
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let (open, choice) = question_dialog(&app, ctx);
                assert!(open && choice == Choice::None, "aucun choix sans clic");
            });
        }
    }
}
