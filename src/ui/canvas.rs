//! Toile : affichage de l'image (zoom, déplacement de la vue, damier sous la
//! transparence), contour de la sélection, aperçus pendant un geste, et comportement de
//! chaque outil.

use super::tools::Tool;
use crate::app::App;
use crate::doc::{Content, Layer, LayerId};
use crate::vector::{PathCmd, Shape, ShapeKind};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};
use image::GrayImage;
use rusty_ui::tokens as tk;

const ZOOM_MIN: f32 = 0.02;
const ZOOM_MAX: f32 = 64.0;

/// Geste en cours sur la toile.
enum Gesture {
    /// Trait de pinceau ou de gomme : dernier point, couverture déjà posée.
    Stroke { layer: LayerId, last: (f32, f32), done: GrayImage },
    /// Cadre tiré (sélection, forme, recadrage, dégradé) : point de départ.
    Drag { start: (f32, f32) },
    Lasso(Vec<(f32, f32)>),
    MoveLayer { layer: LayerId, start: (f32, f32), orig: (i32, i32) },
    MoveShape { layer: LayerId, index: usize, start: (f32, f32), orig: (f32, f32) },
    Pan { start: Pos2, orig: Vec2 },
    Pencil(Vec<(f32, f32)>),
    Polyline(Vec<(f32, f32)>),
    /// Lignes de découpe en cours (angles posés un par un).
    PolyLasso(Vec<(f32, f32)>),
}

/// Distance (pixels d'écran) sous laquelle un clic sur le premier angle ferme la découpe.
const CLOSE_RADIUS: f32 = 8.0;

pub struct CanvasState {
    pub zoom: f32,
    pub pan: Vec2,
    /// Ajuster l'image à la fenêtre à la prochaine image affichée.
    pub fit: bool,
    texture: Option<egui::TextureHandle>,
    tex_rev: u64,
    gesture: Option<Gesture>,
    /// Contour de la sélection (cache) : révision et points.
    outline: (u64, Vec<(u32, u32)>),
    /// Zone sélectionnée teintée (cache) : masque dont elle vient et sa texture.
    selection_tint: Option<(GrayImage, egui::TextureHandle)>,
    /// Forme sélectionnée du calque vectoriel actif.
    pub selected_shape: Option<usize>,
    /// Position du pointeur sur l'image (barre d'état).
    pub pointer: Option<(i32, i32)>,
    /// Dernière ligne mesurée (coordonnées de l'image) et échelle de cette image.
    pub measure: Option<((f32, f32), (f32, f32))>,
    pub scale: Option<crate::measure::Scale>,
}

impl Default for CanvasState {
    fn default() -> Self {
        CanvasState { zoom: 1.0, pan: Vec2::ZERO, fit: true, texture: None, tex_rev: 0, gesture: None, outline: (0, vec![]), selection_tint: None, selected_shape: None, pointer: None, measure: None, scale: None }
    }
}

impl CanvasState {
    pub fn cancel_gesture(&mut self) {
        self.gesture = None;
    }

    /// Ligne brisée en cours (Entrée la termine).
    pub fn polyline_active(&self) -> bool {
        matches!(self.gesture, Some(Gesture::Polyline(_)))
    }
}

/// Teinte de la zone sélectionnée : la sélection reste visible tant qu'on ne la retire pas
/// (Ctrl+D, Échap sans geste en cours, ou « Désélectionner »), même en changeant d'outil.
fn selection_tint(ctx: &egui::Context, mask: &GrayImage) -> egui::TextureHandle {
    let (r, g, b) = (tk::ACCENT_TEAL.r(), tk::ACCENT_TEAL.g(), tk::ACCENT_TEAL.b());
    let rgba: Vec<u8> = mask.pixels().flat_map(|m| [r, g, b, (m[0] as u32 * 70 / 255) as u8]).collect();
    let img = egui::ColorImage::from_rgba_unmultiplied([mask.width() as usize, mask.height() as usize], &rgba);
    ctx.load_texture("rusty_photo_selection", img, egui::TextureOptions::NEAREST)
}

/// Fond derrière l'image (zones transparentes) : damier ou couleur unie, au choix, pour
/// mieux voir ce qui est transparent ou presque.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    #[default]
    Checker,
    Black,
    White,
    Grey,
    /// Couleur choisie (`ToolState::backdrop_color`).
    Custom,
}

