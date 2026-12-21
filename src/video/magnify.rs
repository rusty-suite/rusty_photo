//! Révélateur : amplifie des mouvements et des variations de couleur trop petits pour
//! l'œil (vibration d'une machine, respiration, pouls visible sur la peau).
//!
//! Méthode « eulérienne » (Wu et al., MIT, 2012) : on ne suit aucun objet, on regarde
//! chaque point de l'image au fil du temps.
//! 1. L'image est décomposée en niveaux de détail (pyramide) ; les niveaux grossiers
//!    portent les mouvements et les teintes, les plus fins surtout du bruit.
//! 2. Pour chaque point, la variation dans le temps est filtrée : seules les fréquences
//!    choisies restent (par exemple 0,8 à 3 Hz pour le pouls, 10 à 50 Hz pour une
//!    machine — dans la limite de la moitié de la cadence de la vidéo).
//! 3. Cette variation est multipliée, puis ajoutée à l'image d'origine.
//!
//! Le calcul se fait sur une copie réduite (largeur `WORK_WIDTH`) pour tenir en mémoire ;
//! seule la variation amplifiée est agrandie et ajoutée à l'image en pleine taille.

use super::{Clip, Frame};
use image::imageops::FilterType;
use image::{ImageBuffer, Rgb, RgbaImage};
use rustfft::num_complex::Complex;
use std::sync::Arc;

/// Largeur de travail (pixels) : assez pour voir les mouvements, raisonnable en mémoire.
pub const WORK_WIDTH: u32 = 640;

type Rgbf = ImageBuffer<Rgb<f32>, Vec<f32>>;

/// Ce qui est amplifié.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Variations de couleur (pouls, rougeur) : niveau grossier seulement.
    Color,
    /// Petits mouvements (vibrations, respiration) : plusieurs niveaux de détail.
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub mode: Mode,
    /// Bande de fréquences gardée (Hz).
    pub low_hz: f32,
    pub high_hz: f32,
    /// Facteur d'amplification.
    pub amplify: f32,
    /// Niveaux de la pyramide (plus = mouvements plus larges, moins de bruit).
    pub levels: u32,
    /// Calcul sur la luminance seule, rendu en noir et blanc : moins de bruit de couleur,
    /// mouvements plus lisibles.
    pub grayscale: bool,
}

/// Ce que devient l'image hors du sujet (quand un masque de sujet est donné).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outside {
    /// Image d'origine, sans amplification.
    Keep,
    /// Assombrie, pour que le sujet ressorte.
    Darken,
    /// En niveaux de gris.
    Gray,
    /// Remplacée par une couleur unie (fond retiré).
    Color([u8; 3]),
}

impl Params {
    /// Réglage pour faire ressortir le pouls (couleur de la peau, 48 à 180 battements/min).
    pub const PULSE: Params = Params { mode: Mode::Color, low_hz: 0.8, high_hz: 3.0, amplify: 50.0, levels: 4, grayscale: false };
}

/// Clip amplifié (même taille et mêmes durées que l'original), sans sujet : l'image
/// entière. `progress` reçoit 0 à 1. (L'interface passe toujours par `magnify_masked`.)
#[cfg(test)]
pub fn magnify(clip: &Clip, p: &Params, progress: &dyn Fn(f32)) -> Clip {
    magnify_masked(clip, p, None, Outside::Keep, progress)
}

