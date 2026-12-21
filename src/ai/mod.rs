//! Modèles d'IA locaux : registre, téléchargement vérifié et exécution.
//!
//! Chaque modèle est un fichier ONNX libre (licence indiquée dans le registre). Il est
//! téléchargé une seule fois, à la première utilisation et avec l'accord de l'utilisateur,
//! depuis la copie publiée par le projet (pré-version `models-1` du dépôt : les adresses
//! d'origine peuvent disparaître). Taille et empreinte SHA-256 sont vérifiées avant tout
//! usage ; un fichier incomplet ou différent n'est jamais gardé. Les images ne quittent
//! jamais le PC : l'inférence tourne localement (voir `engine`).
//!
//! Ajouter un modèle : une constante `Model` ici, puis un module qui prépare ses entrées et
//! lit ses sorties à l'aide d'`engine::Session`.


use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Adresse de la copie des modèles (pré-version du dépôt, jamais « latest »).
macro_rules! mirror {
    ($file:literal) => {
        concat!("https://github.com/rusty-suite/rusty_photo/releases/download/models-1/", $file)
    };
}

pub mod engine;
pub mod face;
pub mod gpu;
pub mod modnet;
pub mod sam;

/// Modèle disponible : fichier, adresse, taille, empreinte et licence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// Licence du modèle (affichée avant le téléchargement).
    pub license: &'static str,
}

/// U²-Net allégé (détourage d'objet générique, rapide).
pub const U2NETP: Model = Model {
    file: "u2netp.onnx",
    url: mirror!("u2netp.onnx"),
    size: 4_574_861,
    sha256: "309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8",
    license: "Apache-2.0",
};

/// MODNet : détourage de personnes, fin (cheveux) et stable d'une image à l'autre.
pub const MODNET: Model = Model {
    file: "modnet.onnx",
    url: mirror!("modnet.onnx"),
    size: 25_888_640,
    sha256: "07c308cf0fc7e6e8b2065a12ed7fc07e1de8febb7dc7839d7b7f15dd66584df9",
    license: "Apache-2.0",
};

/// MobileSAM, encodeur : décrit l'image une fois pour tous les clics.
pub const SAM_ENCODER: Model = Model {
    file: "mobile_sam_image_encoder.onnx",
    url: mirror!("mobile_sam_image_encoder.onnx"),
    size: 28_157_093,
    sha256: "580f5fb648ea1062c0aabc26217aed56921985f03f0cbbd852bba81d760cc749",
    license: "Apache-2.0",
};

/// MobileSAM, décodeur : masque de l'objet désigné par les clics (rapide).
pub const SAM_DECODER: Model = Model {
    file: "sam_mask_decoder_single.onnx",
    url: mirror!("sam_mask_decoder_single.onnx"),
    size: 16_501_323,
    sha256: "93915fc7c993ab9d59ab8c9ccd3bce37f7509c81ab4150a74abd4d2abbd8570d",
    license: "Apache-2.0",
};

/// UltraFace RFB-320 : détection de visages, très léger.
pub const FACE: Model = Model {
    file: "version-RFB-320.onnx",
    url: mirror!("version-RFB-320.onnx"),
    size: 1_270_727,
    sha256: "34cd7e60aeff28744c657de7a3dc64e872d506741de66987f3426f2b79f88017",
    license: "MIT",
};

/// Fonction du programme et modèles dont elle a besoin (téléchargés ensemble).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    /// Détourage d'objet (éditeur).
    Object,
    /// Détourage de personnes image par image (révélateur).
    Person,
    /// Détourage par clics (révélateur, éditeur).
    Click,
    /// Visages : suivi et zone de mesure du pouls.
    Face,
    /// Moteur carte graphique (ONNX Runtime) : pas un modèle, mais téléchargé de même.
    Gpu,
}

impl Feature {
    pub const ALL: [Feature; 5] = [Feature::Object, Feature::Person, Feature::Click, Feature::Face, Feature::Gpu];