impl Backdrop {
    pub const ALL: [(Backdrop, &'static str); 5] = [(Backdrop::Checker, "bg.checker"), (Backdrop::Black, "bg.black"), (Backdrop::White, "bg.white"), (Backdrop::Grey, "bg.grey"), (Backdrop::Custom, "bg.custom")];
}

/// Peint le fond choisi dans `r`.
pub fn paint_backdrop(p: &egui::Painter, r: Rect, b: Backdrop, custom: [u8; 3]) {
    let color = match b {
        Backdrop::Checker => return checkerboard(p, r),
        Backdrop::Black => Color32::BLACK,
        Backdrop::White => Color32::WHITE,
        Backdrop::Grey => Color32::from_gray(128),
        Backdrop::Custom => Color32::from_rgb(custom[0], custom[1], custom[2]),
    };
    p.rect_filled(r, 0.0, color);
}

/// Damier sous les zones transparentes.
fn checkerboard(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, 0.0, Color32::from_gray(200));
    let s = 10.0;
    let (cols, rows) = ((r.width() / s).ceil() as i32, (r.height() / s).ceil() as i32);
    if cols * rows > 40_000 {
        return; // très grand : fond uni (le damier coûterait trop à dessiner)
    }
    for y in 0..rows {
        for x in (y % 2..cols).step_by(2) {
            let cell = Rect::from_min_size(r.min + Vec2::new(x as f32 * s, y as f32 * s), Vec2::splat(s)).intersect(r);
            p.rect_filled(cell, 0.0, Color32::from_gray(160));
        }
    }
}

/// Nouvelle sélection combinée à l'actuelle selon l'outil (et adoucie si demandé).
fn apply_selection(app: &mut App, new: GrayImage) {
    let (op, feather) = (app.tools.sel_op, app.tools.feather);
    let Some(ed) = app.editor.as_mut() else { return };
    let new = if feather > 0.0 { crate::selection::feather(&new, feather) } else { new };
    match (ed.selection.as_mut(), op) {
        (Some(cur), op) if op != crate::selection::Op::Replace => crate::selection::combine(cur, &new, op),
        _ => ed.selection = Some(new),
    }
    if ed.selection.as_ref().is_some_and(|m| crate::selection::bounds(m).is_none()) {
        ed.selection = None;
    }
    ed.revision += 1;
}

/// Index du calque vectoriel où ajouter une forme : l'actif s'il est vectoriel, sinon un
/// nouveau calque « Formes » au-dessus.
fn vector_layer(app: &mut App) -> Option<usize> {
    let name = app.lang.t("layers.shapes");
    let ed = app.editor.as_mut()?;
    match ed.active_layer() {
        Some(l) if matches!(l.content, Content::Vector(_)) => {
            ed.record();
            ed.active_index()
        }
        _ => {
            ed.add_layer(Layer::vector(&name));
            ed.active_index()
        }
    }
}

/// Ajoute une forme (avec les réglages de l'outil) au calque vectoriel.
fn add_shape(app: &mut App, mut shape: Shape) {
    let t = &app.tools;
    let is_text = matches!(shape.kind, ShapeKind::Text { .. });
    shape.stroke = (t.shape_stroke && !is_text).then_some((t.fg, t.stroke_width));
    shape.fill = if is_text { Some(t.fg) } else { (t.shape_fill && !matches!(shape.kind, ShapeKind::Line { .. })).then_some(t.bg) };
    let Some(i) = vector_layer(app) else { return };
    let Some(ed) = app.editor.as_mut() else { return };
    let l = &mut ed.doc.layers[i];
    // Forme placée dans le repère du calque.
    shape.x -= l.x as f32;
    shape.y -= l.y as f32;
    if let Content::Vector(shapes) = &mut l.content {
        shapes.push(shape);
        app.canvas.selected_shape = Some(shapes.len() - 1);
    }
    ed.touched();
}

/// Courbes lissées passant par les points (Catmull-Rom → Bézier), relatives à `origin`.
fn smooth_path(pts: &[(f32, f32)], origin: (f32, f32)) -> Vec<PathCmd> {
    let p: Vec<(f32, f32)> = pts.iter().map(|(x, y)| (x - origin.0, y - origin.1)).collect();
    let mut cmds = vec![PathCmd::Move(p[0].0, p[0].1)];
    for i in 0..p.len().saturating_sub(1) {
        let p0 = p[i.saturating_sub(1)];
        let (p1, p2) = (p[i], p[i + 1]);
        let p3 = p[(i + 2).min(p.len() - 1)];
        let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0);
        let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) / 6.0);
        cmds.push(PathCmd::Cubic(c1.0, c1.1, c2.0, c2.1, p2.0, p2.1));
    }
    cmds
}

