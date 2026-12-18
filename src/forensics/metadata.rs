//! Informations d'un fichier image : métadonnées (EXIF avec position GPS, XMP, IPTC,
//! profil de couleur, commentaires, textes PNG), indices de génération par IA (identifiants
//! de contenu C2PA, type de source « généré par IA » de l'IPTC, paramètres de Stable
//! Diffusion ou ComfyUI enregistrés dans le PNG, logiciel générateur), miniature intégrée,
//! données cachées après la fin de l'image et empreinte du fichier.
//!
//! Lecture seule des octets du fichier : rien n'est exécuté ni modifié.

use sha2::{Digest, Sha256};

/// Une information trouvée : catégorie, nom, valeur.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub group: Group,
    pub name: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Indices de génération par IA (en tête : c'est souvent ce qu'on cherche).
    Ai,
    /// Position GPS.
    Gps,
    File,
    Exif,
    Xmp,
    Text,
    Hidden,
}

impl Group {
    pub fn key(self) -> &'static str {
        match self {
            Group::Ai => "meta.group_ai",
            Group::Gps => "meta.group_gps",
            Group::File => "meta.group_file",
            Group::Exif => "meta.group_exif",
            Group::Xmp => "meta.group_xmp",
            Group::Text => "meta.group_text",
            Group::Hidden => "meta.group_hidden",
        }
    }
}

/// Rapport complet sur les octets d'un fichier.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub items: Vec<Item>,
    /// Miniature intégrée (EXIF), décodée : peut montrer l'image *avant* retouche.
    pub thumbnail: Option<image::RgbaImage>,
    /// Données après la fin de l'image : position et taille.
    pub trailing: Option<(usize, usize)>,
    /// Textes libres (commentaires, descriptions, invites d'IA) à passer à l'analyse des
    /// injections de prompt.
    pub texts: Vec<(String, String)>,
}

fn push(r: &mut Report, group: Group, name: &str, value: impl Into<String>) {
    let value = value.into();
    if !value.trim().is_empty() {
        r.items.push(Item { group, name: name.to_owned(), value });
    }
}

/// Analyse les octets d'un fichier image.
pub fn analyze(bytes: &[u8]) -> Report {
    let mut r = Report::default();
    push(&mut r, Group::File, "SHA-256", hex(&Sha256::digest(bytes)));
    push(&mut r, Group::File, "Size", format!("{} B", bytes.len()));
    if let Ok(f) = image::guess_format(bytes) {
        push(&mut r, Group::File, "Format", format!("{f:?}"));
    }
    exif(bytes, &mut r);
    if is_png(bytes) {
        png_chunks(bytes, &mut r);
    }
    if is_jpeg(bytes) {
        jpeg_segments(bytes, &mut r);
    }
    xmp(bytes, &mut r);
    c2pa(bytes, &mut r);
    r.trailing = trailing(bytes);
    if let Some((at, len)) = r.trailing {
        let kind = signature(&bytes[at..]).unwrap_or("?");
        push(&mut r, Group::Hidden, "Data after end of image", format!("{len} B at offset {at} ({kind})"));
    }
    r.items.sort_by_key(|i| i.group);
    r
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn is_png(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn is_jpeg(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8])
}

/// Type de données reconnu d'après ses premiers octets (contenu caché).
pub fn signature(b: &[u8]) -> Option<&'static str> {
    let sigs: [(&[u8], &str); 9] = [
        (b"PK\x03\x04", "ZIP"),
        (b"Rar!", "RAR"),
        (b"7z\xBC\xAF\x27\x1C", "7-Zip"),
        (b"%PDF", "PDF"),
        (b"\x89PNG", "PNG"),
        (&[0xFF, 0xD8, 0xFF], "JPEG"),
        (b"GIF8", "GIF"),
        (b"MZ", "Windows executable"),
        (b"\x7fELF", "Linux executable"),
    ];
    sigs.iter().find(|(s, _)| b.starts_with(s)).map(|(_, n)| *n).or_else(|| b.iter().take(64).all(|c| c.is_ascii_graphic() || c.is_ascii_whitespace()).then_some("text"))
}

