//! Images animées et vidéos : une suite d'images (`Clip`) avec leur durée.
//!
//! - `mod.rs` : le clip, la lecture des formats animés (GIF, APNG, WebP animé, suite
//!   d'images numérotées) et l'export (GIF animé, suite de PNG) ;
//! - `magnify` : amplification de mouvements et de couleurs invisibles à l'œil
//!   (méthode eulérienne : filtre temporel par fréquence, puis amplification) et
//!   estimation du pouls ;
//! - `analysis` : enquête image par image (mouvement, images dupliquées ou manquantes,
//!   coupures, régularité du rythme).

pub mod analysis;
pub mod export;
pub mod ffmpeg;
pub mod isolate;
pub mod magnify;
pub mod presets;
pub mod pulse;
pub mod track;

use image::{AnimationDecoder, RgbaImage};
use std::path::Path;
use std::sync::Arc;

/// Une image du clip et sa durée d'affichage.
#[derive(Clone)]
pub struct Frame {
    pub image: Arc<RgbaImage>,
    pub delay_ms: u32,
}

/// Suite d'images de même taille.
#[derive(Clone, Default)]
pub struct Clip {
    pub frames: Vec<Frame>,
}

/// Durée par défaut d'une image sans durée connue (25 images par seconde).
pub const DEFAULT_DELAY_MS: u32 = 40;

impl Clip {
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn size(&self) -> (u32, u32) {
        self.frames.first().map_or((0, 0), |f| f.image.dimensions())
    }

    /// Durée totale (millisecondes).
    pub fn duration_ms(&self) -> u64 {
        self.frames.iter().map(|f| f.delay_ms as u64).sum()
    }

    /// Cadence moyenne (images par seconde).
    pub fn fps(&self) -> f32 {
        let d = self.duration_ms();
        if d == 0 {
            return 1000.0 / DEFAULT_DELAY_MS as f32;
        }
        self.len() as f32 * 1000.0 / d as f32
    }

    /// Image affichée à l'instant `t_ms` (boucle à la fin) ; tests seulement, la lecture passe
    /// par `frame_at_in`.
    #[cfg(test)]
    pub fn frame_at(&self, t_ms: u64) -> usize {
        self.frame_at_in(0, self.len().saturating_sub(1), 0, t_ms)
    }

    /// Image à l'instant `elapsed_ms` d'une lecture en boucle du passage `start..=end`,
    /// commencée à l'image `from` (chaque image garde sa durée).
    pub fn frame_at_in(&self, start: usize, end: usize, from: usize, elapsed_ms: u64) -> usize {
        if self.is_empty() {
            return 0;
        }
        let end = end.min(self.len() - 1);
        let start = start.min(end);
        let span = &self.frames[start..=end];
        let total: u64 = span.iter().map(|f| f.delay_ms as u64).sum::<u64>().max(1);
        let offset: u64 = span[..from.clamp(start, end) - start].iter().map(|f| f.delay_ms as u64).sum();
        let mut t = (offset + elapsed_ms) % total;
        for (i, f) in span.iter().enumerate() {
            if t < f.delay_ms as u64 {
                return start + i;
            }
            t -= f.delay_ms as u64;
        }
        end
    }

    /// Garde les images `start..=end` (couper le début et la fin).
    pub fn trim(&mut self, start: usize, end: usize) {
        if self.is_empty() || start > end {
            return;
        }
        let end = end.min(self.len() - 1);
        self.frames = self.frames[start.min(end)..=end].to_vec();
    }

    /// Change la vitesse : durées multipliées par `1 / speed`.
    pub fn set_speed(&mut self, speed: f32) {
        let k = 1.0 / speed.clamp(0.05, 20.0);
        for f in &mut self.frames {
            f.delay_ms = ((f.delay_ms as f32 * k).round() as u32).max(1);
        }
    }

    pub fn reverse(&mut self) {
        self.frames.reverse();
    }

    /// Tourne toutes les images d'un quart de tour (`quarters` : 1 = 90° à droite, 2 = 180°,
    /// 3 = 90° à gauche).
    pub fn rotate(&mut self, quarters: u8) {
        for f in &mut self.frames {
            let img = f.image.as_ref();
            f.image = Arc::new(match quarters % 4 {
                1 => image::imageops::rotate90(img),
                2 => image::imageops::rotate180(img),
                3 => image::imageops::rotate270(img),
                _ => continue,
            });
        }
    }