/// Points rapprochés éliminés (tracé à main levée plus léger, courbe plus douce).
fn simplify(pts: &[(f32, f32)], min: f32) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    for p in pts {
        if out.last().is_none_or(|l: &(f32, f32)| (p.0 - l.0).hypot(p.1 - l.1) >= min) {
            out.push(*p);
        }
    }
    if let (Some(last), Some(end)) = (out.last().copied(), pts.last()) {
        if last != *end {
            out.push(*end);
        }
    }
    out
}

/// Forme « chemin » à partir de points (coin haut-gauche = origine de la forme).
fn path_shape(pts: &[(f32, f32)], smooth: bool) -> Option<Shape> {
    if pts.len() < 2 {
        return None;
    }
    let x0 = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
    let y0 = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
    let cmds = if smooth {
        smooth_path(pts, (x0, y0))
    } else {
        let mut c = vec![PathCmd::Move(pts[0].0 - x0, pts[0].1 - y0)];
        c.extend(pts[1..].iter().map(|p| PathCmd::Line(p.0 - x0, p.1 - y0)));
        c
    };
    Some(Shape::new(ShapeKind::Path(cmds), x0, y0))
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let Some(ed) = app.editor.as_ref() else { return };
    let (w, h) = (ed.doc.width as f32, ed.doc.height as f32);
    let (area, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0.0, tk::BG_PANEL);

    // Zoom : ajusté à la fenêtre, Ctrl + molette autour du pointeur.
    if app.canvas.fit {
        app.canvas.zoom = ((area.width() - 40.0) / w).min((area.height() - 40.0) / h).clamp(ZOOM_MIN, 1.0);
        app.canvas.pan = Vec2::ZERO;
        app.canvas.fit = false;
    }
    let (scroll, ctrl) = ui.input(|i| (i.raw_scroll_delta.y, i.modifiers.command));
    if resp.hovered() && scroll != 0.0 {
        if ctrl {
            let old = app.canvas.zoom;
            let new = (old * (1.0 + scroll * 0.0015)).clamp(ZOOM_MIN, ZOOM_MAX);
            if let Some(p) = resp.hover_pos() {
                // Le point sous le pointeur reste en place.
                let rel = p - area.center() - app.canvas.pan;
                app.canvas.pan -= rel * (new / old - 1.0);
            }
            app.canvas.zoom = new;
        } else {
            let shift = ui.input(|i| i.modifiers.shift);
            app.canvas.pan += if shift { Vec2::new(scroll, 0.0) } else { Vec2::new(0.0, scroll) };
        }
    }
    let zoom = app.canvas.zoom;
    let doc_rect = Rect::from_center_size(area.center() + app.canvas.pan, Vec2::new(w, h) * zoom);
    let to_doc = |p: Pos2| ((p.x - doc_rect.min.x) / zoom, (p.y - doc_rect.min.y) / zoom);
    let to_screen = |x: f32, y: f32| Pos2::new(doc_rect.min.x + x * zoom, doc_rect.min.y + y * zoom);

    // Image finale : texture recalculée seulement quand le document change.
    let ed = app.editor.as_ref().unwrap();
    if app.canvas.texture.is_none() || app.canvas.tex_rev != ed.revision {
        let img = ed.doc.composite();
        let max = ui.ctx().input(|i| i.max_texture_side) as u32;
        let img = if img.width() > max || img.height() > max { image::imageops::thumbnail(&img, max, max) } else { img };
        let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        let opts = if zoom >= 2.0 { egui::TextureOptions::NEAREST } else { egui::TextureOptions::LINEAR };
        match app.canvas.texture.as_mut() {
            Some(t) => t.set(color, opts),
            None => app.canvas.texture = Some(ui.ctx().load_texture("rusty_photo_canvas", color, opts)),
        }
        app.canvas.tex_rev = ed.revision;
    }
    paint_backdrop(&painter, doc_rect, app.tools.backdrop, app.tools.backdrop_color);
    if let Some(t) = &app.canvas.texture {
        painter.image(t.id(), doc_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
    painter.rect_stroke(doc_rect, 0.0, Stroke::new(1.0, tk::BORDER), egui::StrokeKind::Outside);

    // Zone sélectionnée teintée (recalculée seulement si le masque change).
    match ed.selection.as_ref() {
        Some(mask) if app.tools.show_selection => {
            if app.canvas.selection_tint.as_ref().is_none_or(|(m, _)| m != mask) {
                app.canvas.selection_tint = Some((mask.clone(), selection_tint(ui.ctx(), mask)));
            }
            if let Some((_, tex)) = &app.canvas.selection_tint {
                painter.image(tex.id(), doc_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
        }
        _ => app.canvas.selection_tint = None,
    }
    // Contour de la sélection (« fourmis »), recalculé quand elle change.
    if let Some(mask) = ed.selection.as_ref() {
        if app.canvas.outline.0 != ed.revision {
            app.canvas.outline = (ed.revision, crate::selection::outline(mask));
        }
        let pts = &app.canvas.outline.1;
        let step = (pts.len() / 20_000).max(1);
        let t = ui.input(|i| i.time);
        for (k, (x, y)) in pts.iter().enumerate().step_by(step) {
            let c = if ((*x + *y) as f64 / 4.0 + t * 4.0) as i64 % 2 == 0 { Color32::WHITE } else { Color32::BLACK };
            painter.rect_filled(Rect::from_min_size(to_screen(*x as f32, *y as f32), Vec2::splat(zoom.max(1.0))), 0.0, c);
            let _ = k;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
    }
    // Dernière mesure, gardée à l'écran tant que l'outil Mesure est choisi.
    if let (Tool::Measure, Some((a, b)), None) = (app.tools.tool, app.canvas.measure, app.canvas.gesture.as_ref()) {
        let text = crate::measure::label(a, b, app.canvas.scale, app.tools.measure_unit);
        measure_line(&painter, to_screen(a.0, a.1), to_screen(b.0, b.1), &text);
    }
    // Cadre de la forme sélectionnée (outil Déplacer, calque vectoriel).
    if let (Some(i), Some(l)) = (app.canvas.selected_shape, ed.active_layer()) {
        if let Content::Vector(shapes) = &l.content {
            if let Some(s) = shapes.get(i) {
                let [x, y, sw, sh] = s.bounds();
                let r = Rect::from_min_max(to_screen(x + l.x as f32, y + l.y as f32), to_screen(x + sw + l.x as f32, y + sh + l.y as f32)).expand(3.0);
                painter.rect_stroke(r, 0.0, Stroke::new(1.5, tk::ACCENT_TEAL), egui::StrokeKind::Outside);
            }
        }
    }

    let pointer = resp.hover_pos().or(resp.interact_pointer_pos());
    app.canvas.pointer = pointer.map(|p| {
        let (x, y) = to_doc(p);
        (x.floor() as i32, y.floor() as i32)
    });
    let tool = app.tools.tool;
    let space = ui.input(|i| i.key_down(egui::Key::Space));
    let middle = ui.input(|i| i.pointer.middle_down());
    if (tool == Tool::Hand || space || middle) && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    } else if resp.hovered() && tool != Tool::Move {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    // Aperçu de la taille du pinceau.
    if matches!(tool, Tool::Brush | Tool::Eraser) {
        if let Some(p) = resp.hover_pos() {
            painter.circle_stroke(p, app.tools.brush.size / 2.0 * zoom, Stroke::new(1.0, tk::TEXT_PRIMARY));
        }
    }

    // ── Gestes ──────────────────────────────────────────────────────────────
    if resp.drag_started() || (resp.clicked() && app.canvas.gesture.is_none()) {
        let Some(p) = pointer else { return };
        let d = to_doc(p);
        start(app, if space || middle { Tool::Hand } else { tool }, d, p);
    }
    if resp.dragged() {
        if let Some(p) = pointer {
            drag(app, to_doc(p), p);
        }
    }
    // Aperçus du geste en cours.
    if let (Some(g), Some(p)) = (app.canvas.gesture.as_ref(), pointer) {
        let preview = Stroke::new(1.5, tk::ACCENT_TEAL);
        match g {
            Gesture::Drag { start } => {
                let a = to_screen(start.0, start.1);
                let r = Rect::from_two_pos(a, p);
                match tool {
                    Tool::EllipseSelect | Tool::Ellipse => {
                        painter.add(egui::Shape::ellipse_stroke(r.center(), r.size() / 2.0, preview));
                    }
                    Tool::Line | Tool::Gradient => {
                        painter.line_segment([a, p], preview);
                    }
                    Tool::Measure => {
                        let text = crate::measure::label(*start, to_doc(p), app.canvas.scale, app.tools.measure_unit);
                        measure_line(&painter, a, p, &text);
                    }
                    _ => {
                        painter.rect_stroke(r, 0.0, preview, egui::StrokeKind::Middle);
                    }
                }
            }
            Gesture::Lasso(pts) | Gesture::Pencil(pts) => {
                let line: Vec<Pos2> = pts.iter().map(|q| to_screen(q.0, q.1)).collect();
                painter.add(egui::Shape::line(line, preview));
            }
            Gesture::Polyline(pts) => {
                let mut line: Vec<Pos2> = pts.iter().map(|q| to_screen(q.0, q.1)).collect();
                line.push(p);
                painter.add(egui::Shape::line(line, preview));
            }
            Gesture::PolyLasso(pts) => {
                let mut line: Vec<Pos2> = pts.iter().map(|q| to_screen(q.0, q.1)).collect();
                line.push(p);
                painter.add(egui::Shape::line(line, Stroke::new(1.5, tk::WARNING)));
                // Premier angle entouré : cliquer dessus ferme la découpe.
                if let Some(f) = pts.first() {
                    painter.circle_stroke(to_screen(f.0, f.1), CLOSE_RADIUS, Stroke::new(1.5, tk::WARNING));
                }
                for q in pts {
                    painter.circle_filled(to_screen(q.0, q.1), 3.0, tk::WARNING);
                }
            }
            _ => {}
        }
    }
    let double = resp.double_clicked();
    if resp.drag_stopped() || (resp.clicked() && !matches!(app.canvas.gesture, Some(Gesture::Polyline(_)))) || double {
        if let Some(p) = pointer {
            finish(app, to_doc(p), double);
        }
    }
    // Lignes de découpe : chaque clic pose un angle ; double-clic, clic sur le premier
    // angle ou Entrée ferment la forme, qui devient la sélection.
    if tool == Tool::PolyLasso && (resp.clicked() || double) && !(space || middle) {
        if let Some(p) = pointer {
            let d = to_doc(p);
            let first_near = |pts: &[(f32, f32)]| pts.len() >= 3 && pts.first().is_some_and(|f| to_screen(f.0, f.1).distance(p) <= CLOSE_RADIUS);
            // egui signale un double-clic pour deux clics rapides même éloignés : il ne
            // ferme la découpe que s'il tombe sur le dernier angle posé.
            let double_here = |pts: &[(f32, f32)]| double && pts.last().is_some_and(|l| to_screen(l.0, l.1).distance(p) <= CLOSE_RADIUS);
            match app.canvas.gesture.take() {
                Some(Gesture::PolyLasso(pts)) if double_here(&pts) || first_near(&pts) => close_cut_lines(app, pts),
                Some(Gesture::PolyLasso(mut pts)) => {
                    pts.push(d);
                    app.canvas.gesture = Some(Gesture::PolyLasso(pts));
                }
                other => app.canvas.gesture = other.or(Some(Gesture::PolyLasso(vec![d]))),
            }
        }
    }
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        if let Some(Gesture::PolyLasso(_)) = app.canvas.gesture {
            if let Some(Gesture::PolyLasso(pts)) = app.canvas.gesture.take() {
                close_cut_lines(app, pts);
            }
        }
    }
    // Entrée termine la ligne brisée ; Échap annule le geste.
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) && app.canvas.polyline_active() {
        if let Some(Gesture::Polyline(pts)) = app.canvas.gesture.take() {
            if let Some(s) = path_shape(&pts, false) {
                add_shape(app, s);
            }
        }
    }
    // Échap : annule le geste en cours, sinon retire la sélection.
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if app.canvas.gesture.take().is_none() {
            if let Some(ed) = app.editor.as_mut().filter(|e| e.selection.is_some()) {
                ed.selection = None;
                ed.revision += 1;
            }
        }
    }
}

/// Ligne de mesure : trait, extrémités et longueur écrite au milieu sur un fond lisible.
fn measure_line(painter: &egui::Painter, a: Pos2, b: Pos2, text: &str) {
    let stroke = Stroke::new(2.0, tk::WARNING);
    painter.line_segment([a, b], stroke);
    for p in [a, b] {
        painter.circle_filled(p, 3.5, tk::WARNING);
    }
    let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), tk::TEXT_PRIMARY);
    let at = a.lerp(b, 0.5) + Vec2::new(8.0, -8.0 - galley.size().y);
    painter.rect_filled(Rect::from_min_size(at, galley.size()).expand(4.0), 4.0, tk::BG_WINDOW);
    painter.galley(at, galley, tk::TEXT_PRIMARY);
}

