//! Sélections : masque de la taille de la toile (0 = hors sélection, 255 = sélectionné,
//! valeurs intermédiaires = bords adoucis). Formes (rectangle, ellipse, lasso), baguette
//! magique (couleurs proches et contiguës), combinaisons (ajouter, retirer, croiser),
//! inversion et adoucissement. Les filtres, le pinceau et le détourage s'y limitent.

use image::{GrayImage, Luma, RgbaImage};

/// Façon de combiner une nouvelle sélection avec l'actuelle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Op {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

/// Combine `new` dans `cur` selon `op`.
pub fn combine(cur: &mut GrayImage, new: &GrayImage, op: Op) {
    for (c, n) in cur.pixels_mut().zip(new.pixels()) {
        let (a, b) = (c[0], n[0]);
        c[0] = match op {
            Op::Replace => b,
            Op::Add => a.max(b),
            Op::Subtract => a.saturating_sub(b),
            Op::Intersect => a.min(b),
        };
    }
}

/// Rectangle (coins inclus, bornés à la toile).
pub fn rect(w: u32, h: u32, x0: f32, y0: f32, x1: f32, y1: f32) -> GrayImage {
    let (ax, bx) = (x0.min(x1).max(0.0) as u32, x0.max(x1).min(w as f32) as u32);
    let (ay, by) = (y0.min(y1).max(0.0) as u32, y0.max(y1).min(h as f32) as u32);
    let mut m = GrayImage::new(w, h);
    for y in ay..by {
        for x in ax..bx {
            m.put_pixel(x, y, Luma([255]));
        }
    }
    m
}

/// Ellipse inscrite dans le rectangle donné (bord anticrénelé sur un pixel).
pub fn ellipse(w: u32, h: u32, x0: f32, y0: f32, x1: f32, y1: f32) -> GrayImage {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (rx, ry) = (((x1 - x0) / 2.0).abs().max(0.5), ((y1 - y0) / 2.0).abs().max(0.5));
    let mut m = GrayImage::new(w, h);
    for (x, y, p) in m.enumerate_pixels_mut() {
        let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
        let d = (dx * dx + dy * dy).sqrt();
        let cov = ((1.0 - d) * rx.min(ry) + 0.5).clamp(0.0, 1.0);
        p[0] = (cov * 255.0) as u8;
    }
    m
}

