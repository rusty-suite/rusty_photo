//! Export d'un clip au format choisi, sans programme extérieur :
//! - **GIF animé** : lisible partout, 256 couleurs par image ;
//! - **APNG** (PNG animé) : couleurs exactes, sans perte, lu par les navigateurs ;
//! - **AVI (MJPEG)** : vidéo lue par tous les lecteurs (VLC, Lecteur Windows, navigateurs
//!   via conversion…) ; chaque image est un JPEG, conteneur RIFF écrit ici ;
//! - **suite d'images** PNG ou JPEG numérotées, pour d'autres logiciels.

use super::Clip;
use std::io::Write;
use std::path::Path;

/// Formats d'export d'un clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Gif,
    Apng,
    Avi,
    PngFrames,
    JpegFrames,
}

impl Format {
    pub const ALL: [Format; 5] = [Format::Avi, Format::Gif, Format::Apng, Format::PngFrames, Format::JpegFrames];

    /// Clé de langue du nom affiché.
    pub fn key(self) -> &'static str {
        match self {
            Format::Gif => "vexport.gif",
            Format::Apng => "vexport.apng",
            Format::Avi => "vexport.avi",
            Format::PngFrames => "vexport.png_frames",
            Format::JpegFrames => "vexport.jpeg_frames",
        }
    }

    /// Extension du fichier ; `None` pour une suite d'images (on choisit un dossier).
    pub fn extension(self) -> Option<&'static str> {
        match self {
            Format::Gif => Some("gif"),
            Format::Apng => Some("png"),
            Format::Avi => Some("avi"),
            Format::PngFrames | Format::JpegFrames => None,
        }
    }
}

/// Qualité JPEG des images de l'AVI et des suites JPEG.
const JPEG_QUALITY: u8 = 90;

