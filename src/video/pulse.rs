//! Pouls sans contact (photopléthysmographie par caméra, « rPPG »).
//!
//! À chaque battement, le sang qui arrive dans la peau absorbe un peu plus de lumière,
//! surtout dans le vert : la couleur moyenne de la peau varie d'environ 0,1 à 1 %. Les
//! variations d'éclairage et les mouvements changent cette couleur bien davantage.
//!
//! Méthode POS (Wang, den Brinker, Stuijk, de Haan, *Algorithmic Principles of Remote
//! PPG*, IEEE TBME 2017), choisie pour sa robustesse aux mouvements et à la lumière :
//! 1. moyenne RGB de la peau à chaque image (masque du sujet × teinte de peau) ;
//! 2. sur des fenêtres de 1,6 s, chaque canal est divisé par sa moyenne : l'intensité de
//!    la lumière (qui multiplie les trois canaux) disparaît ;
//! 3. projection sur deux axes orthogonaux à la teinte de peau (G − B et G + B − 2R), puis
//!    combinaison qui annule ce qui reste commun aux deux (reflets, mouvements) ;
//! 4. filtre passe-bande 0,7–3,5 Hz (42–210 battements par minute), spectre, pic.
//!
//! Lumière colorée ou qui clignote : si une zone de référence (le fond, hors sujet) est
//! fournie, ses variations relatives sont retirées de celles de la peau avant POS (même
//! lumière, sans pouls). Limite physique : la cadence doit dépasser deux fois la plus haute
//! fréquence cherchée (3,5 Hz → 7 images/s au moins, Nyquist) ; la qualité dépend de la
//! compression vidéo, qui peut effacer des variations aussi petites.
//!
//! Oxygène : seulement un **indice relatif expérimental**. Un oxymètre compare deux
//! longueurs d'onde choisies (rouge 660 nm, infrarouge 940 nm) et est étalonné sur des
//! mesures sanguines ; une caméra RGB n'a ni ces longueurs d'onde ni cet étalonnage. Le
//! « rapport des rapports » rouge/bleu (Guazzi et al. 2015) suit seulement des
//! *changements* sur une même vidéo ; ce n'est pas une saturation en %, ni un outil
//! médical.

use super::Clip;
use image::GrayImage;
use rustfft::num_complex::Complex;

/// Bande du pouls (Hz) : 42 à 210 battements par minute.
pub const LOW_HZ: f64 = 0.7;
pub const HIGH_HZ: f64 = 3.5;
/// Fenêtre POS (secondes) : environ un battement lent ; valeur de l'article.
const POS_WINDOW_S: f64 = 1.6;
/// Fenêtre du suivi des battements par minute dans le temps (secondes).
const TRACK_WINDOW_S: f64 = 8.0;
/// Durée minimale pour une mesure (secondes) : quelques battements au moins.
pub const MIN_SECONDS: f64 = 5.0;
/// Pixels de peau pris en compte au minimum dans une image.
const MIN_SKIN_PIXELS: f64 = 50.0;

/// Résultat de la mesure.
#[derive(Clone, Debug, Default)]
pub struct Pulse {
    /// Battements par minute sur toute la durée.
    pub bpm: f64,
    /// Qualité du signal (dB, de Haan 2013) : au-dessus de 0 dB, le pouls domine.
    pub snr_db: f64,
    /// Onde du pouls (une valeur par image, normalisée à ±1 environ).
    pub wave: Vec<f32>,
    /// Battements par minute au fil du temps : (instant au centre de la fenêtre, bpm).
    pub track: Vec<(f32, f32)>,
    /// Indice d'oxygène relatif (instant, %) : 0 = niveau du début ; positif = plus
    /// d'oxygène qu'au début, d'après le rapport rouge/bleu. Expérimental, non médical.
    pub oxygen: Vec<(f32, f32)>,
}

