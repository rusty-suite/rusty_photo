//! Mesures sur l'image : longueur et angle d'une ligne tracée, en pixels, et en unité
//! réelle une fois l'image étalonnée (une ligne tracée sur un objet de taille connue,
//! une règle par exemple, donne l'échelle).
//!
//! L'échelle ne vaut que dans le plan de l'objet de référence : un objet plus proche ou
//! plus loin de l'appareil, ou vu de biais, est mesuré faux. L'interface le rappelle.

/// Unités proposées et leur valeur en millimètres.
pub const UNITS: [(&str, f32); 5] = [("mm", 1.0), ("cm", 10.0), ("m", 1000.0), ("in", 25.4), ("ft", 304.8)];

/// Échelle de l'image : millimètres par pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub mm_per_px: f32,
}

impl Scale {
    /// Échelle tirée d'une ligne de référence de `px` pixels qui mesure `value` `unit`.
    pub fn from_reference(px: f32, value: f32, unit: usize) -> Option<Scale> {
        let mm = value * UNITS.get(unit)?.1;
        (px > 0.5 && mm > 0.0).then_some(Scale { mm_per_px: mm / px })
    }

    /// Longueur de `px` pixels dans l'unité `unit`.
    pub fn convert(self, px: f32, unit: usize) -> f32 {
        px * self.mm_per_px / UNITS.get(unit).map_or(1.0, |u| u.1)
    }
}

/// Longueur (pixels) et angle (degrés, 0 = horizontale vers la droite, sens inverse des
/// aiguilles d'une montre comme sur un rapporteur) d'une ligne.
pub fn line(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    // `+ 0.0` : une ligne horizontale donne 0° et non « -0° ».
    ((dx * dx + dy * dy).sqrt(), (-dy).atan2(dx).to_degrees() + 0.0)
}

/// Texte affiché : « 245 px · 12,3 cm · 30° ».
pub fn label(a: (f32, f32), b: (f32, f32), scale: Option<Scale>, unit: usize) -> String {
    let (len, angle) = line(a, b);
    let unit_name = UNITS.get(unit).map_or("", |u| u.0);
    match scale {
        Some(s) => format!("{len:.0} px · {:.2} {unit_name} · {angle:.0}°", s.convert(len, unit)),
        None => format!("{len:.0} px · {angle:.0}°"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_line_sets_the_scale() {
        // Règle de 30 cm couvrant 600 pixels : 0,5 mm par pixel.
        let s = Scale::from_reference(600.0, 30.0, 1).unwrap();
        assert!((s.mm_per_px - 0.5).abs() < 1e-6);
        assert!((s.convert(200.0, 1) - 10.0).abs() < 1e-4, "200 px = 10 cm");
        assert!((s.convert(200.0, 3) - 100.0 / 25.4).abs() < 1e-4, "en pouces");
        assert!(Scale::from_reference(0.0, 30.0, 1).is_none());
        assert!(Scale::from_reference(100.0, 0.0, 1).is_none());
        assert!(Scale::from_reference(100.0, 5.0, 99).is_none());
    }

    #[test]
    fn length_angle_and_label() {
        let (len, angle) = line((0.0, 0.0), (30.0, -40.0));
        assert!((len - 50.0).abs() < 1e-4 && (angle - 53.13).abs() < 0.01);
        assert_eq!(label((0.0, 0.0), (100.0, 0.0), None, 1), "100 px · 0°");
        let s = Scale::from_reference(100.0, 5.0, 1);
        assert_eq!(label((0.0, 0.0), (100.0, 0.0), s, 1), "100 px · 5.00 cm · 0°");
    }
}
