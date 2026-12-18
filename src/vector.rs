//! Formes vectorielles d'un calque (outils inspirés d'Inkscape) : rectangle (coins
//! arrondis), ellipse, trait, chemin de Bézier, texte. Chaque forme garde ses propriétés
//! (remplissage, contour, épaisseur, rotation) et reste modifiable ; le rendu anticrénelé
//! passe par tiny-skia, l'export SVG garde les formes vectorielles.

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke as SkStroke, Transform};

/// Couleur RVBA (0 à 255).
pub type Rgba = [u8; 4];

/// Commande d'un chemin (coordonnées dans le repère de la forme).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PathCmd {
    Move(f32, f32),
    Line(f32, f32),
    /// Courbe de Bézier cubique : deux points de contrôle, puis le point d'arrivée.
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ShapeKind {
    /// Rectangle `w` × `h`, coins arrondis de rayon `radius`.
    Rect { w: f32, h: f32, radius: f32 },
    Ellipse { w: f32, h: f32 },
    /// Trait de (0, 0) à (`dx`, `dy`).
    Line { dx: f32, dy: f32 },
    Path(Vec<PathCmd>),
    /// Texte sur une ligne par paragraphe ; `size` en pixels.
    Text { text: String, size: f32, bold: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub kind: ShapeKind,
    /// Position du coin haut-gauche (repère du calque).
    pub x: f32,
    pub y: f32,
    /// Rotation en degrés autour du centre de la forme.
    pub rotation: f32,
    pub fill: Option<Rgba>,
    /// Contour : couleur et épaisseur.
    pub stroke: Option<(Rgba, f32)>,
}

impl Shape {
    pub fn new(kind: ShapeKind, x: f32, y: f32) -> Shape {
        Shape { kind, x, y, rotation: 0.0, fill: None, stroke: Some(([0, 0, 0, 255], 2.0)) }
    }

    /// Taille du cadre de la forme (avant rotation).
    pub fn size(&self) -> (f32, f32) {
        match &self.kind {
            ShapeKind::Rect { w, h, .. } | ShapeKind::Ellipse { w, h } => (*w, *h),
            ShapeKind::Line { dx, dy } => (dx.abs(), dy.abs()),
            ShapeKind::Path(cmds) => {
                let pts = points(cmds);
                let (x1, y1) = pts.iter().fold((0.0f32, 0.0f32), |(a, b), (x, y)| (a.max(*x), b.max(*y)));
                (x1, y1)
            }
            ShapeKind::Text { text, size, bold } => crate::text::measure(text, *size, *bold),
        }
    }

    /// Cadre englobant (repère du calque, sans rotation) : x, y, largeur, hauteur.
    pub fn bounds(&self) -> [f32; 4] {
        let (w, h) = self.size();
        match &self.kind {
            ShapeKind::Line { dx, dy } => [self.x + dx.min(0.0), self.y + dy.min(0.0), w, h],
            _ => [self.x, self.y, w, h],
        }
    }

    /// Le point (repère du calque) est-il sur la forme ? Tolérance `tol` pixels (contour).
    pub fn hit(&self, px: f32, py: f32, tol: f32) -> bool {
        let [x, y, w, h] = self.bounds();
        // Point ramené dans le repère non tourné de la forme.
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let a = -self.rotation.to_radians();
        let (dx, dy) = (px - cx, py - cy);
        let (qx, qy) = (cx + dx * a.cos() - dy * a.sin(), cy + dx * a.sin() + dy * a.cos());
        match &self.kind {
            ShapeKind::Line { dx, dy } => {
                let (ax, ay, bx, by) = (self.x, self.y, self.x + dx, self.y + dy);
                let (vx, vy) = (bx - ax, by - ay);
                let len2 = (vx * vx + vy * vy).max(1e-6);
                let t = (((qx - ax) * vx + (qy - ay) * vy) / len2).clamp(0.0, 1.0);
                (qx - (ax + t * vx)).hypot(qy - (ay + t * vy)) <= tol + self.stroke.map_or(1.0, |s| s.1 / 2.0)
            }
            _ => qx >= x - tol && qx <= x + w + tol && qy >= y - tol && qy <= y + h + tol,
        }
    }

    /// Chemin tiny-skia de la forme, dans son repère (le texte est rendu à part).
    fn path(&self) -> Option<tiny_skia::Path> {
        let mut pb = PathBuilder::new();
        match &self.kind {
            ShapeKind::Rect { w, h, radius } => {
                let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
                if r <= 0.0 {
                    pb.push_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, w.max(0.5), h.max(0.5))?);
                } else {
                    // Coins arrondis : quarts de cercle approchés par des courbes cubiques.
                    let k = 0.552_284_8 * r;
                    let (w, h) = (*w, *h);
                    pb.move_to(r, 0.0);
                    pb.line_to(w - r, 0.0);
                    pb.cubic_to(w - r + k, 0.0, w, r - k, w, r);
                    pb.line_to(w, h - r);
                    pb.cubic_to(w, h - r + k, w - r + k, h, w - r, h);
                    pb.line_to(r, h);
                    pb.cubic_to(r - k, h, 0.0, h - r + k, 0.0, h - r);
                    pb.line_to(0.0, r);
                    pb.cubic_to(0.0, r - k, r - k, 0.0, r, 0.0);
                    pb.close();
                }
            }
            ShapeKind::Ellipse { w, h } => pb.push_oval(tiny_skia::Rect::from_xywh(0.0, 0.0, w.max(0.5), h.max(0.5))?),
            ShapeKind::Line { dx, dy } => {
                pb.move_to(0.0, 0.0);
                pb.line_to(*dx, *dy);
            }
            ShapeKind::Path(cmds) => {
                for c in cmds {
                    match *c {
                        PathCmd::Move(x, y) => pb.move_to(x, y),
                        PathCmd::Line(x, y) => pb.line_to(x, y),
                        PathCmd::Cubic(a, b, c, d, e, f) => pb.cubic_to(a, b, c, d, e, f),
                        PathCmd::Close => pb.close(),
                    }
                }
            }
            ShapeKind::Text { .. } => return None,
        }
        pb.finish()
    }

    /// Transformation repère de la forme → repère du calque (position puis rotation).
    fn transform(&self) -> Transform {
        let (w, h) = self.size();
        let (cx, cy) = (w / 2.0, h / 2.0);
        Transform::from_translate(self.x, self.y).pre_rotate_at(self.rotation, cx, cy)
    }
}