/// EXIF : tous les champs lisibles, position GPS en degrés décimaux, miniature.
fn exif(bytes: &[u8], r: &mut Report) {
    let Ok(ex) = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)) else { return };
    let mut gps = [None::<f64>; 2];
    let mut refs = ['N', 'E'];
    for f in ex.fields() {
        let name = format!("{}", f.tag);
        let value = f.display_value().with_unit(&ex).to_string();
        match f.tag {
            exif::Tag::GPSLatitude | exif::Tag::GPSLongitude => {
                if let exif::Value::Rational(v) = &f.value {
                    if v.len() == 3 {
                        let deg = v[0].to_f64() + v[1].to_f64() / 60.0 + v[2].to_f64() / 3600.0;
                        gps[usize::from(f.tag == exif::Tag::GPSLongitude)] = Some(deg);
                    }
                }
                push(r, Group::Gps, &name, value);
            }
            exif::Tag::GPSLatitudeRef | exif::Tag::GPSLongitudeRef => {
                if let Some(c) = value.trim_matches('"').chars().next() {
                    refs[usize::from(f.tag == exif::Tag::GPSLongitudeRef)] = c;
                }
                push(r, Group::Gps, &name, value);
            }
            t if t.context() == exif::Context::Gps => push(r, Group::Gps, &name, value),
            exif::Tag::Software | exif::Tag::ImageDescription | exif::Tag::UserComment | exif::Tag::Artist | exif::Tag::Copyright => {
                let text = value.trim_matches('"').to_owned();
                if looks_ai(&text) {
                    push(r, Group::Ai, &name, text.clone());
                }
                r.texts.push((format!("EXIF {name}"), text));
                push(r, Group::Exif, &name, value);
            }
            _ => push(r, Group::Exif, &name, value),
        }
    }
    if let (Some(lat), Some(lon)) = (gps[0], gps[1]) {
        let lat = if refs[0] == 'S' { -lat } else { lat };
        let lon = if refs[1] == 'W' { -lon } else { lon };
        push(r, Group::Gps, "Position", format!("{lat:.6}, {lon:.6}"));
    }
    // Miniature : décalage et taille donnés par l'EXIF, relatifs au début des données TIFF.
    let off = ex.get_field(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL).and_then(|f| f.value.get_uint(0));
    let len = ex.get_field(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL).and_then(|f| f.value.get_uint(0));
    if let (Some(o), Some(l)) = (off, len) {
        let buf = ex.buf();
        if let Some(data) = buf.get(o as usize..(o as usize + l as usize)) {
            r.thumbnail = crate::io::decode(data).ok();
            if r.thumbnail.is_some() {
                push(r, Group::Hidden, "Embedded thumbnail", format!("{l} B"));
            }
        }
    }
}

/// Mots qui trahissent un générateur d'images par IA.
fn looks_ai(text: &str) -> bool {
    let t = text.to_lowercase();
    ["stable diffusion", "midjourney", "dall-e", "dall·e", "firefly", "comfyui", "automatic1111", "novelai", "imagen", "ideogram", "flux", "leonardo.ai", "sdxl", "generated by ai", "ai generated", "made with ai", "openai", "gemini", "grok"]
        .iter()
        .any(|w| t.contains(w))
}

/// Blocs de texte du PNG (`tEXt`, `iTXt`, `zTXt` non compressé exclu) et profil `iCCP`.
fn png_chunks(b: &[u8], r: &mut Report) {
    let mut i = 8;
    while i + 12 <= b.len() {
        let len = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        let kind = &b[i + 4..i + 8];
        let Some(data) = b.get(i + 8..i + 8 + len) else { break };
        match kind {
            b"tEXt" | b"iTXt" => {
                let nul = data.iter().position(|c| *c == 0).unwrap_or(data.len());
                let key = String::from_utf8_lossy(&data[..nul]).into_owned();
                // iTXt : drapeau de compression, méthode, langue, mot-clé traduit, puis le texte.
                let rest = &data[(nul + 1).min(data.len())..];
                let text = if kind == b"iTXt" && rest.len() >= 2 && rest[0] == 0 {
                    let mut parts = rest[2..].splitn(3, |c| *c == 0);
                    let _ = (parts.next(), parts.next());
                    String::from_utf8_lossy(parts.next().unwrap_or(&[])).into_owned()
                } else {
                    String::from_utf8_lossy(rest).into_owned()
                };
                let lower = key.to_lowercase();
                // « parameters » : Stable Diffusion (AUTOMATIC1111) ; « prompt » et
                // « workflow » : ComfyUI. L'invite de génération y est en clair.
                if matches!(lower.as_str(), "parameters" | "prompt" | "workflow" | "negative_prompt" | "sd-metadata" | "dream") || looks_ai(&text) {
                    push(r, Group::Ai, &format!("PNG {key}"), short(&text));
                } else if !key.eq_ignore_ascii_case("XML:com.adobe.xmp") {
                    push(r, Group::Text, &format!("PNG {key}"), short(&text));
                }
                r.texts.push((format!("PNG {key}"), text));
            }
            b"zTXt" => {
                let nul = data.iter().position(|c| *c == 0).unwrap_or(data.len());
                push(r, Group::Text, &format!("PNG {} (compressed)", String::from_utf8_lossy(&data[..nul])), format!("{} B", len));
            }
            b"iCCP" => {
                let nul = data.iter().position(|c| *c == 0).unwrap_or(data.len());
                push(r, Group::File, "Color profile", String::from_utf8_lossy(&data[..nul]).into_owned());
            }
            b"caBX" => push(r, Group::Ai, "C2PA (PNG caBX)", format!("{len} B")),
            b"IEND" => break,
            _ => {}
        }
        i += 12 + len;
    }
}

