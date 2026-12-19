//! Filigranes invisibles connus des générateurs d'images.
//!
//! **Stable Diffusion** (Stability AI) marque ses images avec la bibliothèque libre
//! `invisible-watermark`, méthode « dwtDct » :
//! - SDXL et les modèles récents de Stability : message fixe de 48 bits
//!   (`0xB3EC907BB19E`) ;
//! - Stable Diffusion 1.x (scripts d'origine) : le texte `StableDiffusionV1` (136 bits).
//!
//! Lecture, identique à la bibliothèque d'origine : plan U de l'espace YUV (formule
//! d'OpenCV), image coupée à un multiple de 4, transformée en ondelettes de Haar (bande
//! basse LL), blocs de 4 × 4 parcourus ligne par ligne ; dans chaque bloc, le coefficient
//! de plus grande valeur absolue (hors premier) porte un bit : 1 si son reste modulo 36
//! dépasse 18. Chaque bit du message revient tous les N blocs ; le vote moyen décide.
//!
//! Le filigrane résiste à la compression JPEG légère mais pas à un recadrage, une
//! rotation ou une forte retouche. D'autres marques (SynthID de Google, Tree-Ring,
//! Stable Signature de Meta) ne se lisent pas sans la clé ou le modèle de leur éditeur.

use image::RgbaImage;

/// Pas de quantification du plan U (`scales = [0, 36, 36]`, seul U est utilisé).
const SCALE: f64 = 36.0;
const BLOCK: usize = 4;
/// Message SDXL (`scripts/demo/detect.py` de Stability AI).
pub const SDXL_MESSAGE: u64 = 0xB3EC_907B_B19E;
pub const SDXL_BITS: usize = 48;
/// Texte de Stable Diffusion 1.x (`scripts/txt2img.py`).
pub const SD1_TEXT: &str = "StableDiffusionV1";

/// Taille minimale (Stability refuse en dessous de 256 × 256).
pub const MIN_SIDE: u32 = 256;

/// Plan U (0 à 255, arrondi comme OpenCV en 8 bits) de l'image coupée à un multiple de 4,
/// puis sa bande basse de Haar : (lignes, colonnes, valeurs).
fn u_ll(img: &RgbaImage) -> (usize, usize, Vec<f64>) {
    let (w, h) = ((img.width() as usize / 4) * 4, (img.height() as usize / 4) * 4);
    let u = |x: usize, y: usize| {
        let p = img.get_pixel(x as u32, y as u32);
        let (r, g, b) = (p[0] as f64, p[1] as f64, p[2] as f64);
        let yv = 0.299 * r + 0.587 * g + 0.114 * b;
        (0.492 * (b - yv) + 128.0).round().clamp(0.0, 255.0)
    };
    let (rows, cols) = (h / 2, w / 2);
    let mut ll = vec![0f64; rows * cols];
    for y in 0..rows {
        for x in 0..cols {
            // Haar orthonormé (pywt) : somme des quatre pixels divisée par 2.
            ll[y * cols + x] = (u(2 * x, 2 * y) + u(2 * x + 1, 2 * y) + u(2 * x, 2 * y + 1) + u(2 * x + 1, 2 * y + 1)) / 2.0;
        }
    }
    (rows, cols, ll)
}

/// Lit `len` bits (votes moyens sur tous les blocs).
pub fn decode_bits(img: &RgbaImage, len: usize) -> Vec<bool> {
    let (rows, cols, ll) = u_ll(img);
    let mut sum = vec![0u32; len];
    let mut count = vec![0u32; len];
    let mut num = 0usize;
    for bi in 0..rows / BLOCK {
        for bj in 0..cols / BLOCK {
            // Coefficient de plus grande valeur absolue, hors premier (ordre ligne par ligne).
            let at = |k: usize| ll[(bi * BLOCK + k / BLOCK) * cols + bj * BLOCK + k % BLOCK];
            let mut best = 1;
            for k in 2..BLOCK * BLOCK {
                if at(k).abs() > at(best).abs() {
                    best = k;
                }
            }
            let bit = (at(best).abs() % SCALE) > 0.5 * SCALE;
            sum[num % len] += bit as u32;
            count[num % len] += 1;
            num += 1;
        }
    }
    sum.iter().zip(count).map(|(s, c)| c > 0 && (*s as f64 / c as f64) * 255.0 > 127.0).collect()
}

