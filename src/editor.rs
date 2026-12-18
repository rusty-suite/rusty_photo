//! État d'édition d'un document : historique (annuler / rétablir), calque actif,
//! sélection, et toutes les opérations sur les calques et l'image. Aucune interface ici :
//! tout se teste sans fenêtre.
//!
//! L'historique garde des copies de la pile de calques ; les pixels étant partagés
//! (`Arc`), une étape ne coûte que les calques réellement modifiés.

use crate::doc::{Content, Document, Layer, LayerId};
use crate::filters::Filter;
use image::{GrayImage, RgbaImage};
use std::path::PathBuf;
use std::sync::Arc;

/// Étapes d'annulation gardées au plus.
const HISTORY: usize = 60;

#[derive(Clone)]
struct Snapshot {
    width: u32,
    height: u32,
    layers: Vec<Layer>,
    active: Option<LayerId>,
}

pub struct Editor {
    pub doc: Document,
    /// Fichier d'origine ou dernier enregistrement (projet ou image).
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub active: Option<LayerId>,
    /// Masque de sélection (taille de la toile) ; `None` : tout.
    pub selection: Option<GrayImage>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// Augmente à chaque changement visible (l'affichage recalcule l'image finale).
    pub revision: u64,
}

impl Editor {
    pub fn new(doc: Document, path: Option<PathBuf>) -> Editor {
        let active = doc.layers.last().map(|l| l.id);
        Editor { doc, path, dirty: false, active, selection: None, undo: vec![], redo: vec![], revision: 1 }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { width: self.doc.width, height: self.doc.height, layers: self.doc.layers.clone(), active: self.active }
    }

    /// À appeler avant une modification : état actuel gardé pour « Annuler ».
    pub fn record(&mut self) {
        self.undo.push(self.snapshot());
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
        self.revision += 1;
    }

    /// Changement visible sans nouvelle étape (trait en cours, déplacement).
    pub fn touched(&mut self) {
        self.revision += 1;
        self.dirty = true;
    }

    fn restore(&mut self, s: Snapshot) {
        self.doc.width = s.width;
        self.doc.height = s.height;
        self.doc.layers = s.layers;
        self.active = s.active.filter(|id| self.doc.index_of(*id).is_some()).or(self.doc.layers.last().map(|l| l.id));
        // Une sélection d'une autre taille de toile n'a plus de sens.
        if self.selection.as_ref().is_some_and(|m| m.dimensions() != (self.doc.width, self.doc.height)) {
            self.selection = None;
        }
        self.revision += 1;
        self.dirty = true;
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        self.redo.push(self.snapshot());
        self.restore(s);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.undo.push(self.snapshot());
        self.restore(s);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active.and_then(|id| self.doc.index_of(id))
    }

    pub fn active_layer(&self) -> Option<&Layer> {
        self.active.and_then(|id| self.doc.layer(id))
    }

    /// Ajoute un calque au-dessus du calque actif et le rend actif.
    pub fn add_layer(&mut self, layer: Layer) {
        self.record();
        let at = self.active_index().map_or(self.doc.layers.len(), |i| i + 1);
        self.active = Some(layer.id);
        self.doc.layers.insert(at, layer);
    }

    /// Nouveau calque transparent de la taille de la toile.
    pub fn add_empty_layer(&mut self, name: &str) {
        self.add_layer(Layer::raster(name, RgbaImage::new(self.doc.width, self.doc.height)));
    }

    /// Image ajoutée en calque, centrée sur la toile (superposition d'images).
    pub fn add_image_layer(&mut self, img: RgbaImage, name: &str) {
        let mut l = Layer::raster(name, img);
        if let Content::Raster(i) = &l.content {
            l.x = (self.doc.width as i32 - i.width() as i32) / 2;
            l.y = (self.doc.height as i32 - i.height() as i32) / 2;
        }
        self.add_layer(l);
    }

    pub fn duplicate_active(&mut self, suffix: &str) {
        let Some(i) = self.active_index() else { return };
        let mut copy = self.doc.layers[i].clone();
        copy.id = crate::doc::next_id();
        copy.name = format!("{} {suffix}", copy.name);
        self.add_layer(copy);
    }

    /// Supprime le calque actif (il en reste toujours un).
    pub fn delete_active(&mut self) {
        let Some(i) = self.active_index() else { return };
        if self.doc.layers.len() <= 1 {
            return;
        }
        self.record();
        self.doc.layers.remove(i);
        self.active = self.doc.layers.get(i.saturating_sub(1)).map(|l| l.id);
    }

