//! Analyses visuelles : chacune transforme l'image en une vue qui révèle ce que l'œil ne
//! voit pas.
//!
//! - **Points jaunes d'imprimante** : les imprimantes laser couleur ajoutent une grille de
//!   points jaunes presque invisibles (code de suivi : numéro de série, date). Le jaune
//!   absorbe le bleu : ces points ressortent dans l'écart entre le rouge-vert et le bleu,
//!   fortement amplifié.
//! - **Spectre de fréquences** : un motif répété (trame, filigrane, artefacts de
//!   suréchantillonnage des générateurs d'images) donne des pics brillants hors du centre.
//! - **Bruit résiduel** : l'image moins sa version lissée ; une zone collée ou générée a
//!   souvent un grain différent du reste.
//! - **Niveau d'erreur JPEG (ELA)** : l'image réenregistrée en JPEG puis comparée ; les
//!   parties retouchées réagissent autrement que le reste.
//! - **Plans de bits** : un bit d'un canal ; des données cachées par stéganographie dans
//!   les bits de poids faible y apparaissent comme un motif ou un bruit anormal.

use image::{Rgba, RgbaImage};
use rustfft::num_complex::Complex;

/// Vue d'analyse et ses réglages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    YellowDots { gain: f32 },
    Spectrum,
    Noise { gain: f32 },
    Ela { quality: u8, gain: f32 },
    /// Canal (0 R, 1 V, 2 B, 3 A) et bit (0 = poids faible).
    BitPlane { channel: u8, bit: u8 },
}

impl View {
    pub const ALL: [View; 5] = [View::YellowDots { gain: 12.0 }, View::Spectrum, View::Noise { gain: 10.0 }, View::Ela { quality: 90, gain: 20.0 }, View::BitPlane { channel: 0, bit: 0 }];

    pub fn key(self) -> &'static str {
        match self {
            View::YellowDots { .. } => "view.yellow_dots",
            View::Spectrum => "view.spectrum",
            View::Noise { .. } => "view.noise",
            View::Ela { .. } => "view.ela",
            View::BitPlane { .. } => "view.bit_plane",
        }
    }

    pub fn apply(self, img: &RgbaImage) -> RgbaImage {
        match self {
            View::YellowDots { gain } => yellow_dots(img, gain),
            View::Spectrum => spectrum(img),
            View::Noise { gain } => noise_residual(img, gain),
            View::Ela { quality, gain } => ela(img, quality, gain),
            View::BitPlane { channel, bit } => bit_plane(img, channel, bit),
        }
    }
}

/// Jaune pâle révélé : bleu absent alors que rouge et vert sont là. Points sombres sur
/// fond blanc (lisibles comme une impression), couleur jaune foncé pour les distinguer.
pub fn yellow_dots(img: &RgbaImage, gain: f32) -> RgbaImage {
    let mut out = RgbaImage::new(img.width(), img.height());
    for (o, p) in out.pixels_mut().zip(img.pixels()) {
        let rg = (p[0] as f32 + p[1] as f32) / 2.0;
        let yellow = (rg - p[2] as f32).max(0.0) * gain;
        let v = (255.0 - yellow).clamp(0.0, 255.0) as u8;
        *o = Rgba([v, v, (v as f32 * 0.35) as u8 + if v > 250 { 164 } else { 0 }, 255]);
    }
    out
}

/// Nombre de points jaunes isolés trouvés (taches de 1 à 9 pixels), pour le rapport.
pub fn count_yellow_dots(img: &RgbaImage) -> usize {
    let (w, h) = img.dimensions();
    let is_dot = |x: u32, y: u32| {
        let p = img.get_pixel(x, y);
        let rg = (p[0] as i32 + p[1] as i32) / 2;
        rg - p[2] as i32 > 12 && rg > 150
    };
    let mut seen = vec![false; (w * h) as usize];
    let mut dots = 0;
    for y in 0..h {
        for x in 0..w {
            if seen[(y * w + x) as usize] || !is_dot(x, y) {
                continue;
            }
            let (mut stack, mut size) = (vec![(x, y)], 0);
            while let Some((px, py)) = stack.pop() {
                let i = (py * w + px) as usize;
                if seen[i] || !is_dot(px, py) {
                    continue;
                }
                seen[i] = true;
                size += 1;
                if px > 0 {
                    stack.push((px - 1, py));
                }
                if py > 0 {
                    stack.push((px, py - 1));
                }
                if px + 1 < w {
                    stack.push((px + 1, py));
                }
                if py + 1 < h {
                    stack.push((px, py + 1));
                }
            }
            if (1..=9).contains(&size) {
                dots += 1;
            }
        }
    }
    dots
}