/// Forme des lignes de découpe fermée : elle devient la sélection (selon le mode choisi).
fn close_cut_lines(app: &mut App, mut pts: Vec<(f32, f32)>) {
    pts.dedup();
    let Some(ed) = app.editor.as_ref() else { return };
    if pts.len() >= 3 {
        let (w, h) = (ed.doc.width, ed.doc.height);
        apply_selection(app, crate::selection::polygon(w, h, &pts));
    }
}

/// Début d'un geste.
fn start(app: &mut App, tool: Tool, d: (f32, f32), screen: Pos2) {
    let Some(ed) = app.editor.as_mut() else { return };
    match tool {
        Tool::Hand => app.canvas.gesture = Some(Gesture::Pan { start: screen, orig: app.canvas.pan }),
        Tool::Move => {
            // Calque vectoriel : la forme sous le pointeur (la plus haute) se déplace.
            if let Some(l) = ed.active_layer() {
                if let Content::Vector(shapes) = &l.content {
                    let (lx, ly) = (d.0 - l.x as f32, d.1 - l.y as f32);
                    let hit = shapes.iter().enumerate().rev().find(|(_, s)| s.hit(lx, ly, 4.0 / app.canvas.zoom)).map(|(i, s)| (i, (s.x, s.y)));
                    app.canvas.selected_shape = hit.map(|h| h.0);
                    if let Some((index, orig)) = hit {
                        let layer = l.id;
                        ed.record();
                        app.canvas.gesture = Some(Gesture::MoveShape { layer, index, start: d, orig });
                        return;
                    }
                }
            }
            if let Some(l) = ed.active_layer() {
                let (layer, orig) = (l.id, (l.x, l.y));
                ed.record();
                app.canvas.gesture = Some(Gesture::MoveLayer { layer, start: d, orig });
            }
        }
        Tool::Brush | Tool::Eraser => {
            // Pinceau : sur un calque d'image ; un calque vectoriel reçoit un calque d'image
            // au-dessus (ses formes restent modifiables), la gomme convertit le calque.
            let raster = ed.active_layer().is_some_and(|l| matches!(l.content, Content::Raster(_)));
            if !raster {
                if tool == Tool::Eraser {
                    ed.record();
                    if let Some(i) = ed.active_index() {
                        ed.rasterize(i);
                    }
                } else {
                    let name = app.lang.t("layers.paint");
                    let ed = app.editor.as_mut().unwrap();
                    ed.add_empty_layer(&name);
                }
            } else {
                ed.record();
            }
            let ed = app.editor.as_mut().unwrap();
            let Some(l) = ed.active_layer() else { return };
            let (lw, lh) = l.size((ed.doc.width, ed.doc.height));
            app.canvas.gesture = Some(Gesture::Stroke { layer: l.id, last: d, done: GrayImage::new(lw, lh) });
            drag(app, d, screen);
        }
        Tool::Lasso => app.canvas.gesture = Some(Gesture::Lasso(vec![d])),
        Tool::Pencil => app.canvas.gesture = Some(Gesture::Pencil(vec![d])),
        Tool::Polyline => match app.canvas.gesture.as_mut() {
            Some(Gesture::Polyline(pts)) => pts.push(d),
            _ => app.canvas.gesture = Some(Gesture::Polyline(vec![d])),
        },
        // Lignes de découpe : gérées au clic (voir `show`), jamais par un cadre tiré.
        Tool::Wand | Tool::ColorSelect | Tool::PolyLasso | Tool::Fill | Tool::Picker | Tool::Text => {}
        _ => app.canvas.gesture = Some(Gesture::Drag { start: d }),
    }
}

