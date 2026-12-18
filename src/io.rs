//! Ouverture et export des images.
//!
//! Lecture : tous les formats que la bibliothèque `image` lit en pur Rust (PNG, JPEG, GIF,
//! BMP, ICO, TIFF, WebP, TGA, QOI, PNM, DDS, HDR, OpenEXR, Farbfeld), le format reconnu
//! d'après le contenu et non l'extension ; SVG rendu en image ; projet `.rphoto` (calques).
//! Écriture : PNG, JPEG (qualité réglable), WebP (sans perte), AVIF (écriture seulement :
//! la lecture demanderait une bibliothèque C), GIF, BMP, TIFF, ICO,
//! TGA, QOI, PNM, SVG (formes vectorielles gardées, calques d'image intégrés) et projet.

use crate::doc::{Content, Document};
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::io::Cursor;
use std::path::Path;

/// Plus grand côté accepté pour un SVG rendu (au-delà, réduit).
const SVG_MAX: f32 = 8192.0;

/// Format d'export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    Png,
    Jpeg { quality: u8 },
    WebP,
    Avif,
    Gif,
    Bmp,
    Tiff,
    Ico,
    Tga,
    Qoi,
    Pnm,
    Svg,
    Project,
}

impl Export {
    pub const ALL: [Export; 13] = [
        Export::Png,
        Export::Jpeg { quality: 90 },
        Export::WebP,
        Export::Avif,
        Export::Gif,
        Export::Bmp,
        Export::Tiff,
        Export::Ico,
        Export::Tga,
        Export::Qoi,
        Export::Pnm,
        Export::Svg,
        Export::Project,
    ];

    pub fn extension(self) -> &'static str {
        match self {
            Export::Png => "png",
            Export::Jpeg { .. } => "jpg",
            Export::WebP => "webp",
            Export::Avif => "avif",
            Export::Gif => "gif",
            Export::Bmp => "bmp",
            Export::Tiff => "tiff",
            Export::Ico => "ico",
            Export::Tga => "tga",
            Export::Qoi => "qoi",
            Export::Pnm => "ppm",
            Export::Svg => "svg",
            Export::Project => crate::project::EXTENSION,
        }
    }

    /// Nom montré à l'utilisateur.
    pub fn label(self) -> &'static str {
        match self {
            Export::Png => "PNG",
            Export::Jpeg { .. } => "JPEG",
            Export::WebP => "WebP",
            Export::Avif => "AVIF",
            Export::Gif => "GIF",
            Export::Bmp => "BMP",
            Export::Tiff => "TIFF",
            Export::Ico => "ICO",
            Export::Tga => "TGA",
            Export::Qoi => "QOI",
            Export::Pnm => "PNM (PPM)",
            Export::Svg => "SVG",
            Export::Project => "Rusty Photo (.rphoto)",
        }
    }

    /// Le format garde-t-il la transparence ?
    pub fn keeps_alpha(self) -> bool {
        !matches!(self, Export::Jpeg { .. } | Export::Bmp | Export::Pnm)
    }

    /// Format d'après l'extension d'un nom de fichier.
    #[cfg(test)]
    pub fn from_path(path: &Path) -> Option<Export> {
        let ext = path.extension()?.to_string_lossy().to_lowercase();
        Some(match ext.as_str() {
            "jpg" | "jpeg" | "jpe" | "jfif" => Export::Jpeg { quality: 90 },
            "tif" => Export::Tiff,
            "pbm" | "pgm" | "pnm" => Export::Pnm,
            e => *Export::ALL.iter().find(|f| f.extension() == e)?,
        })
    }
}

/// Extensions ouvrables (boîte de dialogue « Ouvrir »).
pub const OPEN_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jpe", "jfif", "gif", "bmp", "ico", "tif", "tiff", "webp", "tga", "qoi", "pbm", "pgm", "ppm", "pnm", "pam", "dds", "hdr", "exr", "ff", "svg", "rphoto",
];

