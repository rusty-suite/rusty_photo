//! Filtres de retouche : réglages (luminosité, contraste, teinte, saturation, niveaux…),
//! effets (flou, netteté, contours, relief, pixellisation, vignette, bruit) et
//! conversions (niveaux de gris, sépia, négatif, seuil, postérisation).
//!
//! Chaque filtre est une fonction pure image → image, avec un ou deux paramètres ; la
//! transparence est gardée. `apply_masked` limite un filtre à une sélection.

use image::{Rgba, RgbaImage};

/// Filtre et ses réglages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Filter {
    /// -100 à 100.
    Brightness(f32),
    /// -100 à 100.
    Contrast(f32),
    /// Teinte (degrés, -180 à 180), saturation (-100 à 100), luminosité (-100 à 100).
    HueSaturation(f32, f32, f32),
    /// Noir et blanc d'entrée (0 à 255), gamma (0,1 à 5).
    Levels(f32, f32, f32),
    /// Étirement automatique des niveaux (du plus sombre au plus clair).
    AutoContrast,
    Grayscale,
    Sepia,
    Invert,
    /// Seuil (0 à 255).
    Threshold(f32),
    /// Nombre de niveaux par canal (2 à 32).
    Posterize(f32),
    /// Rayon du flou gaussien (pixels).
    Blur(f32),
    /// Force de la netteté (masque flou, 0 à 300 %).
    Sharpen(f32),
    /// Contours (Sobel).
    Edges,
    Emboss,
    /// Médiane 3×3 : réduit le bruit en gardant les bords.
    Denoise,
    /// Taille des blocs (pixels).
    Pixelate(f32),
    /// Assombrissement des bords (0 à 100).
    Vignette(f32),
    /// Bruit ajouté (0 à 100).
    Noise(f32),
}

impl Filter {
    /// Filtres proposés, avec leurs réglages par défaut.
    pub const ALL: [Filter; 18] = [
        Filter::Brightness(20.0),
        Filter::Contrast(20.0),
        Filter::HueSaturation(0.0, 20.0, 0.0),
        Filter::Levels(0.0, 255.0, 1.0),
        Filter::AutoContrast,
        Filter::Grayscale,
        Filter::Sepia,
        Filter::Invert,
        Filter::Threshold(128.0),
        Filter::Posterize(4.0),
        Filter::Blur(2.0),
        Filter::Sharpen(80.0),
        Filter::Edges,
        Filter::Emboss,
        Filter::Denoise,
        Filter::Pixelate(8.0),
        Filter::Vignette(50.0),
        Filter::Noise(15.0),
    ];