/// Pointeur déplacé pendant un geste.
fn drag(app: &mut App, d: (f32, f32), screen: Pos2) {
    let brush = {
        let mut b = app.tools.brush;
        b.color = app.tools.fg;
        b.erase = app.tools.tool == Tool::Eraser;
        b
    };
    let Some(ed) = app.editor.as_mut() else { return };
    match app.canvas.gesture.as_mut() {
        Some(Gesture::Pan { start, orig }) => app.canvas.pan = *orig + (screen - *start),
        Some(Gesture::Stroke { layer, last, done }) => {
            let Some(l) = ed.doc.layer(*layer).cloned() else { return };
            let mask = ed.mask_for(&l).map(|(m, x, y)| (m.clone(), x, y));
            let (a, b) = ((last.0 - l.x as f32, last.1 - l.y as f32), (d.0 - l.x as f32, d.1 - l.y as f32));
            if let Some(img) = ed.doc.layer_mut(*layer).and_then(|l| l.pixels_mut()) {
                crate::paint::stroke(img, done, &brush, a, b, mask.as_ref().map(|(m, x, y)| (m, *x, *y)));
            }
            *last = d;
            ed.touched();
        }
        Some(Gesture::MoveLayer { layer, start, orig }) => {
            if let Some(l) = ed.doc.layer_mut(*layer) {
                l.x = orig.0 + (d.0 - start.0).round() as i32;
                l.y = orig.1 + (d.1 - start.1).round() as i32;
            }
            ed.touched();
        }
        Some(Gesture::MoveShape { layer, index, start, orig }) => {
            if let Some(Content::Vector(shapes)) = ed.doc.layer_mut(*layer).map(|l| &mut l.content) {
                if let Some(s) = shapes.get_mut(*index) {
                    s.x = orig.0 + d.0 - start.0;
                    s.y = orig.1 + d.1 - start.1;
                }
            }
            ed.touched();
        }
        Some(Gesture::Lasso(pts)) | Some(Gesture::Pencil(pts)) => pts.push(d),
        _ => {}
    }
}

