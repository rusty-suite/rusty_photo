//! Document : une pile de calques (du fond vers le dessus) sur une toile de taille fixe.
//!
//! Chaque calque se déplace librement (position en pixels, même hors de la toile), a son
//! opacité et son mode de fusion, et contient soit des pixels (image, dessin au pinceau),
//! soit des formes vectorielles (rectangles, ellipses, chemins, texte) qui restent
//! modifiables. L'image finale (`composite`) se recalcule à la demande ; les pixels d'un
//! calque sont partagés (`Arc`) entre l'état courant et l'historique : une étape
//! d'annulation ne recopie que les calques réellement modifiés.

use crate::vector::Shape;
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Identifiant stable d'un calque (sélection, glisser-déposer).
pub type LayerId = u64;

/// Mode de fusion d'un calque avec ce qui est dessous.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Difference,
}

impl Blend {
    pub const ALL: [Blend; 7] = [Blend::Normal, Blend::Multiply, Blend::Screen, Blend::Overlay, Blend::Darken, Blend::Lighten, Blend::Difference];

    pub fn key(self) -> &'static str {
        match self {
            Blend::Normal => "blend.normal",
            Blend::Multiply => "blend.multiply",
            Blend::Screen => "blend.screen",
            Blend::Overlay => "blend.overlay",
            Blend::Darken => "blend.darken",
            Blend::Lighten => "blend.lighten",
            Blend::Difference => "blend.difference",
        }
    }

    /// Couleur résultante d'un canal (0 à 1) : `b` = dessous, `s` = calque.
    fn channel(self, b: f32, s: f32) -> f32 {
        match self {
            Blend::Normal => s,
            Blend::Multiply => b * s,
            Blend::Screen => 1.0 - (1.0 - b) * (1.0 - s),
            Blend::Overlay => {
                if b < 0.5 {
                    2.0 * b * s
                } else {
                    1.0 - 2.0 * (1.0 - b) * (1.0 - s)
                }
            }
            Blend::Darken => b.min(s),
            Blend::Lighten => b.max(s),
            Blend::Difference => (b - s).abs(),
        }
    }
}

