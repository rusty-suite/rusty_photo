//! Plusieurs images ouvertes, une par onglet.
//!
//! Le document affiché vit dans les champs habituels de `App` (`editor`, `file_bytes`,
//! `canvas`, `investigation`) : tout le reste du programme continue de ne connaître que le
//! document actif. Les autres onglets sont rangés dans `App::tabs`, chacun avec son
//! historique, sa vue, sa sélection et son enquête ; changer d'onglet échange simplement
//! le document affiché avec celui de l'onglet choisi.
//!
//! Règle de la suite (fermer un onglet ≠ fermer le programme) : la barre d'onglets ne fait
//! que *demander* une action ([`TabAction`]), appliquée par [`App::apply_tab_action`] après
//! le dessin de l'image ; fermer le dernier onglet laisse le programme ouvert sur la page
//! d'accueil. Rien ici ne suppose qu'un document existe.

use crate::app::App;
use crate::editor::Editor;
use crate::ui::canvas::CanvasState;
use crate::ui::investigation::InvestigationState;
use std::sync::Arc;

/// Document rangé (onglet non affiché).
pub struct DocSlot {
    pub editor: Editor,
    pub file_bytes: Option<Arc<Vec<u8>>>,
    pub canvas: CanvasState,
    pub investigation: InvestigationState,
}

/// Onglet de la barre : le document affiché est `Active`, les autres sont rangés.
pub enum Tab {
    Active,
    Stored(Box<DocSlot>),
}

/// Action demandée par la barre d'onglets (ou un raccourci), appliquée après le dessin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabAction {
    Select(usize),
    /// Fermer l'onglet (une question est posée d'abord s'il a des modifications).
    Close(usize),
    Next,
}

/// Libellé d'un onglet : nom du fichier, marqué s'il a des modifications non enregistrées.
pub fn label(editor: &Editor, untitled: &str) -> String {
    let name = editor.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| untitled.to_string());
    if editor.dirty {
        format!("{name} •")
    } else {
        name
    }
}

impl App {
    /// Index de l'onglet affiché.
    pub fn active_tab(&self) -> Option<usize> {
        self.tabs.iter().position(|t| matches!(t, Tab::Active))
    }

    /// Document d'un onglet (affiché ou rangé), pour la barre d'onglets.
    pub fn tab_editor(&self, i: usize) -> Option<&Editor> {
        match self.tabs.get(i)? {
            Tab::Active => self.editor.as_ref(),
            Tab::Stored(slot) => Some(&slot.editor),
        }
    }

    /// Retire le document affiché des champs de `App` (`None` s'il n'y en a pas).
    fn take_active(&mut self) -> Option<DocSlot> {
        let editor = self.editor.take()?;
        Some(DocSlot { editor, file_bytes: self.file_bytes.take(), canvas: std::mem::take(&mut self.canvas), investigation: std::mem::take(&mut self.investigation) })
    }

    fn show_slot(&mut self, slot: DocSlot) {
        self.editor = Some(slot.editor);
        self.file_bytes = slot.file_bytes;
        self.canvas = slot.canvas;
        self.investigation = slot.investigation;
    }

    /// Ouvre un nouveau document dans un nouvel onglet, qui devient l'onglet affiché.
    pub fn add_document(&mut self, editor: Editor, file_bytes: Option<Arc<Vec<u8>>>) {
        if let (Some(i), Some(slot)) = (self.active_tab(), self.take_active()) {
            self.tabs[i] = Tab::Stored(Box::new(slot));
        }
        self.tabs.push(Tab::Active);
        self.show_slot(DocSlot { editor, file_bytes, canvas: CanvasState::default(), investigation: InvestigationState::default() });
        self.canvas.fit = true;
    }

    /// Affiche l'onglet `i` (le document affiché jusque-là est rangé tel quel).
    pub fn select_tab(&mut self, i: usize) {
        if i >= self.tabs.len() || matches!(self.tabs[i], Tab::Active) {
            return;
        }
        let Tab::Stored(slot) = std::mem::replace(&mut self.tabs[i], Tab::Active) else { return };
        if let Some(cur) = self.tabs.iter().enumerate().position(|(k, t)| k != i && matches!(t, Tab::Active)) {
            match self.take_active() {
                Some(old) => self.tabs[cur] = Tab::Stored(Box::new(old)),
                None => {
                    self.tabs.remove(cur);
                }
            }
        }
        self.show_slot(*slot);
        // Un geste ou un réglage de filtre en cours concernait l'autre image.
        self.dialogs.close_document_dialogs();
    }

    /// Ferme l'onglet `i` sans question. Le programme reste ouvert, même sans document.
    pub fn close_tab_now(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        if matches!(self.tabs[i], Tab::Active) {
            drop(self.take_active());
            self.tabs.remove(i);
            // L'onglet voisin (à droite, sinon à gauche) devient l'onglet affiché.
            if !self.tabs.is_empty() {
                let next = i.min(self.tabs.len() - 1);
                if let Tab::Stored(slot) = std::mem::replace(&mut self.tabs[next], Tab::Active) {
                    self.show_slot(*slot);
                }
            }
            self.dialogs.close_document_dialogs();
        } else {
            self.tabs.remove(i);
        }
    }

