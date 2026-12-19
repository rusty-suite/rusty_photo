//! Détourage automatique : un modèle d'IA (U²-Net, licence Apache-2.0) calcule, pour chaque
//! pixel, s'il appartient au sujet principal ; le fond devient transparent.
//!
//! Tout se passe sur le PC : le modèle (fichier ONNX) est téléchargé une seule fois, à la
//! première utilisation, depuis une adresse fixe ; son empreinte SHA-256 est vérifiée avant
//! tout usage, puis il est exécuté par tract (pur Rust, sans programme externe ni
//! bibliothèque C). L'image n'est jamais envoyée nulle part.
//!
//! Les outils classiques (baguette magique, lasso, adoucissement des bords) complètent le
//! résultat (voir `selection`).

use image::{GrayImage, RgbaImage};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tract_onnx::prelude::*;

/// Modèle disponible : nom du fichier, adresse, taille et empreinte attendues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// Côté de l'image d'entrée du modèle.
    pub input: usize,
}

/// U²-Net allégé (rapide, quelques Mo) : bon sur les portraits et objets nets.
pub const U2NETP: Model = Model {
    file: "u2netp.onnx",
    url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx",
    size: 4_574_861,
    sha256: "309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8",
    input: 320,
};

/// Dossier des modèles, dans les données du programme.
pub fn models_dir(work_dir: &Path) -> PathBuf {
    work_dir.join("models")
}

pub fn model_path(work_dir: &Path, m: &Model) -> PathBuf {
    models_dir(work_dir).join(m.file)
}

/// Le modèle est-il déjà là (et intact) ?
pub fn installed(work_dir: &Path, m: &Model) -> bool {
    let p = model_path(work_dir, m);
    std::fs::metadata(&p).is_ok_and(|md| md.len() == m.size) && sha256_file(&p).is_some_and(|h| h == m.sha256)
}

fn sha256_file(p: &Path) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h).ok()?;
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Télécharge le modèle (octets reçus dans `progress`), vérifie l'empreinte, puis le met
/// en place. Un fichier incomplet ou différent n'est jamais gardé.
pub fn download(work_dir: &Path, m: &Model, user_agent: &str, progress: Arc<AtomicU64>) -> Result<(), String> {
    let dir = models_dir(work_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{}.part", m.file));
    let resp = ureq::get(m.url).set("User-Agent", user_agent).call().map_err(|e| e.to_string())?;
    let mut reader = std::io::Read::take(resp.into_reader(), m.size + 1);
    let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = std::io::Read::read(&mut reader, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut file, &buf[..n]).map_err(|e| e.to_string())?;
        hasher.update(&buf[..n]);
        total += n as u64;
        progress.store(total, Ordering::Relaxed);
    }
    drop(file);
    let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if total != m.size || hash != m.sha256 {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("empreinte du modèle incorrecte ({total} octets)"));
    }
    std::fs::rename(&tmp, model_path(work_dir, m)).map_err(|e| e.to_string())
}

/// Modèle chargé, prêt à détourer plusieurs images.
pub struct Matter {
    plan: Arc<TypedSimplePlan>,
    input: usize,
}

impl Matter {
    pub fn load(path: &Path, m: &Model) -> Result<Matter, String> {
        let s = m.input;
        let plan = tract_onnx::onnx()
            .model_for_path(path)
            .and_then(|model| model.with_input_fact(0, f32::fact([1, 3, s, s]).into()))
            .and_then(|model| model.into_optimized())
            .and_then(|model| model.into_runnable())
            .map_err(|e| format!("{e:?}"))?;
        Ok(Matter { plan, input: s })
    }

    /// Masque du sujet (0 = fond, 255 = sujet), à la taille de l'image.
    pub fn mask(&self, img: &RgbaImage) -> Result<GrayImage, String> {
        let s = self.input;
        let small = image::imageops::resize(img, s as u32, s as u32, image::imageops::FilterType::Triangle);
        // Normalisation attendue par U²-Net (moyennes et écarts-types d'ImageNet).
        let (mean, std) = ([0.485f32, 0.456, 0.406], [0.229f32, 0.224, 0.225]);
        let tensor: Tensor = tract_ndarray::Array4::from_shape_fn((1, 3, s, s), |(_, c, y, x)| {
            let v = small.get_pixel(x as u32, y as u32)[c] as f32 / 255.0;
            (v - mean[c]) / std[c]
        })
        .into();
        let out = self.plan.run(tvec!(tensor.into())).map_err(|e: TractError| e.to_string())?;
        let pred = out[0].to_plain_array_view::<f32>().map_err(|e: TractError| e.to_string())?;
        let values: Vec<f32> = pred.iter().copied().collect();
        if values.len() < s * s {
            return Err("sortie du modèle inattendue".into());
        }
        // Étirement entre le minimum et le maximum (comme les outils de référence).
        let (mi, ma) = values.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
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

    /// Modèle réel (chemin dans `RUSTY_PHOTO_MODEL`) : un disque sombre sur fond clair
    /// uni est gardé, le fond est retiré.
    #[test]
    #[ignore]
    fn real_model_separates_subject_from_background() {
        let path = std::path::PathBuf::from(std::env::var("RUSTY_PHOTO_MODEL").expect("RUSTY_PHOTO_MODEL"));
        assert_eq!(sha256_file(&path).as_deref(), Some(U2NETP.sha256), "empreinte du modèle");
        let m = Matter::load(&path, &U2NETP).unwrap();
        let img = RgbaImage::from_fn(400, 300, |x, y| {
            let d = ((x as f32 - 200.0).powi(2) + (y as f32 - 150.0).powi(2)).sqrt();
            if d < 90.0 { image::Rgba([180, 40, 30, 255]) } else { image::Rgba([235, 235, 240, 255]) }
        });
        let mask = m.mask(&img).unwrap();
        assert_eq!(mask.dimensions(), (400, 300));
        let (inside, outside) = (mask.get_pixel(200, 150)[0], mask.get_pixel(10, 10)[0]);
        assert!(inside > 200 && outside < 40, "sujet {inside}, fond {outside}");
    }

    #[test]
    fn missing_model_is_not_installed() {
        assert!(!installed(&std::env::temp_dir().join("rusty_photo_no_model"), &U2NETP));
    }
}
