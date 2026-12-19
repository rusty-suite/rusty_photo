//! Quel générateur a pu créer l'image ? Trois sortes d'indices, pondérés :
//!
//! - **métadonnées** (le plus fort) : nom du générateur ou de l'outil laissé dans le
//!   fichier (logiciel, invite, identifiants C2PA…) ;
//! - **taille de l'image** : chaque générateur produit quelques tailles natives
//!   (1792 × 1024 pour DALL·E 3, 1456 × 816 pour Midjourney, formats de SDXL…) ; deux
//!   côtés multiples de 64 restent un indice faible, commun aux modèles de diffusion ;
//! - **grille de 8 pixels** dans les détails : le décodeur des modèles de diffusion
//!   « latente » (Stable Diffusion, Flux) reconstruit l'image par blocs de 8 × 8 et laisse
//!   une légère périodicité. Les blocs de compression JPEG ont la même taille : l'indice
//!   est ignoré pour un JPEG.
//!
//! Ce sont des indices, pas des preuves : une photo peut avoir l'une de ces tailles, et
//! les métadonnées s'effacent ou se falsifient.

use image::RgbaImage;

/// Générateurs reconnus et mots qui les désignent dans les métadonnées (en minuscules).
const MODELS: &[(&str, &[&str])] = &[
    ("Midjourney", &["midjourney"]),
    ("DALL·E / GPT Image (OpenAI)", &["dall-e", "dall·e", "dalle", "openai", "gpt-image", "gpt-4o", "chatgpt"]),
    ("Adobe Firefly", &["firefly"]),
    ("Stable Diffusion", &["stable diffusion", "stable-diffusion", "stablediffusion", "sdxl", "sd_xl", "automatic1111", "comfyui", "invokeai", "fooocus", "sampler:", "cfg scale"]),
    ("Flux (Black Forest Labs)", &["flux.1", "flux1", "flux-dev", "flux-schnell", "flux-pro", "black forest labs"]),
    ("Google Imagen / Gemini", &["imagen", "gemini", "synthid"]),
    ("Ideogram", &["ideogram"]),
    ("Leonardo.Ai", &["leonardo.ai", "leonardo ai"]),
    ("NovelAI", &["novelai"]),
    ("Microsoft Designer / Bing", &["bing image creator", "microsoft designer", "designer.microsoft"]),
    ("Grok (xAI)", &["grok", "x.ai"]),
];

/// Tailles natives (largeur, hauteur ; l'inverse compte aussi) par générateur.
const SIZES: &[(&str, &[(u32, u32)])] = &[
    ("Stable Diffusion", &[(512, 512), (512, 768), (768, 768), (1152, 896), (1216, 832), (1344, 768), (1536, 640)]),
    ("DALL·E / GPT Image (OpenAI)", &[(1792, 1024), (1536, 1024), (256, 256)]),
    ("Midjourney", &[(1456, 816), (1232, 928), (1344, 896), (1680, 720), (2048, 2048)]),
    ("Adobe Firefly", &[(2048, 2048), (2304, 1792), (2688, 1536)]),
    ("Google Imagen / Gemini", &[(1408, 768), (1280, 896)]),
    ("Flux (Black Forest Labs)", &[(1360, 768), (1440, 1440)]),
];

/// Poids des indices (somme = force de la piste).
const W_METADATA: u32 = 10;
const W_SIZE: u32 = 3;
const W_GRID64: u32 = 1;
const W_VAE: u32 = 2;

/// Rapport (phase la plus marquée / moyenne) au-delà duquel la grille de 8 pixels compte.
const VAE_THRESHOLD: f32 = 1.12;

/// Pourquoi un générateur est proposé.
#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    /// Texte des métadonnées qui le nomme.
    Metadata(String),
    /// Taille native de ce générateur.
    Size(u32, u32),
    /// Deux côtés multiples de 64 pixels.
    Grid64,
    /// Grille de 8 pixels dans les détails (rapport mesuré).
    Vae(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    pub model: &'static str,
    pub score: u32,
    pub reasons: Vec<Reason>,
}

impl Guess {
    /// Force de la piste : forte (nommé dans le fichier), moyenne, faible.
    pub fn strength_key(&self) -> &'static str {
        match self.score {
            s if s >= W_METADATA => "gen.strong",
            s if s >= W_SIZE => "gen.medium",
            _ => "gen.weak",
        }
    }
}

/// Pistes de générateurs, de la plus probable à la moins probable (vide : aucun indice).
pub fn guess(img: &RgbaImage, texts: &[(String, String)], is_jpeg: bool) -> Vec<Guess> {
    let mut guesses: Vec<Guess> = Vec::new();
    let mut add = |model: &'static str, weight: u32, reason: Reason| match guesses.iter_mut().find(|g| g.model == model) {
        Some(g) => {
            if !g.reasons.contains(&reason) {
                g.score += weight;
                g.reasons.push(reason);
            }
        }
        None => guesses.push(Guess { model, score: weight, reasons: vec![reason] }),
    };
    // Métadonnées : un seul indice par générateur (le premier texte qui le nomme).
    for (model, words) in MODELS {
        let hit = texts.iter().find_map(|(k, v)| {
            let text = format!("{k} {v}").to_lowercase();
            words.iter().any(|w| text.contains(w)).then(|| excerpt(&format!("{k}: {v}")))
        });
        if let Some(t) = hit {
            add(model, W_METADATA, Reason::Metadata(t));
        }
    }
    let (w, h) = img.dimensions();
    for (model, sizes) in SIZES {
        if sizes.iter().any(|&(a, b)| (a, b) == (w, h) || (b, a) == (w, h)) {
            add(model, W_SIZE, Reason::Size(w, h));
        }
    }
    let latent = ["Stable Diffusion", "Flux (Black Forest Labs)"];
    if w % 64 == 0 && h % 64 == 0 && (256..=2048).contains(&w) && (256..=2048).contains(&h) {
        for m in latent {
            add(m, W_GRID64, Reason::Grid64);
        }
    }
    if !is_jpeg {
        let r = vae_grid(img);
        if r >= VAE_THRESHOLD {
            for m in latent {
                add(m, W_VAE, Reason::Vae(r));
            }
        }
    }
    guesses.sort_by(|a, b| b.score.cmp(&a.score).then(a.model.cmp(b.model)));
    guesses
}