    pub fn key(self) -> &'static str {
        match self {
            Filter::Brightness(_) => "filter.brightness",
            Filter::Contrast(_) => "filter.contrast",
            Filter::HueSaturation(..) => "filter.hue_saturation",
            Filter::Levels(..) => "filter.levels",
            Filter::AutoContrast => "filter.auto_contrast",
            Filter::Grayscale => "filter.grayscale",
            Filter::Sepia => "filter.sepia",
            Filter::Invert => "filter.invert",
            Filter::Threshold(_) => "filter.threshold",
            Filter::Posterize(_) => "filter.posterize",
            Filter::Blur(_) => "filter.blur",
            Filter::Sharpen(_) => "filter.sharpen",
            Filter::Edges => "filter.edges",
            Filter::Emboss => "filter.emboss",
            Filter::Denoise => "filter.denoise",
            Filter::Pixelate(_) => "filter.pixelate",
            Filter::Vignette(_) => "filter.vignette",
            Filter::Noise(_) => "filter.noise",
        }
    }

    /// Réglages : (clé de langue, valeur, minimum, maximum) de chaque paramètre.
    pub fn params(&mut self) -> Vec<(&'static str, &mut f32, f32, f32)> {
        match self {
            Filter::Brightness(v) | Filter::Contrast(v) => vec![("param.amount", v, -100.0, 100.0)],
            Filter::HueSaturation(h, s, l) => vec![("param.hue", h, -180.0, 180.0), ("param.saturation", s, -100.0, 100.0), ("param.lightness", l, -100.0, 100.0)],
            Filter::Levels(b, w, g) => vec![("param.black", b, 0.0, 254.0), ("param.white", w, 1.0, 255.0), ("param.gamma", g, 0.1, 5.0)],
            Filter::Threshold(v) => vec![("param.level", v, 0.0, 255.0)],
            Filter::Posterize(v) => vec![("param.levels", v, 2.0, 32.0)],
            Filter::Blur(v) => vec![("param.radius", v, 0.5, 50.0)],
            Filter::Sharpen(v) => vec![("param.amount", v, 0.0, 300.0)],
            Filter::Pixelate(v) => vec![("param.block", v, 2.0, 100.0)],
            Filter::Vignette(v) | Filter::Noise(v) => vec![("param.amount", v, 0.0, 100.0)],
            _ => vec![],
        }
    }

    pub fn apply(self, img: &RgbaImage) -> RgbaImage {
        match self {
            Filter::Brightness(v) => map(img, |c| c + v / 100.0),
            Filter::Contrast(v) => {
                let k = (1.0 + v / 100.0).max(0.0).powi(2);
                map(img, |c| (c - 0.5) * k + 0.5)
            }
            Filter::HueSaturation(h, s, l) => hue_saturation(img, h, s, l),
            Filter::Levels(b, w, g) => {
                let (b, w) = (b / 255.0, (w / 255.0).max(b / 255.0 + 1.0 / 255.0));
                map(img, |c| ((c - b) / (w - b)).clamp(0.0, 1.0).powf(1.0 / g.max(0.01)))
            }
            Filter::AutoContrast => auto_contrast(img),
            Filter::Grayscale => per_pixel(img, |[r, g, b]| {
                let y = luma(r, g, b);
                [y, y, y]
            }),
            Filter::Sepia => per_pixel(img, |[r, g, b]| [r * 0.393 + g * 0.769 + b * 0.189, r * 0.349 + g * 0.686 + b * 0.168, r * 0.272 + g * 0.534 + b * 0.131]),
            Filter::Invert => map(img, |c| 1.0 - c),
            Filter::Threshold(t) => per_pixel(img, |[r, g, b]| {
                let v = if luma(r, g, b) * 255.0 >= t { 1.0 } else { 0.0 };
                [v, v, v]
            }),
            Filter::Posterize(n) => {
                let n = n.round().max(2.0) - 1.0;
                map(img, |c| (c * n).round() / n)
            }
            Filter::Blur(r) => gaussian_blur(img, r),
            Filter::Sharpen(a) => {
                let blurred = gaussian_blur(img, 1.5);
                combine(img, &blurred, |o, b| o + (o - b) * a / 100.0)
            }
            Filter::Edges => sobel(img),
            Filter::Emboss => convolve3(img, [[-2.0, -1.0, 0.0], [-1.0, 1.0, 1.0], [0.0, 1.0, 2.0]], 0.0),
            Filter::Denoise => median3(img),
            Filter::Pixelate(b) => pixelate(img, b.round().max(2.0) as u32),
            Filter::Vignette(a) => vignette(img, a / 100.0),
            Filter::Noise(a) => noise(img, a / 100.0),
        }
    }
}

/// Applique `f` seulement où la sélection `mask` (0 à 255, même taille) le permet, avec un
/// fondu proportionnel aux bords adoucis.
pub fn apply_masked(img: &RgbaImage, filtered: &RgbaImage, mask: &image::GrayImage) -> RgbaImage {
    let mut out = img.clone();
    for (x, y, o) in out.enumerate_pixels_mut() {
        let m = mask.get_pixel(x.min(mask.width() - 1), y.min(mask.height() - 1))[0] as f32 / 255.0;
        if m <= 0.0 {
            continue;
        }
        let f = filtered.get_pixel(x, y);
        for k in 0..4 {
            o[k] = (o[k] as f32 * (1.0 - m) + f[k] as f32 * m).round() as u8;
        }
    }
    out
}

pub fn luma(r: f32, g: f32, b: f32) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