fn bits_of(value: u64, len: usize) -> Vec<bool> {
    (0..len).rev().map(|i| (value >> i) & 1 == 1).collect()
}

fn bits_of_bytes(bytes: &[u8]) -> Vec<bool> {
    bytes.iter().flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1 == 1)).collect()
}

/// Verdict, avec le nombre de bits conformes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Image trop petite pour lire le filigrane.
    TooSmall,
    None,
    Partial,
    Likely,
    VeryLikely,
}

impl Verdict {
    pub fn key(self) -> &'static str {
        match self {
            Verdict::TooSmall => "wm.too_small",
            Verdict::None => "wm.none",
            Verdict::Partial => "wm.partial",
            Verdict::Likely => "wm.likely",
            Verdict::VeryLikely => "wm.very_likely",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Check {
    pub verdict: Verdict,
    pub matching: usize,
    pub total: usize,
}

/// Seuils de Stability pour SDXL (sur 48 bits) : ≤ 27 aucun, 28–33 partiel, 34–35
/// probable (0,02 % de faux positifs dans leur essai), ≥ 36 très probable (aucun).
fn sdxl_verdict(m: usize) -> Verdict {
    match m {
        0..=27 => Verdict::None,
        28..=33 => Verdict::Partial,
        34..=35 => Verdict::Likely,
        _ => Verdict::VeryLikely,
    }
}

/// Mêmes proportions pour le texte de SD 1.x (136 bits).
fn sd1_verdict(m: usize) -> Verdict {
    match m {
        0..=79 => Verdict::None,
        80..=95 => Verdict::Partial,
        96..=101 => Verdict::Likely,
        _ => Verdict::VeryLikely,
    }
}

fn matching(a: &[bool], b: &[bool]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x == y).count()
}

/// Filigrane SDXL.
pub fn check_sdxl(img: &RgbaImage) -> Check {
    if img.width() < MIN_SIDE || img.height() < MIN_SIDE {
        return Check { verdict: Verdict::TooSmall, matching: 0, total: SDXL_BITS };
    }
    let m = matching(&decode_bits(img, SDXL_BITS), &bits_of(SDXL_MESSAGE, SDXL_BITS));
    Check { verdict: sdxl_verdict(m), matching: m, total: SDXL_BITS }
}

/// Filigrane de Stable Diffusion 1.x (« StableDiffusionV1 »).
pub fn check_sd1(img: &RgbaImage) -> Check {
    let expected = bits_of_bytes(SD1_TEXT.as_bytes());
    if img.width() < MIN_SIDE || img.height() < MIN_SIDE {
        return Check { verdict: Verdict::TooSmall, matching: 0, total: expected.len() };
    }
    let m = matching(&decode_bits(img, expected.len()), &expected);
    Check { verdict: sd1_verdict(m), matching: m, total: expected.len() }
}

/// Inscrit un message comme la bibliothèque d'origine (tests seulement : vérifie que la
/// lecture retrouve ce que l'écriture a mis, à travers les conversions de couleur).
#[cfg(test)]
pub fn embed(img: &RgbaImage, bits: &[bool]) -> RgbaImage {
    let (w, h) = ((img.width() as usize / 4) * 4, (img.height() as usize / 4) * 4);
    let mut yuv: Vec<[f64; 3]> = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let p = img.get_pixel(x as u32, y as u32);
            let (r, g, b) = (p[0] as f64, p[1] as f64, p[2] as f64);
            let yv = 0.299 * r + 0.587 * g + 0.114 * b;
            yuv.push([yv, (0.492 * (b - yv) + 128.0).round().clamp(0.0, 255.0), 0.877 * (r - yv) + 128.0]);
        }
    }
    let (rows, cols) = (h / 2, w / 2);
    // Haar direct sur U.
    let u = |x: usize, y: usize, v: &Vec<[f64; 3]>| v[y * w + x][1];
    let mut ll = vec![0f64; rows * cols];
    let mut hl = vec![0f64; rows * cols];
    let mut lh = vec![0f64; rows * cols];
    let mut hh = vec![0f64; rows * cols];
    for y in 0..rows {
        for x in 0..cols {
            let (a, b, c, d) = (u(2 * x, 2 * y, &yuv), u(2 * x + 1, 2 * y, &yuv), u(2 * x, 2 * y + 1, &yuv), u(2 * x + 1, 2 * y + 1, &yuv));
            let i = y * cols + x;
            ll[i] = (a + b + c + d) / 2.0;
            hl[i] = (a - b + c - d) / 2.0;
            lh[i] = (a + b - c - d) / 2.0;
            hh[i] = (a - b - c + d) / 2.0;
        }
    }
    let mut num = 0;
    for bi in 0..rows / BLOCK {
        for bj in 0..cols / BLOCK {
            let idx = |k: usize| (bi * BLOCK + k / BLOCK) * cols + bj * BLOCK + k % BLOCK;
            let mut best = 1;
            for k in 2..BLOCK * BLOCK {
                if ll[idx(k)].abs() > ll[idx(best)].abs() {
                    best = k;
                }
            }
            let bit = bits[num % bits.len()] as u8 as f64;
            let v = ll[idx(best)];
            let q = ((v.abs() / SCALE).floor() + 0.25 + 0.5 * bit) * SCALE;
            ll[idx(best)] = if v >= 0.0 { q } else { -q };
            num += 1;
        }
    }
    // Haar inverse, puis retour en RVB (arrondi en 8 bits, comme l'image enregistrée).
    for y in 0..rows {
        for x in 0..cols {
            let i = y * cols + x;
            let (s, p, q, r) = (ll[i], hl[i], lh[i], hh[i]);
            yuv[(2 * y) * w + 2 * x][1] = (s + p + q + r) / 2.0;
            yuv[(2 * y) * w + 2 * x + 1][1] = (s - p + q - r) / 2.0;
            yuv[(2 * y + 1) * w + 2 * x][1] = (s + p - q - r) / 2.0;
            yuv[(2 * y + 1) * w + 2 * x + 1][1] = (s - p - q + r) / 2.0;
        }
    }
    let mut out = img.clone();
    for y in 0..h {
        for x in 0..w {
            let [yv, uu, vv] = yuv[y * w + x];
            let b = yv + (uu - 128.0) / 0.492;
            let r = yv + (vv - 128.0) / 0.877;
            let g = (yv - 0.299 * r - 0.114 * b) / 0.587;
            let c = |v: f64| v.round().clamp(0.0, 255.0) as u8;
            out.put_pixel(x as u32, y as u32, image::Rgba([c(r), c(g), c(b), 255]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(w: u32, h: u32) -> RgbaImage {
        let mut s = 17u32;
        RgbaImage::from_fn(w, h, |x, y| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let n = ((s >> 16) % 30) as u32;
            image::Rgba([(60 + (x / 3) % 120 + n) as u8, (80 + (y / 5) % 100) as u8, (100 + ((x + y) / 7) % 90 + n / 2) as u8, 255])
        })
    }

    #[test]
    fn sdxl_watermark_is_read_back() {
        let img = photo(512, 384);
        let marked = embed(&img, &bits_of(SDXL_MESSAGE, SDXL_BITS));
        let c = check_sdxl(&marked);
        assert_eq!(c.verdict, Verdict::VeryLikely, "{c:?}");
        let clean = check_sdxl(&img);
        assert!(matches!(clean.verdict, Verdict::None | Verdict::Partial), "{clean:?}");
    }

    #[test]
    fn sd1_text_watermark_is_read_back() {
        let img = photo(512, 512);
        let marked = embed(&img, &bits_of_bytes(SD1_TEXT.as_bytes()));
        assert_eq!(check_sd1(&marked).verdict, Verdict::VeryLikely, "{:?}", check_sd1(&marked));
        assert!(matches!(check_sd1(&img).verdict, Verdict::None | Verdict::Partial));
    }

    #[test]
    fn small_images_are_not_read() {
        assert_eq!(check_sdxl(&photo(200, 300)).verdict, Verdict::TooSmall);
        assert_eq!(bits_of(0b101, 3), vec![true, false, true]);
    }
}