    /// Applique l'action demandée par la barre d'onglets. Un onglet modifié est d'abord
    /// affiché, puis la question « Enregistrer ? » est posée (voir `confirm_tab`).
    pub fn apply_tab_action(&mut self, action: TabAction) {
        match action {
            TabAction::Select(i) => self.select_tab(i),
            TabAction::Next => {
                if let Some(i) = self.active_tab() {
                    self.select_tab((i + 1) % self.tabs.len().max(1));
                }
            }
            TabAction::Close(i) => {
                if self.tab_editor(i).is_some_and(|e| e.dirty) {
                    self.select_tab(i);
                    self.confirm_tab = true;
                } else {
                    self.close_tab_now(i);
                }
            }
        }
    }

    /// Un document a-t-il des modifications non enregistrées ? Affiche le premier trouvé
    /// (pour que la question porte sur lui) et renvoie vrai.
    pub fn show_first_dirty(&mut self) -> bool {
        if self.editor.as_ref().is_some_and(|e| e.dirty) {
            return true;
        }
        match (0..self.tabs.len()).find(|&i| self.tab_editor(i).is_some_and(|e| e.dirty)) {
            Some(i) => {
                self.select_tab(i);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Document;
    use image::Rgba;

    fn doc(w: u32) -> Editor {
        Editor::new(Document::blank(w, 10, Rgba([255, 255, 255, 255]), "Fond"), None)
    }

    fn app() -> App {
        let ctx = egui::Context::default();
        App::for_tests(&ctx, std::env::temp_dir().join(format!("rusty_photo_tabs_{}", std::process::id())))
    }

    #[test]
    fn each_tab_keeps_its_own_document() {
        let mut app = app();
        app.add_document(doc(10), None);
        app.add_document(doc(20), None);
        app.add_document(doc(30), None);
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.active_tab(), Some(2));
        assert_eq!(app.editor.as_ref().unwrap().doc.width, 30);
        // Sélection dans le premier, puis aller-retour : elle est toujours là.
        app.select_tab(0);
        assert_eq!(app.editor.as_ref().unwrap().doc.width, 10);
        app.editor.as_mut().unwrap().selection = Some(crate::selection::rect(10, 10, 0.0, 0.0, 5.0, 5.0));
        app.select_tab(1);
        assert_eq!(app.editor.as_ref().unwrap().doc.width, 20);
        app.select_tab(0);
        assert!(app.editor.as_ref().unwrap().selection.is_some());
        assert_eq!(app.tabs.iter().filter(|t| matches!(t, Tab::Active)).count(), 1, "un seul onglet affiché");
        app.apply_tab_action(TabAction::Next);
        assert_eq!(app.active_tab(), Some(1));
    }

    /// Règle de la suite : fermer des onglets, même le dernier, ne ferme jamais le
    /// programme et ne laisse jamais un état sans document affiché alors qu'il en reste.
    #[test]
    fn closing_tabs_never_closes_the_program() {
        let mut app = app();
        app.add_document(doc(10), None);
        app.add_document(doc(20), None);
        app.add_document(doc(30), None);
        // Onglet rangé fermé : l'affiché ne change pas.
        app.apply_tab_action(TabAction::Close(0));
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.editor.as_ref().unwrap().doc.width, 30);
        // Onglet affiché fermé : le voisin s'affiche.
        app.apply_tab_action(TabAction::Close(1));
        assert_eq!(app.editor.as_ref().unwrap().doc.width, 20);
        // Dernier onglet fermé : plus de document, programme toujours là.
        app.apply_tab_action(TabAction::Close(0));
        assert!(app.editor.is_none() && app.tabs.is_empty());
        // Index hors limites : aucun effet, aucun plantage.
        app.apply_tab_action(TabAction::Close(5));
        app.apply_tab_action(TabAction::Select(3));
        app.apply_tab_action(TabAction::Next);
        // Un nouveau document s'ouvre normalement ensuite.
        app.add_document(doc(40), None);
        assert_eq!(app.active_tab(), Some(0));
    }

    #[test]
    fn modified_tab_asks_before_closing() {
        let mut app = app();
        app.add_document(doc(10), None);
        app.editor.as_mut().unwrap().record(); // modification
        app.add_document(doc(20), None);
        app.apply_tab_action(TabAction::Close(0));
        assert!(app.confirm_tab, "question posée");
        assert_eq!(app.editor.as_ref().unwrap().doc.width, 10, "l'onglet concerné est affiché");
        assert_eq!(app.tabs.len(), 2, "rien de fermé avant la réponse");
        assert!(app.show_first_dirty());
    }
}
