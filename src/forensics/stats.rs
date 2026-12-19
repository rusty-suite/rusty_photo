//! Analyses chiffrées : ce que les nombres d'une image trahissent.
//!
//! - **Qualité JPEG** : les tables de quantification du fichier donnent la qualité
//!   d'enregistrement ; des tables standard (libjpeg) pointent vers un logiciel courant,
//!   des tables personnalisées vers un appareil photo ou un logiciel de retouche précis.
//! - **Stéganographie (bits de poids faible)** : test du khi-deux de Westfeld et
//!   Pfitzmann. Cacher des données dans le dernier bit égalise les paires de valeurs
//!   voisines (2k, 2k+1) de l'histogramme ; une photo naturelle ne le fait pas.
//! - **Empreinte perceptuelle** (dHash, 64 bits) : identique pour deux copies d'une même
//!   image même redimensionnées ou recompressées ; sert à comparer la miniature EXIF à
//!   l'image, et à retrouver d'autres copies.

use image::RgbaImage;

/// Table de luminance standard (JPEG, annexe K), dans l'ordre naturel.
const STD_LUMA: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];

/// Position naturelle de chaque coefficient dans l'ordre en zigzag du fichier.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Résultat de la lecture des tables JPEG.
#[derive(Clone, Debug, PartialEq)]
pub struct JpegQuality {
    /// Qualité estimée (1 à 100), échelle de libjpeg.
    pub quality: u8,
    /// Tables exactement celles de libjpeg à cette qualité.
    pub standard: bool,
    /// Nombre de tables de quantification du fichier.
    pub tables: usize,
}

/// Tables de quantification d'un JPEG (ordre naturel), lues dans les segments DQT avant
/// le début des données. `None` si ce n'est pas un JPEG.
fn dqt_tables(b: &[u8]) -> Option<Vec<[u16; 64]>> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut tables = Vec::new();
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        // Début des données (SOS) ou fin d'image : plus de tables après.
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        let end = (i + 2 + len).min(b.len());
        if marker == 0xDB {
            let mut j = i + 4;
            while j < end {
                let wide = b[j] >> 4 != 0;
                j += 1;
                let mut t = [0u16; 64];
                for (k, z) in ZIGZAG.iter().enumerate() {
                    let v = if wide { b.get(j + 2 * k..j + 2 * k + 2).map(|p| u16::from_be_bytes([p[0], p[1]])) } else { b.get(j + k).map(|&v| v as u16) };
                    t[*z] = v?;
                }
                j += if wide { 128 } else { 64 };
                tables.push(t);
            }
        }
        i = end;
    }
    Some(tables)
}

/// Table de luminance que libjpeg produit pour `quality`.
fn libjpeg_luma(quality: u8) -> [u16; 64] {
    let q = quality.clamp(1, 100) as u32;
    let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
    STD_LUMA.map(|s| ((s as u32 * scale + 50) / 100).clamp(1, 255) as u16)
}

/// Qualité d'enregistrement d'un JPEG, d'après sa première table (luminance).
pub fn jpeg_quality(bytes: &[u8]) -> Option<JpegQuality> {
    let tables = dqt_tables(bytes)?;
    let luma = tables.first()?;
    // Qualité dont la table libjpeg est la plus proche (écart absolu total).
    let distance = |q: u8| libjpeg_luma(q).iter().zip(luma).map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs()).sum::<u32>();
    let quality = (1..=100u8).min_by_key(|&q| distance(q))?;
    Some(JpegQuality { quality, standard: distance(quality) == 0, tables: tables.len() })
}

/// Probabilité (0 à 1) que les bits de poids faible de chaque canal (R, V, B) portent des
/// données cachées. Au-delà de ~0,9, l'histogramme a les paires égalisées typiques d'une
/// insertion ; une image naturelle reste proche de 0.
pub fn lsb_embedding(img: &RgbaImage) -> [f32; 3] {
    let mut out = [0f32; 3];
    for (c, o) in out.iter_mut().enumerate() {
        let mut hist = [0u64; 256];
        for p in img.pixels().filter(|p| p[3] > 0) {
            hist[p[c] as usize] += 1;
        }
        let (mut chi, mut pairs) = (0f64, 0u32);
        for k in 0..128 {
            let (a, b) = (hist[2 * k] as f64, hist[2 * k + 1] as f64);
            let expected = (a + b) / 2.0;
            // Paires trop rares : le test n'y est pas fiable.
            if expected >= 5.0 {
                chi += (a - expected).powi(2) / expected;
                pairs += 1;
            }
        }
        *o = if pairs < 2 { 0.0 } else { (1.0 - chi_square_cdf(chi, (pairs - 1) as f64)) as f32 };
    }
    out
}