/// Fin d'un geste (relâché ou clic).
fn finish(app: &mut App, d: (f32, f32), double: bool) {
    let tool = app.tools.tool;
    let gesture = app.canvas.gesture.take();
    let Some(ed) = app.editor.as_mut() else { return };
    let (w, h) = (ed.doc.width, ed.doc.height);
    match (gesture, tool) {
        (Some(Gesture::Polyline(mut pts)), _) => {
            if double {
                pts.dedup();
                if let Some(s) = path_shape(&pts, false) {
                    add_shape(app, s);
                }
            } else {
                app.canvas.gesture = Some(Gesture::Polyline(pts));
            }
        }
        (Some(Gesture::Drag { start }), t) => {
            let (x0, y0, x1, y1) = (start.0.min(d.0), start.1.min(d.1), start.0.max(d.0), start.1.max(d.1));
            let tiny = (x1 - x0) < 2.0 && (y1 - y0) < 2.0;
            match t {
                // Simple clic : la sélection reste (on la retire avec Ctrl+D ou Échap).
                Tool::RectSelect if !tiny => apply_selection(app, crate::selection::rect(w, h, x0, y0, x1, y1)),
                Tool::EllipseSelect if !tiny => apply_selection(app, crate::selection::ellipse(w, h, x0, y0, x1, y1)),
                Tool::Crop if !tiny => {
                    ed.crop(x0.max(0.0) as u32, y0.max(0.0) as u32, (x1.min(w as f32) - x0.max(0.0)) as u32, (y1.min(h as f32) - y0.max(0.0)) as u32);
                    app.canvas.fit = true;
                }
                Tool::Gradient if !tiny => {
                    let (c0, c1) = (app.tools.fg, app.tools.bg);
                    let ed = app.editor.as_mut().unwrap();
                    ed.record();
                    if let Some(i) = ed.active_index() {
                        ed.rasterize(i);
                        let l = ed.doc.layers[i].clone();
                        let mask = ed.mask_for(&l).map(|(m, x, y)| (m.clone(), x, y));
                        if let Some(img) = ed.doc.layers[i].pixels_mut() {
                            crate::paint::gradient(img, (start.0 - l.x as f32, start.1 - l.y as f32), (d.0 - l.x as f32, d.1 - l.y as f32), c0, c1, mask.as_ref().map(|(m, x, y)| (m, *x, *y)));
                        }
                    }
                }
                Tool::Measure if !tiny => app.canvas.measure = Some((start, d)),
                Tool::Rect if !tiny => add_shape(app, Shape::new(ShapeKind::Rect { w: x1 - x0, h: y1 - y0, radius: app.tools.corner_radius }, x0, y0)),
                Tool::Ellipse if !tiny => add_shape(app, Shape::new(ShapeKind::Ellipse { w: x1 - x0, h: y1 - y0 }, x0, y0)),
                Tool::Line if !tiny => add_shape(app, Shape::new(ShapeKind::Line { dx: d.0 - start.0, dy: d.1 - start.1 }, start.0, start.1)),
                _ => {}
            }
        }
        (Some(Gesture::Lasso(pts)), _) => apply_selection(app, crate::selection::polygon(w, h, &pts)),
        (Some(Gesture::Pencil(pts)), _) => {
            let pts = simplify(&pts, 2.0 / app.canvas.zoom.max(0.1));
            if let Some(s) = path_shape(&pts, true) {
                add_shape(app, s);
            }
        }
        (None, Tool::Wand | Tool::ColorSelect) => {
            let img = ed.doc.composite();
            // Sélection de couleur : la même couleur partout, pas seulement la zone touchée.
            let contiguous = tool == Tool::Wand && app.tools.contiguous;
            if d.0 >= 0.0 && d.1 >= 0.0 && (d.0 as u32) < w && (d.1 as u32) < h {
                apply_selection(app, crate::selection::magic_wand(&img, d.0 as u32, d.1 as u32, app.tools.tolerance, contiguous));
            }
        }
        (Some(Gesture::PolyLasso(pts)), _) => app.canvas.gesture = Some(Gesture::PolyLasso(pts)),
        (None, Tool::Fill) => {
            let (color, tol) = (app.tools.fg, app.tools.tolerance);
            ed.record();
            if let Some(i) = ed.active_index() {
                ed.rasterize(i);
                let l = ed.doc.layers[i].clone();
                let mask = ed.mask_for(&l).map(|(m, x, y)| (m.clone(), x, y));
                let (lx, ly) = ((d.0 - l.x as f32).floor(), (d.1 - l.y as f32).floor());
                if let Some(img) = ed.doc.layers[i].pixels_mut() {
                    if lx >= 0.0 && ly >= 0.0 && (lx as u32) < img.width() && (ly as u32) < img.height() {
                        crate::paint::fill(img, lx as u32, ly as u32, color, tol, mask.as_ref().map(|(m, x, y)| (m, *x, *y)));
                    }
                }
            }
        }
        (None, Tool::Picker) => {
            if let Some(c) = crate::paint::pick(&ed.doc.composite(), d.0.floor() as i32, d.1.floor() as i32) {
                app.tools.fg = c;
            }
        }
        (None, Tool::Text) => {
            let (text, size, bold) = (app.tools.text.clone(), app.tools.text_size, app.tools.text_bold);
            if !text.trim().is_empty() {
                add_shape(app, Shape::new(ShapeKind::Text { text, size, bold }, d.0, d.1));
            }
        }
        (Some(Gesture::Stroke { .. }) | Some(Gesture::MoveLayer { .. }) | Some(Gesture::MoveShape { .. }), _) => ed.touched(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freehand_points_are_simplified_and_smoothed() {
        let pts: Vec<(f32, f32)> = (0..100).map(|i| (i as f32 * 0.5, (i as f32 * 0.1).sin() * 10.0 + 20.0)).collect();
        let s = simplify(&pts, 2.0);
        assert!(s.len() < pts.len() / 2 && s.first() == pts.first() && s.last() == pts.last());
        let shape = path_shape(&s, true).unwrap();
        let ShapeKind::Path(cmds) = &shape.kind else { panic!() };
        assert!(matches!(cmds[0], PathCmd::Move(..)));
        assert!(cmds[1..].iter().all(|c| matches!(c, PathCmd::Cubic(..))));
        assert!(shape.x <= 0.0 + 1e-3 && shape.y >= 9.0, "origine = coin haut-gauche");
    }

    #[test]
    fn polyline_needs_two_points() {
        assert!(path_shape(&[(1.0, 1.0)], false).is_none());
        let s = path_shape(&[(10.0, 10.0), (20.0, 5.0)], false).unwrap();
        assert_eq!((s.x, s.y), (10.0, 5.0));
    }
}
