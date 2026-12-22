//! Extraction sélective des archives téléchargées (bibliothèques FFmpeg, moteur carte
//! graphique) : seuls les fichiers retenus par `wanted` sortent, sous le nom qu'il donne ;
//! jamais un exécutable, jamais un chemin choisi par l'archive (pas de « ../ »).
//! Format selon le système : zip sous Windows, tar.xz ailleurs.

use std::io::Read;
use std::path::Path;

/// Extrait de `bytes` dans `out` les fichiers dont `wanted(chemin dans l'archive)` donne
/// un nom. Les liens symboliques sont ignorés (le fichier réel est gardé par son nom).
pub fn extract(bytes: &[u8], out: &Path, wanted: impl Fn(&str) -> Option<String>) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let save = |name: String, data: Vec<u8>| {
        // Nom simple seulement : rien ne sort du dossier choisi.
        if name.contains(['/', '\\']) || name.starts_with('.') {
            return Err(format!("nom refusé : {name}"));
        }
        std::fs::write(out.join(name), data).map_err(|e| e.to_string())
    };
    if cfg!(windows) {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
            if let Some(name) = wanted(f.name()) {
                let mut data = Vec::new();
                f.read_to_end(&mut data).map_err(|e| e.to_string())?;
                save(name, data)?;
            }
        }
    } else {
        let mut tar_bytes = Vec::new();
        lzma_rs::xz_decompress(&mut std::io::Cursor::new(bytes), &mut tar_bytes).map_err(|e| format!("{e:?}"))?;
        let mut archive = tar::Archive::new(std::io::Cursor::new(tar_bytes));
        for entry in archive.entries().map_err(|e| e.to_string())? {
            let mut e = entry.map_err(|e| e.to_string())?;
            if !e.header().entry_type().is_file() {
                continue;
            }
            let path = e.path().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
            if let Some(name) = wanted(&path) {
                let mut data = Vec::new();
                e.read_to_end(&mut data).map_err(|e| e.to_string())?;
                save(name, data)?;
            }
        }
    }
    Ok(())
}