/// Segments JPEG : commentaires (COM), IPTC (APP13), profil de couleur (APP2 ICC).
fn jpeg_segments(b: &[u8], r: &mut Report) {
    let mut i = 2;
    while i + 4 <= b.len() && b[i] == 0xFF {
        let marker = b[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            break; // début des données d'image : plus de métadonnées ensuite
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        let Some(data) = b.get(i + 4..i + 2 + len) else { break };
        match marker {
            0xFE => {
                let text = String::from_utf8_lossy(data).into_owned();
                if looks_ai(&text) {
                    push(r, Group::Ai, "JPEG comment", short(&text));
                }
                push(r, Group::Text, "JPEG comment", short(&text));
                r.texts.push(("JPEG comment".into(), text));
            }
            0xED if data.starts_with(b"Photoshop 3.0") => push(r, Group::Xmp, "IPTC (Photoshop)", format!("{} B", data.len())),
            0xE2 if data.starts_with(b"ICC_PROFILE") => push(r, Group::File, "Color profile", "ICC"),
            0xEB => push(r, Group::Ai, "C2PA / JUMBF (APP11)", format!("{} B", data.len())),
            _ => {}
        }
        i += 2 + len;
    }
}

/// Paquet XMP (texte XML) : type de source numérique (IA), outil, description.
fn xmp(b: &[u8], r: &mut Report) {
    let Some(start) = find(b, b"<x:xmpmeta") else { return };
    let end = find(&b[start..], b"</x:xmpmeta>").map(|e| start + e + 12).unwrap_or(b.len().min(start + 65536));
    let text = String::from_utf8_lossy(&b[start..end]).into_owned();
    push(r, Group::Xmp, "XMP", format!("{} B", end - start));
    // Vocabulaire IPTC des sources : « trainedAlgorithmicMedia » = entièrement généré par
    // IA ; « compositeWithTrainedAlgorithmicMedia » = retouché avec de l'IA.
    if text.contains("compositeWithTrainedAlgorithmicMedia") {
        push(r, Group::Ai, "IPTC DigitalSourceType", "compositeWithTrainedAlgorithmicMedia");
    } else if text.contains("trainedAlgorithmicMedia") {
        push(r, Group::Ai, "IPTC DigitalSourceType", "trainedAlgorithmicMedia");
    }
    for tag in ["xmp:CreatorTool", "photoshop:Credit", "dc:description", "Iptc4xmpExt:AIPromptInformation", "Iptc4xmpExt:AISystemUsed"] {
        if let Some(v) = xml_value(&text, tag) {
            if looks_ai(&v) || tag.contains("AI") {
                push(r, Group::Ai, tag, short(&v));
            }
            push(r, Group::Xmp, tag, short(&v));
            r.texts.push((format!("XMP {tag}"), v));
        }
    }
}

/// Valeur d'un élément ou d'un attribut XML simple (`<tag>v</tag>` ou `tag="v"`).
fn xml_value(xml: &str, tag: &str) -> Option<String> {
    if let Some(i) = xml.find(&format!("{tag}=\"")) {
        let rest = &xml[i + tag.len() + 2..];
        return rest.find('"').map(|e| rest[..e].to_owned());
    }
    let i = xml.find(&format!("<{tag}"))?;
    let rest = &xml[i..];
    let open_end = rest.find('>')? + 1;
    let close = rest.find(&format!("</{tag}>"))?;
    let inner = &rest[open_end..close];
    // Retire les balises internes (rdf:Alt / rdf:li).
    let mut out = String::new();
    let mut in_tag = false;
    for c in inner.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    Some(out.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Identifiants de contenu C2PA (« Content Credentials ») : boîte JUMBF étiquetée « c2pa ».
fn c2pa(b: &[u8], r: &mut Report) {
    if find(b, b"jumb").is_some() && find(b, b"c2pa").is_some() {
        push(r, Group::Ai, "C2PA Content Credentials", "present");
        // Le générateur de la déclaration est en clair dans le manifeste (CBOR).
        if let Some(i) = find(b, b"claim_generator") {
            let tail = &b[i + 15..(i + 200).min(b.len())];
            let text: String = String::from_utf8_lossy(tail).chars().skip_while(|c| !c.is_ascii_alphanumeric()).take_while(|c| !c.is_control()).collect();
            push(r, Group::Ai, "C2PA claim generator", text);
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Fin des données d'image et taille de ce qui suit (PNG après IEND, JPEG après le
/// dernier marqueur de fin, GIF après le marqueur final). `None` : rien après.
pub fn trailing(b: &[u8]) -> Option<(usize, usize)> {
    let end = if is_png(b) {
        find(b, b"IEND").map(|i| i + 8)?
    } else if is_jpeg(b) {
        b.windows(2).rposition(|w| w == [0xFF, 0xD9]).map(|i| i + 2)?
    } else if b.starts_with(b"GIF8") {
        b.iter().rposition(|c| *c == 0x3B).map(|i| i + 1)?
    } else {
        return None;
    };
    // Quelques octets nuls de remplissage ne sont pas des données cachées.
    let rest = &b[end.min(b.len())..];
    (rest.len() > 16 && rest.iter().any(|c| *c != 0)).then_some((end, rest.len()))
}

/// Texte raccourci pour l'affichage (le texte complet reste dans `texts`).
fn short(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 400 { format!("{}…", s.chars().take(400).collect::<String>()) } else { s.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PNG minimal valide avec des blocs de texte ajoutés avant IEND.
    fn png_with(chunks: &[(&[u8; 4], Vec<u8>)], tail: &[u8]) -> Vec<u8> {
        let mut base = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(2, 2).write_to(&mut base, image::ImageFormat::Png).unwrap();
        let base = base.into_inner();
        let iend = find(&base, b"IEND").unwrap() - 4;
        let mut out = base[..iend].to_vec();
        for (kind, data) in chunks {
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(*kind);
            out.extend(data);
            out.extend([0, 0, 0, 0]); // CRC non vérifié par l'analyse
        }
        out.extend(&base[iend..]);
        out.extend(tail);
        out
    }

    #[test]
    fn stable_diffusion_prompt_is_found() {
        let png = png_with(&[(b"tEXt", b"parameters\0a castle on a hill, Steps: 20, Sampler: Euler".to_vec())], &[]);
        let r = analyze(&png);
        let ai: Vec<&Item> = r.items.iter().filter(|i| i.group == Group::Ai).collect();
        assert_eq!(ai.len(), 1);
        assert!(ai[0].value.contains("castle"));
        assert!(r.texts.iter().any(|(_, t)| t.contains("Sampler")), "texte passé à l'analyse des injections");
        assert_eq!(r.items[0].group, Group::Ai, "indices d'IA en tête");
    }

    #[test]
    fn hidden_zip_after_the_image_is_found() {
        let mut tail = b"PK\x03\x04".to_vec();
        tail.extend([7u8; 40]);
        let png = png_with(&[], &tail);
        let r = analyze(&png);
        assert_eq!(r.trailing.map(|t| t.1), Some(44));
        assert!(r.items.iter().any(|i| i.group == Group::Hidden && i.value.contains("ZIP")));
        assert_eq!(trailing(&png_with(&[], &[0u8; 40])), None, "remplissage nul ignoré");
    }

    #[test]
    fn xmp_ai_source_and_tools() {
        let xmp = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:Description Iptc4xmpExt:DigitalSourceType=\"http://cv.iptc.org/newscodes/digitalsourcetype/trainedAlgorithmicMedia\" xmp:CreatorTool=\"Adobe Firefly\"/></x:xmpmeta>";
        let mut data = b"XML:com.adobe.xmp\0\0\0\0\0".to_vec();
        data.extend(xmp);
        let r = analyze(&png_with(&[(b"iTXt", data)], &[]));
        assert!(r.items.iter().any(|i| i.group == Group::Ai && i.value == "trainedAlgorithmicMedia"));
        assert!(r.items.iter().any(|i| i.group == Group::Ai && i.value == "Adobe Firefly"));
    }

    #[test]
    fn jpeg_comment_exif_and_hash() {
        let mut jpg = std::io::Cursor::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new(&mut jpg).encode_image(&image::RgbImage::new(4, 4)).unwrap();
        let jpg = jpg.into_inner();
        // Commentaire inséré juste après SOI.
        let text = b"Made with AI - Midjourney";
        let mut out = jpg[..2].to_vec();
        out.extend([0xFF, 0xFE]);
        out.extend(((text.len() + 2) as u16).to_be_bytes());
        out.extend(text);
        out.extend(&jpg[2..]);
        let r = analyze(&out);
        assert!(r.items.iter().any(|i| i.group == Group::Ai && i.value.contains("Midjourney")));
        let sha = r.items.iter().find(|i| i.name == "SHA-256").unwrap();
        assert_eq!(sha.value.len(), 64);
        assert_eq!(r.trailing, None);
    }

    #[test]
    fn signatures() {
        assert_eq!(signature(b"%PDF-1.7"), Some("PDF"));
        assert_eq!(signature(b"MZ\x90\0"), Some("Windows executable"));
        assert_eq!(signature(b"hello world"), Some("text"));
    }
}