/// Exporte vers `path` (un fichier, ou un dossier pour les suites d'images). Renvoie le
/// nombre d'images écrites.
pub fn export(clip: &Clip, format: Format, path: &Path) -> Result<usize, String> {
    if clip.is_empty() {
        return Err("clip vide".into());
    }
    match format {
        Format::Gif => std::fs::write(path, super::encode_gif(clip)?).map_err(|e| e.to_string())?,
        Format::Apng => std::fs::write(path, apng(clip)?).map_err(|e| e.to_string())?,
        Format::Avi => std::fs::write(path, avi(clip)?).map_err(|e| e.to_string())?,
        Format::PngFrames => return super::export_sequence(clip, path, "frame"),
        Format::JpegFrames => {
            std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
            for (i, f) in clip.frames.iter().enumerate() {
                std::fs::write(path.join(format!("frame_{:04}.jpg", i + 1)), jpeg(&f.image)?).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(clip.len())
}

fn jpeg(img: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&rgb).map_err(|e| e.to_string())?;
    Ok(out)
}

/// PNG animé : chaque image avec sa propre durée, boucle infinie.
pub fn apng(clip: &Clip) -> Result<Vec<u8>, String> {
    let (w, h) = clip.size();
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_animated(clip.len() as u32, 0).map_err(|e| e.to_string())?;
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        for f in &clip.frames {
            writer.set_frame_delay(f.delay_ms.min(u16::MAX as u32) as u16, 1000).map_err(|e| e.to_string())?;
            writer.write_image_data(f.image.as_raw()).map_err(|e| e.to_string())?;
        }
        writer.finish().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Bloc RIFF : identifiant, taille, données (complétées à un nombre pair d'octets).
fn chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

fn list(id: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut body = id.to_vec();
    body.extend_from_slice(content);
    let mut out = Vec::new();
    chunk(&mut out, b"LIST", &body);
    out
}

fn le32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// AVI à flux MJPEG (une image JPEG par trame) : en-têtes `avih`, `strh`, `strf`, données
/// `movi` et index `idx1`, selon la spécification AVI de Microsoft.
pub fn avi(clip: &Clip) -> Result<Vec<u8>, String> {
    let (w, h) = clip.size();
    // Cadence moyenne en millièmes d'image/s (dwRate / dwScale) pour garder les cadences
    // non entières (29,97 images/s).
    let fps_milli = (clip.fps() * 1000.0).round().max(1.0) as u32;
    let frames: Vec<Vec<u8>> = clip.frames.iter().map(|f| jpeg(&f.image)).collect::<Result<_, _>>()?;
    let max_frame = frames.iter().map(|f| f.len()).max().unwrap_or(0) as u32;
    let n = frames.len() as u32;

    let mut avih = Vec::new();
    le32(&mut avih, (1_000_000_000u64 / fps_milli as u64) as u32); // µs par image
    le32(&mut avih, max_frame.saturating_mul(fps_milli / 1000 + 1)); // débit max
    le32(&mut avih, 0); // granularité
    le32(&mut avih, 0x10); // AVIF_HASINDEX
    le32(&mut avih, n);
    le32(&mut avih, 0); // images initiales
    le32(&mut avih, 1); // flux
    le32(&mut avih, max_frame + 8);
    le32(&mut avih, w);
    le32(&mut avih, h);
    avih.extend_from_slice(&[0u8; 16]); // réservé

    let mut strh = Vec::new();
    strh.extend_from_slice(b"vids");
    strh.extend_from_slice(b"MJPG");
    le32(&mut strh, 0); // options
    le32(&mut strh, 0); // priorité + langue
    le32(&mut strh, 0); // images initiales
    le32(&mut strh, 1000); // dwScale
    le32(&mut strh, fps_milli); // dwRate
    le32(&mut strh, 0); // début
    le32(&mut strh, n); // longueur
    le32(&mut strh, max_frame + 8);
    le32(&mut strh, u32::MAX); // qualité par défaut
    le32(&mut strh, 0); // taille d'échantillon
    strh.extend_from_slice(&0u16.to_le_bytes());
    strh.extend_from_slice(&0u16.to_le_bytes());
    strh.extend_from_slice(&(w as u16).to_le_bytes());
    strh.extend_from_slice(&(h as u16).to_le_bytes());

    // BITMAPINFOHEADER du flux MJPEG.
    let mut strf = Vec::new();
    le32(&mut strf, 40);
    le32(&mut strf, w);
    le32(&mut strf, h);
    strf.extend_from_slice(&1u16.to_le_bytes()); // plans
    strf.extend_from_slice(&24u16.to_le_bytes()); // bits par pixel
    strf.extend_from_slice(b"MJPG");
    le32(&mut strf, w * h * 3);
    strf.extend_from_slice(&[0u8; 16]);

    let mut strl_content = Vec::new();
    chunk(&mut strl_content, b"strh", &strh);
    chunk(&mut strl_content, b"strf", &strf);
    let mut hdrl_content = Vec::new();
    chunk(&mut hdrl_content, b"avih", &avih);
    hdrl_content.extend(list(b"strl", &strl_content));
    let hdrl = list(b"hdrl", &hdrl_content);

    // Données : un bloc « 00dc » par image ; l'index note leur position depuis « movi ».
    let mut movi_content = Vec::new();
    let mut idx = Vec::new();
    for f in &frames {
        let offset = 4 + movi_content.len() as u32; // après l'identifiant « movi »
        chunk(&mut movi_content, b"00dc", f);
        idx.extend_from_slice(b"00dc");
        le32(&mut idx, 0x10); // AVIIF_KEYFRAME
        le32(&mut idx, offset);
        le32(&mut idx, f.len() as u32);
    }
    let movi = list(b"movi", &movi_content);

    let mut body = b"AVI ".to_vec();
    body.extend(hdrl);
    body.extend(movi);
    chunk(&mut body, b"idx1", &idx);
    let mut out = Vec::new();
    out.write_all(b"RIFF").map_err(|e| e.to_string())?;
    out.write_all(&(body.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    out.extend(body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::{Clip, Frame};
    use std::sync::Arc;

    fn clip(n: usize) -> Clip {
        Clip {
            frames: (0..n)
                .map(|i| Frame { image: Arc::new(image::RgbaImage::from_fn(48, 32, |x, y| image::Rgba([(x * 5) as u8, (y * 7 + i as u32 * 20) as u8, 90, 255]))), delay_ms: 40 })
                .collect(),
        }
    }

    #[test]
    fn apng_round_trip_keeps_frames_timing_and_exact_colours() {
        let c = clip(5);
        let back = crate::video::decode(&apng(&c).unwrap(), "png").unwrap();
        assert_eq!(back.len(), 5);
        assert_eq!(back.frames[2].delay_ms, 40);
        assert_eq!(back.frames[3].image.as_raw(), c.frames[3].image.as_raw(), "sans perte");
    }

    #[test]
    fn avi_has_the_riff_structure_and_one_jpeg_per_frame() {
        let c = clip(6);
        let a = avi(&c).unwrap();
        assert_eq!(&a[0..4], b"RIFF");
        assert_eq!(&a[8..12], b"AVI ");
        assert_eq!(u32::from_le_bytes(a[4..8].try_into().unwrap()) as usize, a.len() - 8, "taille RIFF exacte");
        // Index : 6 entrées, chacune pointe sur un JPEG (FF D8) dans « movi ».
        let movi = a.windows(4).position(|w| w == b"movi").unwrap();
        let idx = a.windows(4).rposition(|w| w == b"idx1").unwrap();
        let entries = u32::from_le_bytes(a[idx + 4..idx + 8].try_into().unwrap()) as usize / 16;
        assert_eq!(entries, 6);
        for e in 0..entries {
            let base = idx + 8 + e * 16;
            let off = u32::from_le_bytes(a[base + 8..base + 12].try_into().unwrap()) as usize;
            let data = movi + off + 8;
            assert_eq!(&a[movi + off..movi + off + 4], b"00dc");
            assert_eq!(&a[data..data + 2], &[0xFF, 0xD8], "image {e} : JPEG");
        }
    }

    /// Le fichier AVI relu par FFmpeg (à lancer à la main, comme la lecture des vidéos :
    /// `RUSTY_PHOTO_FFMPEG_DATA=<dossier contenant ffmpeg-8.1>`).
    #[test]
    #[ignore]
    fn ffmpeg_reads_the_exported_avi() {
        let data = std::path::PathBuf::from(std::env::var("RUSTY_PHOTO_FFMPEG_DATA").expect("dossier de données"));
        let file = std::env::temp_dir().join(format!("rusty_photo_export_{}.avi", std::process::id()));
        let c = clip(12);
        std::fs::write(&file, avi(&c).unwrap()).unwrap();
        let v = crate::video::ffmpeg::open(&data, &file, 640, &|_| {}).expect("AVI lu par FFmpeg");
        assert_eq!(v.clip.len(), 12);
        assert_eq!(v.clip.size(), (48, 32));
        assert!((v.clip.fps() - 25.0).abs() < 0.5, "cadence : {}", v.clip.fps());
        let _ = std::fs::remove_file(file);
    }
}
