//! Isolement du sujet avant amplification : ce qui ne vient pas de lui est retiré pour que
//! seules ses variations propres (pouls, respiration, vibration) soient amplifiées.
//!
//! - **Retouches au pinceau** : ajout ou retrait au masque, tracés sur une image puis
//!   reportés sur toutes les autres en suivant le déplacement du sujet.
//! - **Lumière** : les variations globales (lampe qui scintille, nuage) sont lues hors du
//!   sujet et retirées de toute l'image (`pulse::compensate_light`).
//! - **Stabilisation** : chaque image est recalée pour que le sujet reste immobile ; son
//!   déplacement n'est plus confondu avec un mouvement à amplifier.

use super::{pulse, track, Clip};
use image::{GrayImage, Luma};

/// Masque du sujet image par image et déplacement du sujet (pixels) par rapport à l'image
/// de référence `reference` (index dans le passage).
#[derive(Clone, Debug, Default)]
pub struct Subject {
    pub masks: Vec<GrayImage>,
    pub offsets: Vec<(f32, f32)>,
    pub reference: usize,
}

/// Retouches au pinceau, dans le repère de l'image de référence du sujet.
#[derive(Clone, Debug)]
pub struct Strokes {
    pub add: GrayImage,
    pub remove: GrayImage,
}

impl Strokes {
    pub fn new(w: u32, h: u32) -> Strokes {
        Strokes { add: GrayImage::new(w, h), remove: GrayImage::new(w, h) }
    }

    pub fn is_empty(&self) -> bool {
        self.add.pixels().all(|p| p[0] == 0) && self.remove.pixels().all(|p| p[0] == 0)
    }

    /// Touche de pinceau ronde en `(x, y)` (repère de référence), bord adouci sur 30 % du
    /// rayon. Ajouter efface le retrait au même endroit, et inversement.
    pub fn dab(&mut self, x: f32, y: f32, radius: f32, add: bool) {
        let (paint, erase) = if add { (&mut self.add, &mut self.remove) } else { (&mut self.remove, &mut self.add) };
        let (w, h) = paint.dimensions();
        let soft = (radius * 0.3).max(1.0);
        let (x0, x1) = ((x - radius).floor().max(0.0) as u32, ((x + radius).ceil().max(0.0) as u32).min(w));
        let (y0, y1) = ((y - radius).floor().max(0.0) as u32, ((y + radius).ceil().max(0.0) as u32).min(h));
        for py in y0..y1 {
            for px in x0..x1 {
                let d = ((px as f32 + 0.5 - x).powi(2) + (py as f32 + 0.5 - y).powi(2)).sqrt();
                let v = (((radius - d) / soft).clamp(0.0, 1.0) * 255.0) as u8;
                if v > 0 {
                    let p = paint.get_pixel_mut(px, py);
                    p[0] = p[0].max(v);
                    let e = erase.get_pixel_mut(px, py);
                    e[0] = e[0].min(255 - v);
                }
            }
        }
    }

    /// Masque retouché : ajouts puis retraits, décalés de `offset` (position du sujet).
    pub fn apply(&self, mask: &GrayImage, offset: (f32, f32)) -> GrayImage {
        let (add, remove) = (track::shift_mask(&self.add, -offset.0, -offset.1), track::shift_mask(&self.remove, -offset.0, -offset.1));
        GrayImage::from_fn(mask.width(), mask.height(), |x, y| {
            let m = mask.get_pixel(x, y)[0].max(add.get_pixel(x, y)[0]);
            Luma([m.min(255 - remove.get_pixel(x, y)[0])])
        })
    }
}

/// Préparation choisie par l'utilisateur.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub stabilize: bool,
    pub light: bool,
}

/// Masques finaux (retouches appliquées).
pub fn final_masks(subject: &Subject, strokes: Option<&Strokes>) -> Vec<GrayImage> {
    (0..subject.masks.len()).map(|i| frame_mask(subject, strokes, i)).collect()
}

/// Masque final d'une image (retouches appliquées).
pub fn frame_mask(subject: &Subject, strokes: Option<&Strokes>, i: usize) -> GrayImage {
    let m = &subject.masks[i];
    match strokes.filter(|s| !s.is_empty() && s.add.dimensions() == m.dimensions()) {
        Some(s) => s.apply(m, offset_from_reference(subject, i)),
        None => m.clone(),
    }
}