    /// Monte (`up`) ou descend le calque actif d'un rang.
    pub fn move_active(&mut self, up: bool) {
        let Some(i) = self.active_index() else { return };
        let j = if up { i + 1 } else { i.wrapping_sub(1) };
        if j >= self.doc.layers.len() {
            return;
        }
        self.record();
        self.doc.layers.swap(i, j);
    }

    /// Fusionne le calque actif avec celui du dessous (résultat : un calque d'image).
    pub fn merge_down(&mut self) {
        let Some(i) = self.active_index().filter(|i| *i > 0) else { return };
        self.record();
        let (w, h) = (self.doc.width, self.doc.height);
        let mut base = RgbaImage::new(w, h);
        for l in &self.doc.layers[i - 1..=i] {
            if l.visible {
                crate::doc::blend_onto(&mut base, &l.render((w, h)), l.x, l.y, l.opacity, l.blend);
            }
        }
        let name = self.doc.layers[i - 1].name.clone();
        let merged = Layer::raster(&name, base);
        self.active = Some(merged.id);
        self.doc.layers.splice(i - 1..=i, [merged]);
    }

    pub fn flatten(&mut self, name: &str) {
        self.record();
        self.doc.flatten(name);
        self.active = self.doc.layers.first().map(|l| l.id);
    }

    /// Masque de la sélection vu depuis un calque placé en (`x`, `y`) : (masque, décalage).
    pub fn mask_for(&self, layer: &Layer) -> Option<(&GrayImage, i32, i32)> {
        self.selection.as_ref().map(|m| (m, layer.x, layer.y))
    }

    /// Applique un filtre au calque actif (dans la sélection s'il y en a une). Un calque
    /// vectoriel est d'abord converti en image.
    pub fn apply_filter(&mut self, f: Filter) -> bool {
        let Some(i) = self.active_index() else { return false };
        self.record();
        self.rasterize(i);
        let layer = &self.doc.layers[i];
        let Content::Raster(img) = &layer.content else { return false };
        let filtered = f.apply(img);
        let out = match &self.selection {
            Some(m) => {
                // Masque ramené au repère du calque.
                let local = GrayImage::from_fn(img.width(), img.height(), |x, y| {
                    let (cx, cy) = (x as i32 + layer.x, y as i32 + layer.y);
                    if cx < 0 || cy < 0 || cx >= m.width() as i32 || cy >= m.height() as i32 {
                        image::Luma([0])
                    } else {
                        *m.get_pixel(cx as u32, cy as u32)
                    }
                });
                crate::filters::apply_masked(img, &filtered, &local)
            }
            None => filtered,
        };
        self.doc.layers[i].content = Content::Raster(Arc::new(out));
        true
    }

    /// Calque vectoriel `i` converti en image (pour le peindre ou le filtrer).
    pub fn rasterize(&mut self, i: usize) {
        let (w, h) = (self.doc.width, self.doc.height);
        let l = &mut self.doc.layers[i];
        if let Content::Vector(shapes) = &l.content {
            let img = crate::vector::render(shapes, w, h);
            l.content = Content::Raster(Arc::new(img));
        }
    }

    /// Recadre la toile sur le rectangle donné (les calques gardent leurs pixels, leur
    /// position suit).
    pub fn crop(&mut self, x: u32, y: u32, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.record();
        for l in &mut self.doc.layers {
            l.x -= x as i32;
            l.y -= y as i32;
            if let Content::Vector(shapes) = &mut l.content {
                for s in shapes {
                    s.x -= x as f32;
                    s.y -= y as f32;
                }
            }
        }
        self.doc.width = w;
        self.doc.height = h;
        self.selection = None;
    }

    /// Recadre sur la sélection.
    pub fn crop_to_selection(&mut self) -> bool {
        let Some((x, y, w, h)) = self.selection.as_ref().and_then(crate::selection::bounds) else { return false };
        self.crop(x, y, w, h);
        true
    }