/// Comme [`magnify`], limité au sujet : `masks` donne pour chaque image la place du sujet
/// (0 = dehors, 255 = dedans, bords adoucis ; même taille que les images). Hors du sujet,
/// l'image devient ce que dit `outside`.
pub fn magnify_masked(clip: &Clip, p: &Params, masks: Option<&[image::GrayImage]>, outside: Outside, progress: &dyn Fn(f32)) -> Clip {
    let n = clip.len();
    if n < 3 {
        return clip.clone();
    }
    // Noir et blanc : les trois canaux reçoivent la luminance (le calcul et le rendu suivent).
    let gray_clip;
    let clip = if p.grayscale {
        gray_clip = Clip {
            frames: clip
                .frames
                .iter()
                .map(|f| {
                    let mut g = f.image.as_ref().clone();
                    for px in g.pixels_mut() {
                        let l = crate::filters::luma(px[0] as f32, px[1] as f32, px[2] as f32).round().clamp(0.0, 255.0) as u8;
                        *px = image::Rgba([l, l, l, px[3]]);
                    }
                    Frame { image: Arc::new(g), delay_ms: f.delay_ms }
                })
                .collect(),
        };
        &gray_clip
    } else {
        clip
    };
    let fps = clip.fps();
    let (w, h) = clip.size();
    let ww = w.min(WORK_WIDTH).max(1);
    let wh = ((h as u64 * ww as u64) / w.max(1) as u64).max(1) as u32;
    let work: Vec<Rgbf> = clip.frames.iter().map(|f| to_float(&image::imageops::resize(f.image.as_ref(), ww, wh, FilterType::Triangle))).collect();
    progress(0.1);
    let levels = p.levels.clamp(1, 6);
    // Bandes de la pyramide : couleur = niveau le plus grossier ; mouvement = niveaux 1 à L
    // (le niveau 0, le plus fin, porte surtout du bruit).
    let bands: Vec<u32> = match p.mode {
        Mode::Color => vec![levels],
        Mode::Motion => (1..=levels).collect(),
    };
    let mut added: Vec<Rgbf> = (0..n).map(|_| Rgbf::new(ww, wh)).collect();
    for (bi, &level) in bands.iter().enumerate() {
        // Série temporelle de la bande à ce niveau, image par image.
        let series: Vec<Rgbf> = work.iter().map(|f| band(f, level, p.mode)).collect();
        let filtered = bandpass(&series, fps, p.low_hz, p.high_hz);
        // Les niveaux fins sont moins amplifiés (moins de bruit et de déformations).
        let alpha = match p.mode {
            Mode::Color => p.amplify,
            Mode::Motion => p.amplify * (level as f32 / levels as f32),
        };
        for (acc, f) in added.iter_mut().zip(filtered) {
            let up = image::imageops::resize(&f, ww, wh, FilterType::Triangle);
            for (a, b) in acc.pixels_mut().zip(up.pixels()) {
                for k in 0..3 {
                    a[k] += b[k] * alpha;
                }
            }
        }
        progress(0.1 + 0.7 * (bi + 1) as f32 / bands.len() as f32);
    }
    // Variation amplifiée agrandie à la taille d'origine, ajoutée à chaque image.
    let frames = clip
        .frames
        .iter()
        .zip(added)
        .enumerate()
        .map(|(i, (f, add))| {
            let add = image::imageops::resize(&add, w, h, FilterType::Triangle);
            let mask = masks.and_then(|m| m.get(i)).filter(|m| m.dimensions() == (w, h));
            let mut out = f.image.as_ref().clone();
            for (j, (o, a)) in out.pixels_mut().zip(add.pixels()).enumerate() {
                // Part du sujet en ce point (1 sans masque).
                let m = mask.map_or(1.0, |m| m.as_raw()[j] as f32 / 255.0);
                let orig = [o[0] as f32, o[1] as f32, o[2] as f32];
                let amp: [f32; 3] = std::array::from_fn(|k| (orig[k] + a[k] * 255.0 * m).clamp(0.0, 255.0));
                let back: [f32; 3] = match outside {
                    Outside::Keep => orig,
                    Outside::Darken => orig.map(|v| v * 0.25),
                    Outside::Gray => [crate::filters::luma(orig[0], orig[1], orig[2]); 3],
                    Outside::Color(c) => c.map(|v| v as f32),
                };
                for k in 0..3 {
                    o[k] = (amp[k] * m + back[k] * (1.0 - m)).round().clamp(0.0, 255.0) as u8;
                }
            }
            Frame { image: Arc::new(out), delay_ms: f.delay_ms }
        })
        .collect();
    progress(1.0);
    Clip { frames }
}

