//! Enquête sur un clip, image par image.
//!
//! - **Différence entre images voisines** : courbe du changement au fil du temps.
//! - **Images dupliquées** : deux images voisines identiques (image répétée pour combler
//!   un trou, ou cadence gonflée).
//! - **Coupures** : saut brutal de différence (changement de plan, ou passage collé).
//! - **Rythme** : durées d'image inhabituelles (images retirées ou ralenti local).
//! - **Bruit** : le grain d'une même caméra reste stable ; un saut de niveau de bruit sur
//!   une seule image ou un passage trahit souvent des images venues d'ailleurs.
//! - **Carte du mouvement** : où l'image change le plus sur l'ensemble du clip.

use super::Clip;
use image::{Rgba, RgbaImage};

/// Côté de l'image réduite utilisée pour les mesures (rapide, insensible au bruit fin).
const SMALL: u32 = 96;
/// Différence moyenne (0 à 1) sous laquelle deux images voisines sont « identiques ».
const DUPLICATE: f32 = 0.0015;

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Différence moyenne (0 à 1) entre l'image i et l'image i + 1.
    pub differences: Vec<f32>,
    /// Images identiques à la précédente.
    pub duplicates: Vec<usize>,
    /// Images où commence un changement brutal.
    pub cuts: Vec<usize>,
    /// Images dont la durée s'écarte de la durée habituelle (index, durée en ms).
    pub odd_timing: Vec<(usize, u32)>,
    /// Niveau de bruit de chaque image (écart moyen à la médiane locale, 0 à 1).
    pub noise: Vec<f32>,
    /// Images dont le bruit s'écarte nettement de celui du clip.
    pub noise_jumps: Vec<usize>,
}

fn small_luma(img: &RgbaImage) -> Vec<f32> {
    image::imageops::thumbnail(img, SMALL, SMALL).pixels().map(|p| crate::filters::luma(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0).collect()
}

/// Médiane d'une liste (copie triée).
fn median(v: &[f32]) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    s.get(s.len() / 2).copied().unwrap_or(0.0)
}

/// Écart absolu médian : dispersion robuste (une valeur aberrante ne la fausse pas).
fn mad(v: &[f32], m: f32) -> f32 {
    median(&v.iter().map(|x| (x - m).abs()).collect::<Vec<_>>())
}

pub fn analyze(clip: &Clip) -> Report {
    let mut r = Report::default();
    if clip.is_empty() {
        return r;
    }
    let lumas: Vec<Vec<f32>> = clip.frames.iter().map(|f| small_luma(&f.image)).collect();
    r.differences = lumas.windows(2).map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| (a - b).abs()).sum::<f32>() / w[0].len().max(1) as f32).collect();
    r.duplicates = r.differences.iter().enumerate().filter(|(_, &d)| d < DUPLICATE).map(|(i, _)| i + 1).collect();
    // Coupure : bien au-dessus du changement habituel du clip (mesure robuste).
    let m = median(&r.differences);
    let spread = mad(&r.differences, m).max(0.002);
    r.cuts = r.differences.iter().enumerate().filter(|(_, &d)| d > m + 8.0 * spread && d > 0.08).map(|(i, _)| i + 1).collect();
    let delays: Vec<f32> = clip.frames.iter().map(|f| f.delay_ms as f32).collect();
    let usual = median(&delays);
    r.odd_timing = clip.frames.iter().enumerate().filter(|(_, f)| (f.delay_ms as f32 - usual).abs() > usual * 0.5).map(|(i, f)| (i, f.delay_ms)).collect();
    r.noise = clip.frames.iter().map(|f| noise_level(&f.image)).collect();
    let nm = median(&r.noise);
    let nspread = mad(&r.noise, nm).max(nm * 0.05).max(1e-4);
    r.noise_jumps = r.noise.iter().enumerate().filter(|(_, &n)| (n - nm).abs() > 6.0 * nspread).map(|(i, _)| i).collect();
    r
}

