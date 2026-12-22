//! Suivi d'un sujet d'une image à l'autre et masques de sujet.
//!
//! Le sujet est un rectangle tracé sur une image. Pour chaque image suivante, on cherche
//! autour de sa position précédente l'endroit qui lui ressemble le plus (somme des écarts
//! de luminance, sur une copie réduite pour aller vite). Le modèle est rafraîchi peu à peu
//! avec ce qui est trouvé : un sujet qui tourne ou change d'éclairage reste suivi, sans
//! dériver brusquement.
//!
//! Précision : la recherche réduite situe le sujet à quelques pixels près ; `refine`
//! affine ensuite en pleine résolution, au dixième de pixel (ajustement d'une parabole sur
//! les écarts voisins du meilleur point), contre l'image de départ (aucune dérive).
//! `stabilize` déplace alors chaque image pour que le sujet reste immobile : le révélateur
//! ne voit plus que ses variations propres (pouls, respiration), pas son déplacement.

use super::Clip;
use image::{GrayImage, Luma};

/// Rectangle (x, y, largeur, hauteur) en pixels de l'image.
pub type Rect = (u32, u32, u32, u32);

/// Côté maximal de la copie réduite utilisée pour la recherche.
const WORK: u32 = 320;
/// Déplacement maximal cherché entre deux images (pixels de la copie réduite).
const SEARCH: i32 = 12;
/// Part du nouvel aspect mêlée au modèle à chaque image.
const ADAPT: f32 = 0.15;

fn luma_small(img: &image::RgbaImage, k: f32) -> Vec<f32> {
    let (w, h) = (((img.width() as f32) / k).round().max(1.0) as u32, ((img.height() as f32) / k).round().max(1.0) as u32);
    let small = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
    small.pixels().map(|p| crate::filters::luma(p[0] as f32, p[1] as f32, p[2] as f32)).collect()
}

/// Position du sujet dans chaque image, à partir de `start` (rectangle) sur l'image
/// `from`. Les images avant `from` reçoivent la position de départ.
pub fn track(clip: &Clip, from: usize, start: Rect) -> Vec<Rect> {
    let n = clip.len();
    if n == 0 {
        return vec![];
    }
    let (w, h) = clip.size();
    let k = (w.max(h) as f32 / WORK as f32).max(1.0);
    let (sw, sh) = (((w as f32) / k).round().max(1.0) as i32, ((h as f32) / k).round().max(1.0) as i32);
    let (rx, ry) = ((start.0 as f32 / k) as i32, (start.1 as f32 / k) as i32);
    let (rw, rh) = (((start.2 as f32 / k) as i32).max(4).min(sw), ((start.3 as f32 / k) as i32).max(4).min(sh));
    let from = from.min(n - 1);
    let first = luma_small(&clip.frames[from].image, k);
    let mut model: Vec<f32> = (0..rh).flat_map(|y| (0..rw).map(move |x| (x, y))).map(|(x, y)| first[((ry + y).clamp(0, sh - 1) * sw + (rx + x).clamp(0, sw - 1)) as usize]).collect();
    let mut out = vec![start; n];
    let (mut px, mut py) = (rx, ry);
    for i in from + 1..n {
        let lum = luma_small(&clip.frames[i].image, k);
        let mut best = (f32::MAX, px, py);
        for dy in -SEARCH..=SEARCH {
            for dx in -SEARCH..=SEARCH {
                let (cx, cy) = (px + dx, py + dy);
                if cx < 0 || cy < 0 || cx + rw > sw || cy + rh > sh {
                    continue;
                }
                let mut sad = 0f32;
                for y in 0..rh {
                    let row = ((cy + y) * sw + cx) as usize;
                    for x in 0..rw as usize {
                        sad += (lum[row + x] - model[(y * rw) as usize + x]).abs();
                        if sad >= best.0 {
                            break;
                        }
                    }
                }
                if sad < best.0 {
                    best = (sad, cx, cy);
                }
            }
        }
        px = best.1;
        py = best.2;
        // Modèle rafraîchi doucement avec le sujet trouvé.
        for y in 0..rh {
            for x in 0..rw {
                let m = &mut model[(y * rw + x) as usize];
                *m = *m * (1.0 - ADAPT) + lum[((py + y) * sw + px + x) as usize] * ADAPT;
            }
        }
        out[i] = (((px as f32) * k) as u32, ((py as f32) * k) as u32, start.2, start.3);
    }
    out
}

