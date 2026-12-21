//! Code de suivi des imprimantes laser couleur (« points jaunes », Machine
//! Identification Code) : une grille régulière de points jaunes minuscules, répétée sur
//! toute la page, qui code le numéro de série et la date d'impression.
//!
//! Compter les points jaunes ne suffit pas : une photo contient souvent des milliers de
//! petits points jaunâtres (bruit, compression, couleurs de la scène). Ce qui trahit un
//! code de suivi, c'est **la grille** : les points se répètent au même écart. On cherche
//! donc l'écart le plus fréquent entre points voisins, et la part des points qui ont un
//! voisin exactement à cet écart.

use image::RgbaImage;

/// Points minimum pour parler de grille.
const MIN_DOTS: usize = 12;
/// Écart cherché entre deux points de la grille (pixels).
const MIN_GAP: i32 = 4;
const MAX_GAP: i32 = 64;
/// Part des points qui doivent suivre la grille pour la retenir.
const MIN_SHARE: f32 = 0.35;

/// Grille trouvée : écart entre deux points (pixels) et part des points qui la suivent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub dx: i32,
    pub dy: i32,
    pub share: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Points jaunes isolés trouvés sur fond clair.
    pub dots: usize,
    pub grid: Option<Grid>,
}

/// Centres des petits points jaunes isolés (1 à 9 pixels) sur un fond clair, comme sur
/// une page imprimée.
pub fn dots(img: &RgbaImage) -> Vec<(i32, i32)> {
    let (w, h) = img.dimensions();
    let is_dot = |x: u32, y: u32| {
        let p = img.get_pixel(x, y);
        let rg = (p[0] as i32 + p[1] as i32) / 2;
        rg - p[2] as i32 > 12 && rg > 150
    };
    let bright = |x: i64, y: i64| {
        if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
            return true;
        }
        let p = img.get_pixel(x as u32, y as u32);
        (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3 > 190
    };
    let mut seen = vec![false; (w * h) as usize];
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if seen[(y * w + x) as usize] || !is_dot(x, y) {
                continue;
            }
            let (mut stack, mut px) = (vec![(x, y)], Vec::new());
            while let Some((cx, cy)) = stack.pop() {
                let i = (cy * w + cx) as usize;
                if seen[i] || !is_dot(cx, cy) || px.len() > 12 {
                    continue;
                }
                seen[i] = true;
                px.push((cx, cy));
                if cx > 0 {
                    stack.push((cx - 1, cy));
                }
                if cy > 0 {
                    stack.push((cx, cy - 1));
                }
                if cx + 1 < w {
                    stack.push((cx + 1, cy));
                }
                if cy + 1 < h {
                    stack.push((cx, cy + 1));
                }
            }
            if !(1..=9).contains(&px.len()) {
                continue;
            }
            let (sx, sy) = px.iter().fold((0i64, 0i64), |(a, b), p| (a + p.0 as i64, b + p.1 as i64));
            let (cx, cy) = (sx / px.len() as i64, sy / px.len() as i64);
            // Fond clair tout autour (à 4 pixels) : un point sur une page, pas un détail
            // jaune d'une photo.
            let ring = [(-4, 0), (4, 0), (0, -4), (0, 4), (-3, -3), (3, 3), (-3, 3), (3, -3)];
            if ring.iter().filter(|(dx, dy)| bright(cx + dx, cy + dy)).count() >= 7 {
                out.push((cx as i32, cy as i32));
            }
        }
    }
    out
}

/// Écart de grille le plus fréquent entre points voisins, s'il est suivi par assez de
/// points.
pub fn grid(dots: &[(i32, i32)]) -> Option<Grid> {
    if dots.len() < MIN_DOTS {
        return None;
    }
    // Points rangés par case de 64 px : on ne compare que des voisins (rapide).
    let mut cells: std::collections::HashMap<(i32, i32), Vec<(i32, i32)>> = std::collections::HashMap::new();
    for &d in dots {
        cells.entry((d.0.div_euclid(MAX_GAP), d.1.div_euclid(MAX_GAP))).or_default().push(d);
    }
    let mut counts: std::collections::HashMap<(i32, i32), usize> = std::collections::HashMap::new();
    for &(x, y) in dots {
        let (cx, cy) = (x.div_euclid(MAX_GAP), y.div_euclid(MAX_GAP));
        for ny in cy - 1..=cy + 1 {
            for nx in cx - 1..=cx + 1 {
                for &(ox, oy) in cells.get(&(nx, ny)).map(|v| v.as_slice()).unwrap_or(&[]) {
                    let (dx, dy) = (ox - x, oy - y);
                    // Un seul sens par paire ; écart dans la plage d'une grille.
                    let forward = dy > 0 || (dy == 0 && dx > 0);
                    let dist = dx.abs().max(dy.abs());
                    if forward && (MIN_GAP..=MAX_GAP).contains(&dist) {
                        *counts.entry((dx, dy)).or_default() += 1;
                    }
                }
            }
        }
    }
    // Écarts regroupés à ±1 pixel près (points pas toujours centrés au pixel près).
    let score = |&(dx, dy): &(i32, i32)| -> usize { (-1..=1).flat_map(|a| (-1..=1).map(move |b| (dx + a, dy + b))).filter_map(|k| counts.get(&k)).sum() };
    let best = counts.keys().max_by_key(|k| (score(k), -(k.0.abs() + k.1.abs())))?;
    let share = score(best) as f32 / dots.len() as f32;
    (share >= MIN_SHARE).then_some(Grid { dx: best.0, dy: best.1, share: share.min(1.0) })
}

pub fn analyze(img: &RgbaImage) -> Report {
    let d = dots(img);
    Report { dots: d.len(), grid: grid(&d) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn page() -> RgbaImage {
        RgbaImage::from_pixel(256, 256, Rgba([250, 250, 250, 255]))
    }

    #[test]
    fn printer_grid_is_found() {
        let mut img = page();
        for y in (6..250).step_by(16) {
            for x in (6..250).step_by(16) {
                img.put_pixel(x, y, Rgba([252, 250, 220, 255]));
            }
        }
        let r = analyze(&img);
        assert!(r.dots > 100);
        let g = r.grid.expect("grille");
        assert!((g.dx, g.dy) == (16, 0) || (g.dx, g.dy) == (0, 16), "{g:?}");
        assert!(g.share > 0.8);
    }

    #[test]
    fn scattered_yellow_noise_is_not_a_grid() {
        let mut img = page();
        let mut s = 9u32;
        for _ in 0..300 {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let (x, y) = (5 + (s >> 8) % 246, 5 + (s >> 20) % 246);
            img.put_pixel(x, y, Rgba([252, 250, 220, 255]));
        }
        let r = analyze(&img);
        assert!(r.dots > 200, "{}", r.dots);
        assert_eq!(r.grid, None);
    }

    #[test]
    fn yellow_details_of_a_photo_are_not_counted() {
        // Points jaunes sur fond sombre (une photo, pas une page) : ignorés.
        let mut img = RgbaImage::from_pixel(64, 64, Rgba([40, 60, 30, 255]));
        for i in 0..10 {
            img.put_pixel(5 + i * 5, 20, Rgba([240, 230, 60, 255]));
        }
        assert_eq!(analyze(&img).dots, 0);
    }
}
