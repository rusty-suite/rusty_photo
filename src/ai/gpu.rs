//! Moteur carte graphique : ONNX Runtime (licence MIT), avec DirectML sous Windows (toute
//! carte compatible DirectX 12) et CUDA sous Linux (cartes NVIDIA, pilote et CUDA 13
//! installés sur le système).
//!
//! Rien n'est lié au programme : les bibliothèques ne sont téléchargées qu'à la demande
//! (réglages, « Carte graphique »), depuis la copie publiée par le projet, empreinte
//! vérifiée, puis chargées à l'exécution. Absentes ou en échec, les modèles tournent sur le
//! processeur (tract) : le réglage « Automatique » ne bloque jamais.

use super::engine::{Backend, Tensor};
use super::Model;
use ort::session::{Session, SessionInputValue};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Mutex, OnceLock};

/// Archive du moteur pour ce système (copie dans la pré-version `models-1`).
#[cfg(windows)]
pub const PACKAGE: Model = Model {
    file: "onnxruntime-directml-1.24.4-win-x64.zip",
    url: mirror!("onnxruntime-directml-1.24.4-win-x64.zip"),
    size: 15_571_047,
    sha256: "82c27a19419e1b95a31a83e56a1e06b1f441b25e313ea7f9740d8817dfb032d6",
    license: "MIT (ONNX Runtime), Microsoft DirectML",
};
#[cfg(not(windows))]
pub const PACKAGE: Model = Model {
    file: "onnxruntime-cuda13-1.32.0-linux-x64.tar.xz",
    url: mirror!("onnxruntime-cuda13-1.32.0-linux-x64.tar.xz"),
    size: 195_148_580,
    sha256: "91ad581b331c938f7ccb15af18b62c6ed663285cb45686584c43dec9a36dbbca",
    license: "MIT (ONNX Runtime)",
};

/// Bibliothèques extraites ; la dernière est ONNX Runtime lui-même.
#[cfg(windows)]
const LIBS: [&str; 3] = ["DirectML.dll", "onnxruntime_providers_shared.dll", "onnxruntime.dll"];
#[cfg(not(windows))]
const LIBS: [&str; 3] = ["libonnxruntime_providers_shared.so", "libonnxruntime_providers_cuda.so", "libonnxruntime.so.1.32.0"];

/// Nom de l'accélérateur affiché.
const ACCELERATOR: &str = if cfg!(windows) { "DirectML" } else { "CUDA" };

/// Dossier des données du programme (fixé au démarrage).
static WORK_DIR: OnceLock<PathBuf> = OnceLock::new();
/// Environnement ONNX Runtime, créé une seule fois.
static ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();

pub fn set_work_dir(work_dir: &Path) {
    let _ = WORK_DIR.set(work_dir.to_path_buf());
}

pub fn dir(work_dir: &Path) -> PathBuf {
    work_dir.join(PACKAGE.file.trim_end_matches(".zip").trim_end_matches(".tar.xz"))
}

pub fn installed(work_dir: &Path) -> bool {
    LIBS.iter().all(|l| dir(work_dir).join(l).is_file())
}

/// Télécharge l'archive (empreinte vérifiée), extrait les bibliothèques et les licences.
pub fn install(work_dir: &Path, user_agent: &str, progress: &AtomicU64) -> Result<(), String> {
    super::fetch(work_dir, &PACKAGE, user_agent, progress, 0)?;
    let archive = super::model_path(work_dir, &PACKAGE);
    let bytes = std::fs::read(&archive).map_err(|e| e.to_string())?;
    crate::archive::extract(&bytes, &dir(work_dir), |path| {
        let name = path.rsplit('/').next()?;
        (LIBS.contains(&name) || name.starts_with("LICENSE") || name.starts_with("ThirdPartyNotices")).then(|| name.to_string())
    })?;
    // L'archive n'est plus utile une fois extraite.
    let _ = std::fs::remove_file(&archive);
    if installed(work_dir) {
        Ok(())
    } else {
        Err("GPU libraries missing from the archive".into())
    }
}