/// Déplacement du sujet sur l'image `i` par rapport à l'image de référence.
pub fn offset_from_reference(subject: &Subject, i: usize) -> (f32, f32) {
    rel(subject, subject.offsets.get(i).copied().unwrap_or((0.0, 0.0)))
}

/// Décalage d'une image par rapport à l'image de référence du sujet.
fn rel(subject: &Subject, o: (f32, f32)) -> (f32, f32) {
    let r = subject.offsets.get(subject.reference).copied().unwrap_or((0.0, 0.0));
    (o.0 - r.0, o.1 - r.1)
}

/// Clip et masques prêts pour l'amplification.
pub fn prepare(clip: &Clip, subject: Option<&Subject>, strokes: Option<&Strokes>, opts: Options) -> (Clip, Option<Vec<GrayImage>>) {
    let Some(subject) = subject.filter(|s| s.masks.len() == clip.len()) else { return (clip.clone(), None) };
    let mut masks = final_masks(subject, strokes);
    let mut out = None;
    if opts.light {
        out = pulse::compensate_light(clip, &pulse::background_of(&masks));
    }
    if opts.stabilize && subject.offsets.len() == clip.len() {
        let offsets: Vec<(f32, f32)> = subject.offsets.iter().map(|&o| rel(subject, o)).collect();
        out = Some(track::stabilize(out.as_ref().unwrap_or(clip), &offsets));
        masks = masks.iter().zip(&offsets).map(|(m, &(dx, dy))| track::shift_mask(m, dx, dy)).collect();
    }
    (out.unwrap_or_else(|| clip.clone()), Some(masks))
}

/// Sujet ramené à une autre taille d'image (aperçu réduit).
pub fn scaled(subject: &Subject, w: u32, h: u32, n: usize) -> Subject {
    let k = w as f32 / subject.masks.first().map_or(w, |m| m.width()).max(1) as f32;
    Subject {
        masks: subject.masks.iter().take(n).map(|m| image::imageops::resize(m, w, h, image::imageops::FilterType::Triangle)).collect(),
        offsets: subject.offsets.iter().take(n).map(|&(x, y)| (x * k, y * k)).collect(),
        reference: subject.reference.min(n.saturating_sub(1)),
    }
}

/// Retouches ramenées à une autre taille.
pub fn scaled_strokes(s: &Strokes, w: u32, h: u32) -> Strokes {
    let f = image::imageops::FilterType::Triangle;
    Strokes { add: image::imageops::resize(&s.add, w, h, f), remove: image::imageops::resize(&s.remove, w, h, f) }
}

/// Sujet d'un rectangle suivi : déplacement précis, masque du rectangle (bords adoucis).
pub fn from_rect(clip: &Clip, from: usize, rect: track::Rect) -> Subject {
    let (w, h) = clip.size();
    let path = track::track(clip, from, rect);
    let offsets = track::refine(clip, from, &path);
    let base = track::rect_mask(w, h, rect, (w.min(h) as f32 / 40.0).max(2.0));
    let masks = offsets.iter().map(|&(dx, dy)| track::shift_mask(&base, -dx, -dy)).collect();
    Subject { masks, offsets, reference: from }
}

/// Sujet d'un masque tracé sur l'image `from` (clic IA) : suivi de son cadre, masque
/// déplacé avec lui.
pub fn from_mask(clip: &Clip, from: usize, mask: &GrayImage) -> Option<Subject> {
    let (bx, by, bw, bh) = crate::selection::bounds(mask)?;
    let path = track::track(clip, from, (bx, by, bw.max(8), bh.max(8)));
    let offsets = track::refine(clip, from, &path);
    let masks = offsets.iter().map(|&(dx, dy)| track::shift_mask(mask, -dx, -dy)).collect();
    Some(Subject { masks, offsets, reference: from })
}