fn to_float(img: &RgbaImage) -> Rgbf {
    Rgbf::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y);
        Rgb([p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0])
    })
}

/// Image réduite `level` fois de moitié.
fn down(img: &Rgbf, level: u32) -> Rgbf {
    let (w, h) = ((img.width() >> level).max(1), (img.height() >> level).max(1));
    image::imageops::resize(img, w, h, FilterType::Triangle)
}

/// Bande d'un niveau : couleur = image réduite (passe-bas) ; mouvement = détails propres à
/// ce niveau (niveau moins le suivant agrandi, pyramide de Laplace).
fn band(img: &Rgbf, level: u32, mode: Mode) -> Rgbf {
    let g = down(img, level);
    match mode {
        Mode::Color => g,
        Mode::Motion => {
            let coarse = image::imageops::resize(&down(img, level + 1), g.width(), g.height(), FilterType::Triangle);
            let mut out = g;
            for (o, c) in out.pixels_mut().zip(coarse.pixels()) {
                for k in 0..3 {
                    o[k] -= c[k];
                }
            }
            out
        }
    }
}

/// Filtre temporel idéal : pour chaque point et chaque canal, seules les fréquences entre
/// `low` et `high` Hz restent (transformée de Fourier de la série, puis inverse).
fn bandpass(series: &[Rgbf], fps: f32, low: f32, high: f32) -> Vec<Rgbf> {
    let n = series.len();
    let (w, h) = series[0].dimensions();
    let mut planner = rustfft::FftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let keep: Vec<bool> = (0..n)
        .map(|k| {
            // Fréquence du coefficient k (les deux moitiés du spectre sont symétriques).
            let f = k.min(n - k) as f32 * fps / n as f32;
            k != 0 && f >= low && f <= high
        })
        .collect();
    let mut out: Vec<Rgbf> = (0..n).map(|_| Rgbf::new(w, h)).collect();
    let mut buf = vec![Complex::new(0f32, 0f32); n];
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                for (t, b) in buf.iter_mut().enumerate() {
                    *b = Complex::new(series[t].get_pixel(x, y)[c], 0.0);
                }
                fwd.process(&mut buf);
                for (b, k) in buf.iter_mut().zip(&keep) {
                    if !k {
                        *b = Complex::new(0.0, 0.0);
                    }
                }
                inv.process(&mut buf);
                for (t, b) in buf.iter().enumerate() {
                    out[t].get_pixel_mut(x, y)[c] = b.re / n as f32;
                }
            }
        }
    }
    out
}