/// Ouvre un fichier : document d'un calque (image) ou projet complet.
pub fn open(path: &Path) -> Result<Document, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Image".into());
    if ext == crate::project::EXTENSION {
        return crate::project::load(path);
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if ext == "svg" || ext == "svgz" {
        return Ok(Document::from_image(svg_to_image(&bytes)?, &name));
    }
    Ok(Document::from_image(decode_hinted(&bytes, image::ImageFormat::from_extension(&ext))?, &name))
}

/// Décode une image, format reconnu d'après son contenu (sans la limite de mémoire par
/// défaut : une photo ou un scan très grand est accepté).
pub fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    decode_hinted(bytes, None)
}

/// Comme `decode`, avec le format tiré de l'extension quand le contenu ne suffit pas à le
/// reconnaître (TGA n'a pas de signature en tête de fichier).
pub fn decode_hinted(bytes: &[u8], hint: Option<ImageFormat>) -> Result<RgbaImage, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    if reader.format().is_none() {
        if let Some(f) = hint {
            reader.set_format(f);
        }
    }
    reader.no_limits();
    Ok(reader.decode().map_err(|e| e.to_string())?.to_rgba8())
}

/// SVG rendu à sa taille propre (réduit si un côté dépasse `SVG_MAX`).
pub fn svg_to_image(bytes: &[u8]) -> Result<RgbaImage, String> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(bytes, &opt).map_err(|e| e.to_string())?;
    let size = tree.size();
    let k = (SVG_MAX / size.width().max(size.height())).min(1.0);
    let (w, h) = ((size.width() * k).ceil().max(1.0) as u32, (size.height() * k).ceil().max(1.0) as u32);
    let mut pm = tiny_skia::Pixmap::new(w, h).ok_or("SVG vide")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pm.as_mut());
    Ok(crate::vector::pixmap_to_image(&pm))
}

/// Image aplatie sur fond blanc (formats sans transparence).
fn on_white(img: &RgbaImage) -> RgbaImage {
    let mut out = RgbaImage::from_pixel(img.width(), img.height(), image::Rgba([255, 255, 255, 255]));
    crate::doc::blend_onto(&mut out, img, 0, 0, 1.0, crate::doc::Blend::Normal);
    out
}

/// Encode l'image finale du document dans le format voulu.
pub fn encode(doc: &Document, format: Export) -> Result<Vec<u8>, String> {
    if format == Export::Svg {
        return Ok(to_svg(doc)?.into_bytes());
    }
    if format == Export::Project {
        return crate::project::to_bytes(doc);
    }
    let img = doc.composite();
    let img = if format.keeps_alpha() { img } else { on_white(&img) };
    let mut out = Cursor::new(Vec::new());
    let err = |e: image::ImageError| e.to_string();
    match format {
        Export::Jpeg { quality } => {
            let rgb = DynamicImage::ImageRgba8(img).to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).encode_image(&rgb).map_err(err)?;
        }
        Export::Ico => {
            // Une icône fait 256 pixels de côté au plus.
            let small = if img.width() > 256 || img.height() > 256 { DynamicImage::ImageRgba8(img).thumbnail(256, 256).to_rgba8() } else { img };
            small.write_to(&mut out, ImageFormat::Ico).map_err(err)?;
        }
        Export::Pnm | Export::Bmp => DynamicImage::ImageRgba8(img).to_rgb8().write_to(&mut out, image_format(format)).map_err(err)?,
        f => img.write_to(&mut out, image_format(f)).map_err(err)?,
    }
    Ok(out.into_inner())
}

fn image_format(f: Export) -> ImageFormat {
    match f {
        Export::Png => ImageFormat::Png,
        Export::Jpeg { .. } => ImageFormat::Jpeg,
        Export::WebP => ImageFormat::WebP,
        Export::Avif => ImageFormat::Avif,
        Export::Gif => ImageFormat::Gif,
        Export::Bmp => ImageFormat::Bmp,
        Export::Tiff => ImageFormat::Tiff,
        Export::Ico => ImageFormat::Ico,
        Export::Tga => ImageFormat::Tga,
        Export::Qoi => ImageFormat::Qoi,
        Export::Pnm => ImageFormat::Pnm,
        Export::Svg | Export::Project => ImageFormat::Png,
    }
}