    /// Redimensionne toute l'image (calques et positions mis à l'échelle).
    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.record();
        let (kx, ky) = (w as f32 / self.doc.width as f32, h as f32 / self.doc.height as f32);
        for l in &mut self.doc.layers {
            l.x = (l.x as f32 * kx).round() as i32;
            l.y = (l.y as f32 * ky).round() as i32;
            match &mut l.content {
                Content::Raster(img) => {
                    let nw = ((img.width() as f32 * kx).round() as u32).max(1);
                    let nh = ((img.height() as f32 * ky).round() as u32).max(1);
                    *img = Arc::new(image::imageops::resize(img.as_ref(), nw, nh, image::imageops::FilterType::Lanczos3));
                }
                Content::Vector(shapes) => {
                    for s in shapes {
                        scale_shape(s, kx, ky);
                    }
                }
            }
        }
        self.doc.width = w;
        self.doc.height = h;
        self.selection = None;
    }

    /// Quart de tour (sens horaire si `cw`) de toute l'image.
    pub fn rotate90(&mut self, cw: bool) {
        self.record();
        // Les calques vectoriels deviennent des images (rotation exacte des pixels).
        for i in 0..self.doc.layers.len() {
            self.rasterize(i);
        }
        let (w, h) = (self.doc.width as i32, self.doc.height as i32);
        for l in &mut self.doc.layers {
            if let Content::Raster(img) = &mut l.content {
                let (lw, lh) = (img.width() as i32, img.height() as i32);
                let rotated = if cw { image::imageops::rotate90(img.as_ref()) } else { image::imageops::rotate270(img.as_ref()) };
                let (nx, ny) = if cw { (h - (l.y + lh), l.x) } else { (l.y, w - (l.x + lw)) };
                l.x = nx;
                l.y = ny;
                *img = Arc::new(rotated);
            }
        }
        self.doc.width = h as u32;
        self.doc.height = w as u32;
        self.selection = None;
    }

    /// Miroir horizontal (`horizontal`) ou vertical de toute l'image.
    pub fn flip(&mut self, horizontal: bool) {
        self.record();
        for i in 0..self.doc.layers.len() {
            self.rasterize(i);
        }
        let (w, h) = (self.doc.width as i32, self.doc.height as i32);
        for l in &mut self.doc.layers {
            if let Content::Raster(img) = &mut l.content {
                let (lw, lh) = (img.width() as i32, img.height() as i32);
                if horizontal {
                    *img = Arc::new(image::imageops::flip_horizontal(img.as_ref()));
                    l.x = w - (l.x + lw);
                } else {
                    *img = Arc::new(image::imageops::flip_vertical(img.as_ref()));
                    l.y = h - (l.y + lh);
                }
            }
        }
        self.selection = None;
    }

    /// Supprime les pixels sélectionnés du calque actif (rendus transparents).
    pub fn clear_selection_pixels(&mut self) -> bool {
        let Some(i) = self.active_index() else { return false };
        let Some(mask) = self.selection.clone() else { return false };
        self.record();
        self.rasterize(i);
        let l = &mut self.doc.layers[i];
        let (lx, ly) = (l.x, l.y);
        let Some(img) = l.pixels_mut() else { return false };
        for (x, y, p) in img.enumerate_pixels_mut() {
            let (cx, cy) = (x as i32 + lx, y as i32 + ly);
            if cx >= 0 && cy >= 0 && (cx as u32) < mask.width() && (cy as u32) < mask.height() {
                let m = mask.get_pixel(cx as u32, cy as u32)[0] as u32;
                p[3] = ((p[3] as u32 * (255 - m)) / 255) as u8;
            }
        }
        true
    }

    /// Copie de la sélection du calque actif en nouveau calque (« copier-coller » sur place).
    pub fn selection_to_layer(&mut self, name: &str) -> bool {
        let Some(i) = self.active_index() else { return false };
        let Some(mask) = self.selection.clone() else { return false };
        let l = &self.doc.layers[i];
        let src = l.render((self.doc.width, self.doc.height));
        let (lx, ly) = (l.x, l.y);
        let mut out = RgbaImage::new(self.doc.width, self.doc.height);
        for (x, y, p) in out.enumerate_pixels_mut() {
            let (sx, sy) = (x as i32 - lx, y as i32 - ly);
            if sx >= 0 && sy >= 0 && (sx as u32) < src.width() && (sy as u32) < src.height() {
                let s = src.get_pixel(sx as u32, sy as u32);
                let m = mask.get_pixel(x, y)[0] as u32;
                *p = image::Rgba([s[0], s[1], s[2], ((s[3] as u32 * m) / 255) as u8]);
            }
        }
        self.add_layer(Layer::raster(name, out));
        true
    }
}