/// Luminance (0 à 1) d'une image réduite à `max` pixels de côté (calcul du spectre).
fn gray(img: &RgbaImage, max: u32) -> (usize, usize, Vec<f32>) {
    let small = if img.width() > max || img.height() > max { image::imageops::thumbnail(img, max, max) } else { img.clone() };
    let (w, h) = (small.width() as usize, small.height() as usize);
    let v = small.pixels().map(|p| crate::filters::luma(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0).collect();
    (w, h, v)
}

/// Amplitude du spectre (transformée de Fourier 2D), centrée, en échelle logarithmique.
pub fn spectrum_values(img: &RgbaImage) -> (usize, usize, Vec<f32>) {
    let (w, h, g) = gray(img, 512);
    let mut planner = rustfft::FftPlanner::<f32>::new();
    let mean = g.iter().sum::<f32>() / g.len().max(1) as f32;
    // Fenêtre de Hann : les bords de l'image ne créent pas de fausses lignes.
    let hann = |i: usize, n: usize| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n.max(2) as f32).cos();
    let mut data: Vec<Complex<f32>> = (0..w * h).map(|i| Complex::new((g[i] - mean) * hann(i % w, w) * hann(i / w, h), 0.0)).collect();
    let row = planner.plan_fft_forward(w);
    for r in data.chunks_mut(w) {
        row.process(r);
    }
    let col = planner.plan_fft_forward(h);
    let mut column = vec![Complex::new(0.0, 0.0); h];
    for x in 0..w {
        for y in 0..h {
            column[y] = data[y * w + x];
        }
        col.process(&mut column);
        for y in 0..h {
            data[y * w + x] = column[y];
        }
    }
    let mut mag = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            // Fréquences nulles au centre.
            let (sx, sy) = ((x + w / 2) % w, (y + h / 2) % h);
            mag[sy * w + sx] = (1.0 + data[y * w + x].norm()).ln();
        }
    }
    (w, h, mag)
}

pub fn spectrum(img: &RgbaImage) -> RgbaImage {
    let (w, h, mag) = spectrum_values(img);
    let max = mag.iter().copied().fold(1e-6, f32::max);
    RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let v = (mag[y as usize * w + x as usize] / max * 255.0) as u8;
        Rgba([v, v, v, 255])
    })
}

/// Force du motif répété le plus net : pic du spectre hors du centre comparé au niveau
/// moyen (1 = aucun motif ; au-delà de ~3, un motif régulier est très probable).
pub fn periodic_score(img: &RgbaImage) -> f32 {
    let (w, h, mag) = spectrum_values(img);
    if w < 16 || h < 16 {
        return 1.0;
    }
    let (cx, cy) = (w / 2, h / 2);
    let mut vals: Vec<f32> = Vec::with_capacity(w * h);
    let mut peak = 0f32;
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as i32 - cx as i32, y as i32 - cy as i32);
            // Basses fréquences (forme générale de l'image) et axes (bords) écartés.
            if dx.abs() < (w / 16) as i32 && dy.abs() < (h / 16) as i32 || dx == 0 || dy == 0 {
                continue;
            }
            let v = mag[y * w + x];
            vals.push(v);
            peak = peak.max(v);
        }
    }
    vals.sort_by(f32::total_cmp);
    let median = vals.get(vals.len() / 2).copied().unwrap_or(1.0).max(1e-3);
    peak / median
}

/// Bruit résiduel : écart à la médiane locale, amplifié.
pub fn noise_residual(img: &RgbaImage, gain: f32) -> RgbaImage {
    let smooth = crate::filters::median3(img);
    let mut out = RgbaImage::new(img.width(), img.height());
    for ((o, p), s) in out.pixels_mut().zip(img.pixels()).zip(smooth.pixels()) {
        let d = (0..3).map(|k| (p[k] as f32 - s[k] as f32).abs()).sum::<f32>() / 3.0 * gain;
        let v = d.clamp(0.0, 255.0) as u8;
        *o = Rgba([v, v, v, 255]);
    }
    out
}