/// Polygone (lasso), règle pair-impair.
pub fn polygon(w: u32, h: u32, pts: &[(f32, f32)]) -> GrayImage {
    let mut m = GrayImage::new(w, h);
    if pts.len() < 3 {
        return m;
    }
    for y in 0..h {
        let py = y as f32 + 0.5;
        let mut xs: Vec<f32> = Vec::new();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if (a.1 <= py && b.1 > py) || (b.1 <= py && a.1 > py) {
                xs.push(a.0 + (py - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        xs.sort_by(f32::total_cmp);
        for pair in xs.chunks(2) {
            if let [x0, x1] = pair {
                for x in (x0.max(0.0).round() as u32)..(x1.min(w as f32).round() as u32) {
                    m.put_pixel(x, y, Luma([255]));
                }
            }
        }
    }
    m
}

/// Distance entre deux couleurs (0 à 255, transparence comprise).
fn distance(a: &image::Rgba<u8>, b: &image::Rgba<u8>) -> u32 {
    (0..4).map(|k| (a[k] as i32 - b[k] as i32).unsigned_abs()).max().unwrap_or(0)
}

/// Baguette magique : pixels de couleur proche (écart ≤ `tolerance`) de celle du point
/// (`x`, `y`) ; contigus seulement, ou dans toute l'image si `contiguous` est faux.
pub fn magic_wand(img: &RgbaImage, x: u32, y: u32, tolerance: u8, contiguous: bool) -> GrayImage {
    let (w, h) = img.dimensions();
    let mut m = GrayImage::new(w, h);
    if x >= w || y >= h {
        return m;
    }
    let seed = *img.get_pixel(x, y);
    let ok = |p: &image::Rgba<u8>| distance(p, &seed) <= u32::from(tolerance);
    if !contiguous {
        for (px, py, p) in img.enumerate_pixels() {
            if ok(p) {
                m.put_pixel(px, py, Luma([255]));
            }
        }
        return m;
    }
    // Remplissage par pile (pas de récursion : images de toute taille).
    let mut stack = vec![(x, y)];
    while let Some((px, py)) = stack.pop() {
        if m.get_pixel(px, py)[0] != 0 || !ok(img.get_pixel(px, py)) {
            continue;
        }
        m.put_pixel(px, py, Luma([255]));
        if px > 0 {
            stack.push((px - 1, py));
        }
        if py > 0 {
            stack.push((px, py - 1));
        }
        if px + 1 < w {
            stack.push((px + 1, py));
        }
        if py + 1 < h {
            stack.push((px, py + 1));
        }
    }
    m
}

pub fn invert(m: &mut GrayImage) {
    for p in m.pixels_mut() {
        p[0] = 255 - p[0];
    }
}

/// Bords adoucis : flou du masque (rayon en pixels).
pub fn feather(m: &GrayImage, radius: f32) -> GrayImage {
    let rgba = RgbaImage::from_fn(m.width(), m.height(), |x, y| {
        let v = m.get_pixel(x, y)[0];
        image::Rgba([v, v, v, 255])
    });
    let b = crate::filters::gaussian_blur(&rgba, radius);
    GrayImage::from_fn(m.width(), m.height(), |x, y| Luma([b.get_pixel(x, y)[0]]))
}

/// Cadre englobant de la sélection (x, y, largeur, hauteur), `None` si vide.
pub fn bounds(m: &GrayImage) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in m.enumerate_pixels() {
        if p[0] > 0 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    (x0 != u32::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// Contour de la sélection (pixels sélectionnés touchant un pixel non sélectionné), pour
/// les « fourmis » affichées par-dessus l'image.
pub fn outline(m: &GrayImage) -> Vec<(u32, u32)> {
    let (w, h) = m.dimensions();
    let inside = |x: i32, y: i32| x >= 0 && y >= 0 && x < w as i32 && y < h as i32 && m.get_pixel(x as u32, y as u32)[0] >= 128;
    let mut out = Vec::new();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if inside(x, y) && (!inside(x - 1, y) || !inside(x + 1, y) || !inside(x, y - 1) || !inside(x, y + 1)) {
                out.push((x as u32, y as u32));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(m: &GrayImage) -> usize {
        m.pixels().filter(|p| p[0] >= 128).count()
    }

    #[test]
    fn shapes_cover_expected_areas() {
        assert_eq!(count(&rect(20, 20, 2.0, 3.0, 12.0, 8.0)), 50);
        let e = count(&ellipse(40, 40, 0.0, 0.0, 40.0, 40.0));
        assert!((e as f32 - std::f32::consts::PI * 400.0).abs() < 40.0, "disque ≈ πr² : {e}");
        let tri = count(&polygon(20, 20, &[(0.0, 0.0), (20.0, 0.0), (0.0, 20.0)]));
        assert!((tri as i32 - 200).abs() < 25, "triangle ≈ 200 : {tri}");
    }

    #[test]
    fn combining_selections() {
        let mut a = rect(10, 10, 0.0, 0.0, 6.0, 10.0);
        combine(&mut a, &rect(10, 10, 4.0, 0.0, 10.0, 10.0), Op::Intersect);
        assert_eq!(count(&a), 20);
        let mut b = rect(10, 10, 0.0, 0.0, 10.0, 10.0);
        combine(&mut b, &rect(10, 10, 0.0, 0.0, 5.0, 10.0), Op::Subtract);
        assert_eq!(count(&b), 50);
        invert(&mut b);
        assert_eq!(count(&b), 50);
    }

    #[test]
    fn magic_wand_stops_at_other_colors() {
        let mut img = RgbaImage::from_pixel(10, 10, image::Rgba([255, 255, 255, 255]));
        for y in 0..10 {
            img.put_pixel(5, y, image::Rgba([0, 0, 0, 255]));
        }
        img.put_pixel(8, 8, image::Rgba([250, 250, 250, 255]));
        let m = magic_wand(&img, 1, 1, 10, true);
        assert_eq!(count(&m), 50, "moitié gauche seulement (le trait noir arrête)");
        assert_eq!(count(&magic_wand(&img, 1, 1, 10, false)), 90, "toute l'image hors trait");
        assert_eq!(count(&magic_wand(&img, 1, 1, 0, false)), 89, "tolérance nulle : le gris clair exclu");
    }

    #[test]
    fn bounds_and_outline() {
        let m = rect(20, 20, 5.0, 5.0, 10.0, 8.0);
        assert_eq!(bounds(&m), Some((5, 5, 5, 3)));
        assert_eq!(bounds(&GrayImage::new(3, 3)), None);
        assert_eq!(outline(&m).len(), 12, "contour d'un rectangle 5×3");
        let f = feather(&m, 2.0);
        assert!(f.get_pixel(4, 6)[0] > 0 && f.get_pixel(4, 6)[0] < 255, "bord adouci");
    }
}