    pub fn models(self) -> &'static [Model] {
        match self {
            Feature::Object => &[U2NETP],
            Feature::Person => &[MODNET],
            Feature::Click => &[SAM_ENCODER, SAM_DECODER],
            Feature::Face => &[FACE],
            Feature::Gpu => &[gpu::PACKAGE],
        }
    }

    /// Taille totale à télécharger (octets).
    pub fn size(self) -> u64 {
        self.models().iter().map(|m| m.size).sum()
    }

    pub fn installed(self, work_dir: &Path) -> bool {
        if self == Feature::Gpu {
            return gpu::installed(work_dir);
        }
        self.models().iter().all(|m| installed(work_dir, m))
    }

    /// Télécharge les modèles manquants ; `progress` cumule les octets reçus.
    pub fn download(self, work_dir: &Path, user_agent: &str, progress: Arc<AtomicU64>) -> Result<(), String> {
        if self == Feature::Gpu {
            return gpu::install(work_dir, user_agent, &progress);
        }
        let mut done = 0u64;
        for m in self.models() {
            if !installed(work_dir, m) {
                fetch(work_dir, m, user_agent, &progress, done)?;
            }
            done += m.size;
            progress.store(done, Ordering::Relaxed);
        }
        Ok(())
    }
}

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

pub(crate) fn sha256_file(p: &Path) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h).ok()?;
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Téléchargement d'un modèle ; `progress` reçoit `base` + octets reçus (progression
/// cumulée quand une fonction a besoin de plusieurs modèles).
pub(crate) fn fetch(work_dir: &Path, m: &Model, user_agent: &str, progress: &AtomicU64, base: u64) -> Result<(), String> {
    let dir = models_dir(work_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{}.part", m.file));
    let resp = ureq::get(m.url).set("User-Agent", user_agent).call().map_err(|e| e.to_string())?;
    // Jamais plus que la taille attendue (+1 pour détecter un fichier trop long).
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
        progress.store(base + total, Ordering::Relaxed);
    }
    drop(file);
    let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if total != m.size || hash != m.sha256 {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: wrong model fingerprint ({total} bytes)", m.file));
    }
    std::fs::rename(&tmp, model_path(work_dir, m)).map_err(|e| e.to_string())
}

/// Dossier des modèles pour les tests réels (`#[ignore]`) : variable `RUSTY_PHOTO_MODELS`.
#[cfg(test)]
pub(crate) fn test_model(m: &Model) -> PathBuf {
    let dir = std::env::var("RUSTY_PHOTO_MODELS").expect("RUSTY_PHOTO_MODELS");
    let p = PathBuf::from(dir).join(m.file);
    assert_eq!(sha256_file(&p).as_deref(), Some(m.sha256), "empreinte de {}", m.file);
    p
}

/// Portrait réel pour les tests de visage et de personne : variable `RUSTY_PHOTO_PORTRAIT`.
#[cfg(test)]
pub(crate) fn test_portrait() -> image::RgbaImage {
    let p = std::env::var("RUSTY_PHOTO_PORTRAIT").expect("RUSTY_PHOTO_PORTRAIT");
    image::open(p).expect("portrait").to_rgba8()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_model_is_not_installed() {
        let dir = std::env::temp_dir().join("rusty_photo_no_model");
        for f in Feature::ALL {
            assert!(!f.installed(&dir));
        }
    }

    #[test]
    fn registry_is_consistent() {
        // Chaque modèle vient de la copie du projet et porte une empreinte complète.
        for f in Feature::ALL {
            for m in f.models() {
                assert!(m.url.ends_with(m.file) && m.url.contains("/models-1/"), "{}", m.file);
                assert!(m.url.starts_with("https://github.com/rusty-suite/rusty_photo/releases/download/"));
                assert_eq!(m.sha256.len(), 64);
                assert!(m.size > 0 && !m.license.is_empty());
            }
        }
        assert_eq!(Feature::Click.size(), 28_157_093 + 16_501_323);
    }

    /// Réseau : le plus petit modèle se télécharge depuis la copie du projet et passe la
    /// vérification (taille, empreinte).
    #[test]
    #[ignore]
    fn mirror_download_is_verified() {
        let dir = std::env::temp_dir().join(format!("rusty_photo_mirror_{}", std::process::id()));
        let progress = Arc::new(AtomicU64::new(0));
        Feature::Face.download(&dir, "rusty_photo-tests", progress.clone()).unwrap();
        assert!(Feature::Face.installed(&dir));
        assert_eq!(progress.load(Ordering::Relaxed), FACE.size);
        let _ = std::fs::remove_dir_all(&dir);
    }
}