fn to8(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Même fonction sur chaque canal de couleur (0 à 1).
fn map(img: &RgbaImage, f: impl Fn(f32) -> f32) -> RgbaImage {
    let lut: Vec<u8> = (0..256).map(|v| to8(f(v as f32 / 255.0))).collect();
    let mut out = img.clone();
    for p in out.pixels_mut() {
        for k in 0..3 {
            p[k] = lut[p[k] as usize];
        }
    }
    out
}

/// Fonction sur la couleur RVB d'un pixel (0 à 1).
fn per_pixel(img: &RgbaImage, f: impl Fn([f32; 3]) -> [f32; 3]) -> RgbaImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let c = f([p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]);
        for k in 0..3 {
            p[k] = to8(c[k]);
        }
    }
    out
}

fn combine(a: &RgbaImage, b: &RgbaImage, f: impl Fn(f32, f32) -> f32) -> RgbaImage {
    let mut out = a.clone();
    for (o, q) in out.pixels_mut().zip(b.pixels()) {
        for k in 0..3 {
            o[k] = to8(f(o[k] as f32 / 255.0, q[k] as f32 / 255.0));
        }
    }
    out
}

pub fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if mx - mn < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s <= 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let h = h / 360.0;
    (hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
}

fn hue_saturation(img: &RgbaImage, dh: f32, ds: f32, dl: f32) -> RgbaImage {
    per_pixel(img, |[r, g, b]| {
        let (h, s, l) = rgb_to_hsl(r, g, b);
        let s = (s * (1.0 + ds / 100.0)).clamp(0.0, 1.0);
        let l = if dl >= 0.0 { l + (1.0 - l) * dl / 100.0 } else { l * (1.0 + dl / 100.0) };
        let (r, g, b) = hsl_to_rgb(h + dh, s, l.clamp(0.0, 1.0));
        [r, g, b]
    })
}

/// Niveaux étirés du plus sombre au plus clair (1 % des extrêmes ignorés).
pub fn auto_contrast(img: &RgbaImage) -> RgbaImage {
    let mut hist = [0u32; 256];
    for p in img.pixels() {
        hist[to8(luma(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0) as usize] += 1;
    }
    let total: u32 = hist.iter().sum();
    let cut = total / 100;
    let (mut lo, mut acc) = (0usize, 0u32);
    while lo < 255 && acc + hist[lo] <= cut {
        acc += hist[lo];
        lo += 1;
    }
    let (mut hi, mut acc) = (255usize, 0u32);
    while hi > lo && acc + hist[hi] <= cut {
        acc += hist[hi];
        hi -= 1;
    }
    let (lo, hi) = (lo as f32 / 255.0, (hi.max(lo + 1)) as f32 / 255.0);
    map(img, |c| (c - lo) / (hi - lo))
}

/// Flou gaussien séparable (horizontal puis vertical), bords prolongés.
pub fn gaussian_blur(img: &RgbaImage, radius: f32) -> RgbaImage {
    let sigma = radius.max(0.3);
    let r = (sigma * 3.0).ceil() as i32;
    let kernel: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = kernel.iter().sum();
    let kernel: Vec<f32> = kernel.iter().map(|k| k / sum).collect();
    let pass = |src: &RgbaImage, horizontal: bool| {
        let (w, h) = src.dimensions();
        let mut out = RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                // Couleurs pondérées par l'alpha : pas de liseré sombre autour du transparent.
                let mut acc = [0f32; 4];
                for (i, k) in kernel.iter().enumerate() {
                    let d = i as i32 - r;
                    let (sx, sy) = if horizontal { ((x as i32 + d).clamp(0, w as i32 - 1) as u32, y) } else { (x, (y as i32 + d).clamp(0, h as i32 - 1) as u32) };
                    let p = src.get_pixel(sx, sy);
                    let a = p[3] as f32 * k;
                    for c in 0..3 {
                        acc[c] += p[c] as f32 * a;
                    }
                    acc[3] += a;
                }
                let a = acc[3].max(1e-6);
                out.put_pixel(x, y, Rgba([(acc[0] / a).round() as u8, (acc[1] / a).round() as u8, (acc[2] / a).round() as u8, acc[3].round().clamp(0.0, 255.0) as u8]));
            }
        }
        out
    };
    pass(&pass(img, true), false)
}