/// Teinte de peau (Chai & Ngan 1999, espace YCbCr) : écarte cheveux, yeux, vêtements et
/// fond restés dans le masque.
pub fn is_skin(r: u8, g: u8, b: u8) -> bool {
    let (r, g, b) = (r as f32, g as f32, b as f32);
    let cb = 128.0 - 0.168_736 * r - 0.331_264 * g + 0.5 * b;
    let cr = 128.0 + 0.5 * r - 0.418_688 * g - 0.081_312 * b;
    (77.0..=127.0).contains(&cb) && (133.0..=173.0).contains(&cr)
}

/// Couleur moyenne pondérée de chaque image (poids = masque, 0..255). Avec `skin`, seuls
/// les pixels de teinte de peau comptent (si assez nombreux, sinon tout le masque).
pub fn mean_rgb(clip: &Clip, masks: &[GrayImage], skin: bool) -> Vec<[f64; 3]> {
    clip.frames
        .iter()
        .zip(masks)
        .map(|(f, m)| {
            let mean = |use_skin: bool| {
                let (mut sum, mut wsum) = ([0f64; 3], 0f64);
                for (p, w) in f.image.pixels().zip(m.pixels()) {
                    if w[0] == 0 || (use_skin && !is_skin(p[0], p[1], p[2])) {
                        continue;
                    }
                    let w = w[0] as f64 / 255.0;
                    for c in 0..3 {
                        sum[c] += p[c] as f64 * w;
                    }
                    wsum += w;
                }
                (wsum >= MIN_SKIN_PIXELS).then(|| sum.map(|s| s / wsum))
            };
            (if skin { mean(true) } else { None }).or_else(|| mean(false)).unwrap_or([0.0; 3])
        })
        .collect()
}

/// Retire de la peau les variations relatives de la lumière vues sur la référence.
pub fn remove_light(skin: &[[f64; 3]], reference: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let avg = |s: &[[f64; 3]], c: usize| s.iter().map(|v| v[c]).sum::<f64>() / s.len().max(1) as f64;
    let ref_mean = [0, 1, 2].map(|c| avg(reference, c));
    skin.iter()
        .zip(reference)
        .map(|(s, r)| [0, 1, 2].map(|c| if r[c] > 0.0 && ref_mean[c] > 0.0 { s[c] / (r[c] / ref_mean[c]) } else { s[c] }))
        .collect()
}

/// Signal POS (Wang et al. 2017, algorithme 1).
pub fn pos(rgb: &[[f64; 3]], fps: f64) -> Vec<f64> {
    let n = rgb.len();
    let l = ((POS_WINDOW_S * fps).ceil() as usize).clamp(2, n.max(2));
    let mut h = vec![0f64; n];
    if n < l {
        return h;
    }
    for t in 0..=n - l {
        let win = &rgb[t..t + l];
        let mu = [0, 1, 2].map(|c| win.iter().map(|v| v[c]).sum::<f64>() / l as f64);
        if mu.iter().any(|&m| m <= 0.0) {
            continue;
        }
        let (s1, s2): (Vec<f64>, Vec<f64>) = win
            .iter()
            .map(|v| {
                let (r, g, b) = (v[0] / mu[0], v[1] / mu[1], v[2] / mu[2]);
                (g - b, g + b - 2.0 * r)
            })
            .unzip();
        let sd2 = std(&s2);
        let alpha = if sd2 > 0.0 { std(&s1) / sd2 } else { 0.0 };
        let p: Vec<f64> = s1.iter().zip(&s2).map(|(a, b)| a + alpha * b).collect();
        let m = p.iter().sum::<f64>() / l as f64;
        for (i, v) in p.iter().enumerate() {
            h[t + i] += v - m;
        }
    }
    h
}

fn std(v: &[f64]) -> f64 {
    let m = v.iter().sum::<f64>() / v.len().max(1) as f64;
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
}

