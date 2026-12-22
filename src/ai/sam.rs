//! MobileSAM : détourage par clics. Un clic « sujet » (ou « fond ») suffit en général ;
//! chaque clic de plus affine.
//!
//! Deux étapes : l'encodeur décrit l'image une fois (le plus long), puis le décodeur rend
//! en quelques dizaines de millisecondes le masque pour n'importe quelle suite de clics,
//! ce qui rend l'outil interactif.
//!
//! Conventions du modèle exporté : l'encodeur reçoit l'image RGB 0..255 (H×W×3), plus grand
//! côté ramené à 1024 ; il normalise et complète lui-même jusqu'à 1024×1024. Le décodeur
//! reçoit les clics dans ce repère 1024, des étiquettes (1 sujet, 0 fond, −1 point vide
//! obligatoire sans cadre), un masque précédent nul, et la taille d'origine : il rend des
//! logits à la taille de l'image (sujet si > 0).

use super::engine::{Device, Session, Tensor};
use image::{imageops::FilterType, GrayImage, RgbaImage};
use std::path::Path;

/// Plus grand côté vu par l'encodeur.
const LONG_SIDE: f32 = 1024.0;
/// Index de l'entrée « taille d'origine » du décodeur (sa valeur fixe la forme de sortie).
const ORIG_SIZE_INPUT: usize = 5;

/// Clic de l'utilisateur, en pixels de l'image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Click {
    pub pos: egui::Pos2,
    /// Vrai = appartient au sujet, faux = fond à exclure.
    pub subject: bool,
}

pub struct Sam {
    encoder: Session,
    decoder: Session,
}

/// Image encodée (réutilisée pour tous les clics sur cette image).
#[derive(Clone)]
pub struct Embedding {
    data: Tensor,
    size: (u32, u32),
}

/// Facteur image → repère 1024 de l'encodeur.
fn scale(w: u32, h: u32) -> f32 {
    LONG_SIDE / w.max(h).max(1) as f32
}

impl Sam {
    pub fn load(encoder: &Path, decoder: &Path, device: Device) -> Result<Sam, String> {
        Ok(Sam { encoder: Session::load(encoder, device, &[])?, decoder: Session::load(decoder, device, &[ORIG_SIZE_INPUT])? })
    }

    pub fn encode(&self, img: &RgbaImage) -> Result<Embedding, String> {
        let s = scale(img.width(), img.height());
        let (w, h) = (((img.width() as f32 * s).round() as u32).max(1), ((img.height() as f32 * s).round() as u32).max(1));
        let small = image::imageops::resize(img, w, h, FilterType::Triangle);
        let data: Vec<f32> = small.pixels().flat_map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
        let out = self.encoder.run(&[Tensor::new(&[h as usize, w as usize, 3], data)])?;
        let data = out.into_iter().next().ok_or("no output")?;
        Ok(Embedding { data, size: img.dimensions() })
    }

    /// Masque (0 / 255, taille de l'image) de l'objet désigné par les clics.
    pub fn mask(&self, emb: &Embedding, clicks: &[Click]) -> Result<GrayImage, String> {
        let (w, h) = emb.size;
        if clicks.is_empty() {
            return Ok(GrayImage::new(w, h));
        }
        let s = scale(w, h);
        let mut coords: Vec<f32> = clicks.iter().flat_map(|c| [c.pos.x * s, c.pos.y * s]).collect();
        let mut labels: Vec<f32> = clicks.iter().map(|c| if c.subject { 1.0 } else { 0.0 }).collect();
        // Point vide exigé par le modèle quand aucun cadre n'est donné.
        coords.extend([0.0, 0.0]);
        labels.push(-1.0);
        let n = labels.len();
        let out = self.decoder.run(&[
            emb.data.clone(),
            Tensor::new(&[1, n, 2], coords),
            Tensor::new(&[1, n], labels),
            Tensor::new(&[1, 1, 256, 256], vec![0.0; 256 * 256]),
            Tensor::new(&[1], vec![0.0]),
            Tensor::new(&[2], vec![h as f32, w as f32]),
        ])?;
        let logits = out.first().ok_or("no output")?;
        let (lw, lh) = match logits.shape.as_slice() {
            [.., lh, lw] => (*lw as u32, *lh as u32),
            _ => return Err("unexpected output".into()),
        };
        let m = GrayImage::from_fn(lw, lh, |x, y| image::Luma([if logits.data[(y * lw + x) as usize] > 0.0 { 255 } else { 0 }]));
        // Sortie normalement déjà à la taille d'origine ; sinon on la remet à l'échelle.
        Ok(if (lw, lh) == (w, h) { m } else { image::imageops::resize(&m, w, h, FilterType::Nearest) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_maps_long_side_to_1024() {
        assert_eq!(scale(2048, 1024), 0.5);
        assert_eq!(scale(512, 768), 1024.0 / 768.0);
    }

    /// Modèle réel : deux formes nettes sur fond uni. Un clic dans le disque rouge rend le
    /// disque (et pas le carré bleu ni le fond) ; la surface trouvée est celle du disque à
    /// 15 % près.
    #[test]
    #[ignore]
    fn real_model_cuts_the_clicked_object() {
        let sam = Sam::load(&crate::ai::test_model(&crate::ai::SAM_ENCODER), &crate::ai::test_model(&crate::ai::SAM_DECODER), Device::Cpu).unwrap();
        let (w, h, r) = (640u32, 480u32, 90.0f32);
        let img = RgbaImage::from_fn(w, h, |x, y| {
            let d = ((x as f32 - 200.0).powi(2) + (y as f32 - 240.0).powi(2)).sqrt();
            if d < r {
                image::Rgba([200, 40, 30, 255])
            } else if (430..560).contains(&x) && (170..300).contains(&y) {
                image::Rgba([30, 60, 200, 255])
            } else {
                image::Rgba([225, 225, 220, 255])
            }
        });
        let emb = sam.encode(&img).unwrap();
        let mask = sam.mask(&emb, &[Click { pos: egui::pos2(200.0, 240.0), subject: true }]).unwrap();
        assert_eq!(mask.dimensions(), (w, h));
        assert_eq!(mask.get_pixel(200, 240)[0], 255);
        assert_eq!(mask.get_pixel(495, 235)[0], 0, "carré bleu exclu");
        assert_eq!(mask.get_pixel(20, 20)[0], 0, "fond exclu");
        let area = mask.pixels().filter(|p| p[0] > 0).count() as f32;
        let disk = std::f32::consts::PI * r * r;
        assert!((area / disk - 1.0).abs() < 0.15, "surface {area} / disque {disk}");
    }
}