/// Convolution 3×3 sur la couleur (alpha gardé), décalage `bias` (0 à 1).
fn convolve3(img: &RgbaImage, k: [[f32; 3]; 3], bias: f32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = img.clone();
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for (j, row) in k.iter().enumerate() {
                for (i, kv) in row.iter().enumerate() {
                    let sx = (x as i32 + i as i32 - 1).clamp(0, w as i32 - 1) as u32;
                    let sy = (y as i32 + j as i32 - 1).clamp(0, h as i32 - 1) as u32;
                    let p = img.get_pixel(sx, sy);
                    for c in 0..3 {
                        acc[c] += p[c] as f32 / 255.0 * kv;
                    }
                }
            }
            let o = out.get_pixel_mut(x, y);
            for c in 0..3 {
                o[c] = to8(acc[c] + bias);
            }
        }
    }
    out
}

/// Contours (gradient de Sobel de la luminance) : blanc sur noir.
pub fn sobel(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let l = |x: i32, y: i32| {
        let p = img.get_pixel(x.clamp(0, w as i32 - 1) as u32, y.clamp(0, h as i32 - 1) as u32);
        luma(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0
    };
    let mut out = RgbaImage::new(w, h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let gx = -l(x - 1, y - 1) - 2.0 * l(x - 1, y) - l(x - 1, y + 1) + l(x + 1, y - 1) + 2.0 * l(x + 1, y) + l(x + 1, y + 1);
            let gy = -l(x - 1, y - 1) - 2.0 * l(x, y - 1) - l(x + 1, y - 1) + l(x - 1, y + 1) + 2.0 * l(x, y + 1) + l(x + 1, y + 1);
            let v = to8((gx * gx + gy * gy).sqrt() / 4.0);
            out.put_pixel(x as u32, y as u32, Rgba([v, v, v, img.get_pixel(x as u32, y as u32)[3]]));
        }
    }
    out
}

/// Médiane 3×3 par canal.
pub fn median3(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = img.clone();
    for y in 0..h {
        for x in 0..w {
            let mut ch = [[0u8; 9]; 3];
            let mut n = 0;
            for dy in -1..=1i32 {
                for dx in -1..=1i32 {
                    let p = img.get_pixel((x as i32 + dx).clamp(0, w as i32 - 1) as u32, (y as i32 + dy).clamp(0, h as i32 - 1) as u32);
                    for c in 0..3 {
                        ch[c][n] = p[c];
                    }
                    n += 1;
                }
            }
            let o = out.get_pixel_mut(x, y);
            for c in 0..3 {
                ch[c].sort_unstable();
                o[c] = ch[c][4];
            }
        }
    }
    out
}

