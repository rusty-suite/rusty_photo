//! Détourage automatique : un modèle d'IA (U²-Net, licence Apache-2.0) calcule, pour chaque
//! pixel, s'il appartient au sujet principal ; le fond devient transparent.
//!
//! Tout se passe sur le PC : le modèle est téléchargé une seule fois, vérifié puis exécuté
//! localement (voir `crate::ai`). L'image n'est jamais envoyée nulle part.
//!
//! Les outils classiques (baguette magique, lasso, adoucissement des bords) complètent le
//! résultat (voir `selection`).

use crate::ai::engine::{Device, Session, Tensor};
use image::{GrayImage, RgbaImage};
use std::path::Path;

/// Côté de l'image d'entrée de U²-Net.
const INPUT: usize = 320;

/// Modèle chargé, prêt à détourer plusieurs images.
pub struct Matter {
    session: Session,
}

impl Matter {
    pub fn load(path: &Path, device: Device) -> Result<Matter, String> {
        Ok(Matter { session: Session::load(path, device, &[])? })
    }

    /// Masque du sujet (0 = fond, 255 = sujet), à la taille de l'image.
    pub fn mask(&self, img: &RgbaImage) -> Result<GrayImage, String> {
        let s = INPUT;
        let small = image::imageops::resize(img, s as u32, s as u32, image::imageops::FilterType::Triangle);
        // Normalisation attendue par U²-Net (moyennes et écarts-types d'ImageNet).
        let (mean, std) = ([0.485f32, 0.456, 0.406], [0.229f32, 0.224, 0.225]);
        let mut data = vec![0f32; 3 * s * s];
        for (i, p) in small.pixels().enumerate() {
            for c in 0..3 {
                data[c * s * s + i] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
            }
        }
        let out = self.session.run(&[Tensor::new(&[1, 3, s, s], data)])?;
        let values = &out.first().ok_or("no output")?.data;
        if values.len() < s * s {
            return Err("unexpected model output".into());
        }
        // Étirement entre le minimum et le maximum (comme les outils de référence).
        let (mi, ma) = values[..s * s].iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        let span = (ma - mi).max(1e-6);
        let small_mask = GrayImage::from_fn(s as u32, s as u32, |x, y| image::Luma([(((values[y as usize * s + x as usize] - mi) / span) * 255.0) as u8]));
        Ok(image::imageops::resize(&small_mask, img.width(), img.height(), image::imageops::FilterType::Triangle))
    }
}

/// Image détourée : transparence multipliée par le masque.
pub fn apply_mask(img: &RgbaImage, mask: &GrayImage) -> RgbaImage {
    let mut out = img.clone();
    for (p, m) in out.pixels_mut().zip(mask.pixels()) {
        p[3] = ((p[3] as u32 * m[0] as u32) / 255) as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_sets_transparency() {
        let img = RgbaImage::from_pixel(2, 1, image::Rgba([10, 20, 30, 255]));
        let mask = GrayImage::from_raw(2, 1, vec![0, 255]).unwrap();
        let out = apply_mask(&img, &mask);
        assert_eq!((out.get_pixel(0, 0)[3], out.get_pixel(1, 0)[3]), (0, 255));
        assert_eq!(out.get_pixel(1, 0).0[..3], [10, 20, 30]);
    }

    /// Modèle réel (dossier dans `RUSTY_PHOTO_MODELS`) : un disque sombre sur fond clair
    /// uni est gardé, le fond est retiré.
    #[test]
    #[ignore]
    fn real_model_separates_subject_from_background() {
        let m = Matter::load(&crate::ai::test_model(&crate::ai::U2NETP), Device::Cpu).unwrap();
        let img = RgbaImage::from_fn(400, 300, |x, y| {
            let d = ((x as f32 - 200.0).powi(2) + (y as f32 - 150.0).powi(2)).sqrt();
            if d < 90.0 { image::Rgba([180, 40, 30, 255]) } else { image::Rgba([235, 235, 240, 255]) }
        });
        let mask = m.mask(&img).unwrap();
        assert_eq!(mask.dimensions(), (400, 300));
        let (inside, outside) = (mask.get_pixel(200, 150)[0], mask.get_pixel(10, 10)[0]);
        assert!(inside > 200 && outside < 40, "sujet {inside}, fond {outside}");
    }
}
