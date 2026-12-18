//! Texte dessiné dans l'image (formes « texte » des calques vectoriels), avec la police
//! Inter de l'interface (fournie par le kit) : même rendu partout, sans dépendre des
//! polices installées. Une ligne par paragraphe, interligne de 1,25.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

/// Interligne (multiple de la taille).
const LINE: f32 = 1.25;

fn font(bold: bool) -> FontRef<'static> {
    let bytes = if bold { rusty_ui::theme::FONT_BOLD } else { rusty_ui::theme::FONT_REGULAR };
    FontRef::try_from_slice(bytes).expect("police intégrée du kit")
}

/// Largeur et hauteur du texte en pixels.
pub fn measure(text: &str, size: f32, bold: bool) -> (f32, f32) {
    let f = font(bold);
    let sf = f.as_scaled(PxScale::from(size.max(1.0)));
    let lines: Vec<&str> = if text.is_empty() { vec![""] } else { text.lines().collect() };
    let width = lines.iter().map(|l| line_width(&sf, l)).fold(0.0, f32::max);
    (width, size * LINE * lines.len().max(1) as f32)
}

fn line_width<F: Font, S: ScaleFont<F>>(sf: &S, line: &str) -> f32 {
    let mut w = 0.0;
    let mut prev = None;
    for c in line.chars() {
        let id = sf.glyph_id(c);
        if let Some(p) = prev {
            w += sf.kern(p, id);
        }
        w += sf.h_advance(id);
        prev = Some(id);
    }
    w
}

/// Texte rendu seul (fond transparent), couleur `color`.
pub fn rasterize(text: &str, size: f32, bold: bool, color: [u8; 4]) -> Option<Pixmap> {
    let f = font(bold);
    let scale = PxScale::from(size.max(1.0));
    let sf = f.as_scaled(scale);
    let (w, h) = measure(text, size, bold);
    let mut pm = Pixmap::new(w.ceil().max(1.0) as u32 + 2, h.ceil().max(1.0) as u32 + 2)?;
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    for (i, line) in text.lines().enumerate() {
        let baseline = size * LINE * i as f32 + sf.ascent() + (size * (LINE - 1.0)) / 2.0;
        let mut x = 0.0;
        let mut prev = None;
        for c in line.chars() {
            let id = sf.glyph_id(c);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            let glyph = id.with_scale_and_position(scale, ab_glyph::point(x, baseline));
            x += sf.h_advance(id);
            prev = Some(id);
            let Some(outline) = f.outline_glyph(glyph) else { continue };
            let b = outline.px_bounds();
            let data = pm.pixels_mut();
            outline.draw(|gx, gy, cov| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px < 0 || py < 0 || px >= pw || py >= ph {
                    return;
                }
                let a = (cov.clamp(0.0, 1.0) * color[3] as f32) as u8;
                let idx = (py * pw + px) as usize;
                // Glyphes qui se chevauchent (rare) : on garde la couverture la plus forte.
                if a > data[idx].alpha() {
                    data[idx] = tiny_skia::ColorU8::from_rgba(color[0], color[1], color[2], a).premultiply();
                }
            });
        }
    }
    Some(pm)
}

/// Dessine le texte sur `pm`, placé par `t` (position et rotation de la forme).
pub fn draw(pm: &mut Pixmap, text: &str, size: f32, bold: bool, color: [u8; 4], t: Transform) {
    if let Some(glyphs) = rasterize(text, size, bold, color) {
        pm.draw_pixmap(0, 0, glyphs.as_ref(), &PixmapPaint::default(), t, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_grow_with_text_and_lines() {
        let (w1, h1) = measure("Hello", 20.0, false);
        let (w2, _) = measure("Hello world", 20.0, false);
        let (_, h2) = measure("a\nb", 20.0, false);
        assert!(w2 > w1 && w1 > 20.0);
        assert!((h2 - 2.0 * h1).abs() < 0.01);
        assert!(measure("W", 20.0, true).0 >= measure("W", 20.0, false).0, "le gras est au moins aussi large");
    }

    #[test]
    fn text_puts_ink_on_the_image() {
        let pm = rasterize("Test", 32.0, false, [0, 0, 0, 255]).unwrap();
        let inked = pm.pixels().iter().filter(|p| p.alpha() > 128).count();
        assert!(inked > 50, "pixels d'encre : {inked}");
    }
}
