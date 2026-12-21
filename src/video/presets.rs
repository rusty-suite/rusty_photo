//! Réglages tout prêts du révélateur : ce qu'une caméra peut faire ressortir, avec la bande
//! de fréquences de chaque phénomène.
//!
//! Limite physique (théorème d'échantillonnage) : une caméra à `f` images par seconde ne
//! voit correctement que les fréquences inférieures à `f / 2`. Au-delà, le mouvement est
//! « replié » : il apparaît, mais à une fausse fréquence plus lente (effet stroboscopique,
//! comme les roues qui semblent tourner à l'envers). Chaque réglage dit donc quelle
//! cadence il demande ; un smartphone au ralenti (120 à 240 images/s) suffit pour beaucoup
//! de machines, une caméra rapide pour les cordes ou les haut-parleurs.
//!
//! Repères utilisés : un moteur à 4 temps et 4 cylindres allume 2 fois par tour (ralenti
//! 750 tr/min = 12,5 Hz pour le vilebrequin, 25 Hz pour l'allumage) ; un moteur
//! électrique sur le secteur à 50 Hz tourne vers 1450 ou 2900 tr/min (24 ou 48 Hz) ; le
//! cœur bat de 50 à 180 fois par minute (0,8 à 3 Hz), la respiration d'un adulte au repos
//! de 10 à 30 fois par minute (0,15 à 0,5 Hz).

use super::magnify::{Mode, Params};

/// Un réglage : clé du nom, de l'explication, et ses paramètres.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub key: &'static str,
    pub params: Params,
}

const fn p(mode: Mode, low_hz: f32, high_hz: f32, amplify: f32, levels: u32) -> Params {
    Params { mode, low_hz, high_hz, amplify, levels, grayscale: false }
}

/// Catalogue, du plus lent au plus rapide.
pub const ALL: &[Preset] = &[
    Preset { key: "preset.structure", params: p(Mode::Motion, 0.1, 2.0, 30.0, 4) },
    Preset { key: "preset.breathing", params: p(Mode::Motion, 0.15, 0.6, 20.0, 4) },
    Preset { key: "preset.baby_breathing", params: p(Mode::Motion, 0.4, 1.2, 25.0, 4) },
    Preset { key: "preset.heart_color", params: p(Mode::Color, 0.8, 3.0, 60.0, 4) },
    Preset { key: "preset.pulse_motion", params: p(Mode::Motion, 0.8, 3.0, 25.0, 3) },
    Preset { key: "preset.tremor", params: p(Mode::Motion, 4.0, 12.0, 20.0, 3) },
    Preset { key: "preset.boat_hull", params: p(Mode::Motion, 1.0, 10.0, 25.0, 3) },
    Preset { key: "preset.engine_idle", params: p(Mode::Motion, 10.0, 15.0, 20.0, 3) },
    Preset { key: "preset.engine_firing", params: p(Mode::Motion, 20.0, 30.0, 20.0, 3) },
    Preset { key: "preset.fan", params: p(Mode::Motion, 10.0, 25.0, 15.0, 3) },
    Preset { key: "preset.pump_motor", params: p(Mode::Motion, 22.0, 26.0, 20.0, 2) },
    Preset { key: "preset.compressor", params: p(Mode::Motion, 45.0, 50.0, 20.0, 2) },
    Preset { key: "preset.pipes", params: p(Mode::Motion, 5.0, 60.0, 15.0, 3) },
    Preset { key: "preset.speaker_bass", params: p(Mode::Motion, 40.0, 120.0, 15.0, 2) },
    Preset { key: "preset.guitar_string", params: p(Mode::Motion, 80.0, 330.0, 10.0, 2) },
];

/// Cadence minimale (images/s) pour voir correctement la bande du réglage.
pub fn needed_fps(p: &Params) -> f32 {
    2.0 * p.high_hz
}

/// Le réglage est-il visible avec la cadence `fps` sans repliement ?
pub fn fits(p: &Params, fps: f32) -> bool {
    p.high_hz <= fps / 2.0
}

/// Fréquence apparente d'un mouvement réel à `f` Hz filmé à `fps` images/s (repliement).
pub fn aliased(f: f32, fps: f32) -> f32 {
    let r = f.rem_euclid(fps);
    if r > fps / 2.0 {
        fps - r
    } else {
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_speed_limits_are_right() {
        let engine = ALL.iter().find(|p| p.key == "preset.engine_idle").unwrap().params;
        assert!(fits(&engine, 30.0), "ralenti visible à 30 images/s (15 Hz au plus)");
        let guitar = ALL.iter().find(|p| p.key == "preset.guitar_string").unwrap().params;
        assert!(!fits(&guitar, 240.0), "corde de guitare : caméra rapide nécessaire");
        assert_eq!(needed_fps(&guitar), 660.0);
        // Moteur à 48 Hz filmé à 30 images/s : apparaît à 12 Hz.
        assert!((aliased(48.0, 30.0) - 12.0).abs() < 1e-4);
        assert!((aliased(10.0, 30.0) - 10.0).abs() < 1e-4);
        assert!(ALL.iter().all(|p| p.params.low_hz < p.params.high_hz), "bandes valides");
    }
}
