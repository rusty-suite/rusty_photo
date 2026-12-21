//! Exécution des modèles ONNX, indépendante du moteur.
//!
//! Les modules de modèles ne voient que `Session` et des tableaux `f32` (`Tensor`) : le
//! moteur peut changer sans les toucher. Moteur actuel : tract (pur Rust, processeur),
//! toujours disponible. Un moteur carte graphique (`gpu`) s'ajoute derrière le même trait
//! quand il est installé ; s'il échoue, le processeur prend le relais.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use tract_onnx::prelude::*;

/// Tableau à plusieurs dimensions (valeurs `f32` à la suite, dernière dimension contiguë).
#[derive(Clone, Debug, PartialEq)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}

impl Tensor {
    pub fn new(shape: &[usize], data: Vec<f32>) -> Tensor {
        debug_assert_eq!(shape.iter().product::<usize>(), data.len());
        Tensor { shape: shape.to_vec(), data }
    }
}

/// Où calculer (réglage de l'utilisateur).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Device {
    /// Carte graphique si disponible, sinon processeur.
    #[default]
    Auto,
    Cpu,
    Gpu,
}

/// Moteur capable d'exécuter un modèle chargé.
pub trait Backend: Send + Sync {
    fn run(&self, inputs: &[Tensor]) -> Result<Vec<Tensor>, String>;
    /// Nom affiché (« CPU », « GPU (DirectML) »…).
    fn label(&self) -> String;
}

/// Modèle chargé, prêt à servir plusieurs fois (partageable entre fils d'exécution).
#[derive(Clone)]
pub struct Session {
    backend: Arc<dyn Backend>,
}

impl Session {
    /// Charge le modèle. `fixed` : entrées dont la *valeur* détermine la forme des sorties
    /// (ex. taille d'origine de l'image pour SAM) ; le moteur processeur les fige dans le
    /// plan, qui est recalculé si elles changent.
    ///
    /// Les modèles chargés sont gardés pour tout le programme (charger un modèle prend du
    /// temps, surtout sur la carte graphique, qui prépare ses calculs au premier usage).
    pub fn load(path: &Path, device: Device, fixed: &[usize]) -> Result<Session, String> {
        type Cache = Mutex<HashMap<(std::path::PathBuf, Device, Vec<usize>), Session>>;
        static CACHE: OnceLock<Cache> = OnceLock::new();
        let key = (path.to_path_buf(), device, fixed.to_vec());
        let cache = CACHE.get_or_init(Default::default);
        if let Some(s) = cache.lock().map_err(|e| e.to_string())?.get(&key) {
            return Ok(s.clone());
        }
        let session = Self::open(path, device, fixed)?;
        cache.lock().map_err(|e| e.to_string())?.insert(key, session.clone());
        Ok(session)
    }

    fn open(path: &Path, device: Device, fixed: &[usize]) -> Result<Session, String> {
        if device != Device::Cpu {
            match super::gpu::load(path) {
                Ok(b) => return Ok(Session { backend: Arc::from(b) }),
                // GPU demandé explicitement mais indisponible : on le dit.
                Err(e) if device == Device::Gpu => return Err(e),
                Err(_) => {}
            }
        }
        Ok(Session { backend: Arc::new(Tract::load(path, fixed)?) })
    }

    pub fn run(&self, inputs: &[Tensor]) -> Result<Vec<Tensor>, String> {
        self.backend.run(inputs)
    }

    pub fn label(&self) -> String {
        self.backend.label()
    }
}

/// État du moteur carte graphique : nom de l'accélérateur, ou raison de son absence.
pub fn gpu_status() -> Result<String, String> {
    super::gpu::status()
}

type Plan = Arc<TypedSimplePlan>;

/// Moteur processeur (tract). Les plans optimisés dépendent des formes d'entrée : ils sont
/// gardés par forme (une vidéo garde la même taille d'image d'un bout à l'autre).
struct Tract {
    model: InferenceModel,
    fixed: Vec<usize>,
    plans: Mutex<HashMap<Vec<u64>, Plan>>,
}

impl Tract {
    fn load(path: &Path, fixed: &[usize]) -> Result<Tract, String> {
        let model = tract_onnx::onnx().model_for_path(path).map_err(|e| format!("{e:?}"))?;
        Ok(Tract { model, fixed: fixed.to_vec(), plans: Mutex::new(HashMap::new()) })
    }

    /// Clé du plan : formes de toutes les entrées et valeurs des entrées figées.
    fn key(&self, inputs: &[Tensor]) -> Vec<u64> {
        let mut k = Vec::new();
        for (i, t) in inputs.iter().enumerate() {
            k.push(t.shape.len() as u64);
            k.extend(t.shape.iter().map(|&d| d as u64));
            if self.fixed.contains(&i) {
                k.extend(t.data.iter().map(|v| v.to_bits() as u64));
            }
        }
        k
    }

    fn plan(&self, inputs: &[Tensor]) -> Result<Plan, String> {
        let key = self.key(inputs);
        if let Some(p) = self.plans.lock().map_err(|e| e.to_string())?.get(&key) {
            return Ok(p.clone());
        }
        let mut model = self.model.clone();
        for (i, t) in inputs.iter().enumerate() {
            let fact: InferenceFact = if self.fixed.contains(&i) {
                to_tract(t)?.into()
            } else {
                f32::fact(&t.shape).into()
            };
            model = model.with_input_fact(i, fact).map_err(|e| format!("{e:?}"))?;
        }
        let plan = model.into_optimized().and_then(|m| m.into_runnable()).map_err(|e| format!("{e:?}"))?;
        self.plans.lock().map_err(|e| e.to_string())?.insert(key, plan.clone());
        Ok(plan)
    }
}

fn to_tract(t: &Tensor) -> Result<tract_onnx::prelude::Tensor, String> {
    tract_ndarray::ArrayD::from_shape_vec(t.shape.clone(), t.data.clone())
        .map(Into::into)
        .map_err(|e| e.to_string())
}

impl Backend for Tract {
    fn run(&self, inputs: &[Tensor]) -> Result<Vec<Tensor>, String> {
        let plan = self.plan(inputs)?;
        // Selon l'optimisation, une entrée figée devient une constante du plan et n'est plus
        // attendue : on ne la donne que si le plan l'attend encore.
        let keep_fixed = plan.model().input_outlets().map_or(0, |o| o.len()) == inputs.len();
        let mut tv = TVec::new();
        for (i, t) in inputs.iter().enumerate() {
            if keep_fixed || !self.fixed.contains(&i) {
                tv.push(to_tract(t)?.into());
            }
        }
        let out = plan.run(tv).map_err(|e| format!("{e:?}"))?;
        out.iter()
            .map(|t| {
                let v = t.to_plain_array_view::<f32>().map_err(|e| format!("{e:?}"))?;
                Ok(Tensor { shape: v.shape().to_vec(), data: v.iter().copied().collect() })
            })
            .collect()
    }

    fn label(&self) -> String {
        "CPU".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plan gardé par forme : deux tailles d'image → deux plans, la même → réutilisé.
    #[test]
    #[ignore]
    fn plans_are_cached_by_shape() {
        let p = crate::ai::test_model(&crate::ai::FACE);
        let t = Tract::load(&p, &[]).unwrap();
        let x = Tensor::new(&[1, 3, 240, 320], vec![0.0; 3 * 240 * 320]);
        let out = t.run(std::slice::from_ref(&x)).unwrap();
        assert_eq!(out[0].shape, vec![1, 4420, 2]);
        t.run(&[x]).unwrap();
        assert_eq!(t.plans.lock().unwrap().len(), 1);
    }
}