fn environment() -> Result<&'static ort::environment::Environment, String> {
    let work_dir = WORK_DIR.get().ok_or("no data folder")?;
    // Pas encore installé : rien n'est retenu (l'installation peut arriver plus tard).
    if ENV.get().is_none() && !installed(work_dir) {
        return Err("GPU runtime not installed".into());
    }
    ENV.get_or_init(|| {
        let d = dir(work_dir);
        // Windows : DirectML.dll chargée d'abord depuis notre dossier (ONNX Runtime la
        // demande par son seul nom, qui serait sinon cherché dans le dossier du système).
        #[cfg(windows)]
        {
            let lib = unsafe { libloading::Library::new(d.join(LIBS[0])) }.map_err(|e| e.to_string())?;
            // Gardée chargée pour toute la durée du programme.
            std::mem::forget(lib);
        }
        ort::init_from(d.join(LIBS[LIBS.len() - 1])).map_err(|e| e.to_string())?.with_name("rusty_photo").build().map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Accélérateur prêt (nom affiché) ou raison de son absence. L'environnement n'est créé
/// que si les bibliothèques sont là (rien n'est chargé sinon).
pub(super) fn status() -> Result<String, String> {
    environment().map(|_| format!("{ACCELERATOR} (ONNX Runtime)"))
}

/// Modèle chargé sur la carte graphique.
struct Gpu {
    session: Mutex<Session>,
    inputs: Vec<String>,
}

pub(super) fn load(path: &Path) -> Result<Box<dyn Backend>, String> {
    let env = environment()?;
    #[cfg(windows)]
    let ep = ort::ep::DirectML::default().build().error_on_failure();
    #[cfg(not(windows))]
    let ep = ort::ep::CUDA::default().build().error_on_failure();
    // DirectML n'accepte ni le plan mémoire ni l'exécution parallèle (documentation d'ONNX
    // Runtime) ; sans effet gênant avec CUDA.
    let session = Session::builder(env)
        .map_err(|e| e.to_string())?
        .with_memory_pattern(false)
        .map_err(|e| e.to_string())?
        .with_parallel_execution(false)
        .map_err(|e| e.to_string())?
        .with_execution_providers([ep])
        .map_err(|e| e.to_string())?
        .commit_from_file(path)
        .map_err(|e| e.to_string())?;
    let inputs = session.inputs().iter().map(|o| o.name().to_string()).collect();
    Ok(Box::new(Gpu { session: Mutex::new(session), inputs }))
}

impl Backend for Gpu {
    fn run(&self, inputs: &[Tensor]) -> Result<Vec<Tensor>, String> {
        let mut values: Vec<(String, SessionInputValue)> = Vec::with_capacity(inputs.len());
        for (name, t) in self.inputs.iter().zip(inputs) {
            let v = ort::value::Tensor::from_array((t.shape.clone(), t.data.clone())).map_err(|e| e.to_string())?;
            values.push((name.clone(), v.into()));
        }
        let mut session = self.session.lock().map_err(|e| e.to_string())?;
        let outputs = session.run(values).map_err(|e| e.to_string())?;
        outputs
            .iter()
            .map(|(_, v)| {
                let (shape, data) = v.try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
                Ok(Tensor { shape: shape.iter().map(|&d| d.max(0) as usize).collect(), data: data.to_vec() })
            })
            .collect()
    }

    fn label(&self) -> String {
        ACCELERATOR.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::engine::Device;

    /// Moteur réel (archive dans `RUSTY_PHOTO_GPU_PACKAGE`, modèles dans
    /// `RUSTY_PHOTO_MODELS`) : l'archive s'installe, MODNet tourne sur la carte graphique et
    /// donne le même masque que le processeur (à l'arrondi près).
    #[test]
    #[ignore]
    fn gpu_matches_cpu() {
        let package = std::env::var("RUSTY_PHOTO_GPU_PACKAGE").expect("RUSTY_PHOTO_GPU_PACKAGE");
        let work = std::env::temp_dir().join(format!("rusty_photo_gpu_{}", std::process::id()));
        let bytes = std::fs::read(&package).unwrap();
        assert_eq!(bytes.len() as u64, PACKAGE.size);
        crate::archive::extract(&bytes, &dir(&work), |p| {
            let name = p.rsplit('/').next()?;
            LIBS.contains(&name).then(|| name.to_string())
        })
        .unwrap();
        assert!(installed(&work));
        set_work_dir(&work);
        eprintln!("{:?}", status());
        let model = crate::ai::test_model(&crate::ai::MODNET);
        let img = crate::ai::test_portrait();
        let gpu = crate::ai::modnet::Modnet::load(&model, Device::Gpu).unwrap();
        assert_ne!(gpu.label(), "CPU");
        let cpu = crate::ai::modnet::Modnet::load(&model, Device::Cpu).unwrap();
        let mut a = None;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            a = Some(gpu.mask(&img).unwrap());
            eprintln!("GPU : {:?}", t.elapsed());
        }
        let a = a.unwrap();
        let b = cpu.mask(&img).unwrap();
        let diff = a.pixels().zip(b.pixels()).map(|(x, y)| (x[0] as i32 - y[0] as i32).abs()).max().unwrap();
        let mean = a.pixels().zip(b.pixels()).map(|(x, y)| (x[0] as i32 - y[0] as i32).abs() as f64).sum::<f64>() / (a.width() * a.height()) as f64;
        eprintln!("écart max {diff}, moyen {mean:.3}");
        assert!(mean < 1.0, "masques différents : écart moyen {mean}");
    }

    /// Réseau : l'archive du moteur se télécharge depuis la copie du projet, est vérifiée,
    /// extraite, puis supprimée.
    #[test]
    #[ignore]
    fn install_from_mirror() {
        let work = std::env::temp_dir().join(format!("rusty_photo_gpu_dl_{}", std::process::id()));
        install(&work, "rusty_photo-tests", &AtomicU64::new(0)).unwrap();
        assert!(installed(&work));
        assert!(!crate::ai::model_path(&work, &PACKAGE).exists(), "archive supprimée");
        let _ = std::fs::remove_dir_all(&work);
    }
}