/// Masque d'un rectangle (255 dedans, 0 dehors), bords adoucis sur `feather` pixels.
pub fn rect_mask(w: u32, h: u32, r: Rect, feather: f32) -> GrayImage {
    let (x0, y0, x1, y1) = (r.0 as f32, r.1 as f32, (r.0 + r.2) as f32, (r.1 + r.3) as f32);
    GrayImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        // Distance au bord vers l'intérieur (négative dehors).
        let inside = (fx - x0).min(x1 - fx).min(fy - y0).min(y1 - fy);
        let v = if feather <= 0.0 { if inside >= 0.0 { 1.0 } else { 0.0 } } else { (inside / feather + 0.5).clamp(0.0, 1.0) };
        Luma([(v * 255.0).round() as u8])
    })
}

/// Luminance pleine résolution (lecture rapide, bords répétés).
struct Luma32 {
    w: i32,
    h: i32,
    v: Vec<f32>,
}

impl Luma32 {
    fn new(img: &image::RgbaImage) -> Luma32 {
        let v = img.pixels().map(|p| crate::filters::luma(p[0] as f32, p[1] as f32, p[2] as f32)).collect();
        Luma32 { w: img.width() as i32, h: img.height() as i32, v }
    }

    fn at(&self, x: i32, y: i32) -> f32 {
        self.v[(y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) as usize]
    }
}

/// Points du motif de référence : au plus ~64×64 échantillons répartis dans le rectangle.
fn samples(r: Rect) -> Vec<(i32, i32)> {
    let step = (r.2.max(r.3) / 64).max(1) as usize;
    (r.1..r.1 + r.3).step_by(step).flat_map(|y| (r.0..r.0 + r.2).step_by(step).map(move |x| (x as i32, y as i32))).collect()
}

/// Décalage du minimum d'une parabole passant par trois écarts voisins (−1, 0, +1).
fn parabola(left: f32, mid: f32, right: f32) -> f32 {
    let d = left - 2.0 * mid + right;
    if d > 1e-6 { (0.5 * (left - right) / d).clamp(-0.5, 0.5) } else { 0.0 }
}

/// Déplacement précis du sujet (pixels, dixième de pixel) par rapport à l'image `from`,
/// pour chaque image, à partir du suivi grossier `path` (`track`).
pub fn refine(clip: &Clip, from: usize, path: &[Rect]) -> Vec<(f32, f32)> {
    let n = clip.len().min(path.len());
    if n == 0 {
        return vec![];
    }
    let from = from.min(n - 1);
    let start = path[from];
    let pts = samples(start);
    let base = Luma32::new(&clip.frames[from].image);
    let model: Vec<f32> = pts.iter().map(|&(x, y)| base.at(x, y)).collect();
    // Rayon de recherche : l'erreur de la recherche réduite (son facteur) + 1 pixel.
    let (w, h) = clip.size();
    let radius = (w.max(h) as f32 / WORK as f32).ceil() as i32 + 1;
    (0..n)
        .map(|i| {
            if i == from {
                return (0.0, 0.0);
            }
            let lum = Luma32::new(&clip.frames[i].image);
            let (gx, gy) = (path[i].0 as i32 - start.0 as i32, path[i].1 as i32 - start.1 as i32);
            let cost = |dx: i32, dy: i32| pts.iter().zip(&model).map(|(&(x, y), m)| (lum.at(x + dx, y + dy) - m).abs()).sum::<f32>();
            let mut best = (f32::MAX, gx, gy);
            for dy in gy - radius..=gy + radius {
                for dx in gx - radius..=gx + radius {
                    let c = cost(dx, dy);
                    if c < best.0 {
                        best = (c, dx, dy);
                    }
                }
            }
            let (c, bx, by) = best;
            let sx = parabola(cost(bx - 1, by), c, cost(bx + 1, by));
            let sy = parabola(cost(bx, by - 1), c, cost(bx, by + 1));
            (bx as f32 + sx, by as f32 + sy)
        })
        .collect()
}

