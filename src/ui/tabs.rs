//! Barre d'onglets des images ouvertes.
//!
//! Dessinée avec `&App` (lecture seule) : un clic ne change rien pendant le dessin, il
//! renvoie une [`TabAction`] appliquée après (voir `tabs.rs`). La croix de chaque onglet
//! est petite, collée au nom de l'image et loin du coin de la fenêtre : elle ne se
//! confond pas avec la croix qui ferme le programme, et ne ferme que cette image.

use crate::app::App;
use crate::tabs::{self, TabAction};
use rusty_ui::{icons::phosphor as ph, tokens as tk, Text};

pub fn bar(app: &App, ui: &mut egui::Ui) -> Option<TabAction> {
    let mut action = None;
    let untitled = app.lang.t("tabs.untitled");
    let close_tip = app.lang.t("tabs.close");
    egui::ScrollArea::horizontal().id_salt("doc_tabs_scroll").show(ui, |ui| {
        ui.horizontal(|ui| {
            for i in 0..app.tabs.len() {
                let Some(ed) = app.tab_editor(i) else { continue };
                let active = app.active_tab() == Some(i);
                let fill = if active { tk::BG_RAISED } else { egui::Color32::TRANSPARENT };
                let color = if active { tk::TEXT_PRIMARY } else { tk::TEXT_SECONDARY };
                egui::Frame::new().fill(fill).corner_radius(6.0).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let name = ui.add(egui::Label::new(Text::Label.rich(tabs::label(ed, &untitled)).color(color)).sense(egui::Sense::click()));
                        let path = ed.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| untitled.clone());
                        let name = name.on_hover_text(path);
                        if name.clicked() {
                            action = Some(TabAction::Select(i));
                        }
                        // Clic du milieu : ferme l'onglet, comme dans un navigateur.
                        if name.middle_clicked() {
                            action = Some(TabAction::Close(i));
                        }
                        let close = ui.add(egui::Button::new(rusty_ui::icons::rich(ph::X, 12.0).color(tk::TEXT_MUTED)).frame(false).small()).on_hover_text(&close_tip);
                        if close.clicked() {
                            action = Some(TabAction::Close(i));
                        }
                    });
                });
            }
        });
    });
    action
}