/// Niveau de bruit d'une image : écart moyen à la médiane 3 × 3, sur une copie réduite à
/// 512 pixels au plus (le grain reste mesurable, le calcul rapide).
pub fn noise_level(img: &RgbaImage) -> f32 {
    let small = if img.width() > 512 || img.height() > 512 { image::imageops::thumbnail(img, 512, 512) } else { img.clone() };
    let smooth = crate::filters::median3(&small);
    let total: f32 = small.pixels().zip(smooth.pixels()).map(|(p, s)| (0..3).map(|k| (p[k] as f32 - s[k] as f32).abs()).sum::<f32>() / 3.0).sum();
    total / (small.width() * small.height()).max(1) as f32 / 255.0
}

/// Carte du mouvement : changement moyen de chaque point sur tout le clip, en fausses
/// couleurs (noir : immobile, puis bleu, vert, jaune, rouge : très mobile).
pub fn motion_map(clip: &Clip) -> RgbaImage {
    let (w, h) = clip.size();
    if clip.len() < 2 {
        return RgbaImage::new(w.max(1), h.max(1));
    }
    let (sw, sh) = (w.min(640).max(1), ((h as u64 * w.min(640) as u64) / w.max(1) as u64).max(1) as u32);
    let frames: Vec<RgbaImage> = clip.frames.iter().map(|f| image::imageops::resize(f.image.as_ref(), sw, sh, image::imageops::FilterType::Triangle)).collect();
    let mut acc = vec![0f32; (sw * sh) as usize];
    for pair in frames.windows(2) {
        for (i, (a, b)) in pair[0].pixels().zip(pair[1].pixels()).enumerate() {
            acc[i] += (0..3).map(|k| (a[k] as f32 - b[k] as f32).abs()).sum::<f32>() / 3.0;
        }
    }
    let max = acc.iter().copied().fold(1e-6, f32::max);
    RgbaImage::from_fn(sw, sh, |x, y| heat(acc[(y * sw + x) as usize] / max))
}

/// Fausse couleur d'une valeur 0 à 1.
pub fn heat(v: f32) -> Rgba<u8> {
    let v = v.clamp(0.0, 1.0).sqrt(); // petits mouvements rendus visibles
    let stops = [(0.0, [0, 0, 0]), (0.25, [20, 40, 200]), (0.5, [20, 200, 80]), (0.75, [250, 220, 30]), (1.0, [240, 40, 30])];
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if v <= b {
            let t = (v - a) / (b - a);
            let c = |k: usize| (ca[k] as f32 + (cb[k] as f32 - ca[k] as f32) * t) as u8;
            return Rgba([c(0), c(1), c(2), 255]);
        }
    }
    Rgba([240, 40, 30, 255])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::{Clip, Frame};
    use std::sync::Arc;

    fn noisy(seed: u32, base: u8, amount: u32) -> RgbaImage {
        let mut s = seed;
        RgbaImage::from_fn(64, 48, |_, _| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = base.saturating_add(((s >> 16) % amount.max(1)) as u8);
            Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn duplicates_cuts_timing_and_noise_are_found() {
        let mut frames: Vec<Frame> = (0..12).map(|i| Frame { image: Arc::new(noisy(i, 80, 20)), delay_ms: 40 }).collect();
        // Image 5 répétée (dupliquée), coupure franche à l'image 8 (plan clair),
        // durée anormale à l'image 3, image 10 sans aucun grain (venue d'ailleurs).
        frames[5].image = frames[4].image.clone();
        for f in frames.iter_mut().skip(8) {
            f.image = Arc::new(noisy(99 + f.delay_ms, 200, 20));
        }
        frames[3].delay_ms = 200;
        frames[10].image = Arc::new(RgbaImage::from_pixel(64, 48, Rgba([210, 210, 210, 255])));
        let clip = Clip { frames };
        let r = analyze(&clip);
        assert_eq!(r.differences.len(), 11);
        assert!(r.duplicates.contains(&5), "{:?}", r.duplicates);
        assert!(r.cuts.contains(&8), "{:?} / {:?}", r.cuts, r.differences);
        assert_eq!(r.odd_timing, vec![(3, 200)]);
        assert!(r.noise_jumps.contains(&10), "{:?} / {:?}", r.noise_jumps, r.noise);
        let map = motion_map(&clip);
        assert_eq!(map.dimensions(), (64, 48));
        assert_eq!(heat(0.0), Rgba([0, 0, 0, 255]));
    }
}