/// Moyenne glissante centrée (rayon `r` images) : lisse un trajet bruité (détection de
/// visage image par image) sans le retarder. Aux extrémités la fenêtre se resserre en
/// restant centrée (sinon le début et la fin seraient tirés vers l'intérieur).
pub fn smooth(path: &[(f32, f32)], r: usize) -> Vec<(f32, f32)> {
    let n = path.len();
    (0..n)
        .map(|i| {
            let r = r.min(i).min(n - 1 - i);
            let (a, b) = (i - r, i + r + 1);
            let k = (b - a) as f32;
            let (sx, sy) = path[a..b].iter().fold((0.0, 0.0), |(x, y), p| (x + p.0, y + p.1));
            (sx / k, sy / k)
        })
        .collect()
}

/// Échantillon bilinéaire d'une image (bords répétés).
fn bilinear(img: &image::RgbaImage, x: f32, y: f32) -> image::Rgba<u8> {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let px = |xx: i32, yy: i32| img.get_pixel(xx.clamp(0, w - 1) as u32, yy.clamp(0, h - 1) as u32);
    let (x0, y0) = (x0 as i32, y0 as i32);
    let (a, b, c, d) = (px(x0, y0), px(x0 + 1, y0), px(x0, y0 + 1), px(x0 + 1, y0 + 1));
    let mut out = [0u8; 4];
    for (k, o) in out.iter_mut().enumerate() {
        let top = a[k] as f32 * (1.0 - fx) + b[k] as f32 * fx;
        let bottom = c[k] as f32 * (1.0 - fx) + d[k] as f32 * fx;
        *o = (top * (1.0 - fy) + bottom * fy).round() as u8;
    }
    image::Rgba(out)
}

/// Image décalée de (−dx, −dy) : le contenu qui était en (x + dx, y + dy) vient en (x, y).
pub fn shift_image(img: &image::RgbaImage, dx: f32, dy: f32) -> image::RgbaImage {
    image::RgbaImage::from_fn(img.width(), img.height(), |x, y| bilinear(img, x as f32 + dx, y as f32 + dy))
}

/// Masque décalé comme `shift_image`.
pub fn shift_mask(m: &GrayImage, dx: f32, dy: f32) -> GrayImage {
    let rgba = image::RgbaImage::from_fn(m.width(), m.height(), |x, y| {
        let v = m.get_pixel(x, y)[0];
        image::Rgba([v, v, v, 255])
    });
    let s = shift_image(&rgba, dx, dy);
    GrayImage::from_fn(m.width(), m.height(), |x, y| Luma([s.get_pixel(x, y)[0]]))
}