fn scale_shape(s: &mut crate::vector::Shape, kx: f32, ky: f32) {
    use crate::vector::{PathCmd, ShapeKind};
    s.x *= kx;
    s.y *= ky;
    match &mut s.kind {
        ShapeKind::Rect { w, h, radius } => {
            *w *= kx;
            *h *= ky;
            *radius *= kx.min(ky);
        }
        ShapeKind::Ellipse { w, h } => {
            *w *= kx;
            *h *= ky;
        }
        ShapeKind::Line { dx, dy } => {
            *dx *= kx;
            *dy *= ky;
        }
        ShapeKind::Path(cmds) => {
            for c in cmds {
                *c = match *c {
                    PathCmd::Move(x, y) => PathCmd::Move(x * kx, y * ky),
                    PathCmd::Line(x, y) => PathCmd::Line(x * kx, y * ky),
                    PathCmd::Cubic(a, b, c2, d, e, f) => PathCmd::Cubic(a * kx, b * ky, c2 * kx, d * ky, e * kx, f * ky),
                    PathCmd::Close => PathCmd::Close,
                }
            }
        }
        ShapeKind::Text { size, .. } => *size *= ky,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn editor() -> Editor {
        Editor::new(Document::blank(20, 10, Rgba([255, 255, 255, 255]), "Fond"), None)
    }

    #[test]
    fn undo_redo_restore_layers() {
        let mut e = editor();
        e.add_empty_layer("Calque 1");
        assert_eq!(e.doc.layers.len(), 2);
        assert!(e.undo());
        assert_eq!(e.doc.layers.len(), 1);
        assert!(e.redo());
        assert_eq!(e.doc.layers.len(), 2);
        assert!(!e.redo());
    }

    #[test]
    fn layers_order_merge_and_delete() {
        let mut e = editor();
        e.add_image_layer(RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255])), "Rouge");
        assert_eq!(e.doc.layers[1].x, 8, "image ajoutée centrée");
        e.move_active(false);
        assert_eq!(e.doc.layers[0].name, "Rouge");
        e.move_active(true);
        e.merge_down();
        assert_eq!(e.doc.layers.len(), 1);
        assert_eq!(e.doc.composite().get_pixel(9, 4).0, [255, 0, 0, 255]);
        e.delete_active();
        assert_eq!(e.doc.layers.len(), 1, "le dernier calque reste");
    }

    #[test]
    fn filter_respects_selection_and_layer_offset() {
        let mut e = editor();
        e.selection = Some(crate::selection::rect(20, 10, 0.0, 0.0, 10.0, 10.0));
        assert!(e.apply_filter(Filter::Invert));
        let out = e.doc.composite();
        assert_eq!(out.get_pixel(2, 2)[0], 0, "inversé dans la sélection");
        assert_eq!(out.get_pixel(15, 2)[0], 255, "intact ailleurs");
    }

    #[test]
    fn crop_rotate_flip_resize() {
        let mut e = editor();
        e.doc.layers[0].pixels_mut().unwrap().put_pixel(0, 0, Rgba([0, 0, 255, 255]));
        e.rotate90(true);
        assert_eq!((e.doc.width, e.doc.height), (10, 20));
        assert_eq!(e.doc.composite().get_pixel(9, 0).0, [0, 0, 255, 255], "coin haut-gauche → haut-droit");
        e.flip(true);
        assert_eq!(e.doc.composite().get_pixel(0, 0).0, [0, 0, 255, 255]);
        e.resize(5, 10);
        assert_eq!((e.doc.width, e.doc.height), (5, 10));
        e.crop(1, 1, 3, 3);
        assert_eq!(e.doc.composite().dimensions(), (3, 3));
        assert!(e.undo() && e.doc.width == 5);
    }

    #[test]
    fn selection_copy_and_clear() {
        let mut e = editor();
        e.selection = Some(crate::selection::rect(20, 10, 0.0, 0.0, 5.0, 5.0));
        assert!(e.selection_to_layer("Copie"));
        let Content::Raster(img) = &e.doc.layers[1].content else { panic!() };
        assert_eq!((img.get_pixel(1, 1)[3], img.get_pixel(10, 1)[3]), (255, 0));
        e.active = Some(e.doc.layers[0].id);
        assert!(e.clear_selection_pixels());
        let Content::Raster(base) = &e.doc.layers[0].content else { panic!() };
        assert_eq!((base.get_pixel(1, 1)[3], base.get_pixel(10, 1)[3]), (0, 255));
    }
}