/// Contenu d'un calque.
#[derive(Clone, Debug)]
pub enum Content {
    /// Pixels (RVBA non prémultiplié).
    Raster(Arc<RgbaImage>),
    /// Formes vectorielles, dans le repère du calque.
    Vector(Vec<Shape>),
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    /// 0 (transparent) à 1.
    pub opacity: f32,
    pub blend: Blend,
    /// Position du coin haut-gauche du calque sur la toile (pixels, entiers).
    pub x: i32,
    pub y: i32,
    pub content: Content,
}

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn next_id() -> LayerId {
    NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Layer {
    pub fn raster(name: &str, img: RgbaImage) -> Layer {
        Layer { id: next_id(), name: name.to_owned(), visible: true, opacity: 1.0, blend: Blend::Normal, x: 0, y: 0, content: Content::Raster(Arc::new(img)) }
    }

    pub fn vector(name: &str) -> Layer {
        Layer { id: next_id(), name: name.to_owned(), visible: true, opacity: 1.0, blend: Blend::Normal, x: 0, y: 0, content: Content::Vector(vec![]) }
    }

    /// Taille du calque en pixels (calque vectoriel : celle de la toile, il la couvre).
    pub fn size(&self, canvas: (u32, u32)) -> (u32, u32) {
        match &self.content {
            Content::Raster(img) => img.dimensions(),
            Content::Vector(_) => canvas,
        }
    }

    /// Pixels du calque, modifiables (copie seulement s'ils sont partagés avec l'historique).
    pub fn pixels_mut(&mut self) -> Option<&mut RgbaImage> {
        match &mut self.content {
            Content::Raster(img) => Some(Arc::make_mut(img)),
            Content::Vector(_) => None,
        }
    }

    /// Image du calque (rendu des formes pour un calque vectoriel).
    pub fn render(&self, canvas: (u32, u32)) -> Arc<RgbaImage> {
        match &self.content {
            Content::Raster(img) => img.clone(),
            Content::Vector(shapes) => Arc::new(crate::vector::render(shapes, canvas.0, canvas.1)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Document {
    pub width: u32,
    pub height: u32,
    /// Du fond vers le dessus.
    pub layers: Vec<Layer>,
}

impl Document {
    /// Document d'une seule image (calque « Fond »).
    pub fn from_image(img: RgbaImage, name: &str) -> Document {
        let (width, height) = img.dimensions();
        Document { width, height, layers: vec![Layer::raster(name, img)] }
    }

    /// Document vierge, fond de couleur `bg` (transparent si alpha 0).
    pub fn blank(width: u32, height: u32, bg: Rgba<u8>, name: &str) -> Document {
        Document::from_image(RgbaImage::from_pixel(width.max(1), height.max(1), bg), name)
    }

    pub fn index_of(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
    }

    /// Image finale : calques visibles fusionnés du fond vers le dessus, sur fond
    /// transparent.
    pub fn composite(&self) -> RgbaImage {
        let mut out = RgbaImage::new(self.width, self.height);
        for l in self.layers.iter().filter(|l| l.visible && l.opacity > 0.0) {
            let img = l.render((self.width, self.height));
            blend_onto(&mut out, &img, l.x, l.y, l.opacity, l.blend);
        }
        out
    }

    /// Calques fusionnés en un seul (aplatir l'image).
    pub fn flatten(&mut self, name: &str) {
        let img = self.composite();
        self.layers = vec![Layer::raster(name, img)];
    }
}

/// Fusionne `src` (placé en `x`, `y`) sur `dst`, avec l'opacité et le mode donnés.
/// Formule « source sur destination » ; le mode de fusion ne change que la couleur, là
/// où les deux se recouvrent (comme les éditeurs courants).
pub fn blend_onto(dst: &mut RgbaImage, src: &RgbaImage, x: i32, y: i32, opacity: f32, blend: Blend) {
    let (dw, dh) = (dst.width() as i64, dst.height() as i64);
    let (sw, sh) = (src.width() as i64, src.height() as i64);
    let x0 = (x as i64).max(0);
    let y0 = (y as i64).max(0);
    let x1 = (x as i64 + sw).min(dw);
    let y1 = (y as i64 + sh).min(dh);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for py in y0..y1 {
        for px in x0..x1 {
            let s = src.get_pixel((px - x as i64) as u32, (py - y as i64) as u32);
            let sa = s[3] as f32 / 255.0 * opacity;
            if sa <= 0.0 {
                continue;
            }
            let d = dst.get_pixel_mut(px as u32, py as u32);
            let da = d[3] as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            let mut c = [0u8; 4];
            for k in 0..3 {
                let (sc, dc) = (s[k] as f32 / 255.0, d[k] as f32 / 255.0);
                // Couleur du calque modifiée par le mode, là où il y a quelque chose dessous.
                let mixed = sc * (1.0 - da) + blend.channel(dc, sc) * da;
                let v = (mixed * sa + dc * da * (1.0 - sa)) / out_a.max(1e-6);
                c[k] = (v * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            c[3] = (out_a * 255.0).round() as u8;
            *d = Rgba(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(img: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        img.get_pixel(x, y).0
    }

    #[test]
    fn layers_stack_with_offset_and_opacity() {
        let mut doc = Document::blank(10, 10, Rgba([255, 255, 255, 255]), "Fond");
        let mut red = Layer::raster("Rouge", RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255])));
        red.x = 6;
        red.y = 6;
        doc.layers.push(red);
        let out = doc.composite();
        assert_eq!(px(&out, 0, 0), [255, 255, 255, 255], "fond visible hors du calque");
        assert_eq!(px(&out, 7, 7), [255, 0, 0, 255], "calque déplacé, coupé au bord de la toile");
        doc.layers[1].opacity = 0.5;
        let c = px(&doc.composite(), 7, 7);
        assert!((c[1] as i32 - 128).abs() <= 1 && c[0] == 255, "moitié rouge, moitié blanc : {c:?}");
        doc.layers[1].visible = false;
        assert_eq!(px(&doc.composite(), 7, 7), [255, 255, 255, 255]);
    }

    #[test]
    fn layer_fully_outside_is_ignored() {
        let mut doc = Document::blank(4, 4, Rgba([0, 0, 0, 255]), "Fond");
        let mut l = Layer::raster("Hors", RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255])));
        l.x = -10;
        doc.layers.push(l);
        assert_eq!(doc.composite(), Document::blank(4, 4, Rgba([0, 0, 0, 255]), "x").composite());
    }

    #[test]
    fn blend_modes() {
        let base = |c: u8| RgbaImage::from_pixel(1, 1, Rgba([c, c, c, 255]));
        let run = |b: Blend, under: u8, over: u8| {
            let mut d = base(under);
            blend_onto(&mut d, &base(over), 0, 0, 1.0, b);
            d.get_pixel(0, 0)[0]
        };
        assert_eq!(run(Blend::Multiply, 255, 128), 128);
        assert_eq!(run(Blend::Screen, 0, 128), 128);
        assert_eq!(run(Blend::Darken, 100, 200), 100);
        assert_eq!(run(Blend::Lighten, 100, 200), 200);
        assert_eq!(run(Blend::Difference, 200, 50), 150);
    }

    #[test]
    fn transparent_canvas_keeps_layer_colors() {
        let mut d = RgbaImage::new(1, 1);
        blend_onto(&mut d, &RgbaImage::from_pixel(1, 1, Rgba([10, 20, 30, 128])), 0, 0, 1.0, Blend::Multiply);
        assert_eq!(d.get_pixel(0, 0).0, [10, 20, 30, 128], "rien dessous : le mode ne change rien");
    }

    #[test]
    fn pixels_are_copied_only_when_shared() {
        let mut l = Layer::raster("A", RgbaImage::new(2, 2));
        let snapshot = l.clone();
        l.pixels_mut().unwrap().put_pixel(0, 0, Rgba([1, 2, 3, 4]));
        let Content::Raster(old) = &snapshot.content else { panic!() };
        assert_eq!(old.get_pixel(0, 0).0, [0, 0, 0, 0], "l'historique garde l'ancienne version");
    }
}