/// Analyse du niveau d'erreur JPEG.
pub fn ela(img: &RgbaImage, quality: u8, gain: f32) -> RgbaImage {
    let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut buf = std::io::Cursor::new(Vec::new());
    if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality.clamp(1, 100)).encode_image(&rgb).is_err() {
        return img.clone();
    }
    let Ok(again) = crate::io::decode(&buf.into_inner()) else { return img.clone() };
    let mut out = RgbaImage::new(img.width(), img.height());
    for ((o, p), q) in out.pixels_mut().zip(img.pixels()).zip(again.pixels()) {
        let c: Vec<u8> = (0..3).map(|k| ((p[k] as f32 - q[k] as f32).abs() * gain).clamp(0.0, 255.0) as u8).collect();
        *o = Rgba([c[0], c[1], c[2], 255]);
    }
    out
}

/// Un bit d'un canal, en noir et blanc.
pub fn bit_plane(img: &RgbaImage, channel: u8, bit: u8) -> RgbaImage {
    let (c, b) = (channel.min(3) as usize, bit.min(7));
    let mut out = RgbaImage::new(img.width(), img.height());
    for (o, p) in out.pixels_mut().zip(img.pixels()) {
        let v = if (p[c] >> b) & 1 == 1 { 255 } else { 0 };
        *o = Rgba([v, v, v, 255]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faint_yellow_dots_become_visible() {
        // Papier blanc, points jaune très pâle (bleu à peine plus bas) tous les 8 pixels.
        let mut img = RgbaImage::from_pixel(64, 64, Rgba([250, 250, 250, 255]));
        for y in (4..64).step_by(8) {
            for x in (4..64).step_by(8) {
                img.put_pixel(x, y, Rgba([252, 250, 228, 255]));
            }
        }
        let v = yellow_dots(&img, 12.0);
        assert!(v.get_pixel(4, 4)[0] < 50, "point révélé : {:?}", v.get_pixel(4, 4));
        assert!(v.get_pixel(0, 0)[0] > 240, "papier blanc");
        assert_eq!(count_yellow_dots(&img), 64);
        // La grille régulière se voit aussi dans le spectre.
        assert!(periodic_score(&img) > 1.5);
    }

    #[test]
    fn regular_pattern_scores_higher_than_noise() {
        let stripes = RgbaImage::from_fn(128, 128, |x, y| {
            let v = if (x / 4 + y / 4) % 2 == 0 { 200 } else { 50 };
            Rgba([v, v, v, 255])
        });
        let mut seed = 12345u32;
        let noise = RgbaImage::from_fn(128, 128, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = (seed >> 16) as u8;
            Rgba([v, v, v, 255])
        });
        let (a, b) = (periodic_score(&stripes), periodic_score(&noise));
        assert!(a > 2.0 * b, "motif {a} contre bruit {b}");
        assert_eq!(spectrum(&stripes).dimensions(), (128, 128));
    }

    #[test]
    fn pasted_smooth_area_shows_in_noise_and_ela() {
        // Photo « bruitée », avec un carré lisse collé.
        let mut seed = 7u32;
        let mut img = RgbaImage::from_fn(64, 64, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = 100 + ((seed >> 16) % 40) as u8;
            Rgba([v, v, v, 255])
        });
        for y in 20..40 {
            for x in 20..40 {
                img.put_pixel(x, y, Rgba([120, 120, 120, 255]));
            }
        }
        let n = noise_residual(&img, 10.0);
        let avg = |x0: u32, y0: u32| (0..10).flat_map(|dy| (0..10).map(move |dx| (dx, dy))).map(|(dx, dy)| n.get_pixel(x0 + dx, y0 + dy)[0] as u32).sum::<u32>() / 100;
        assert!(avg(25, 25) < avg(2, 2) / 2, "zone lisse : bruit plus faible");
        assert_eq!(ela(&img, 90, 20.0).dimensions(), (64, 64));
    }

    #[test]
    fn bit_planes() {
        let img = RgbaImage::from_pixel(2, 1, Rgba([0b0000_0001, 0, 0, 255]));
        assert_eq!(bit_plane(&img, 0, 0).get_pixel(0, 0)[0], 255);
        assert_eq!(bit_plane(&img, 0, 1).get_pixel(0, 0)[0], 0);
    }
}