/// Points d'un chemin (extrémités et points de contrôle).
fn points(cmds: &[PathCmd]) -> Vec<(f32, f32)> {
    cmds.iter()
        .flat_map(|c| match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => vec![(x, y)],
            PathCmd::Cubic(a, b, c, d, e, f) => vec![(a, b), (c, d), (e, f)],
            PathCmd::Close => vec![],
        })
        .collect()
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], c[3]);
    p.anti_alias = true;
    p
}

/// Rendu des formes sur une image `w` × `h` transparente.
pub fn render(shapes: &[Shape], w: u32, h: u32) -> RgbaImage {
    let Some(mut pm) = Pixmap::new(w.max(1), h.max(1)) else { return RgbaImage::new(w, h) };
    for s in shapes {
        draw(&mut pm, s);
    }
    pixmap_to_image(&pm)
}

/// Dessine une forme sur une surface tiny-skia.
pub fn draw(pm: &mut Pixmap, s: &Shape) {
    let t = s.transform();
    if let ShapeKind::Text { text, size, bold } = &s.kind {
        if let Some(c) = s.fill.or(s.stroke.map(|st| st.0)) {
            crate::text::draw(pm, text, *size, *bold, c, t);
        }
        return;
    }
    let Some(path) = s.path() else { return };
    if let Some(f) = s.fill {
        pm.fill_path(&path, &paint(f), FillRule::Winding, t, None);
    }
    if let Some((c, width)) = s.stroke {
        let st = SkStroke { width: width.max(0.1), line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..SkStroke::default() };
        pm.stroke_path(&path, &paint(c), &st, t, None);
    }
}

/// Surface tiny-skia (prémultipliée) → image RVBA ordinaire.
pub fn pixmap_to_image(pm: &Pixmap) -> RgbaImage {
    let mut out = RgbaImage::new(pm.width(), pm.height());
    for (o, p) in out.pixels_mut().zip(pm.pixels()) {
        let c = p.demultiply();
        *o = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    out
}

/// Image RVBA → surface tiny-skia (pour dessiner par-dessus).
#[cfg(test)]
pub fn image_to_pixmap(img: &RgbaImage) -> Option<Pixmap> {
    let mut pm = Pixmap::new(img.width(), img.height())?;
    for (p, i) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
        *p = tiny_skia::ColorU8::from_rgba(i[0], i[1], i[2], i[3]).premultiply();
    }
    Some(pm)
}

