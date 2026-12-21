//! Détection de visages (UltraFace RFB-320, licence MIT) : cadres des visages d'une image.
//!
//! Sert à placer et suivre la zone de mesure du pouls (front, joues) : un visage détecté à
//! chaque image suit le sujet bien mieux qu'une recherche de motif quand il tourne la tête
//! ou que la lumière change.
//!
//! Entrée du modèle : 320×240, RGB, (v − 127) / 128. Sorties : 4420 ancres, score « visage »
//! (indice 1) et cadre en coordonnées 0..1 (coins). Post-traitement standard : seuil, puis
//! suppression des cadres qui se recouvrent (NMS).

use super::engine::{Device, Session, Tensor};
use image::{imageops::FilterType, RgbaImage};
use std::path::Path;

const W: u32 = 320;
const H: u32 = 240;
/// Score minimal retenu (valeur de référence du modèle).
pub const THRESHOLD: f32 = 0.7;
/// Recouvrement au-delà duquel deux cadres désignent le même visage.
const NMS_IOU: f32 = 0.5;

/// Visage trouvé : cadre en pixels de l'image et score 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub rect: egui::Rect,
    pub score: f32,
}

pub struct FaceDetector {
    session: Session,
}

impl FaceDetector {
    pub fn load(path: &Path, device: Device) -> Result<FaceDetector, String> {
        Ok(FaceDetector { session: Session::load(path, device, &[])? })
    }

    /// Visages de l'image, du plus sûr au moins sûr.
    pub fn detect(&self, img: &RgbaImage) -> Result<Vec<Face>, String> {
        let small = image::imageops::resize(img, W, H, FilterType::Triangle);
        let n = (W * H) as usize;
        let mut data = vec![0f32; 3 * n];
        for (i, p) in small.pixels().enumerate() {
            for c in 0..3 {
                data[c * n + i] = (p[c] as f32 - 127.0) / 128.0;
            }
        }
        let out = self.session.run(&[Tensor::new(&[1, 3, H as usize, W as usize], data)])?;
        let (scores, boxes) = match out.as_slice() {
            [s, b, ..] => (s, b),
            _ => return Err("unexpected outputs".into()),
        };
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        let anchors = scores.data.len() / 2;
        if boxes.data.len() != anchors * 4 {
            return Err(format!("unexpected outputs {:?} {:?}", scores.shape, boxes.shape));
        }
        let candidates = (0..anchors)
            .filter(|&a| scores.data[a * 2 + 1] >= THRESHOLD)
            .map(|a| {
                let b = &boxes.data[a * 4..a * 4 + 4];
                Face {
                    rect: egui::Rect::from_min_max(
                        egui::pos2(b[0].clamp(0.0, 1.0) * iw, b[1].clamp(0.0, 1.0) * ih),
                        egui::pos2(b[2].clamp(0.0, 1.0) * iw, b[3].clamp(0.0, 1.0) * ih),
                    ),
                    score: scores.data[a * 2 + 1],
                }
            })
            .collect();
        Ok(nms(candidates, NMS_IOU))
    }
}

/// Intersection sur union de deux cadres.
pub fn iou(a: egui::Rect, b: egui::Rect) -> f32 {
    let i = a.intersect(b);
    let inter = if i.is_positive() { i.area() } else { 0.0 };
    let union = a.area() + b.area() - inter;
    if union > 0.0 { inter / union } else { 0.0 }
}

/// Suppression des non-maxima : garde le meilleur cadre de chaque groupe qui se recouvre.
fn nms(mut faces: Vec<Face>, max_iou: f32) -> Vec<Face> {
    faces.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Face> = Vec::new();
    for f in faces {
        if kept.iter().all(|k| iou(k.rect, f.rect) <= max_iou) {
            kept.push(f);
        }
    }
    kept
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn face(x: f32, y: f32, s: f32, score: f32) -> Face {
        Face { rect: egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(s, s)), score }
    }

    #[test]
    fn nms_keeps_best_of_overlapping_boxes() {
        let kept = nms(vec![face(0.0, 0.0, 10.0, 0.8), face(1.0, 1.0, 10.0, 0.95), face(50.0, 50.0, 10.0, 0.75)], 0.5);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].score, 0.95);
        assert_eq!(kept[1].rect.min, egui::pos2(50.0, 50.0));
    }

    #[test]
    fn iou_of_identical_and_disjoint() {
        let a = face(0.0, 0.0, 10.0, 1.0).rect;
        assert!((iou(a, a) - 1.0).abs() < 1e-6);
        assert_eq!(iou(a, face(20.0, 20.0, 10.0, 1.0).rect), 0.0);
        // Moitié décalée : intersection 50, union 150.
        assert!((iou(a, egui::Rect::from_min_size(egui::pos2(5.0, 0.0), egui::vec2(10.0, 10.0))) - 1.0 / 3.0).abs() < 1e-6);
    }

    /// Modèle réel sur un portrait réel : un visage, dans la moitié haute, de taille
    /// plausible ; un fond uni n'en contient aucun.
    #[test]
    #[ignore]
    fn real_model_finds_the_face() {
        let d = FaceDetector::load(&crate::ai::test_model(&crate::ai::FACE), Device::Cpu).unwrap();
        let img = crate::ai::test_portrait();
        let faces = d.detect(&img).unwrap();
        assert!(!faces.is_empty(), "aucun visage");
        let r = faces[0].rect;
        let (w, h) = (img.width() as f32, img.height() as f32);
        assert!(r.center().y < h * 0.6 && r.width() > w * 0.05 && r.width() < w * 0.9, "{r:?}");
        let blank = RgbaImage::from_pixel(640, 480, image::Rgba([120, 130, 140, 255]));
        assert!(d.detect(&blank).unwrap().is_empty());
    }
}