/// Filtre passe-bande par transformée de Fourier (bords adoucis sur 0,1 Hz pour éviter
/// les oscillations parasites d'une coupure franche).
pub fn bandpass(sig: &[f64], fps: f64, low: f64, high: f64) -> Vec<f64> {
    let n = sig.len();
    if n < 4 {
        return sig.to_vec();
    }
    let mean = sig.iter().sum::<f64>() / n as f64;
    let mut buf: Vec<Complex<f64>> = sig.iter().map(|v| Complex::new(v - mean, 0.0)).collect();
    let mut planner = rustfft::FftPlanner::<f64>::new();
    planner.plan_fft_forward(n).process(&mut buf);
    let ramp = 0.1;
    for (k, b) in buf.iter_mut().enumerate() {
        let f = k.min(n - k) as f64 * fps / n as f64;
        let g = if f < low - ramp || f > high + ramp {
            0.0
        } else if f < low {
            (f - (low - ramp)) / ramp
        } else if f > high {
            ((high + ramp) - f) / ramp
        } else {
            1.0
        };
        *b *= g;
    }
    planner.plan_fft_inverse(n).process(&mut buf);
    buf.iter().map(|b| b.re / n as f64).collect()
}

/// Spectre de puissance (fenêtre de Hann, complété par des zéros pour lire la fréquence
/// finement) : (fréquence Hz, puissance).
fn spectrum(sig: &[f64], fps: f64) -> Vec<(f64, f64)> {
    let n = sig.len();
    let size = 8192.max(n.next_power_of_two());
    let mean = sig.iter().sum::<f64>() / n.max(1) as f64;
    let mut buf: Vec<Complex<f64>> = (0..size)
        .map(|i| {
            let w = if i < n { 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n - 1).max(1) as f64).cos() } else { 0.0 };
            Complex::new(sig.get(i).map_or(0.0, |v| (v - mean) * w), 0.0)
        })
        .collect();
    rustfft::FftPlanner::<f64>::new().plan_fft_forward(size).process(&mut buf);
    (1..size / 2).map(|k| (k as f64 * fps / size as f64, buf[k].norm_sqr())).collect()
}

/// Pic du pouls dans la bande et qualité du signal (dB) : puissance à ±0,1 Hz du pic et de
/// sa première harmonique, rapportée au reste de la bande (de Haan & Jeanne 2013).
pub fn peak(sig: &[f64], fps: f64) -> Option<(f64, f64)> {
    let spec = spectrum(sig, fps);
    let band: Vec<&(f64, f64)> = spec.iter().filter(|(f, _)| (LOW_HZ..=HIGH_HZ).contains(f)).collect();
    let &&(f0, _) = band.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let near = |f: f64| (f - f0).abs() <= 0.1 || (f - 2.0 * f0).abs() <= 0.2;
    let (mut s, mut noise) = (0.0, 0.0);
    for (f, p) in spec.iter().filter(|(f, _)| (LOW_HZ..=2.0 * HIGH_HZ).contains(f)) {
        if near(*f) {
            s += p;
        } else {
            noise += p;
        }
    }
    (s > 0.0).then(|| (f0, 10.0 * (s / noise.max(1e-30)).log10()))
}

/// Rapport des rapports rouge/bleu sur une fenêtre : (AC/DC rouge) / (AC/DC bleu), où AC
/// est l'amplitude du canal filtré autour de la fréquence du pouls.
fn ratio_of_ratios(rgb: &[[f64; 3]], fps: f64, f0: f64) -> Option<f64> {
    let ac_dc = |c: usize| {
        let ch: Vec<f64> = rgb.iter().map(|v| v[c]).collect();
        let dc = ch.iter().sum::<f64>() / ch.len() as f64;
        let ac = std(&bandpass(&ch, fps, (f0 - 0.2).max(0.3), f0 + 0.2));
        (dc > 0.0).then_some(ac / dc)
    };
    let (r, b) = (ac_dc(0)?, ac_dc(2)?);
    (b > 0.0).then_some(r / b)
}