    /// Miroir horizontal (gauche-droite) ou vertical (haut-bas) de toutes les images.
    pub fn flip(&mut self, horizontal: bool) {
        for f in &mut self.frames {
            f.image = Arc::new(if horizontal { image::imageops::flip_horizontal(f.image.as_ref()) } else { image::imageops::flip_vertical(f.image.as_ref()) });
        }
    }

    /// Copie des images `start..=end` (un passage), sans toucher au clip.
    pub fn slice(&self, start: usize, end: usize) -> Clip {
        if self.is_empty() {
            return Clip::default();
        }
        let end = end.min(self.len() - 1);
        Clip { frames: self.frames[start.min(end)..=end].to_vec() }
    }

    /// Ajoute un autre clip à la suite ; ses images sont mises à la taille de ce clip.
    pub fn append(&mut self, other: Clip) {
        let (w, h) = self.size();
        for f in other.frames {
            let image = if self.is_empty() || f.image.dimensions() == (w, h) { f.image } else { Arc::new(image::imageops::resize(f.image.as_ref(), w, h, image::imageops::FilterType::Triangle)) };
            self.frames.push(Frame { image, delay_ms: f.delay_ms });
        }
    }
}

/// Extensions lues comme images animées (une image fixe donne un clip d'une image).
pub const ANIMATED_EXTENSIONS: &[&str] = &["gif", "png", "apng", "webp"];

/// Lit une image animée. Erreur lisible si le format n'est pas pris en charge.
pub fn open(path: &Path) -> Result<Clip, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    decode(&bytes, &ext)
}

/// Décode des octets d'image animée (`ext` sert d'indice quand la signature manque).
pub fn decode(bytes: &[u8], ext: &str) -> Result<Clip, String> {
    let cursor = std::io::Cursor::new(bytes);
    let frames = if bytes.starts_with(b"GIF8") {
        image::codecs::gif::GifDecoder::new(cursor).map_err(|e| e.to_string())?.into_frames()
    } else if bytes.starts_with(b"\x89PNG") {
        let dec = image::codecs::png::PngDecoder::new(cursor).map_err(|e| e.to_string())?;
        if dec.is_apng().map_err(|e| e.to_string())? {
            dec.apng().map_err(|e| e.to_string())?.into_frames()
        } else {
            return still(bytes);
        }
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let dec = image::codecs::webp::WebPDecoder::new(cursor).map_err(|e| e.to_string())?;
        if dec.has_animation() {
            dec.into_frames()
        } else {
            return still(bytes);
        }
    } else if ANIMATED_EXTENSIONS.contains(&ext) {
        return Err("format animé illisible".into());
    } else {
        return still(bytes);
    };
    let mut clip = Clip::default();
    for f in frames {
        let f = f.map_err(|e| e.to_string())?;
        let (n, d) = f.delay().numer_denom_ms();
        let delay = if d == 0 { DEFAULT_DELAY_MS } else { (n / d).max(1) };
        // Les navigateurs affichent les durées < 20 ms à 100 ms : même convention.
        let delay = if delay < 20 { 100 } else { delay };
        clip.frames.push(Frame { image: Arc::new(f.into_buffer()), delay_ms: delay });
    }
    if clip.is_empty() {
        return Err("aucune image".into());
    }
    Ok(clip)
}

/// Image fixe : clip d'une seule image.
fn still(bytes: &[u8]) -> Result<Clip, String> {
    let img = crate::io::decode(bytes)?;
    Ok(Clip { frames: vec![Frame { image: Arc::new(img), delay_ms: DEFAULT_DELAY_MS }] })
}

/// Suite d'images d'un dossier (triées par nom : image001.png, image002.png…), même
/// taille ; `fps` donne la durée de chaque image.
pub fn open_sequence(files: &[std::path::PathBuf], fps: f32) -> Result<Clip, String> {
    let mut files = files.to_vec();
    files.sort();
    let delay = (1000.0 / fps.clamp(0.1, 240.0)).round() as u32;
    let mut clip = Clip::default();
    for f in &files {
        let img = crate::io::decode(&std::fs::read(f).map_err(|e| e.to_string())?)?;
        if clip.frames.first().is_some_and(|first| first.image.dimensions() != img.dimensions()) {
            return Err(format!("{} : taille différente des autres images", f.display()));
        }
        clip.frames.push(Frame { image: Arc::new(img), delay_ms: delay });
    }
    if clip.is_empty() {
        return Err("aucune image".into());
    }
    Ok(clip)
}