/// Clip stabilisé : chaque image est déplacée pour annuler le déplacement du sujet.
pub fn stabilize(clip: &Clip, offsets: &[(f32, f32)]) -> Clip {
    let mut out = clip.clone();
    for (f, &(dx, dy)) in out.frames.iter_mut().zip(offsets) {
        if dx != 0.0 || dy != 0.0 {
            f.image = std::sync::Arc::new(shift_image(&f.image, dx, dy));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::Frame;
    use std::sync::Arc;

    /// Carré texturé qui avance de 3 pixels par image sur un fond bruité.
    fn moving(n: usize) -> Clip {
        Clip {
            frames: (0..n)
                .map(|i| {
                    let mut s = 77u32;
                    let img = image::RgbaImage::from_fn(200, 120, |x, y| {
                        s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        let bg = 60 + ((s >> 16) % 20) as u8;
                        let ox = x as i32 - (30 + 3 * i as i32);
                        if (0..24).contains(&ox) && (40..64).contains(&y) {
                            let v = if (ox / 4 + y as i32 / 4) % 2 == 0 { 230 } else { 140 };
                            image::Rgba([v, v, v, 255])
                        } else {
                            image::Rgba([bg, bg, bg, 255])
                        }
                    });
                    Frame { image: Arc::new(img), delay_ms: 40 }
                })
                .collect(),
        }
    }

    #[test]
    fn moving_subject_is_followed() {
        let clip = moving(15);
        let path = track(&clip, 0, (30, 40, 24, 24));
        // Dernière image : le carré est à x = 30 + 3 × 14 = 72.
        let (x, y, _, _) = path[14];
        assert!((x as i32 - 72).abs() <= 2 && (y as i32 - 40).abs() <= 2, "position suivie : {:?}", path[14]);
    }

    #[test]
    fn refinement_reaches_subpixel_precision_and_stabilizes() {
        // Motif lisse (pas de bord franc) qui se déplace de 0,7 px par image en x et
        // 0,3 px en y : position attendue connue exactement.
        let f = |x: f32, y: f32| 128.0 + 60.0 * ((x * 0.21).sin() * (y * 0.17).cos()) + 40.0 * ((x * 0.05 + y * 0.08).sin());
        let frames = (0..10)
            .map(|i| {
                let (ox, oy) = (0.7 * i as f32, 0.3 * i as f32);
                let img = image::RgbaImage::from_fn(160, 120, |x, y| {
                    let v = f(x as f32 - ox, y as f32 - oy).round() as u8;
                    image::Rgba([v, v, v, 255])
                });
                Frame { image: Arc::new(img), delay_ms: 40 }
            })
            .collect();
        let clip = Clip { frames };
        let start = (50, 40, 50, 40);
        let path = track(&clip, 0, start);
        let off = refine(&clip, 0, &path);
        for (i, &(dx, dy)) in off.iter().enumerate() {
            let (ex, ey) = (0.7 * i as f32, 0.3 * i as f32);
            assert!((dx - ex).abs() < 0.15 && (dy - ey).abs() < 0.15, "image {i} : ({dx}, {dy}) au lieu de ({ex}, {ey})");
        }
        // Stabilisé : le centre du sujet garde sa valeur d'une image à l'autre.
        let stable = stabilize(&clip, &off);
        let v0 = stable.frames[0].image.get_pixel(75, 60)[0] as i32;
        for fr in &stable.frames {
            assert!((fr.image.get_pixel(75, 60)[0] as i32 - v0).abs() <= 3);
        }
    }

    #[test]
    fn smoothing_keeps_a_steady_path_and_averages_noise() {
        let noisy: Vec<(f32, f32)> = (0..9).map(|i| (10.0 + if i % 2 == 0 { 1.0 } else { -1.0 }, 5.0)).collect();
        let s = smooth(&noisy, 2);
        assert!(s[4].0 > 9.7 && s[4].0 < 10.3 && s[4].1 == 5.0, "{:?}", s[4]);
        // Trajet régulier : aucune avance ni retard, même aux extrémités.
        let line: Vec<(f32, f32)> = (0..10).map(|i| (1.5 * i as f32, 0.0)).collect();
        assert!(smooth(&line, 2).iter().zip(&line).all(|(a, b)| (a.0 - b.0).abs() < 1e-4));
    }

    #[test]
    fn feathered_mask_is_inside_out_and_soft_at_the_edge() {
        let m = rect_mask(40, 30, (10, 10, 20, 10), 4.0);
        assert_eq!(m.get_pixel(20, 15)[0], 255);
        assert_eq!(m.get_pixel(2, 2)[0], 0);
        let edge = m.get_pixel(10, 15)[0];
        assert!(edge > 40 && edge < 220, "bord adouci : {edge}");
    }
}
