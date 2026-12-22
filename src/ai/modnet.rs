//! MODNet : détourage de personnes (alpha fin : cheveux, contours), image par image.
//!
//! Prétraitement de référence du modèle publié : plus petit côté ramené à 512 px, côtés
//! multiples de 32 (le réseau divise cinq fois par deux), valeurs ramenées à [-1, 1].
//! Sortie : alpha 0..1 à la taille d'entrée, remis à la taille de l'image.

use super::engine::{Device, Session, Tensor};
use image::{imageops::FilterType, GrayImage, RgbaImage};
use std::path::Path;

/// Plus petit côté traité (valeur d'entraînement du modèle).
const SHORT_SIDE: f32 = 512.0;
/// Les côtés doivent être des multiples de cette valeur.
const STRIDE: u32 = 32;

pub struct Modnet {
    session: Session,
}

/// Taille d'entrée du réseau pour une image `w`×`h` : plus petit côté à 512 px (valeur
/// d'entraînement), sans agrandir une petite image (le calcul croît avec la surface et
/// l'agrandissement n'ajoute aucun détail).
pub fn input_size(w: u32, h: u32) -> (u32, u32) {
    let scale = (SHORT_SIDE / w.min(h).max(1) as f32).min(1.0);
    let snap = |v: u32| ((v as f32 * scale / STRIDE as f32).round() as u32).max(1) * STRIDE;
    (snap(w), snap(h))
}

impl Modnet {
    pub fn load(path: &Path, device: Device) -> Result<Modnet, String> {
        Ok(Modnet { session: Session::load(path, device, &[])? })
    }

    pub fn label(&self) -> String {
        self.session.label()
    }

    /// Masque de la personne (0 = fond, 255 = personne), à la taille de l'image.
    pub fn mask(&self, img: &RgbaImage) -> Result<GrayImage, String> {
        let (w, h) = input_size(img.width(), img.height());
        let small = image::imageops::resize(img, w, h, FilterType::Triangle);
        let (wu, hu) = (w as usize, h as usize);
        let mut data = vec![0f32; 3 * wu * hu];
        for (i, p) in small.pixels().enumerate() {
            for c in 0..3 {
                data[c * wu * hu + i] = (p[c] as f32 / 255.0 - 0.5) / 0.5;
            }
        }
        let out = self.session.run(&[Tensor::new(&[1, 3, hu, wu], data)])?;
        let alpha = out.first().ok_or("no output")?;
        if alpha.data.len() != wu * hu {
            return Err(format!("unexpected output {:?}", alpha.shape));
        }
        let m = GrayImage::from_fn(w, h, |x, y| image::Luma([(alpha.data[y as usize * wu + x as usize].clamp(0.0, 1.0) * 255.0).round() as u8]));
        Ok(image::imageops::resize(&m, img.width(), img.height(), FilterType::Triangle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_size_keeps_ratio_on_stride() {
        assert_eq!(input_size(1920, 1080), (896, 512));
        assert_eq!(input_size(512, 512), (512, 512));
        // Vidéo décodée à 640 px : pas d'agrandissement, côtés arrondis à 32.
        assert_eq!(input_size(640, 360), (640, 352));
    }

    /// Modèle réel sur un portrait réel (`RUSTY_PHOTO_PORTRAIT` : une personne centrée,
    /// fond dégagé dans les coins hauts) : la poitrine est gardée, les coins hauts
    /// (fond) sont retirés.
    #[test]
    #[ignore]
    fn real_model_keeps_person_removes_background() {
        let m = Modnet::load(&crate::ai::test_model(&crate::ai::MODNET), Device::Cpu).unwrap();
        let img = crate::ai::test_portrait();
        let mask = m.mask(&img).unwrap();
        let (w, h) = img.dimensions();
        assert_eq!(mask.dimensions(), (w, h));
        let body = mask.get_pixel(w / 2, h * 55 / 100)[0];
        let corners = [mask.get_pixel(w / 20, h / 20)[0], mask.get_pixel(w - 1 - w / 20, h / 20)[0]];
        assert!(body > 128 && corners.iter().all(|&c| c < 64), "corps {body}, coins {corners:?}");
    }
}
