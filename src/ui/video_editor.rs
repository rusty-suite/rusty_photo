//! Page « Éditeur vidéo » : lecture, découpe du début et de la fin, vitesse, lecture à
//! l'envers, export (GIF animé ou suite d'images PNG), et envoi d'une image vers
//! l'éditeur d'images.

use crate::app::App;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if super::video::empty_or_loading(app, ui) {
        return;
    }
    super::video::header(app, ui);
    let lang = app.lang.clone();
    let rev = app.video.revision;
    let Some(clip) = app.video.clip.as_ref() else { return };
    let max_h = (ui.available_height() - 200.0).max(160.0);
    super::video::player(ui, "editor", clip, rev, &mut app.video.player, max_h);
    let last = clip.len().saturating_sub(1);
    let mut action: Option<Edit> = None;
    ui_kit::card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(Text::Label.rich(lang.t("video.trim")).color(tk::TEXT_SECONDARY));
            let (mut a, mut b) = app.video.trim;
            ui.add(egui::DragValue::new(&mut a).range(0..=last).prefix(format!("{} ", lang.t("video.from"))));
            ui.add(egui::DragValue::new(&mut b).range(0..=last).prefix(format!("{} ", lang.t("video.to"))));
            if ui_kit::button(ui, &lang.t("video.here_start"), ButtonKind::Quiet).clicked() {
                a = app.video.player.frame;
            }
            if ui_kit::button(ui, &lang.t("video.here_end"), ButtonKind::Quiet).clicked() {
                b = app.video.player.frame;
            }
            app.video.trim = (a.min(b), b.max(a));
            if ui_kit::button(ui, &lang.t("video.apply_trim"), ButtonKind::Secondary).clicked() {
                action = Some(Edit::Trim);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(Text::Label.rich(lang.t("video.speed")).color(tk::TEXT_SECONDARY));
            ui.add(egui::Slider::new(&mut app.video.speed, 0.1..=8.0).logarithmic(true).suffix(" ×"));
            if ui_kit::button(ui, &lang.t("video.apply_speed"), ButtonKind::Secondary).clicked() {
                action = Some(Edit::Speed);
            }
            if ui_kit::button_icon(ui, ph::ARROW_U_UP_LEFT, &lang.t("video.reverse"), ButtonKind::Secondary).clicked() {
                action = Some(Edit::Reverse);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui_kit::button_icon(ui, ph::IMAGE, &lang.t("video.to_editor"), ButtonKind::Secondary).on_hover_text(lang.t("video.to_editor_tip")).clicked() {
                action = Some(Edit::ToEditor);
            }
            if ui_kit::button_icon(ui, ph::GIF, &lang.t("video.export_gif"), ButtonKind::Primary).clicked() {
                action = Some(Edit::ExportGif);
            }
            if ui_kit::button_icon(ui, ph::FOLDER_SIMPLE, &lang.t("video.export_frames"), ButtonKind::Secondary).clicked() {
                action = Some(Edit::ExportFrames);
            }
        });
    });
    if let Some(a) = action {
        run(app, a);
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Trim,
    Speed,
    Reverse,
    ToEditor,
    ExportGif,
    ExportFrames,
}

fn run(app: &mut App, a: Edit) {
    let lang = app.lang.clone();
    let Some(clip) = app.video.clip.as_mut() else { return };
    match a {
        Edit::Trim => {
            let (s, e) = app.video.trim;
            clip.trim(s, e);
        }
        Edit::Speed => clip.set_speed(app.video.speed),
        Edit::Reverse => clip.reverse(),
        Edit::ToEditor => {
            if let Some(f) = clip.frames.get(app.video.player.frame) {
                let img = f.image.as_ref().clone();
                super::video::frame_to_editor(app, &img);
            }
            return;
        }
        Edit::ExportGif => {
            let Some(path) = app.file_dialog().add_filter("GIF", &["gif"]).set_file_name(concat!("video", ".gif")).save_file() else { return };
            let Some(clip) = app.video.clip.as_ref() else { return };
            let result = crate::video::encode_gif(clip).and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()));
            match result {
                Ok(()) => {
                    app.toasts.push(Tone::Success, lang.t("file.saved"), String::new());
                }
                Err(e) => {
                    app.toasts.push(Tone::Error, lang.t("file.save_failed"), e);
                }
            }
            return;
        }
        Edit::ExportFrames => {
            let Some(dir) = app.file_dialog().pick_folder() else { return };
            let Some(clip) = app.video.clip.as_ref() else { return };
            match crate::video::export_sequence(clip, &dir, "frame") {
                Ok(n) => {
                    app.toasts.push(Tone::Success, lang.tf("video.frames_saved", &[("count", &n.to_string())]), String::new());
                }
                Err(e) => {
                    app.toasts.push(Tone::Error, lang.t("file.save_failed"), e);
                }
            }
            return;
        }
    }
    // Clip modifié : découpe remise à tout le clip, lecture au début, résultats à refaire.
    let len = app.video.clip.as_ref().map_or(0, |c| c.len());
    app.video.trim = (0, len.saturating_sub(1));
    app.video.player.frame = 0;
    app.video.revision += 1;
    app.video.investigation = Default::default();
    app.video.revealer = Default::default();
}