/// Texte de métadonnées raccourci pour l'affichage.
fn excerpt(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 80 {
        format!("{}…", s.chars().take(80).collect::<String>())
    } else {
        s.to_string()
    }
}

/// Périodicité de 8 pixels : écart moyen entre pixels voisins selon leur position dans la
/// grille de 8 (colonnes et lignes). Une image sans grille donne des phases égales
/// (rapport ≈ 1) ; une grille de décodeur en fait ressortir une.
pub fn vae_grid(img: &RgbaImage) -> f32 {
    let (w, h) = img.dimensions();
    if w < 32 || h < 32 {
        return 1.0;
    }
    let luma = |x: u32, y: u32| {
        let p = img.get_pixel(x, y);
        crate::filters::luma(p[0] as f32, p[1] as f32, p[2] as f32)
    };
    let mut phase = [0f64; 8];
    let mut count = [0u64; 8];
    // Échantillonnage d'une ligne et d'une colonne sur deux : assez pour la statistique.
    for y in (0..h).step_by(2) {
        for x in 1..w {
            phase[(x % 8) as usize] += (luma(x, y) - luma(x - 1, y)).abs() as f64;
            count[(x % 8) as usize] += 1;
        }
    }
    for x in (0..w).step_by(2) {
        for y in 1..h {
            phase[(y % 8) as usize] += (luma(x, y) - luma(x, y - 1)).abs() as f64;
            count[(y % 8) as usize] += 1;
        }
    }
    let means: Vec<f64> = phase.iter().zip(count).map(|(p, c)| p / c.max(1) as f64).collect();
    let avg = means.iter().sum::<f64>() / 8.0;
    if avg < 1e-6 {
        return 1.0;
    }
    (means.iter().copied().fold(0.0, f64::max) / avg) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn noise(w: u32, h: u32, seed: u32) -> RgbaImage {
        let mut s = seed;
        RgbaImage::from_fn(w, h, |_, _| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = 90 + ((s >> 16) % 60) as u8;
            Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn metadata_names_the_generator() {
        let texts = vec![("Software".to_string(), "Adobe Firefly 3".to_string()), ("parameters".to_string(), "a cat, Steps: 20, Sampler: Euler a, CFG scale: 7".to_string())];
        let g = guess(&noise(100, 90, 1), &texts, true);
        assert_eq!(g.len(), 2);
        assert!(g.iter().all(|x| x.score >= W_METADATA && x.strength_key() == "gen.strong"));
        assert!(g.iter().any(|x| x.model == "Adobe Firefly"));
        assert!(g.iter().any(|x| x.model == "Stable Diffusion"));
    }

    #[test]
    fn native_sizes_and_multiples_of_64() {
        let g = guess(&noise(1792, 1024, 2), &[], true);
        assert_eq!(g[0].model, "DALL·E / GPT Image (OpenAI)");
        assert_eq!(g[0].strength_key(), "gen.medium");
        // 1024 × 768 : aucun format natif listé, mais multiples de 64 (indice faible).
        let g = guess(&noise(1024, 768, 3), &[], true);
        assert!(g.iter().all(|x| x.strength_key() == "gen.weak" && x.reasons == vec![Reason::Grid64]));
        // Photo d'appareil (4000 × 3000) sans métadonnées d'IA : aucune piste.
        assert!(guess(&noise(400, 300, 4), &[], true).is_empty());
    }

    #[test]
    fn eight_pixel_grid_is_found_but_not_in_jpeg() {
        // Bruit fin, plus une marche tous les 8 pixels (comme un décodeur par blocs).
        let mut img = noise(256, 256, 5);
        for (x, y, p) in img.enumerate_pixels_mut() {
            if x % 8 == 0 || y % 8 == 0 {
                let v = p[0].saturating_add(40);
                *p = Rgba([v, v, v, 255]);
            }
        }
        assert!(vae_grid(&img) > VAE_THRESHOLD, "{}", vae_grid(&img));
        assert!(vae_grid(&noise(256, 256, 6)) < VAE_THRESHOLD, "bruit seul : {}", vae_grid(&noise(256, 256, 6)));
        let g = guess(&img, &[], false);
        assert!(g.iter().any(|x| x.model == "Stable Diffusion" && x.reasons.iter().any(|r| matches!(r, Reason::Vae(_)))));
        let g = guess(&img, &[], true);
        assert!(g.iter().all(|x| !x.reasons.iter().any(|r| matches!(r, Reason::Vae(_)))), "JPEG : grille ignorée");
    }
}
