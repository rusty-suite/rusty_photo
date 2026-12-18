//! Outils de peinture sur un calque d'image : pinceau (taille, dureté, opacité), gomme
//! (vers la transparence), pot de peinture (couleurs contiguës proches), dégradé, et
//! pipette. Toutes les coordonnées sont celles du calque ; la sélection éventuelle (masque
//! de la toile, décalé de la position du calque) limite l'effet.

use image::{GrayImage, Rgba, RgbaImage};

/// Réglages d'un trait.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub color: [u8; 4],
    /// Diamètre en pixels.
    pub size: f32,
    /// 0 (bord très doux) à 1 (bord net).
    pub hardness: f32,
    /// 0 à 1.
    pub opacity: f32,
    /// Gomme : retire de l'opacité au lieu de peindre.
    pub erase: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Brush { color: [0, 0, 0, 255], size: 12.0, hardness: 0.8, opacity: 1.0, erase: false }
    }
}

/// Valeur de la sélection en un point du calque (1 sans sélection).
fn selected(mask: Option<(&GrayImage, i32, i32)>, x: i32, y: i32) -> f32 {
    match mask {
        None => 1.0,
        Some((m, ox, oy)) => {
            let (cx, cy) = (x + ox, y + oy);
            if cx < 0 || cy < 0 || cx >= m.width() as i32 || cy >= m.height() as i32 {
                0.0
            } else {
                m.get_pixel(cx as u32, cy as u32)[0] as f32 / 255.0
            }
        }
    }
}

/// Force du pinceau à la distance `d` du centre (rayon `r`).
fn falloff(d: f32, r: f32, hardness: f32) -> f32 {
    if d >= r {
        return 0.0;
    }
    let inner = r * hardness.clamp(0.0, 1.0);
    if d <= inner {
        1.0
    } else {
        let t = (d - inner) / (r - inner).max(1e-3);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

/// Une empreinte du pinceau en (`cx`, `cy`). `done` garde, pour chaque pixel du trait en
/// cours, la plus forte couverture déjà posée : repasser au même endroit pendant un trait
/// ne fonce pas la couleur (comme un vrai pinceau d'éditeur).
fn dab(img: &mut RgbaImage, done: &mut GrayImage, b: &Brush, cx: f32, cy: f32, mask: Option<(&GrayImage, i32, i32)>) {
    let r = (b.size / 2.0).max(0.5);
    let (w, h) = img.dimensions();
    let (x0, x1) = ((cx - r).floor().max(0.0) as u32, ((cx + r).ceil() as u32).min(w));
    let (y0, y1) = ((cy - r).floor().max(0.0) as u32, ((cy + r).ceil() as u32).min(h));
    for y in y0..y1 {
        for x in x0..x1 {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let cov = falloff(d, r, b.hardness) * b.opacity * selected(mask, x as i32, y as i32);
            let prev = done.get_pixel(x, y)[0] as f32 / 255.0;
            if cov <= prev {
                continue;
            }
            // Seule la part nouvelle de couverture est appliquée.
            let add = (cov - prev) / (1.0 - prev).max(1e-3);
            done.put_pixel(x, y, image::Luma([(cov * 255.0) as u8]));
            let p = img.get_pixel_mut(x, y);
            if b.erase {
                p[3] = (p[3] as f32 * (1.0 - add)).round() as u8;
            } else {
                let sa = add * b.color[3] as f32 / 255.0;
                let da = p[3] as f32 / 255.0;
                let oa = sa + da * (1.0 - sa);
                for k in 0..3 {
                    p[k] = ((b.color[k] as f32 * sa + p[k] as f32 * da * (1.0 - sa)) / oa.max(1e-6)).round() as u8;
                }
                p[3] = (oa * 255.0).round() as u8;
            }
        }
    }
}

/// Trait du point `a` au point `b` : empreintes rapprochées (un quart de rayon).
pub fn stroke(img: &mut RgbaImage, done: &mut GrayImage, b: &Brush, a: (f32, f32), to: (f32, f32), mask: Option<(&GrayImage, i32, i32)>) {
    let len = (to.0 - a.0).hypot(to.1 - a.1);
    let step = (b.size / 8.0).max(0.5);
    let n = (len / step).ceil().max(1.0) as usize;
    for k in 0..=n {
        let t = k as f32 / n as f32;
        dab(img, done, b, a.0 + (to.0 - a.0) * t, a.1 + (to.1 - a.1) * t, mask);
    }
}

/// Pot de peinture : couleurs contiguës proches de celle du point, remplacées par `color`.
pub fn fill(img: &mut RgbaImage, x: u32, y: u32, color: [u8; 4], tolerance: u8, mask: Option<(&GrayImage, i32, i32)>) -> bool {
    let region = crate::selection::magic_wand(img, x, y, tolerance, true);
    let mut changed = false;
    for (px, py, m) in region.enumerate_pixels() {
        let s = selected(mask, px as i32, py as i32);
        if m[0] == 0 || s <= 0.0 {
            continue;
        }
        let p = img.get_pixel_mut(px, py);
        for k in 0..4 {
            p[k] = (p[k] as f32 * (1.0 - s) + color[k] as f32 * s).round() as u8;
        }
        changed = true;
    }
    changed
}

/// Dégradé linéaire de `c0` (en `a`) à `c1` (en `b`), sur tout le calque (ou la sélection).
pub fn gradient(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), c0: [u8; 4], c1: [u8; 4], mask: Option<(&GrayImage, i32, i32)>) {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (vx * vx + vy * vy).max(1e-6);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let s = selected(mask, x as i32, y as i32);
        if s <= 0.0 {
            continue;
        }
        let t = (((x as f32 - a.0) * vx + (y as f32 - a.1) * vy) / len2).clamp(0.0, 1.0);
        for k in 0..4 {
            let v = c0[k] as f32 + (c1[k] as f32 - c0[k] as f32) * t;
            p[k] = (p[k] as f32 * (1.0 - s) + v * s).round() as u8;
        }
    }
}