/// Sujet de masques calculés par l'IA sur des images clés `(index, masque)` (toutes les
/// images si le calcul est assez rapide). Le déplacement est suivi sur le cadre du premier
/// masque ; entre deux images clés, le masque de la plus proche est déplacé avec le sujet.
pub fn from_keyframes(clip: &Clip, keys: &[(usize, GrayImage)]) -> Option<Subject> {
    let (k0, m0) = keys.first()?;
    let offsets = match crate::selection::bounds(m0) {
        Some((bx, by, bw, bh)) => track::refine(clip, *k0, &track::track(clip, *k0, (bx, by, bw.max(8), bh.max(8)))),
        None => vec![(0.0, 0.0); clip.len()],
    };
    let masks = (0..clip.len())
        .map(|i| {
            let (k, m) = keys.iter().min_by_key(|(k, _)| k.abs_diff(i)).expect("au moins une image clé");
            if *k == i {
                return m.clone();
            }
            let (a, b) = (offsets[*k], offsets[i]);
            track::shift_mask(m, a.0 - b.0, a.1 - b.1)
        })
        .collect();
    Some(Subject { masks, offsets, reference: *k0 })
}

/// Sujet « visage » : cadres détectés image par image (un `None` = pas de visage), le plus
/// proche du précédent si plusieurs. Les trous sont comblés par le dernier cadre vu ; le
/// déplacement est lissé puis affiné. Masque : ellipse du visage, un peu élargie.
pub fn from_faces(clip: &Clip, faces: &[Vec<egui::Rect>]) -> Option<Subject> {
    let (w, h) = clip.size();
    let first = faces.iter().position(|f| !f.is_empty())?;
    let mut cur = faces[first][0];
    let rects: Vec<egui::Rect> = (0..clip.len())
        .map(|i| {
            if let Some(best) = faces.get(i).and_then(|f| f.iter().min_by(|a, b| (a.center() - cur.center()).length().total_cmp(&(b.center() - cur.center()).length()))) {
                // Un saut énorme (autre personne) est ignoré.
                if (best.center() - cur.center()).length() < cur.width() {
                    cur = *best;
                }
            }
            cur
        })
        .collect();
    let base = rects[first];
    let centers: Vec<(f32, f32)> = rects.iter().map(|r| (r.center().x - base.center().x, r.center().y - base.center().y)).collect();
    let smooth = track::smooth(&centers, 2);
    let to_rect = |r: egui::Rect| (r.min.x.max(0.0) as u32, r.min.y.max(0.0) as u32, (r.width() as u32).max(8), (r.height() as u32).max(8));
    let path: Vec<track::Rect> = smooth.iter().map(|&(dx, dy)| to_rect(base.translate(egui::vec2(dx, dy)))).collect();
    let offsets = track::refine(clip, first, &path);
    let mask = ellipse_mask(w, h, base.expand2(egui::vec2(base.width() * 0.05, base.height() * 0.1)));
    let masks = offsets.iter().map(|&(dx, dy)| track::shift_mask(&mask, -dx, -dy)).collect();
    Some(Subject { masks, offsets, reference: first })
}