fn hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Formes en SVG (éléments seuls, repère du calque décalé de `ox`, `oy`).
pub fn to_svg(shapes: &[Shape], ox: f32, oy: f32) -> String {
    let mut out = String::new();
    for s in shapes {
        let (w, h) = s.size();
        let transform = format!("translate({} {}) rotate({} {} {})", s.x + ox, s.y + oy, s.rotation, w / 2.0, h / 2.0);
        let fill = s.fill.map_or("none".to_owned(), hex);
        let fill_op = s.fill.map_or(1.0, |c| c[3] as f32 / 255.0);
        let stroke = s.stroke.map_or(String::from("stroke=\"none\""), |(c, wd)| format!("stroke=\"{}\" stroke-opacity=\"{}\" stroke-width=\"{wd}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"", hex(c), c[3] as f32 / 255.0));
        let style = format!("fill=\"{fill}\" fill-opacity=\"{fill_op}\" {stroke} transform=\"{transform}\"");
        let el = match &s.kind {
            ShapeKind::Rect { w, h, radius } => format!("<rect width=\"{w}\" height=\"{h}\" rx=\"{radius}\" {style}/>"),
            ShapeKind::Ellipse { w, h } => format!("<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {style}/>", w / 2.0, h / 2.0, w / 2.0, h / 2.0),
            ShapeKind::Line { dx, dy } => format!("<line x1=\"0\" y1=\"0\" x2=\"{dx}\" y2=\"{dy}\" {style}/>"),
            ShapeKind::Path(cmds) => {
                let d: Vec<String> = cmds
                    .iter()
                    .map(|c| match *c {
                        PathCmd::Move(x, y) => format!("M{x} {y}"),
                        PathCmd::Line(x, y) => format!("L{x} {y}"),
                        PathCmd::Cubic(a, b, c, d, e, f) => format!("C{a} {b} {c} {d} {e} {f}"),
                        PathCmd::Close => "Z".into(),
                    })
                    .collect();
                format!("<path d=\"{}\" {style}/>", d.join(" "))
            }
            ShapeKind::Text { text, size, bold } => {
                let weight = if *bold { "bold" } else { "normal" };
                let color = s.fill.or(s.stroke.map(|st| st.0)).unwrap_or([0, 0, 0, 255]);
                let lines: String = text.lines().enumerate().map(|(i, l)| format!("<tspan x=\"0\" dy=\"{}\">{}</tspan>", if i == 0 { *size } else { size * 1.25 }, xml(l))).collect();
                format!("<text font-family=\"Inter, sans-serif\" font-size=\"{size}\" font-weight=\"{weight}\" fill=\"{}\" transform=\"{transform}\">{lines}</text>", hex(color))
            }
        };
        out.push_str(&el);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Rgba {
        [255, 0, 0, 255]
    }

    #[test]
    fn filled_rectangle_is_drawn_where_expected() {
        let mut s = Shape::new(ShapeKind::Rect { w: 10.0, h: 10.0, radius: 0.0 }, 5.0, 5.0);
        s.fill = Some(red());
        s.stroke = None;
        let img = render(&[s], 30, 30);
        assert_eq!(img.get_pixel(10, 10).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(20, 20)[3], 0, "hors de la forme : transparent");
    }

    #[test]
    fn rotation_moves_the_corners() {
        let mut s = Shape::new(ShapeKind::Rect { w: 20.0, h: 4.0, radius: 0.0 }, 10.0, 18.0);
        s.fill = Some(red());
        s.stroke = None;
        let flat = render(std::slice::from_ref(&s), 40, 40);
        s.rotation = 90.0;
        let turned = render(&[s.clone()], 40, 40);
        assert_eq!(flat.get_pixel(12, 20)[3], 255);
        assert_eq!(turned.get_pixel(12, 20)[3], 0, "après un quart de tour, l'extrémité n'y est plus");
        assert_eq!(turned.get_pixel(20, 12)[3], 255, "elle est en haut");
        assert!(s.hit(20.0, 12.0, 0.5) && !s.hit(12.0, 20.0, 0.5));
    }

    #[test]
    fn line_hit_test_uses_the_segment() {
        let s = Shape::new(ShapeKind::Line { dx: 100.0, dy: 0.0 }, 0.0, 50.0);
        assert!(s.hit(50.0, 51.0, 2.0));
        assert!(!s.hit(50.0, 60.0, 2.0));
    }

    #[test]
    fn svg_keeps_vector_shapes_and_escapes_text() {
        let mut t = Shape::new(ShapeKind::Text { text: "a<b".into(), size: 20.0, bold: false }, 1.0, 2.0);
        t.fill = Some(red());
        let e = Shape::new(ShapeKind::Ellipse { w: 10.0, h: 6.0 }, 0.0, 0.0);
        let svg = to_svg(&[t, e], 0.0, 0.0);
        assert!(svg.contains("<ellipse cx=\"5\" cy=\"3\" rx=\"5\" ry=\"3\""));
        assert!(svg.contains("a&lt;b") && svg.contains("fill=\"#ff0000\""));
    }

    #[test]
    fn pixmap_round_trip() {
        let img = RgbaImage::from_pixel(3, 2, image::Rgba([10, 200, 30, 255]));
        assert_eq!(pixmap_to_image(&image_to_pixmap(&img).unwrap()), img);
    }
}