fn pixelate(img: &RgbaImage, block: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = img.clone();
    for by in (0..h).step_by(block as usize) {
        for bx in (0..w).step_by(block as usize) {
            let (x1, y1) = ((bx + block).min(w), (by + block).min(h));
            let mut acc = [0u64; 4];
            let n = ((x1 - bx) * (y1 - by)) as u64;
            for y in by..y1 {
                for x in bx..x1 {
                    let p = img.get_pixel(x, y);
                    for c in 0..4 {
                        acc[c] += u64::from(p[c]);
                    }
                }
            }
            let avg = Rgba([(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, (acc[3] / n) as u8]);
            for y in by..y1 {
                for x in bx..x1 {
                    out.put_pixel(x, y, avg);
                }
            }
        }
    }
    out
}

fn vignette(img: &RgbaImage, amount: f32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let maxd = (cx * cx + cy * cy).sqrt().max(1.0);
    let mut out = img.clone();
    for (x, y, p) in out.enumerate_pixels_mut() {
        let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / maxd;
        let k = 1.0 - amount * d.powi(2);
        for c in 0..3 {
            p[c] = (p[c] as f32 * k.max(0.0)).round() as u8;
        }
    }
    out
}

/// Bruit déterministe (même résultat à chaque essai : l'aperçu ne scintille pas).
fn noise(img: &RgbaImage, amount: f32) -> RgbaImage {
    let mut seed: u32 = 0x9E37_79B9;
    let mut out = img.clone();
    for p in out.pixels_mut() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let n = ((seed % 2001) as f32 / 1000.0 - 1.0) * amount * 128.0;
        for c in 0..3 {
            p[c] = (p[c] as f32 + n).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(c: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(8, 8, Rgba(c))
    }

    #[test]
    fn simple_adjustments() {
        assert_eq!(Filter::Invert.apply(&solid([10, 20, 30, 255])).get_pixel(0, 0).0, [245, 235, 225, 255]);
        assert_eq!(Filter::Brightness(100.0).apply(&solid([10, 10, 10, 255])).get_pixel(0, 0)[0], 255);
        let g = Filter::Grayscale.apply(&solid([255, 0, 0, 200])).get_pixel(0, 0).0;
        assert_eq!((g[0], g[1], g[2], g[3]), (76, 76, 76, 200), "alpha gardé");
        assert_eq!(Filter::Threshold(128.0).apply(&solid([200, 200, 200, 255])).get_pixel(0, 0)[0], 255);
        let p = Filter::Posterize(2.0).apply(&solid([100, 200, 30, 255])).get_pixel(0, 0).0;
        assert_eq!((p[0], p[1], p[2]), (0, 255, 0));
    }

    #[test]
    fn every_filter_runs_and_keeps_size() {
        let mut img = RgbaImage::new(12, 9);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = Rgba([(x * 20) as u8, (y * 25) as u8, 100, 255]);
        }
        for f in Filter::ALL {
            assert_eq!(f.apply(&img).dimensions(), (12, 9), "{f:?}");
        }
    }

    #[test]
    fn hsl_round_trip_and_hue_shift() {
        for c in [(1.0, 0.0, 0.0), (0.2, 0.5, 0.8), (0.5, 0.5, 0.5)] {
            let (h, s, l) = rgb_to_hsl(c.0, c.1, c.2);
            let (r, g, b) = hsl_to_rgb(h, s, l);
            assert!((r - c.0).abs() < 1e-4 && (g - c.1).abs() < 1e-4 && (b - c.2).abs() < 1e-4);
        }
        let green = Filter::HueSaturation(120.0, 0.0, 0.0).apply(&solid([255, 0, 0, 255])).get_pixel(0, 0).0;
        assert!(green[1] > 250 && green[0] < 5, "rouge tourné de 120° = vert : {green:?}");
    }

    #[test]
    fn blur_smooths_an_edge_and_edges_find_it() {
        let mut img = solid([0, 0, 0, 255]);
        for y in 0..8 {
            for x in 4..8 {
                img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        let b = gaussian_blur(&img, 1.5);
        let mid = b.get_pixel(4, 4)[0];
        assert!(mid > 30 && mid < 225, "bord adouci : {mid}");
        let e = sobel(&img);
        assert!(e.get_pixel(4, 4)[0] > 100 && e.get_pixel(0, 4)[0] == 0);
    }

    #[test]
    fn median_removes_an_isolated_speck() {
        let mut img = solid([50, 50, 50, 255]);
        img.put_pixel(4, 4, Rgba([255, 255, 255, 255]));
        assert_eq!(median3(&img).get_pixel(4, 4)[0], 50);
    }

    #[test]
    fn mask_limits_the_filter() {
        let img = solid([0, 0, 0, 255]);
        let f = Filter::Invert.apply(&img);
        let mut mask = image::GrayImage::new(8, 8);
        mask.put_pixel(1, 1, image::Luma([255]));
        let out = apply_masked(&img, &f, &mask);
        assert_eq!(out.get_pixel(1, 1)[0], 255);
        assert_eq!(out.get_pixel(2, 2)[0], 0);
    }

    #[test]
    fn auto_contrast_stretches() {
        let mut img = RgbaImage::new(10, 1);
        for x in 0..10 {
            img.put_pixel(x, 0, Rgba([100 + x as u8 * 5, 100 + x as u8 * 5, 100 + x as u8 * 5, 255]));
        }
        let out = auto_contrast(&img);
        assert!(out.get_pixel(0, 0)[0] < 10 && out.get_pixel(9, 0)[0] > 245);
    }
}
