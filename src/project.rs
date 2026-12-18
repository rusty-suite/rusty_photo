//! Projet `.rphoto` : le document avec tous ses calques, pour reprendre le travail plus
//! tard. Archive ZIP : `document.json` (taille, calques, positions, opacités, modes,
//! formes vectorielles) et `layers/<n>.png` (pixels de chaque calque d'image, sans perte).

use crate::doc::{Blend, Content, Document, Layer};
use crate::vector::Shape;
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;

pub const EXTENSION: &str = "rphoto";
/// Version du format (lecture des projets d'une version future refusée proprement).
const FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Meta {
    format: u32,
    width: u32,
    height: u32,
    layers: Vec<LayerMeta>,
}

#[derive(Serialize, Deserialize)]
struct LayerMeta {
    name: String,
    visible: bool,
    opacity: f32,
    blend: Blend,
    x: i32,
    y: i32,
    /// Calque d'image : nom du PNG dans l'archive ; calque vectoriel : ses formes.
    png: Option<String>,
    shapes: Option<Vec<Shape>>,
}

pub fn to_bytes(doc: &Document) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut layers = Vec::new();
    for (i, l) in doc.layers.iter().enumerate() {
        let (png, shapes) = match &l.content {
            Content::Raster(img) => {
                let name = format!("layers/{i}.png");
                let mut buf = Cursor::new(Vec::new());
                img.write_to(&mut buf, image::ImageFormat::Png).map_err(|e| e.to_string())?;
                zip.start_file(&name, opts).map_err(|e| e.to_string())?;
                zip.write_all(&buf.into_inner()).map_err(|e| e.to_string())?;
                (Some(name), None)
            }
            Content::Vector(shapes) => (None, Some(shapes.clone())),
        };
        layers.push(LayerMeta { name: l.name.clone(), visible: l.visible, opacity: l.opacity, blend: l.blend, x: l.x, y: l.y, png, shapes });
    }
    let meta = Meta { format: FORMAT, width: doc.width, height: doc.height, layers };
    zip.start_file("document.json", opts).map_err(|e| e.to_string())?;
    zip.write_all(serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?.as_bytes()).map_err(|e| e.to_string())?;
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

pub fn from_bytes(bytes: &[u8]) -> Result<Document, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut text = String::new();
    zip.by_name("document.json").map_err(|e| e.to_string())?.read_to_string(&mut text).map_err(|e| e.to_string())?;
    let meta: Meta = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if meta.format > FORMAT {
        return Err(format!("projet d'une version plus récente (format {})", meta.format));
    }
    let mut layers = Vec::new();
    for m in meta.layers {
        let content = match (m.png, m.shapes) {
            (Some(name), _) => {
                let mut data = Vec::new();
                zip.by_name(&name).map_err(|e| e.to_string())?.read_to_end(&mut data).map_err(|e| e.to_string())?;
                Content::Raster(Arc::new(crate::io::decode(&data)?))
            }
            (None, shapes) => Content::Vector(shapes.unwrap_or_default()),
        };
        layers.push(Layer { id: crate::doc::next_id(), name: m.name, visible: m.visible, opacity: m.opacity.clamp(0.0, 1.0), blend: m.blend, x: m.x, y: m.y, content });
    }
    Ok(Document { width: meta.width.max(1), height: meta.height.max(1), layers })
}

pub fn load(path: &Path) -> Result<Document, String> {
    from_bytes(&std::fs::read(path).map_err(|e| e.to_string())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vector::ShapeKind;

    #[test]
    fn project_keeps_layers_positions_and_shapes() {
        let mut d = Document::blank(20, 10, image::Rgba([1, 2, 3, 255]), "Fond");
        let mut v = Layer::vector("Texte");
        v.x = 4;
        v.opacity = 0.5;
        v.blend = Blend::Screen;
        if let Content::Vector(s) = &mut v.content {
            s.push(Shape::new(ShapeKind::Text { text: "Bonjour".into(), size: 12.0, bold: true }, 1.0, 1.0));
        }
        d.layers.push(v);
        let back = from_bytes(&to_bytes(&d).unwrap()).unwrap();
        assert_eq!((back.width, back.height, back.layers.len()), (20, 10, 2));
        let l = &back.layers[1];
        assert_eq!((l.name.as_str(), l.x, l.opacity, l.blend), ("Texte", 4, 0.5, Blend::Screen));
        let Content::Vector(s) = &l.content else { panic!("calque vectoriel attendu") };
        assert!(matches!(&s[0].kind, ShapeKind::Text { text, bold: true, .. } if text == "Bonjour"));
        assert_eq!(back.composite().get_pixel(0, 0).0, [1, 2, 3, 255]);
    }

    #[test]
    fn newer_format_is_refused() {
        let meta = Meta { format: 99, width: 1, height: 1, layers: vec![] };
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("document.json", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(serde_json::to_string(&meta).unwrap().as_bytes()).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(from_bytes(&bytes).is_err());
    }
}
