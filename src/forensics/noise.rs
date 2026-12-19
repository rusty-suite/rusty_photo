//! Détail du bruit et des motifs d'une image.
//!
//! - **Bruit par zone** : l'image est découpée en carrés ; dans chacun, l'écart moyen
//!   entre les pixels et leur médiane locale mesure le grain. Une photo d'un seul appareil
//!   a un grain à peu près régulier ; une zone collée d'une autre image, retouchée ou
//!   générée ressort plus lisse ou plus granuleuse.
//! - **Motifs répétés** : les pics du spectre de fréquences hors du centre ; chacun donne
//!   l'écart du motif en pixels et son angle (trame d'impression, grille de points jaunes,
//!   filigrane, grille de 8 pixels des générateurs d'images…).

use image::RgbaImage;

/// Côté des carrés de mesure du bruit (pixels).
pub const BLOCK: u32 = 32;

/// Bruit de chaque carré (0 à 1), en lignes de `cols` carrés.
pub struct NoiseGrid {
    pub cols: u32,
    pub rows: u32,
    pub values: Vec<f32>,
}

impl NoiseGrid {
    pub fn median(&self) -> f32 {
        let mut v = self.values.clone();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    }

    /// Part des carrés dont le bruit s'écarte de plus de moitié de la médiane (0 à 1) :
    /// près de 0, grain régulier ; élevée, zones d'origines différentes possibles.
    pub fn irregular_share(&self) -> f32 {
        let m = self.median().max(1e-4);
        let odd = self.values.iter().filter(|&&v| (v - m).abs() > m * 0.5).count();
        odd as f32 / self.values.len().max(1) as f32
    }
}

/// Bruit par carré (les zones plates, sans aucun détail, comptent aussi : un ciel parfait
/// d'une vraie photo garde un peu de grain).
pub fn grid(img: &RgbaImage) -> NoiseGrid {
    let smooth = crate::filters::median3(img);
    let (w, h) = img.dimensions();
    let (cols, rows) = (w.div_ceil(BLOCK).max(1), h.div_ceil(BLOCK).max(1));
    let mut sum = vec![0f32; (cols * rows) as usize];
    let mut count = vec![0u32; (cols * rows) as usize];
    for (x, y, p) in img.enumerate_pixels() {
        let s = smooth.get_pixel(x, y);
        let d = (0..3).map(|k| (p[k] as f32 - s[k] as f32).abs()).sum::<f32>() / 3.0 / 255.0;
        let i = ((y / BLOCK) * cols + x / BLOCK) as usize;
        sum[i] += d;
        count[i] += 1;
    }
    let values = sum.iter().zip(count).map(|(s, c)| s / c.max(1) as f32).collect();
    NoiseGrid { cols, rows, values }
}

/// Carte du bruit en fausses couleurs, à la taille de l'image : chaque carré coloré selon
/// son écart à la médiane (bleu : plus lisse, vert : normal, rouge : plus granuleux).
pub fn map(img: &RgbaImage) -> RgbaImage {
    let g = grid(img);
    let m = g.median().max(1e-4);
    let (w, h) = img.dimensions();
    RgbaImage::from_fn(w, h, |x, y| {
        let v = g.values[((y / BLOCK) * g.cols + x / BLOCK) as usize];
        // Rapport au bruit habituel : 0,5 (bleu) … 1 (vert) … 2 (rouge), échelle log.
        let t = ((v / m).max(1e-3).log2() / 2.0 + 0.5).clamp(0.0, 1.0);
        let base = img.get_pixel(x, y);
        let lum = crate::filters::luma(base[0] as f32, base[1] as f32, base[2] as f32) / 255.0;
        let (r, gr, b) = if t < 0.5 { (0.0, t * 2.0, 1.0 - t * 2.0) } else { ((t - 0.5) * 2.0, 1.0 - (t - 0.5) * 2.0, 0.0) };
        // Couleur mêlée à l'image en gris : on garde les repères visuels.
        let mix = |c: f32| ((0.55 * c + 0.45 * lum) * 255.0) as u8;
        image::Rgba([mix(r), mix(gr), mix(b), 255])
    })
}

