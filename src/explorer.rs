//! Intégration à l'explorateur de fichiers : Rusty Photo proposé dans « Ouvrir avec »
//! pour les images et les vidéos, clic droit « Ouvrir avec Rusty Photo », et demande
//! pour devenir le programme par défaut.
//!
//! Le mécanisme (registre de l'utilisateur sous Windows, sans droits administrateur ;
//! fichiers `.desktop` sous Linux) est dans le kit (`rusty_core::shell`) ; ce module dit
//! seulement ce que Rusty Photo inscrit, avec des libellés dans la langue en cours.
//! Windows 10/11 ne laisse aucun programme se déclarer seul « par défaut » : la page des
//! Paramètres s'ouvre et la personne confirme.

use crate::app::{APP_ID, APP_NAME};
use rusty_core::shell::{DocumentType, FileType, Verb};
use rusty_core::Lang;
use std::path::PathBuf;

/// Type MIME d'une extension ouverte par Rusty Photo (Linux).
fn mime_of(ext: &str) -> Option<&'static str> {
    Some(match ext {
        // Projet de Rusty Photo (type propre, avec son icône de document).
        "rphoto" => "application/x-rusty-photo",
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "ico" => "image/vnd.microsoft.icon",
        "tif" | "tiff" => "image/tiff",
        "webp" => "image/webp",
        "tga" => "image/x-tga",
        "qoi" => "image/qoi",
        "pbm" => "image/x-portable-bitmap",
        "pgm" => "image/x-portable-graymap",
        "ppm" => "image/x-portable-pixmap",
        "pnm" | "pam" => "image/x-portable-anymap",
        "dds" => "image/vnd-ms.dds",
        "hdr" => "image/vnd.radiance",
        "exr" => "image/x-exr",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "wmv" => "video/x-ms-wmv",
        "mpg" | "mpeg" => "video/mpeg",
        "ts" | "mts" | "m2ts" => "video/mp2t",
        "3gp" => "video/3gpp",
        "flv" => "video/x-flv",
        "ogv" => "video/ogg",
        _ => return None,
    })
}

/// Extensions proposées : images (sauf le projet `.rphoto`, propre au programme mais
/// inscrit aussi), puis vidéos.
fn extensions() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = crate::io::OPEN_EXTENSIONS.to_vec();
    v.extend(crate::video::ffmpeg::EXTENSIONS);
    v
}

fn mimes(exts: &[&str]) -> Vec<String> {
    let mut m: Vec<String> = exts.iter().filter_map(|e| mime_of(e)).map(String::from).collect();
    m.sort();
    m.dedup();
    m
}

/// Rusty Photo comme programme pour les images et les vidéos (« Ouvrir avec »).
pub fn media_type(lang: &Lang) -> FileType {
    let exts = extensions();
    FileType {
        app_id: APP_ID.into(),
        app_name: APP_NAME.into(),
        description: lang.t("explorer.type"),
        extensions: exts.iter().map(|e| format!(".{e}")).collect(),
        mime_types: mimes(&exts),
        // Projet .rphoto (calques gardés) : icône de document propre, distincte de celle du
        // programme ; ressource 2 de l'exe (voir `build.rs`).
        documents: vec![DocumentType {
            extension: ".rphoto".into(),
            mime_type: "application/x-rusty-photo".into(),
            description: lang.t("explorer.type_project"),
            icon_resource: 2,
            icon_png: include_bytes!("../assets/doc/doc-rphoto-256.png"),
        }],
    }
}

/// Clic droit « Ouvrir avec Rusty Photo ».
pub fn open_verb(lang: &Lang) -> Verb {
    let exts = extensions();
    Verb { key: "RustyPhotoOpen".into(), label: lang.t("explorer.verb_open"), args: vec![], extensions: exts.iter().map(|e| format!(".{e}")).collect(), mime_types: mimes(&exts) }
}

fn exe() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// Inscrit ou retire Rusty Photo dans « Ouvrir avec » ; renvoie l'erreur à afficher.
pub fn set_open_with(lang: &Lang, on: bool) -> Result<(), String> {
    let ft = media_type(lang);
    let r = if on { exe().ok_or_else(|| std::io::Error::other("exe")).and_then(|e| ft.register(&e)) } else { ft.unregister() };
    r.map_err(|e| e.to_string())
}

/// Ajoute ou retire l'entrée du clic droit.
pub fn set_verb(lang: &Lang, on: bool) -> Result<(), String> {
    let v = open_verb(lang);
    let r = if on { exe().ok_or_else(|| std::io::Error::other("exe")).and_then(|e| v.register(&e)) } else { v.unregister() };
    r.map_err(|e| e.to_string())
}

/// Demande à devenir le programme par défaut des images et vidéos.
pub fn request_default(lang: &Lang) -> Result<rusty_core::shell::DefaultRequest, String> {
    let exe = exe().ok_or("exe")?;
    media_type(lang).request_default(&exe).map_err(|e| e.to_string())
}

/// Au démarrage : réécrit les inscriptions actives avec l'emplacement actuel du programme
/// (application portable : le dossier a pu changer) et dans la langue en cours.
pub fn refresh(lang: &Lang) {
    let Some(exe) = exe() else { return };
    let (ft, verb) = (media_type(lang), open_verb(lang));
    let mut results = vec![];
    if ft.is_registered() {
        results.push(ft.register(&exe));
    }
    if verb.is_registered() {
        results.push(verb.register(&exe));
    }
    for e in results.into_iter().filter_map(Result::err) {
        log::warn!("Intégration à l'explorateur : {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_and_videos_are_offered() {
        let lang = crate::lang::load(&std::env::temp_dir(), "EN_en");
        let ft = media_type(&lang);
        assert!(ft.extensions.contains(&".png".to_string()) && ft.extensions.contains(&".mp4".to_string()));
        assert!(ft.mime_types.contains(&"image/jpeg".to_string()) && ft.mime_types.contains(&"video/mp4".to_string()));
        // Chaque extension d'image ou de vidéo courante a son type MIME (menus Linux).
        for e in ["png", "jpg", "gif", "webp", "tiff", "mp4", "mov", "mkv", "webm"] {
            assert!(mime_of(e).is_some(), "{e}");
        }
        let v = open_verb(&lang);
        assert_eq!(v.extensions.len(), ft.extensions.len());
        // Projet : type propre avec son icône de document (ressource 2, PNG valide).
        assert!(ft.mime_types.contains(&"application/x-rusty-photo".to_string()));
        assert_eq!(ft.documents.len(), 1);
        assert_eq!((ft.documents[0].extension.as_str(), ft.documents[0].icon_resource), (".rphoto", 2));
        assert!(ft.documents[0].icon_png.starts_with(b"\x89PNG"));
    }
}