/// GIF animé (boucle infinie). Le GIF n'a que 256 couleurs par image : les dégradés
/// fins perdent en précision.
pub fn encode_gif(clip: &Clip) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new_with_speed(&mut out, 10);
        enc.set_repeat(image::codecs::gif::Repeat::Infinite).map_err(|e| e.to_string())?;
        for f in &clip.frames {
            let delay = image::Delay::from_numer_denom_ms(f.delay_ms, 1);
            enc.encode_frame(image::Frame::from_parts(f.image.as_ref().clone(), 0, 0, delay)).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

/// Suite de PNG numérotés dans `dir` (`prefix_0001.png`…). Renvoie le nombre écrit.
pub fn export_sequence(clip: &Clip, dir: &Path, prefix: &str) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (i, f) in clip.frames.iter().enumerate() {
        f.image.save(dir.join(format!("{prefix}_{:04}.png", i + 1))).map_err(|e| e.to_string())?;
    }
    Ok(clip.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    pub(crate) fn moving_square(n: usize, w: u32, h: u32) -> Clip {
        Clip {
            frames: (0..n)
                .map(|i| {
                    let img = RgbaImage::from_fn(w, h, |x, y| if (x as usize).abs_diff(5 + i * 2) < 3 && y.abs_diff(h / 2) < 3 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 0, 0, 255]) });
                    Frame { image: Arc::new(img), delay_ms: 50 }
                })
                .collect(),
        }
    }

    #[test]
    fn gif_round_trip_keeps_frames_and_timing() {
        let clip = moving_square(6, 40, 20);
        let gif = encode_gif(&clip).unwrap();
        let back = decode(&gif, "gif").unwrap();
        assert_eq!(back.len(), 6);
        assert_eq!(back.size(), (40, 20));
        assert_eq!(back.frames[0].delay_ms, 50);
        assert!((back.fps() - 20.0).abs() < 0.01);
        assert_eq!(back.frame_at(0), 0);
        assert_eq!(back.frame_at(120), 2);
        assert_eq!(back.frame_at(300 + 60), 1, "boucle");
    }

    #[test]
    fn still_image_is_a_one_frame_clip() {
        let mut png = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(4, 4, Rgba([1, 2, 3, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let clip = decode(&png.into_inner(), "png").unwrap();
        assert_eq!(clip.len(), 1);
    }

    #[test]
    fn rotation_flip_and_slice() {
        let mut c = moving_square(4, 40, 20);
        let first = c.frames[0].image.get_pixel(0, 0).0;
        c.rotate(1);
        assert_eq!(c.size(), (20, 40), "quart de tour : largeur et hauteur échangées");
        assert_eq!(c.frames[0].image.get_pixel(19, 0).0, first, "coin haut-gauche → haut-droit");
        c.rotate(3);
        assert_eq!(c.size(), (40, 20), "retour à l'orientation d'origine");
        c.flip(true);
        assert_eq!(c.frames[0].image.get_pixel(39, 0).0, first);
        let s = c.slice(1, 2);
        assert_eq!(s.len(), 2);
        assert_eq!(c.len(), 4, "le clip d'origine reste entier");
    }

    #[test]
    fn append_resizes_to_the_first_clip() {
        let mut a = moving_square(3, 40, 20);
        a.append(moving_square(2, 80, 40));
        assert_eq!(a.len(), 5);
        assert!(a.frames.iter().all(|f| f.image.dimensions() == (40, 20)));
    }

    #[test]
    fn trim_speed_and_reverse() {
        let mut clip = moving_square(10, 30, 10);
        clip.trim(2, 6);
        assert_eq!(clip.len(), 5);
        clip.set_speed(2.0);
        assert_eq!(clip.frames[0].delay_ms, 25);
        let first = clip.frames[0].image.clone();
        clip.reverse();
        assert!(Arc::ptr_eq(&clip.frames[4].image, &first));
        clip.trim(4, 1); // bornes inversées : aucun effet
        assert_eq!(clip.len(), 5);
    }

    #[test]
    fn sequence_export_and_import() {
        let dir = std::env::temp_dir().join(format!("rusty_photo_seq_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let clip = moving_square(4, 16, 8);
        assert_eq!(export_sequence(&clip, &dir, "frame").unwrap(), 4);
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        let back = open_sequence(&files, 10.0).unwrap();
        assert_eq!(back.len(), 4);
        assert_eq!(back.frames[0].delay_ms, 100);
        let _ = std::fs::remove_dir_all(dir);
    }
}