/// Mesure complète sur des couleurs moyennes de peau (une par image).
pub fn measure(rgb: &[[f64; 3]], fps: f64) -> Option<Pulse> {
    let n = rgb.len();
    if fps <= 2.0 * HIGH_HZ || (n as f64) < MIN_SECONDS * fps {
        return None;
    }
    let filtered = bandpass(&pos(rgb, fps), fps, LOW_HZ, HIGH_HZ);
    let (f0, snr_db) = peak(&filtered, fps)?;
    let scale = filtered.iter().fold(0f64, |m, v| m.max(v.abs())).max(1e-12);
    let wave = filtered.iter().map(|v| (v / scale) as f32).collect();
    // Suivi dans le temps : fenêtres de 8 s (ou toute la durée), pas de 1 s.
    let win = ((TRACK_WINDOW_S * fps) as usize).min(n);
    let step = (fps as usize).max(1);
    let mut track = Vec::new();
    let mut ror = Vec::new();
    let mut start = 0;
    while start + win <= n {
        let part = &filtered[start..start + win];
        let t = (start as f64 + win as f64 / 2.0) / fps;
        if let Some((f, _)) = peak(part, fps) {
            track.push((t as f32, (f * 60.0) as f32));
            if let Some(r) = ratio_of_ratios(&rgb[start..start + win], fps, f) {
                ror.push((t as f32, r));
            }
        }
        start += step;
    }
    // Plus de rouge pulsé (rapport plus grand) = moins d'oxygène : l'indice est inversé et
    // rapporté au début de la vidéo.
    let oxygen = match ror.first() {
        Some(&(_, r0)) if r0 > 0.0 => ror.iter().map(|&(t, r)| (t, ((r0 / r - 1.0) * 100.0) as f32)).collect(),
        _ => vec![],
    };
    Some(Pulse { bpm: f0 * 60.0, snr_db, wave, track, oxygen })
}

/// Mesure sur un clip : peau dans `subject`, lumière lue dans `reference` (fond) si donnée.
pub fn analyze(clip: &Clip, subject: &[GrayImage], reference: Option<&[GrayImage]>) -> Option<Pulse> {
    let skin = mean_rgb(clip, subject, true);
    let rgb = match reference {
        Some(r) => remove_light(&skin, &mean_rgb(clip, r, false)),
        None => skin,
    };
    measure(&rgb, clip.fps() as f64)
}

/// Fond = inverse du masque du sujet (zone de référence de la lumière).
pub fn background_of(masks: &[GrayImage]) -> Vec<GrayImage> {
    masks.iter().map(|m| GrayImage::from_fn(m.width(), m.height(), |x, y| image::Luma([255 - m.get_pixel(x, y)[0]]))).collect()
}