/// Enregistre (écriture dans un fichier temporaire puis renommage : jamais de fichier
/// à moitié écrit si le programme s'arrête).
pub fn save(doc: &Document, path: &Path, format: Export) -> Result<(), String> {
    let bytes = encode(doc, format)?;
    let tmp = path.with_extension("rphoto-tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Document en SVG : chaque calque visible, du fond vers le dessus ; formes en éléments
/// vectoriels, images en PNG intégré.
pub fn to_svg(doc: &Document) -> Result<String, String> {
    let mut body = String::new();
    for l in doc.layers.iter().filter(|l| l.visible) {
        body.push_str(&format!("<g opacity=\"{}\">\n", l.opacity));
        match &l.content {
            Content::Raster(img) => {
                let mut png = Cursor::new(Vec::new());
                img.write_to(&mut png, ImageFormat::Png).map_err(|e| e.to_string())?;
                body.push_str(&format!(
                    "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" href=\"data:image/png;base64,{}\"/>\n",
                    l.x,
                    l.y,
                    img.width(),
                    img.height(),
                    base64(&png.into_inner())
                ));
            }
            Content::Vector(shapes) => body.push_str(&crate::vector::to_svg(shapes, l.x as f32, l.y as f32)),
        }
        body.push_str("</g>\n");
    }
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n{body}</svg>\n",
        w = doc.width,
        h = doc.height
    ))
}

/// Base64 standard (données intégrées au SVG).
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Layer;
    use crate::vector::{Shape, ShapeKind};

    fn sample() -> Document {
        let mut d = Document::blank(40, 30, image::Rgba([0, 128, 255, 255]), "Fond");
        let mut v = Layer::vector("Formes");
        if let Content::Vector(s) = &mut v.content {
            let mut e = Shape::new(ShapeKind::Ellipse { w: 10.0, h: 10.0 }, 5.0, 5.0);
            e.fill = Some([255, 0, 0, 255]);
            s.push(e);
        }
        d.layers.push(v);
        d
    }

    #[test]
    fn every_raster_format_round_trips() {
        let d = sample();
        for f in Export::ALL.into_iter().filter(|f| !matches!(f, Export::Svg | Export::Project)) {
            let bytes = encode(&d, f).unwrap_or_else(|e| panic!("{}: {e}", f.label()));
            // AVIF : écriture seulement (la lecture demanderait une bibliothèque C).
            if f == Export::Avif {
                assert_eq!(&bytes[4..8], b"ftyp", "fichier AVIF valide");
                continue;
            }
            let back = decode_hinted(&bytes, Some(image_format(f))).unwrap_or_else(|e| panic!("{} relu : {e}", f.label()));
            assert_eq!(back.dimensions(), (40, 30), "{}", f.label());
            // Couleur du fond retrouvée (formats avec perte : à quelques unités près).
            let p = back.get_pixel(35, 25);
            assert!(p[2] > 200 && p[0] < 40, "{} : {:?}", f.label(), p);
        }
    }

    #[test]
    fn jpeg_flattens_transparency_on_white() {
        let d = Document::blank(4, 4, image::Rgba([0, 0, 0, 0]), "Vide");
        let back = decode(&encode(&d, Export::Jpeg { quality: 95 }).unwrap()).unwrap();
        assert!(back.get_pixel(1, 1)[0] > 245);
    }

    #[test]
    fn svg_export_is_readable_again() {
        let svg = to_svg(&sample()).unwrap();
        assert!(svg.contains("<ellipse") && svg.contains("data:image/png;base64,"));
        let img = svg_to_image(svg.as_bytes()).unwrap();
        assert_eq!(img.dimensions(), (40, 30));
        assert!(img.get_pixel(10, 10)[0] > 200, "ellipse rouge rendue");
    }

    #[test]
    fn formats_from_extension() {
        assert_eq!(Export::from_path(Path::new("a.JPEG")), Some(Export::Jpeg { quality: 90 }));
        assert_eq!(Export::from_path(Path::new("a.tif")), Some(Export::Tiff));
        assert_eq!(Export::from_path(Path::new("a.rphoto")), Some(Export::Project));
        assert_eq!(Export::from_path(Path::new("a.xyz")), None);
    }

    #[test]
    fn base64_matches_reference() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
