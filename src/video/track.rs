//! Suivi d'un sujet d'une image à l'autre et masques de sujet.
//!
//! Le sujet est un rectangle tracé sur une image. Pour chaque image suivante, on cherche
//! autour de sa position précédente l'endroit qui lui ressemble le plus (somme des écarts
//! de luminance, sur une copie réduite pour aller vite). Le modèle est rafraîchi peu à peu
//! avec ce qui est trouvé : un sujet qui tourne ou change d'éclairage reste suivi, sans
//! dériver brusquement.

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
    fn feathered_mask_is_inside_out_and_soft_at_the_edge() {
        let m = rect_mask(40, 30, (10, 10, 20, 10), 4.0);
        assert_eq!(m.get_pixel(20, 15)[0], 255);
        assert_eq!(m.get_pixel(2, 2)[0], 0);
        let edge = m.get_pixel(10, 15)[0];
        assert!(edge > 40 && edge < 220, "bord adouci : {edge}");
    }
}