/// Spectre des variations du clip : puissance moyenne par fréquence (Hz), pour choisir la
/// bande à amplifier. Calculé sur une image très réduite (rapide).
pub fn motion_spectrum(clip: &Clip) -> Vec<(f32, f32)> {
    let n = clip.len();
    if n < 4 {
        return vec![];
    }
    let fps = clip.fps();
    let small: Vec<Vec<f32>> = clip
        .frames
        .iter()
        .map(|f| {
            let s = image::imageops::thumbnail(f.image.as_ref(), 48, 48);
            s.pixels().map(|p| crate::filters::luma(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0).collect()
        })
        .collect();
    let mut planner = rustfft::FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let mut power = vec![0f32; n / 2 + 1];
    let px = small[0].len();
    let mut buf = vec![Complex::new(0f32, 0f32); n];
    for i in 0..px {
        let mean = small.iter().map(|f| f[i]).sum::<f32>() / n as f32;
        for (t, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(small[t][i] - mean, 0.0);
        }
        fft.process(&mut buf);
        for (k, pw) in power.iter_mut().enumerate() {
            *pw += buf[k].norm_sqr();
        }
    }
    power.iter().enumerate().skip(1).map(|(k, &p)| (k as f32 * fps / n as f32, p / px as f32)).collect()
}

/// Fréquence la plus marquée du spectre dans `[low, high]` Hz et sa force (rapport au
/// niveau moyen de la bande).
pub fn dominant(spectrum: &[(f32, f32)], low: f32, high: f32) -> Option<(f32, f32)> {
    let band: Vec<&(f32, f32)> = spectrum.iter().filter(|(f, _)| *f >= low && *f <= high).collect();
    let mean = band.iter().map(|(_, p)| p).sum::<f32>() / band.len().max(1) as f32;
    let (f, p) = band.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    (mean > 0.0).then_some((*f, p / mean))
}

/// Pouls estimé (battements par minute) d'après la couleur du centre de l'image (le
/// visage doit y être, immobile et bien éclairé) : canal vert, fréquence dominante entre
/// 0,7 et 3,5 Hz. `None` si le clip est trop court (moins de 5 secondes) ou trop flou.
pub fn pulse_bpm(clip: &Clip) -> Option<(f32, f32)> {
    if clip.duration_ms() < 5000 {
        return None;
    }
    let fps = clip.fps();
    let greens: Vec<f32> = clip
        .frames
        .iter()
        .map(|f| {
            let (w, h) = f.image.dimensions();
            let (x0, y0, x1, y1) = (w / 4, h / 4, w * 3 / 4, h * 3 / 4);
            let mut sum = 0f64;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += f.image.get_pixel(x, y)[1] as f64;
                }
            }
            (sum / ((x1 - x0) * (y1 - y0)).max(1) as f64) as f32
        })
        .collect();
    let mean = greens.iter().sum::<f32>() / greens.len() as f32;
    // Complété par des zéros jusqu'à 4096 points : fréquence lue plus finement.
    let n = 4096.max(greens.len().next_power_of_two());
    let mut buf: Vec<Complex<f32>> = (0..n).map(|i| Complex::new(greens.get(i).map_or(0.0, |g| g - mean), 0.0)).collect();
    rustfft::FftPlanner::<f32>::new().plan_fft_forward(n).process(&mut buf);
    let spectrum: Vec<(f32, f32)> = (1..n / 2).map(|k| (k as f32 * fps / n as f32, buf[k].norm_sqr())).collect();
    let (f, strength) = dominant(&spectrum, 0.7, 3.5)?;
    (strength > 3.0).then_some((f * 60.0, strength))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// Clip dont la couleur du centre « bat » faiblement à `hz` (comme un pouls).
    fn pulsing(hz: f32, fps: f32, seconds: f32, amp: f32) -> Clip {
        let n = (fps * seconds) as usize;
        Clip {
            frames: (0..n)
                .map(|i| {
                    let t = i as f32 / fps;
                    let g = (128.0 + amp * (std::f32::consts::TAU * hz * t).sin()) as u8;
                    Frame { image: Arc::new(RgbaImage::from_pixel(32, 24, Rgba([120, g, 110, 255]))), delay_ms: (1000.0 / fps) as u32 }
                })
                .collect(),
        }
    }

    #[test]
    fn pulse_is_estimated() {
        // 72 battements par minute = 1,2 Hz, à peine visible (± 1 niveau de vert).
        let clip = pulsing(1.2, 25.0, 10.0, 1.5);
        let (bpm, _) = pulse_bpm(&clip).expect("pouls trouvé");
        assert!((bpm - 72.0).abs() < 4.0, "{bpm}");
        assert!(pulse_bpm(&pulsing(1.2, 25.0, 2.0, 1.5)).is_none(), "trop court");
    }

    #[test]
    fn colour_change_is_amplified_in_its_band_only() {
        // 1,25 Hz pendant 4 s : nombre entier de battements (pas d'effet de bord du filtre).
        let clip = pulsing(1.25, 25.0, 4.0, 3.0);
        let range = |c: &Clip| {
            let g: Vec<u8> = c.frames.iter().map(|f| f.image.get_pixel(16, 12)[1]).collect();
            g.iter().max().unwrap() - g.iter().min().unwrap()
        };
        let before = range(&clip);
        let out = magnify(&clip, &Params { amplify: 20.0, ..Params::PULSE }, &|_| {});
        assert_eq!(out.len(), clip.len());
        assert_eq!(out.size(), clip.size());
        assert!(range(&out) > before * 5, "amplifié : {} contre {}", range(&out), before);
        // Bande sans le battement (8 à 12 Hz) : bien moins d'effet (seules les petites
        // harmoniques dues à l'arrondi des couleurs y passent).
        let off = magnify(&clip, &Params { low_hz: 8.0, high_hz: 12.0, amplify: 20.0, ..Params::PULSE }, &|_| {});
        assert!(range(&off) * 3 < range(&out), "hors bande : {} contre {}", range(&off), range(&out));
    }

    #[test]
    fn small_motion_is_amplified_and_spectrum_shows_its_frequency() {
        // Bord vertical qui oscille de ± 0,5 pixel à 3 Hz (flou : sous-pixel).
        let (fps, hz) = (30.0f32, 3.0f32);
        let clip = Clip {
            frames: (0..90)
                .map(|i| {
                    let shift = 0.5 * (std::f32::consts::TAU * hz * i as f32 / fps).sin();
                    let img = RgbaImage::from_fn(64, 32, |x, _| {
                        let v = (((x as f32 - 32.0 - shift) * 0.5).tanh() * 100.0 + 128.0) as u8;
                        Rgba([v, v, v, 255])
                    });
                    Frame { image: Arc::new(img), delay_ms: 33 }
                })
                .collect(),
        };
        let spec = motion_spectrum(&clip);
        let (f, strength) = dominant(&spec, 0.5, 14.0).unwrap();
        assert!((f - 3.0).abs() < 0.6 && strength > 3.0, "pic à {f} Hz ({strength})");
        let swing = |c: &Clip| {
            let v: Vec<u8> = c.frames.iter().map(|fr| fr.image.get_pixel(32, 16)[0]).collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        let out = magnify(&clip, &Params { mode: Mode::Motion, low_hz: 2.0, high_hz: 4.0, amplify: 10.0, levels: 3, grayscale: false }, &|_| {});
        assert!(swing(&out) > swing(&clip) * 2, "mouvement amplifié : {} contre {}", swing(&out), swing(&clip));
    }

    #[test]
    fn amplification_stays_inside_the_subject_and_background_can_be_replaced() {
        let clip = pulsing(1.25, 25.0, 4.0, 3.0);
        let (w, h) = clip.size();
        // Sujet : moitié gauche de l'image.
        let mask = image::GrayImage::from_fn(w, h, |x, _| image::Luma([if x < w / 2 { 255 } else { 0 }]));
        let masks = vec![mask; clip.len()];
        let out = magnify_masked(&clip, &Params { amplify: 20.0, ..Params::PULSE }, Some(&masks), Outside::Color([0, 0, 255]), &|_| {});
        let range_at = |x: u32| {
            let g: Vec<u8> = out.frames.iter().map(|f| f.image.get_pixel(x, 12)[1]).collect();
            g.iter().max().unwrap() - g.iter().min().unwrap()
        };
        assert!(range_at(4) > 10, "sujet amplifié");
        assert_eq!(out.frames[5].image.get_pixel(w - 2, 12).0, [0, 0, 255, 255], "fond remplacé par la couleur");
    }

    #[test]
    fn grayscale_mode_renders_in_black_and_white() {
        let clip = pulsing(1.25, 25.0, 4.0, 3.0);
        let out = magnify(&clip, &Params { grayscale: true, ..Params::PULSE }, &|_| {});
        let p = out.frames[3].image.get_pixel(5, 5);
        assert!(p[0] == p[1] && p[1] == p[2], "gris : {p:?}");
    }
}
