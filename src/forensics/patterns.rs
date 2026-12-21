//! Motifs dans l'image : zones copiées-collées dans la même image (« copier-déplacer »,
//! retouche classique pour cacher ou dupliquer un élément) et codes QR.
//!
//! Copier-déplacer, en trois étapes pour éviter les fausses alertes :
//! 1. l'image (réduite) est découpée en blocs de 16 × 16 qui se chevauchent ; chaque bloc
//!    assez texturé reçoit une empreinte fine (moyennes d'une grille 4 × 4, sans la
//!    luminosité moyenne, quantifiées) ;
//! 2. chaque paire de blocs éloignés de même empreinte est **vérifiée pixel à pixel** :
//!    seule une copie quasi exacte est gardée (deux zones naturelles qui se ressemblent
//!    n'y passent pas) ;
//! 3. les paires de même décalage sont regroupées en zones d'un seul tenant ; une zone
//!    trop petite est ignorée, et un décalage qui fait correspondre une grande part de la
//!    zone où il est possible est une texture répétitive (carrelage, tissu, grille), pas
//!    une retouche.

use image::{GrayImage, RgbaImage};
use std::collections::HashMap;

/// Côté maximal de l'image analysée (au-delà, réduite : calcul rapide).
const MAX: u32 = 512;
const BLOCK: u32 = 16;
const STEP: u32 = 2;
/// Écart-type minimal d'un bloc (les zones unies se ressemblent toutes : ignorées).
const MIN_STD: f32 = 8.0;
/// Écart moyen maximal (niveaux de gris) entre un bloc et sa copie.
const MAX_DIFF: f32 = 3.0;
/// Blocs minimum d'une zone d'un seul tenant pour la retenir.
const MIN_BLOCKS: usize = 10;
/// Part de la zone où un décalage est possible au-delà de laquelle il s'agit d'une texture
/// répétitive (presque tout correspond à lui-même décalé), pas d'un collage.
const TEXTURE_SHARE: f32 = 0.4;

/// Zone dupliquée : rectangle source, décalage vers sa copie (pixels de l'image d'origine)
/// et nombre de blocs vérifiés (force de la trouvaille).
#[derive(Clone, Debug, PartialEq)]
pub struct Clone {
    pub rect: [u32; 4],
    pub shift: (i32, i32),
    pub blocks: usize,
}

fn to_gray(img: &RgbaImage) -> (GrayImage, f32) {
    let small = if img.width() > MAX || img.height() > MAX { image::imageops::thumbnail(img, MAX, MAX) } else { img.clone() };
    let k = img.width() as f32 / small.width().max(1) as f32;
    (image::DynamicImage::ImageRgba8(small).to_luma8(), k)
}

/// Écart moyen absolu entre deux blocs.
fn block_diff(g: &GrayImage, a: (u32, u32), b: (u32, u32)) -> f32 {
    let mut d = 0u32;
    for y in 0..BLOCK {
        for x in 0..BLOCK {
            d += (g.get_pixel(a.0 + x, a.1 + y)[0] as i32 - g.get_pixel(b.0 + x, b.1 + y)[0] as i32).unsigned_abs();
        }
    }
    d as f32 / (BLOCK * BLOCK) as f32
}

/// Zones d'un seul tenant parmi des positions de blocs (voisins à 2 pas au plus).
fn components(points: &[(u32, u32)]) -> Vec<Vec<(u32, u32)>> {
    let set: std::collections::HashSet<(u32, u32)> = points.iter().copied().collect();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for &p in points {
        if !seen.insert(p) {
            continue;
        }
        let (mut stack, mut comp) = (vec![p], vec![]);
        while let Some(q) = stack.pop() {
            comp.push(q);
            let r = (STEP * 2) as i64;
            for dy in (-r..=r).step_by(STEP as usize) {
                for dx in (-r..=r).step_by(STEP as usize) {
                    let n = (q.0 as i64 + dx, q.1 as i64 + dy);
                    if n.0 >= 0 && n.1 >= 0 {
                        let n = (n.0 as u32, n.1 as u32);
                        if set.contains(&n) && seen.insert(n) {
                            stack.push(n);
                        }
                    }
                }
            }
        }
        out.push(comp);
    }
    out
}