/// Pipette : couleur de l'image finale au point donné.
pub fn pick(img: &RgbaImage, x: i32, y: i32) -> Option<[u8; 4]> {
    (x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height()).then(|| img.get_pixel(x as u32, y as u32).0)
}

/// Pixel transparent (calque neuf).
pub const CLEAR: Rgba<u8> = Rgba([0, 0, 0, 0]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_paints_along_the_line_without_darkening_overlaps() {
        let mut img = RgbaImage::from_pixel(50, 20, Rgba([255, 255, 255, 255]));
        let mut done = GrayImage::new(50, 20);
        let b = Brush { color: [0, 0, 0, 255], size: 6.0, hardness: 1.0, opacity: 0.5, erase: false };
        stroke(&mut img, &mut done, &b, (5.0, 10.0), (45.0, 10.0), None);
        let mid = img.get_pixel(25, 10)[0];
        assert!((mid as i32 - 128).abs() <= 2, "moitié d'opacité, sans cumul des empreintes : {mid}");
        assert_eq!(img.get_pixel(25, 2)[0], 255, "loin du trait : intact");
    }

    #[test]
    fn eraser_makes_transparent_and_selection_limits() {
        let mut img = RgbaImage::from_pixel(20, 20, Rgba([0, 0, 255, 255]));
        let mut done = GrayImage::new(20, 20);
        let sel = crate::selection::rect(20, 20, 0.0, 0.0, 10.0, 20.0);
        let b = Brush { size: 30.0, hardness: 1.0, erase: true, ..Brush::default() };
        stroke(&mut img, &mut done, &b, (10.0, 10.0), (10.0, 10.0), Some((&sel, 0, 0)));
        assert_eq!(img.get_pixel(5, 10)[3], 0, "gommé dans la sélection");
        assert_eq!(img.get_pixel(15, 10)[3], 255, "intact hors sélection");
    }

    #[test]
    fn fill_and_gradient() {
        let mut img = RgbaImage::from_pixel(10, 10, Rgba([255, 255, 255, 255]));
        for y in 0..10 {
            img.put_pixel(5, y, Rgba([0, 0, 0, 255]));
        }
        assert!(fill(&mut img, 1, 1, [255, 0, 0, 255], 10, None));
        assert_eq!(img.get_pixel(2, 2).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(8, 8).0, [255, 255, 255, 255], "autre côté du trait intact");
        let mut g = RgbaImage::new(11, 1);
        gradient(&mut g, (0.0, 0.0), (10.0, 0.0), [0, 0, 0, 255], [200, 200, 200, 255], None);
        assert_eq!(g.get_pixel(5, 0)[0], 100);
        assert_eq!(pick(&g, 10, 0), Some([200, 200, 200, 255]));
        assert_eq!(pick(&g, 11, 0), None);
    }
}