/// Ellipse inscrite dans `r`, bord adouci sur 3 % de sa taille.
pub fn ellipse_mask(w: u32, h: u32, r: egui::Rect) -> GrayImage {
    let (c, a, b) = (r.center(), (r.width() / 2.0).max(1.0), (r.height() / 2.0).max(1.0));
    let soft = 0.06;
    GrayImage::from_fn(w, h, |x, y| {
        let d = (((x as f32 + 0.5 - c.x) / a).powi(2) + ((y as f32 + 0.5 - c.y) / b).powi(2)).sqrt();
        Luma([(((1.0 - d) / soft + 0.5).clamp(0.0, 1.0) * 255.0) as u8])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::Frame;
    use std::sync::Arc;

    #[test]
    fn strokes_add_and_remove_follow_the_subject() {
        let mut s = Strokes::new(40, 30);
        s.dab(10.0, 10.0, 4.0, true);
        s.dab(30.0, 20.0, 4.0, false);
        let full = GrayImage::from_pixel(40, 30, Luma([0]));
        // Sujet déplacé de (+5, +2) : l'ajout suit.
        let m = s.apply(&full, (5.0, 2.0));
        assert_eq!(m.get_pixel(15, 12)[0], 255, "ajout déplacé avec le sujet");
        assert_eq!(m.get_pixel(10, 10)[0], 0);
        let all = GrayImage::from_pixel(40, 30, Luma([255]));
        let m = s.apply(&all, (0.0, 0.0));
        assert_eq!(m.get_pixel(30, 20)[0], 0, "retrait");
        assert_eq!(m.get_pixel(5, 25)[0], 255, "reste intact");
        // Ajouter par-dessus un retrait l'annule.
        s.dab(30.0, 20.0, 4.0, true);
        assert_eq!(s.apply(&all, (0.0, 0.0)).get_pixel(30, 20)[0], 255);
    }

    /// Carré texturé qui se déplace et dont la teinte bat, sous une lampe qui scintille.
    fn moving_pulsing() -> Clip {
        let frames = (0..40)
            .map(|i| {
                let ox = 20.0 + 1.5 * i as f32;
                let light = 1.0 + 0.05 * (i as f32 * 0.9).sin();
                let img = image::RgbaImage::from_fn(120, 60, |x, y| {
                    let lx = x as f32 - ox;
                    let v = if (0.0..30.0).contains(&lx) && (15..45).contains(&y) { 150.0 + 60.0 * ((lx * 0.4).sin() * (y as f32 * 0.3).cos()) } else { 90.0 };
                    let c = (v * light).round().clamp(0.0, 255.0) as u8;
                    image::Rgba([c, c, c, 255])
                });
                Frame { image: Arc::new(img), delay_ms: 40 }
            })
            .collect();
        Clip { frames }
    }

    #[test]
    fn stabilized_subject_stays_still_and_light_is_flat() {
        let clip = moving_pulsing();
        let subject = from_rect(&clip, 0, (20, 15, 30, 30));
        let (out, masks) = prepare(&clip, Some(&subject), None, Options { stabilize: true, light: true });
        let masks = masks.unwrap();
        // Le sujet reste au même endroit : sa texture ne bouge plus (à l'arrondi près).
        let v0 = out.frames[0].image.get_pixel(30, 30)[0] as i32;
        for f in &out.frames {
            assert!((f.image.get_pixel(30, 30)[0] as i32 - v0).abs() <= 6, "{} contre {v0}", f.image.get_pixel(30, 30)[0]);
        }
        // Les masques stabilisés restent sur le sujet.
        assert!(masks.iter().all(|m| m.get_pixel(35, 30)[0] > 200));
        // La lumière ne scintille plus sur le fond.
        let bg: Vec<u8> = out.frames.iter().map(|f| f.image.get_pixel(110, 5)[0]).collect();
        assert!(bg.iter().max().unwrap() - bg.iter().min().unwrap() <= 2, "{bg:?}");
    }

    #[test]
    fn faces_with_gaps_give_a_continuous_subject() {
        let clip = moving_pulsing();
        let faces: Vec<Vec<egui::Rect>> = (0..40)
            .map(|i| if i % 5 == 3 { vec![] } else { vec![egui::Rect::from_min_size(egui::pos2(20.0 + 1.5 * i as f32, 15.0), egui::vec2(30.0, 30.0))] })
            .collect();
        let s = from_faces(&clip, &faces).unwrap();
        assert_eq!(s.masks.len(), 40);
        let (dx, _) = s.offsets[39];
        assert!((dx - 1.5 * 39.0).abs() < 1.0, "{dx}");
        assert!(s.masks[39].get_pixel((20.0 + 1.5 * 39.0 + 15.0) as u32, 30)[0] > 200);
    }

    #[test]
    fn keyframe_masks_follow_the_subject_in_between() {
        let clip = moving_pulsing();
        let key = |i: usize| {
            let x0 = 20 + (1.5 * i as f32) as u32;
            (i, GrayImage::from_fn(120, 60, |x, y| Luma([if (x0..x0 + 30).contains(&x) && (15..45).contains(&y) { 255 } else { 0 }])))
        };
        let s = from_keyframes(&clip, &[key(0), key(20)]).unwrap();
        // Image 10 (pas d'image clé) : masque déplacé de 15 px avec le sujet.
        assert!(s.masks[10].get_pixel(20 + 15 + 2, 30)[0] > 200);
        assert!(s.masks[10].get_pixel(20 + 15 - 3, 30)[0] < 50);
        assert_eq!(s.masks[20], key(20).1, "image clé gardée telle quelle");
    }

    #[test]
    fn ellipse_mask_is_inside_out() {
        let m = ellipse_mask(100, 80, egui::Rect::from_min_size(egui::pos2(20.0, 10.0), egui::vec2(60.0, 60.0)));
        assert_eq!(m.get_pixel(50, 40)[0], 255);
        assert_eq!(m.get_pixel(21, 11)[0], 0, "coin du cadre hors de l'ellipse");
    }
}