/// Zones copiées-collées dans l'image, de la plus grande à la plus petite.
pub fn copy_move(img: &RgbaImage) -> Vec<Clone> {
    let (g, k) = to_gray(img);
    let (w, h) = g.dimensions();
    if w < BLOCK * 3 || h < BLOCK * 3 {
        return vec![];
    }
    let cell = BLOCK / 4;
    let mut by_sig: HashMap<[i8; 16], Vec<(u32, u32)>> = HashMap::new();
    let mut y = 0;
    while y + BLOCK <= h {
        let mut x = 0;
        while x + BLOCK <= w {
            let mut q = [0f32; 16];
            let (mut sum, mut sum2) = (0f32, 0f32);
            for dy in 0..BLOCK {
                for dx in 0..BLOCK {
                    let v = g.get_pixel(x + dx, y + dy)[0] as f32;
                    q[((dy / cell) * 4 + dx / cell) as usize] += v;
                    sum += v;
                    sum2 += v * v;
                }
            }
            let n = (BLOCK * BLOCK) as f32;
            let mean = sum / n;
            let std = (sum2 / n - mean * mean).max(0.0).sqrt();
            if std >= MIN_STD {
                let cn = (cell * cell) as f32;
                let sig = q.map(|s| ((s / cn - mean) / 6.0).round().clamp(-127.0, 127.0) as i8);
                by_sig.entry(sig).or_default().push((x, y));
            }
            x += STEP;
        }
        y += STEP;
    }
    // Paires vérifiées pixel à pixel, rangées par décalage.
    let mut shifts: HashMap<(i32, i32), Vec<(u32, u32)>> = HashMap::new();
    for blocks in by_sig.values().filter(|b| b.len() >= 2 && b.len() <= 30) {
        for (i, a) in blocks.iter().enumerate() {
            for b in &blocks[i + 1..] {
                let (dx, dy) = (b.0 as i32 - a.0 as i32, b.1 as i32 - a.1 as i32);
                if dx.abs().max(dy.abs()) < BLOCK as i32 * 2 {
                    continue; // trop proches : même zone, pas une copie
                }
                if block_diff(&g, *a, *b) > MAX_DIFF {
                    continue;
                }
                let key = if (dy, dx) < (0, 0) { (-dx, -dy) } else { (dx, dy) };
                let src = if key == (dx, dy) { *a } else { *b };
                shifts.entry(key).or_default().push(src);
            }
        }
    }
    let mut out: Vec<Clone> = Vec::new();
    for ((dx, dy), v) in shifts {
        for comp in components(&v) {
            if comp.len() < MIN_BLOCKS {
                continue;
            }
            let x0 = comp.iter().map(|p| p.0).min().unwrap_or(0);
            let y0 = comp.iter().map(|p| p.1).min().unwrap_or(0);
            let x1 = comp.iter().map(|p| p.0).max().unwrap_or(0) + BLOCK;
            let y1 = comp.iter().map(|p| p.1).max().unwrap_or(0) + BLOCK;
            // Texture répétitive : le décalage fait correspondre une grande part de la zone
            // où il est possible (image moins le décalage).
            let possible = ((w as i32 - dx.abs()).max(1) * (h as i32 - dy.abs()).max(1)) as f32;
            if ((x1 - x0) * (y1 - y0)) as f32 > possible * TEXTURE_SHARE {
                continue;
            }
            let s = |v: u32| (v as f32 * k) as u32;
            out.push(Clone { rect: [s(x0), s(y0), s(x1 - x0), s(y1 - y0)], shift: ((dx as f32 * k) as i32, (dy as f32 * k) as i32), blocks: comp.len() });
        }
    }
    out.sort_by(|a, b| b.blocks.cmp(&a.blocks));
    out.truncate(20);
    out
}

/// Codes QR lisibles dans l'image : texte de chacun.
pub fn qr_codes(img: &RgbaImage) -> Vec<String> {
    let g = image::DynamicImage::ImageRgba8(img.clone()).to_luma8();
    let mut prepared = rqrr::PreparedImage::prepare(g);
    prepared.detect_grids().into_iter().filter_map(|grid| grid.decode().ok().map(|(_, text)| text)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn textured(w: u32, h: u32, seed: u32) -> RgbaImage {
        let mut s = seed;
        RgbaImage::from_fn(w, h, |_, _| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = ((s >> 16) & 0xFF) as u8;
            Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn pasted_patch_is_found_with_its_shift() {
        let mut img = textured(200, 160, 3);
        // Bloc texturé distinct copié 90 pixels plus à droite.
        let patch = textured(36, 36, 99);
        image::imageops::overlay(&mut img, &patch, 20, 40);
        image::imageops::overlay(&mut img, &patch, 110, 40);
        let found = copy_move(&img);
        assert!(!found.is_empty(), "copie trouvée");
        assert_eq!(found[0].shift, (90, 0));
    }

    #[test]
    fn untouched_image_has_no_copy() {
        assert!(copy_move(&textured(200, 160, 5)).is_empty());
    }

    #[test]
    fn repetitive_texture_is_not_a_copy() {
        // Carrelage : le même motif tous les 40 pixels partout dans l'image.
        let tile = textured(40, 40, 7);
        let mut img = RgbaImage::new(240, 200);
        for y in (0..200).step_by(40) {
            for x in (0..240).step_by(40) {
                image::imageops::overlay(&mut img, &tile, x, y);
            }
        }
        assert!(copy_move(&img).is_empty(), "{:?}", copy_move(&img));
    }
}