/// Corrige les variations globales de lumière du clip (gain par canal et par image lu
/// sur la référence) : le révélateur n'amplifie plus le scintillement des lampes ni les
/// nuages qui passent. `None` si la référence est trop petite pour être fiable.
pub fn compensate_light(clip: &Clip, reference: &[GrayImage]) -> Option<Clip> {
    let light = mean_rgb(clip, reference, false);
    if light.iter().any(|l| l.iter().any(|&v| v <= 0.0)) {
        return None;
    }
    let avg = [0, 1, 2].map(|c| light.iter().map(|v| v[c]).sum::<f64>() / light.len().max(1) as f64);
    let mut out = clip.clone();
    for (f, l) in out.frames.iter_mut().zip(&light) {
        let gain = [0, 1, 2].map(|c| (avg[c] / l[c]) as f32);
        let mut img = (*f.image).clone();
        for p in img.pixels_mut() {
            for c in 0..3 {
                p[c] = (p[c] as f32 * gain[c]).round().clamp(0.0, 255.0) as u8;
            }
        }
        f.image = std::sync::Arc::new(img);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::Frame;
    use image::{Rgba, RgbaImage};
    use std::f64::consts::TAU;
    use std::sync::Arc;

    /// Signature du pouls dans la couleur de la peau (variation relative par canal, R G B) :
    /// le vert varie le plus (absorption de l'hémoglobine), d'après Wang et al. 2017.
    const PULSE_SIG: [f64; 3] = [0.33, 0.77, 0.53];
    const SKIN: [f64; 3] = [190.0, 130.0, 110.0];

    /// Couleurs de peau synthétiques : pouls à `hz` (amplitude relative `amp`), lumière
    /// dont l'intensité varie fortement à `light_hz`.
    fn skin_signal(hz: f64, amp: f64, light_hz: f64, light_amp: f64, fps: f64, seconds: f64) -> Vec<[f64; 3]> {
        (0..(fps * seconds) as usize)
            .map(|i| {
                let t = i as f64 / fps;
                let p = (TAU * hz * t).sin();
                let light = 1.0 + light_amp * (TAU * light_hz * t).sin();
                [0, 1, 2].map(|c| SKIN[c] * light * (1.0 + amp * PULSE_SIG[c] * p))
            })
            .collect()
    }

    #[test]
    fn pos_finds_pulse_under_strong_light_changes() {
        // Pouls 72/min (1,2 Hz) d'amplitude 0,5 % ; lumière qui varie de ±5 % à 1,6 Hz
        // (dix fois plus fort, dans la bande du pouls).
        let rgb = skin_signal(1.2, 0.005, 1.6, 0.05, 30.0, 20.0);
        let p = measure(&rgb, 30.0).unwrap();
        assert!((p.bpm - 72.0).abs() < 2.0, "POS : {}", p.bpm);
        assert!(p.snr_db > 3.0, "qualité {}", p.snr_db);
        // Méthode naïve (canal vert seul) : trompée par la lumière.
        let green: Vec<f64> = rgb.iter().map(|v| v[1]).collect();
        let (f, _) = peak(&bandpass(&green, 30.0, LOW_HZ, HIGH_HZ), 30.0).unwrap();
        assert!((f * 60.0 - 96.0).abs() < 2.0, "vert seul : {}", f * 60.0);
    }

    #[test]
    fn reference_region_removes_coloured_flicker() {
        // Lumière qui change de teinte de deux façons indépendantes (rouge à 1,5 Hz, bleu à
        // 2,3 Hz) : POS n'annule qu'une direction de couleur parasite à la fois ; la
        // référence (mur éclairé par les mêmes lampes) retire les deux.
        let (fps, n) = (30.0, 600);
        let tint = |t: f64| [1.0 + 0.04 * (TAU * 1.5 * t).sin(), 1.0, 1.0 + 0.04 * (TAU * 2.3 * t).sin()];
        let skin: Vec<[f64; 3]> = (0..n)
            .map(|i| {
                let t = i as f64 / fps;
                let p = (TAU * 1.0 * t).sin();
                let l = tint(t);
                [0, 1, 2].map(|c| SKIN[c] * l[c] * (1.0 + 0.004 * PULSE_SIG[c] * p))
            })
            .collect();
        let wall: Vec<[f64; 3]> = (0..n).map(|i| tint(i as f64 / fps).map(|l| 150.0 * l)).collect();
        let with_ref = measure(&remove_light(&skin, &wall), fps).unwrap();
        assert!((with_ref.bpm - 60.0).abs() < 2.0, "avec référence : {}", with_ref.bpm);
        let without = measure(&skin, fps).unwrap();
        assert!((without.bpm - 60.0).abs() > 5.0, "sans référence, le scintillement l'emporte : {}", without.bpm);
    }

    #[test]
    fn heart_rate_change_is_followed_over_time() {
        // 60/min pendant 15 s puis 90/min pendant 15 s (phase continue).
        let fps = 30.0;
        let mut phase = 0.0;
        let rgb: Vec<[f64; 3]> = (0..900)
            .map(|i| {
                phase += TAU * if i < 450 { 1.0 } else { 1.5 } / fps;
                [0, 1, 2].map(|c| SKIN[c] * (1.0 + 0.005 * PULSE_SIG[c] * phase.sin()))
            })
            .collect();
        let p = measure(&rgb, fps).unwrap();
        let at = |t: f32| p.track.iter().min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs())).unwrap().1;
        assert!((at(5.0) - 60.0).abs() < 3.0, "début {}", at(5.0));
        assert!((at(25.0) - 90.0).abs() < 3.0, "fin {}", at(25.0));
    }

    #[test]
    fn oxygen_index_follows_red_blue_ratio() {
        // Pendant 30 s, la part pulsée du rouge augmente de 20 % (comme quand la
        // saturation baisse) : l'indice relatif doit baisser d'environ 1 − 1/1,2 ≈ 17 %.
        let fps = 30.0;
        let rgb: Vec<[f64; 3]> = (0..900)
            .map(|i| {
                let t = i as f64 / fps;
                let red = if t < 15.0 { 1.0 } else { 1.2 };
                let sig = [PULSE_SIG[0] * red, PULSE_SIG[1], PULSE_SIG[2]];
                let p = (TAU * 1.2 * t).sin();
                [0, 1, 2].map(|c| SKIN[c] * (1.0 + 0.005 * sig[c] * p))
            })
            .collect();
        let p = measure(&rgb, fps).unwrap();
        let first = p.oxygen.first().unwrap().1;
        let last = p.oxygen.last().unwrap().1;
        assert!(first.abs() < 0.5, "référence {first}");
        assert!((last + 16.7).abs() < 2.0, "fin {last}");
    }

    #[test]
    fn too_short_or_too_slow_gives_nothing() {
        assert!(measure(&skin_signal(1.2, 0.005, 0.3, 0.0, 30.0, 3.0), 30.0).is_none());
        // 5 images/s : Nyquist à 2,5 Hz, sous la limite haute de la bande.
        assert!(measure(&skin_signal(1.2, 0.005, 0.3, 0.0, 5.0, 20.0), 5.0).is_none());
    }

    #[test]
    fn skin_tone_test_accepts_skin_rejects_others() {
        assert!(is_skin(190, 130, 110));
        assert!(is_skin(120, 80, 60));
        assert!(!is_skin(40, 90, 200), "bleu");
        assert!(!is_skin(60, 160, 60), "vert");
        assert!(!is_skin(128, 128, 128), "gris");
    }

    /// Clip : un carré « peau » qui bat à 1,2 Hz sur un mur, sous une lampe qui scintille.
    fn clip_with_flicker() -> (Clip, Vec<GrayImage>) {
        let fps = 25.0;
        let frames = (0..250)
            .map(|i| {
                let t = i as f64 / fps;
                let light = 1.0 + 0.03 * (TAU * 2.0 * t).sin();
                let p = (TAU * 1.2 * t).sin();
                let img = RgbaImage::from_fn(40, 30, |x, _| {
                    let base = if x < 20 { [190.0 * (1.0 + 0.01 * 0.33 * p), 130.0 * (1.0 + 0.01 * 0.77 * p), 110.0 * (1.0 + 0.01 * 0.53 * p)] } else { [150.0, 150.0, 150.0] };
                    let c = base.map(|v| (v * light).round().clamp(0.0, 255.0) as u8);
                    Rgba([c[0], c[1], c[2], 255])
                });
                Frame { image: Arc::new(img), delay_ms: 40 }
            })
            .collect();
        let mask = GrayImage::from_fn(40, 30, |x, _| image::Luma([if x < 20 { 255 } else { 0 }]));
        (Clip { frames }, vec![mask; 250])
    }

    #[test]
    fn clip_analysis_and_light_compensation() {
        let (clip, masks) = clip_with_flicker();
        let p = analyze(&clip, &masks, Some(&background_of(&masks))).unwrap();
        assert!((p.bpm - 72.0).abs() < 3.0, "{}", p.bpm);
        // Après compensation, le mur ne varie presque plus (arrondi des couleurs près).
        let fixed = compensate_light(&clip, &background_of(&masks)).unwrap();
        let wall: Vec<u8> = fixed.frames.iter().map(|f| f.image.get_pixel(30, 10)[0]).collect();
        let before: Vec<u8> = clip.frames.iter().map(|f| f.image.get_pixel(30, 10)[0]).collect();
        let range = |v: &[u8]| v.iter().max().unwrap() - v.iter().min().unwrap();
        assert!(range(&wall) <= 1 && range(&before) >= 8, "mur {} (avant {})", range(&wall), range(&before));
    }
}