/// Motif répété trouvé dans le spectre.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    /// Écart entre deux répétitions (pixels de l'image d'origine).
    pub period_px: f32,
    /// Direction de la répétition (degrés, 0 = horizontale).
    pub angle_deg: f32,
    /// Force par rapport au niveau médian du spectre.
    pub strength: f32,
}

/// Les `n` motifs répétés les plus marqués (pics locaux du spectre, hors basses
/// fréquences et hors axes), forts d'au moins `min_strength` fois le niveau médian.
pub fn patterns(img: &RgbaImage, n: usize, min_strength: f32) -> Vec<Pattern> {
    let (sw, sh, mag) = super::views::spectrum_values(img);
    if sw < 16 || sh < 16 {
        return vec![];
    }
    // Le spectre est calculé sur une copie réduite : écart ramené à l'image d'origine.
    let scale = img.width() as f32 / sw as f32;
    let (cx, cy) = (sw as i32 / 2, sh as i32 / 2);
    let at = |x: i32, y: i32| mag[(y as usize) * sw + x as usize];
    let mut sorted = mag.clone();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2].max(1e-3);
    let mut peaks = Vec::new();
    // Moitié haute du spectre seulement (il est symétrique), ligne centrale à droite. Les
    // axes restent : la fenêtre de Hann du spectre évite les faux pics dus aux bords, et
    // une grille alignée sur l'image (cas le plus courant) tombe justement sur un axe.
    for y in 1..=cy {
        for x in 1..sw as i32 - 1 {
            let (dx, dy) = (x - cx, y - cy);
            if (dx.abs() < sw as i32 / 32 && dy.abs() < sh as i32 / 32) || (dy == 0 && dx <= 0) {
                continue;
            }
            let v = at(x, y);
            let local_max = (-1..=1).all(|oy| (-1..=1).all(|ox| (ox == 0 && oy == 0) || at(x + ox, y + oy) <= v));
            if local_max && v / median >= min_strength {
                // Fréquence en cycles par pixel sur chaque axe, puis écart et angle.
                let (fx, fy) = (dx as f32 / sw as f32, dy as f32 / sh as f32);
                let f = (fx * fx + fy * fy).sqrt().max(1e-6);
                peaks.push(Pattern { period_px: scale / f, angle_deg: (-fy).atan2(fx).to_degrees().rem_euclid(180.0), strength: v / median });
            }
        }
    }
    peaks.sort_by(|a, b| b.strength.total_cmp(&a.strength));
    peaks.truncate(n);
    peaks
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn noisy(w: u32, h: u32, amount: u32, seed: u32) -> RgbaImage {
        let mut s = seed;
        RgbaImage::from_fn(w, h, |_, _| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let v = 100 + ((s >> 16) % amount.max(1)) as u8;
            Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn pasted_smooth_area_stands_out_in_the_noise_grid() {
        let mut img = noisy(128, 128, 40, 3);
        for y in 64..128 {
            for x in 64..128 {
                img.put_pixel(x, y, Rgba([120, 120, 120, 255]));
            }
        }
        let g = grid(&img);
        assert_eq!((g.cols, g.rows), (4, 4));
        let corner = g.values[(3 * 4 + 3) as usize];
        assert!(corner < g.values[0] / 4.0, "zone lisse : {corner} contre {}", g.values[0]);
        assert!(g.irregular_share() > 0.2);
        assert!(noisy(128, 128, 40, 4).dimensions() == map(&img).dimensions());
        assert!(grid(&noisy(128, 128, 40, 5)).irregular_share() < 0.1, "grain régulier");
    }

    #[test]
    fn stripes_give_their_period_and_angle() {
        // Lignes verticales tous les 8 pixels : motif horizontal (angle 0°), écart 8 px.
        let img = RgbaImage::from_fn(256, 256, |x, y| {
            let v = if x % 8 < 2 { 40 } else { 200 } as u8;
            let n = ((x * 7 + y * 13) % 5) as u8;
            Rgba([v + n, v + n, v + n, 255])
        });
        let p = patterns(&img, 5, 3.0);
        assert!(!p.is_empty());
        assert!(p.iter().any(|q| (q.period_px - 8.0).abs() < 0.8 && (q.angle_deg < 5.0 || q.angle_deg > 175.0)), "{p:?}");
    }
}