/// Fonction de répartition du khi-deux (approximation de Wilson et Hilferty, précise
/// pour les dizaines de degrés de liberté de ce test).
fn chi_square_cdf(x: f64, k: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let z = ((x / k).cbrt() - (1.0 - 2.0 / (9.0 * k))) / (2.0 / (9.0 * k)).sqrt();
    0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2))
}

/// Fonction d'erreur (Abramowitz et Stegun 7.1.26, erreur < 1,5e-7).
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y = 1.0 - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t + 0.254_829_592) * t * (-x * x).exp();
    if x < 0.0 {
        -y
    } else {
        y
    }
}

/// Empreinte perceptuelle dHash : image réduite à 9 × 8 en gris, un bit par comparaison
/// de deux voisins horizontaux.
pub fn dhash(img: &RgbaImage) -> u64 {
    let small = image::imageops::resize(img, 9, 8, image::imageops::FilterType::Triangle);
    let g = |x: u32, y: u32| {
        let p = small.get_pixel(x, y);
        crate::filters::luma(p[0] as f32, p[1] as f32, p[2] as f32)
    };
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            h = (h << 1) | (g(x, y) > g(x + 1, y)) as u64;
        }
    }
    h
}

/// Nombre de bits différents entre deux empreintes (0 = même image ; au-delà de ~12,
/// images différentes).
pub fn distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn jpeg(img: &RgbaImage, quality: u8) -> Vec<u8> {
        let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
        let mut buf = std::io::Cursor::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality).encode_image(&rgb).unwrap();
        buf.into_inner()
    }

    fn photo(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| Rgba([(x * 3 % 256) as u8, (y * 5 % 256) as u8, ((x + y) * 2 % 256) as u8, 255]))
    }

    #[test]
    fn jpeg_quality_is_read_from_the_tables() {
        let img = photo(64, 64);
        for q in [50u8, 75, 90] {
            let r = jpeg_quality(&jpeg(&img, q)).expect("JPEG");
            assert!((r.quality as i32 - q as i32).abs() <= 2, "qualité {q} lue {}", r.quality);
            assert!(r.tables >= 1);
        }
        assert_eq!(jpeg_quality(b"\x89PNG\r\n\x1a\n"), None);
        // Table maison (toutes à 3) : pas standard.
        let mut fake = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00];
        fake.extend([3u8; 64]);
        fake.extend([0xFF, 0xD9]);
        let r = jpeg_quality(&fake).unwrap();
        assert!(!r.standard);
    }

    #[test]
    fn hidden_bits_are_detected() {
        // Valeurs toutes paires (aucune donnée cachée) : paires très inégales.
        let mut seed = 99u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            seed >> 16
        };
        let clean = RgbaImage::from_fn(128, 128, |_, _| {
            let v = (40 + next() % 160) as u8 & !1;
            Rgba([v, v, v, 255])
        });
        assert!(lsb_embedding(&clean).iter().all(|&p| p < 0.1), "{:?}", lsb_embedding(&clean));
        // Dernier bit remplacé par des données aléatoires : paires égalisées.
        let mut seed2 = 7u32;
        let stego = RgbaImage::from_fn(128, 128, |x, y| {
            seed2 = seed2.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let bit = ((seed2 >> 16) & 1) as u8;
            let p = clean.get_pixel(x, y);
            Rgba([p[0] | bit, p[1] | bit, p[2] | bit, 255])
        });
        assert!(lsb_embedding(&stego).iter().all(|&p| p > 0.9), "{:?}", lsb_embedding(&stego));
    }

    #[test]
    fn perceptual_hash_survives_resizing_but_not_another_image() {
        let a = photo(200, 150);
        let small = image::imageops::thumbnail(&a, 80, 60);
        assert!(distance(dhash(&a), dhash(&small)) <= 6);
        let other = RgbaImage::from_fn(200, 150, |x, y| if (x / 25 + y / 25) % 2 == 0 { Rgba([250, 250, 250, 255]) } else { Rgba([5, 5, 5, 255]) });
        assert!(distance(dhash(&a), dhash(&other)) > 12);
    }
}
