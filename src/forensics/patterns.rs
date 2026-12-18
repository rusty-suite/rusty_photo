//! Motifs dans l'image : zones copiées-collées dans la même image (« copier-déplacer »,
//! retouche classique pour cacher ou dupliquer un élément) et codes QR.
//!
//! Copier-déplacer : l'image (réduite) est découpée en blocs qui se chevauchent ; chaque
//! bloc assez texturé reçoit une empreinte (moyennes de ses quatre quarts, quantifiées) ;
//! deux blocs éloignés de même empreinte sont des candidats. Seuls les décalages qui se
//! répètent (plusieurs blocs voisins déplacés de la même façon) sont gardés : une vraie
//! zone collée, pas une coïncidence.

use image::{GrayImage, RgbaImage};
use std::collections::HashMap;

/// Côté maximal de l'image analysée (au-delà, réduite : calcul rapide).
const MAX: u32 = 512;
const BLOCK: u32 = 12;
const STEP: u32 = 3;
/// Écart-type minimal d'un bloc (les zones unies se ressemblent toutes : ignorées).
const MIN_STD: f32 = 6.0;
/// Nombre minimal de blocs déplacés de la même façon pour retenir une zone.
const MIN_BLOCKS: usize = 6;

/// Zone dupliquée : rectangle source, décalage vers sa copie (pixels de l'image d'origine).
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

/// Zones copiées-collées dans l'image.
pub fn copy_move(img: &RgbaImage) -> Vec<Clone> {
    let (g, k) = to_gray(img);
    let (w, h) = g.dimensions();
    if w < BLOCK * 2 || h < BLOCK * 2 {
        return vec![];
    }
    let half = BLOCK / 2;
    let mut by_sig: HashMap<[u8; 4], Vec<(u32, u32)>> = HashMap::new();
    let mut y = 0;
    while y + BLOCK <= h {
        let mut x = 0;
        while x + BLOCK <= w {
            let mut q = [0f32; 4];
            let (mut sum, mut sum2) = (0f32, 0f32);
            for dy in 0..BLOCK {
                for dx in 0..BLOCK {
                    let v = g.get_pixel(x + dx, y + dy)[0] as f32;
                    q[usize::from(dy >= half) * 2 + usize::from(dx >= half)] += v;
                    sum += v;
                    sum2 += v * v;
                }
            }
            let n = (BLOCK * BLOCK) as f32;
            let std = (sum2 / n - (sum / n).powi(2)).max(0.0).sqrt();
            if std >= MIN_STD {
                let qn = (half * half) as f32;
                let sig = q.map(|s| (s / qn / 4.0) as u8);
                by_sig.entry(sig).or_default().push((x, y));
            }
            x += STEP;
        }
        y += STEP;
    }
    // Décalages entre blocs de même empreinte, comptés.
    let mut shifts: HashMap<(i32, i32), Vec<(u32, u32)>> = HashMap::new();
    for blocks in by_sig.values().filter(|b| b.len() >= 2 && b.len() <= 40) {
        for (i, a) in blocks.iter().enumerate() {
            for b in &blocks[i + 1..] {
                let (dx, dy) = (b.0 as i32 - a.0 as i32, b.1 as i32 - a.1 as i32);
                if dx.abs() + dy.abs() < (BLOCK * 2) as i32 {
                    continue; // blocs voisins qui se chevauchent : pas une copie
                }
                // Décalage normalisé (même sens quelle que soit la paire).
                let key = if (dy, dx) < (0, 0) { (-dx, -dy) } else { (dx, dy) };
                let src = if key == (dx, dy) { *a } else { *b };
                shifts.entry(key).or_default().push(src);
            }
        }
    }
    let mut out: Vec<Clone> = shifts
        .into_iter()
        .filter(|(_, v)| v.len() >= MIN_BLOCKS)
        .map(|((dx, dy), v)| {
            let x0 = v.iter().map(|p| p.0).min().unwrap_or(0);
            let y0 = v.iter().map(|p| p.1).min().unwrap_or(0);
            let x1 = v.iter().map(|p| p.0).max().unwrap_or(0) + BLOCK;
            let y1 = v.iter().map(|p| p.1).max().unwrap_or(0) + BLOCK;
            let s = |v: u32| (v as f32 * k) as u32;
            Clone { rect: [s(x0), s(y0), s(x1 - x0), s(y1 - y0)], shift: ((dx as f32 * k) as i32, (dy as f32 * k) as i32), blocks: v.len() }
        })
        .collect();
    out.sort_by(|a, b| b.blocks.cmp(&a.blocks));
    out.truncate(10);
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
}
