//! Page « Éditeur vidéo » : lecture (passage en boucle, zoom, plein écran), garder le
//! passage choisi, vitesse, lecture à l'envers, rotation et miroir, export au format
//! choisi, et envoi d'une image vers l'éditeur d'images.

use crate::app::App;
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if super::video::empty_or_loading(app, ui) {
        return;
    }
    super::video::header(app, ui);
    let lang = app.lang.clone();
    let rev = app.video.revision;
    let backdrop = (app.tools.backdrop, app.tools.backdrop_color);
    let Some(clip) = app.video.clip.as_ref() else { return };
    let height = (ui.available_height() - 230.0).max(160.0);
    super::video::player(ui, "editor", clip, rev, &mut app.video.player, height, None, backdrop);
    let has_range = app.video.player.range.is_some();
    let mut action: Option<Edit> = None;
    ui_kit::card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(has_range, |ui| {
                if ui_kit::button_icon(ui, ph::SCISSORS, &lang.t("video.keep_range"), ButtonKind::Secondary).on_hover_text(lang.t("video.keep_range_tip")).clicked() {
                    action = Some(Edit::KeepRange);
                }
            });
            if !has_range {
                ui.label(Text::Caption.rich(lang.t("video.range_hint")).color(tk::TEXT_MUTED));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(Text::Label.rich(lang.t("video.speed")).color(tk::TEXT_SECONDARY));
            ui.add(egui::Slider::new(&mut app.video.speed, 0.05..=20.0).logarithmic(true).suffix(" ×"));
            if ui_kit::button(ui, &lang.t("video.apply_speed"), ButtonKind::Secondary).clicked() {
                action = Some(Edit::Speed);
            }
            if ui_kit::button_icon(ui, ph::ARROW_U_UP_LEFT, &lang.t("video.reverse"), ButtonKind::Secondary).clicked() {
                action = Some(Edit::Reverse);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(Text::Label.rich(lang.t("video.orientation")).color(tk::TEXT_SECONDARY));
            for (edit, icon, key) in [
                (Edit::Rotate(3), ph::ARROW_COUNTER_CLOCKWISE, "menu.rotate_ccw"),
                (Edit::Rotate(1), ph::ARROW_CLOCKWISE, "menu.rotate_cw"),
                (Edit::Rotate(2), ph::ARROWS_CLOCKWISE, "video.rotate_180"),
                (Edit::Flip(true), ph::FLIP_HORIZONTAL, "menu.flip_h"),
                (Edit::Flip(false), ph::FLIP_VERTICAL, "menu.flip_v"),
            ] {
                if ui_kit::icon_button(ui, icon, &lang.t(key)).clicked() {
                    action = Some(edit);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui_kit::button_icon(ui, ph::IMAGE, &lang.t("video.to_editor"), ButtonKind::Secondary).on_hover_text(lang.t("video.to_editor_tip")).clicked() {
                action = Some(Edit::ToEditor);
            }
        });
    });
    if let Some(a) = action {
        run(app, a);
    }
    // Export du clip (le passage choisi s'il y en a un, sinon tout).
    super::video::export_row(app, ui, super::video::ExportSource::Clip);
}

#[derive(Clone, Copy)]
enum Edit {
    KeepRange,
    Speed,
    Reverse,
    Rotate(u8),
    Flip(bool),
    ToEditor,
}

fn run(app: &mut App, a: Edit) {
    let span = app.video.clip.as_ref().map(|c| app.video.player.span(c.len()));
    let Some(clip) = app.video.clip.as_mut() else { return };
    match a {
        Edit::KeepRange => {
            if let Some((s, e)) = span {
                clip.trim(s, e);
            }
        }
        Edit::Speed => clip.set_speed(app.video.speed),
        Edit::Reverse => clip.reverse(),
        Edit::Rotate(q) => clip.rotate(q),
        Edit::Flip(h) => clip.flip(h),
        Edit::ToEditor => {
            if let Some(f) = clip.frames.get(app.video.player.frame) {
                let img = f.image.as_ref().clone();
                super::video::frame_to_editor(app, &img);
            }
            return;
        }
    }
    // Clip modifié : passage remis à tout le clip, lecture au début, résultats à refaire.
    app.video.player.range = None;
    app.video.player.frame = 0;
    app.video.player.zoom = Default::default();
    app.video.revision += 1;
    app.video.investigation = Default::default();
    app.video.revealer = Default::default();
}
