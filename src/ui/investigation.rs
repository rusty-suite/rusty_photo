//! Page « Investigation » : informations et indices tirés de l'image ouverte.
//!
//! Lu dès l'ouverture de la page (rapide, lecture seule) : métadonnées, indices d'IA,
//! position GPS, miniature intégrée, données cachées après l'image, empreinte.
//! Sur demande seulement (bouton « Analyser ») : zones copiées-collées, codes QR, points
//! jaunes d'imprimante, motifs répétés, injections de prompt (lecture du texte de
//! l'image), qualité JPEG, stéganographie des bits de poids faible, couleur cachée sous la
//! transparence, miniature comparée à l'image et empreinte perceptuelle, plus longs. Les vues d'analyse transforment l'image à la volée.

use crate::app::App;
use crate::forensics::metadata::{Group, Report};
use crate::forensics::patterns::Clone as CopyZone;
use crate::forensics::views::View;
use rusty_core::injection::{Finding, Severity, Snippet};
use rusty_ui::{self as ui_kit, icons::phosphor as ph, tokens as tk, ButtonKind, Text, Tone};
use std::sync::mpsc::{self, Receiver};

/// Résultat de l'analyse lancée par « Analyser ».
pub struct Deep {
    pub copies: Vec<CopyZone>,
    pub qr: Vec<String>,
    /// Points jaunes sur fond clair, et la grille d'un code de suivi d'imprimante si elle existe.
    pub printer: crate::forensics::printer::Report,
    pub periodic: f32,
    pub injections: Vec<(Finding, Snippet)>,
    pub ocr: bool,
    /// Qualité JPEG du fichier d'origine (`None` : pas un JPEG).
    pub jpeg: Option<crate::forensics::stats::JpegQuality>,
    /// Probabilité de données cachées dans les bits de poids faible (R, V, B).
    pub lsb: [f32; 3],
    /// Pixels transparents qui gardent une couleur.
    pub alpha_hidden: usize,
    /// Écart (bits sur 64) entre la miniature EXIF et l'image (`None` : pas de miniature).
    pub thumb_distance: Option<u32>,
    /// Empreinte perceptuelle de l'image (dHash).
    pub phash: u64,
    /// Générateurs d'IA possibles, du plus probable au moins probable.
    pub generators: Vec<crate::forensics::generator::Guess>,
    /// Filigranes invisibles de Stable Diffusion (SDXL, puis SD 1.x).
    pub watermarks: [crate::forensics::watermark::Check; 2],
    /// Bruit : niveau habituel (0 à 1) et part des zones au grain différent.
    pub noise_level: f32,
    pub noise_irregular: f32,
    /// Motifs répétés les plus marqués.
    pub patterns: Vec<crate::forensics::noise::Pattern>,
}

#[derive(Default)]
pub struct InvestigationState {
    report: Option<Report>,
    /// Révision du document au moment de la lecture (rien à relire sinon).
    report_rev: u64,
    /// Vue affichée (`None` : image d'origine) et sa texture.
    view: Option<View>,
    view_tex: Option<(egui::TextureHandle, Option<View>, u64)>,
    deep: Option<Deep>,
    deep_rx: Option<Receiver<Deep>>,
    thumb_tex: Option<egui::TextureHandle>,
    /// Pixels du fichier d'origine (la couleur sous la transparence y est intacte, alors que
    /// l'image recomposée des calques la met à zéro).
    original: Option<std::sync::Arc<image::RgbaImage>>,
    /// Lecture des données cachées : en cours, puis résultat.
    hidden_rx: Option<Receiver<Hidden>>,
    hidden: Option<Hidden>,
    /// Zoom de la visionneuse, et vue agrandie à toute la fenêtre.
    zoom: rusty_ui::ZoomState,
    fullscreen: bool,
}

/// Vue choisie, calculée en pleine taille (pour l'enregistrer).
fn full_view(app: &mut App, view: Option<View>) -> Option<image::RgbaImage> {
    let orig = original(app);
    let full = app.editor.as_ref()?.doc.composite();
    Some(match view {
        Some(v @ (View::UnderAlpha | View::BitPlane { .. })) => v.apply(orig.as_deref().unwrap_or(&full)),
        Some(v) => v.apply(&full),
        None => full,
    })
}

/// Enregistre la vue affichée, en pleine taille, au format choisi (selon l'extension).
fn save_view(app: &mut App, view: Option<View>) {
    let lang = app.lang.clone();
    let mut dialog = app.file_dialog().set_file_name(concat!("view", ".png"));
    for f in crate::io::Export::ALL.iter().filter(|f| **f != crate::io::Export::Project) {
        dialog = dialog.add_filter(f.label(), &[f.extension()]);
    }
    let Some(path) = dialog.save_file() else { return };
    let Some(format) = crate::io::Export::from_path(&path) else {
        app.toasts.push(Tone::Error, lang.t("file.save_failed"), path.display().to_string());
        return;
    };
    let Some(img) = full_view(app, view) else { return };
    let doc = crate::doc::Document::from_image(img, "view");
    match crate::io::save(&doc, &path, format) {
        Ok(()) => {
            app.toasts.push(Tone::Success, lang.t("file.saved"), path.display().to_string());
        }
        Err(e) => {
            app.toasts.push(Tone::Error, lang.t("file.save_failed"), e);
        }
    }
}

/// Résultat de « Lire les données cachées ».
pub struct Hidden {
    pub report: crate::forensics::hidden::Report,
    /// Codes QR et texte lus dans ce qui est sous la transparence.
    pub qr: Vec<String>,
    pub text_lines: Vec<String>,
    pub injections: usize,
}

/// Pixels d'origine du fichier ouvert (sinon l'image recomposée), gardés pour la page.
fn original(app: &mut App) -> Option<std::sync::Arc<image::RgbaImage>> {
    if app.investigation.original.is_none() {
        let ed = app.editor.as_ref()?;
        let decoded = app.file_bytes.as_deref().and_then(|b| crate::io::decode(b).ok()).filter(|i| i.dimensions() == (ed.doc.width, ed.doc.height));
        app.investigation.original = Some(std::sync::Arc::new(decoded.unwrap_or_else(|| ed.doc.composite())));
    }
    app.investigation.original.clone()
}

fn start_hidden(app: &mut App) {
    let Some(img) = original(app) else { return };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let report = crate::forensics::hidden::read(&img);
        // Ce qui est sous la transparence, lu comme une image : codes QR et texte.
        let (mut qr, mut text_lines, mut injections) = (Vec::new(), Vec::new(), 0);
        if report.hidden_pixels > 0 {
            let mut shown = crate::forensics::hidden::revealed(&img);
            for p in shown.pixels_mut() {
                if p[3] == 0 {
                    *p = image::Rgba([0, 0, 0, 255]);
                }
            }
            qr = crate::forensics::patterns::qr_codes(&shown);
            if let Ok(lines) = rusty_core::ocr::recognize(shown.width(), shown.height(), shown.as_raw()) {
                text_lines = lines.into_iter().map(|l| l.text()).filter(|t| !t.trim().is_empty()).collect();
            }
            injections = crate::forensics::injection::scan(&shown, &[]).findings.len();
        }
        let _ = tx.send(Hidden { report, qr, text_lines, injections });
    });
    app.investigation.hidden_rx = Some(rx);
    app.investigation.hidden = None;
}

/// Résultat de l'analyse arrivé.
pub fn poll(app: &mut App, ctx: &egui::Context) {
    let st = &mut app.investigation;
    if let Some(d) = st.deep_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        st.deep = Some(d);
        st.deep_rx = None;
    }
    if let Some(h) = st.hidden_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        st.hidden = Some(h);
        st.hidden_rx = None;
    }
    if st.deep_rx.is_some() || st.hidden_rx.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}

fn start_deep(app: &mut App) {
    let Some(orig) = original(app) else { return };
    let Some(ed) = app.editor.as_ref() else { return };
    let img = ed.doc.composite();
    let texts = app.investigation.report.as_ref().map(|r| r.texts.clone()).unwrap_or_default();
    let thumb = app.investigation.report.as_ref().and_then(|r| r.thumbnail.clone());
    let bytes = app.file_bytes.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        use crate::forensics::stats;
        let scan = crate::forensics::injection::scan(&img, &texts);
        let phash = stats::dhash(&img);
        let is_jpeg = bytes.as_deref().is_some_and(|b| b.starts_with(&[0xFF, 0xD8]));
        let noise = crate::forensics::noise::grid(&img);
        let deep = Deep {
            generators: crate::forensics::generator::guess(&img, &texts, is_jpeg),
            noise_level: noise.median(),
            noise_irregular: noise.irregular_share(),
            patterns: crate::forensics::noise::patterns(&img, 6, 4.0),
            jpeg: bytes.as_deref().and_then(|b| stats::jpeg_quality(b)),
            lsb: stats::lsb_embedding(&img),
            alpha_hidden: crate::forensics::views::hidden_under_alpha(&orig),
            watermarks: [crate::forensics::watermark::check_sdxl(&orig), crate::forensics::watermark::check_sd1(&orig)],
            thumb_distance: thumb.as_ref().map(|t| stats::distance(stats::dhash(t), phash)),
            phash,
            copies: crate::forensics::patterns::copy_move(&img),
            qr: crate::forensics::patterns::qr_codes(&img),
            printer: crate::forensics::printer::analyze(&orig),
            periodic: crate::forensics::views::periodic_score(&img),
            injections: scan.findings,
            ocr: scan.ocr,
        };
        let _ = tx.send(deep);
    });
    app.investigation.deep_rx = Some(rx);
    app.investigation.deep = None;
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.lang.clone();
    let Some(ed) = app.editor.as_ref() else {
        ui_kit::banner(ui, Tone::Info, &lang.t("inv.no_image"), Some(&lang.t("inv.no_image_text")));
        if ui_kit::button_icon(ui, ph::FOLDER_OPEN, &lang.t("file.open"), ButtonKind::Primary).clicked() {
            app.browse_open();
        }
        return;
    };
    let rev = ed.revision;
    // Métadonnées : celles du fichier d'origine (le document modifié n'en a plus).
    if app.investigation.report.is_none() {
        app.investigation.report = Some(app.file_bytes.as_ref().map(|b| crate::forensics::metadata::analyze(b)).unwrap_or_default());
        app.investigation.report_rev = rev;
        app.investigation.thumb_tex = None;
    }
    ui.label(Text::Body.rich(lang.t("inv.intro")).color(tk::TEXT_SECONDARY));
    ui.columns(2, |cols| {
        summary(app, &mut cols[0]);
        viewer(app, &mut cols[1]);
    });
}

/// Colonne de gauche : indices, analyse complète, métadonnées.
fn summary(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.lang.clone();
    egui::ScrollArea::vertical().id_salt("inv_summary").show(ui, |ui| {
        let running = app.investigation.deep_rx.is_some();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!running, |ui| {
                if ui_kit::button_icon(ui, ph::MAGNIFYING_GLASS, &lang.t("inv.analyze"), ButtonKind::Primary).on_hover_text(lang.t("inv.analyze_tip")).clicked() {
                    start_deep(app);
                }
            });
            if running {
                ui.spinner();
                ui.label(Text::Caption.rich(lang.t("inv.running")).color(tk::TEXT_MUTED));
            }
        });
        if let Some(d) = app.investigation.deep.as_ref() {
            deep_results(ui, &lang, d);
        }
        hidden_section(app, ui);
        let Some(report) = app.investigation.report.clone() else { return };
        if app.file_bytes.is_none() {
            ui.label(Text::Caption.rich(lang.t("inv.no_file")).color(tk::TEXT_MUTED));
        }
        // Indices d'IA en tête, puis le reste par groupe.
        let mut last = None;
        for item in &report.items {
            if last != Some(item.group) {
                last = Some(item.group);
                let color = match item.group {
                    Group::Ai => tk::WARNING,
                    Group::Gps | Group::Hidden => tk::DANGER,
                    _ => tk::TEXT_PRIMARY,
                };
                ui.add_space(tk::SPACE_2);
                ui.label(Text::Heading.rich(lang.t(item.group.key())).color(color));
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(Text::Label.rich(&item.name).color(tk::TEXT_SECONDARY));
                ui.add(egui::Label::new(Text::Body.rich(&item.value).color(tk::TEXT_PRIMARY)).wrap());
            });
        }
        if !report.items.iter().any(|i| i.group == Group::Ai) {
            ui.add_space(tk::SPACE_2);
            ui.label(Text::Caption.rich(lang.t("inv.no_ai_marker")).color(tk::TEXT_MUTED));
        }
        // Miniature intégrée : peut montrer l'image avant retouche.
        if let Some(t) = report.thumbnail.as_ref() {
            ui.add_space(tk::SPACE_2);
            ui.label(Text::Heading.rich(lang.t("inv.thumbnail")).color(tk::TEXT_PRIMARY));
            ui.label(Text::Caption.rich(lang.t("inv.thumbnail_help")).color(tk::TEXT_MUTED));
            let tex = app.investigation.thumb_tex.get_or_insert_with(|| {
                let ci = egui::ColorImage::from_rgba_unmultiplied([t.width() as usize, t.height() as usize], t.as_raw());
                ui.ctx().load_texture("inv_thumb", ci, egui::TextureOptions::LINEAR)
            });
            ui.image((tex.id(), tex.size_vec2()));
        }
        ui.add_space(tk::SPACE_3);
        ui.horizontal_wrapped(|ui| {
            if let (Some((at, _)), Some(bytes)) = (report.trailing, app.file_bytes.clone()) {
                if ui_kit::button_icon(ui, ph::DOWNLOAD_SIMPLE, &lang.t("inv.extract_hidden"), ButtonKind::Secondary).clicked() {
                    if let Some(p) = app.file_dialog().set_file_name("hidden-data.bin").save_file() {
                        match std::fs::write(&p, &bytes[at..]) {
                            Ok(()) => {
                app.toasts.push(Tone::Success, lang.t("file.saved"), String::new());
            }
                            Err(e) => {
                app.toasts.push(Tone::Error, lang.t("file.save_failed"), e.to_string());
            }
                        }
                    }
                }
            }
            if ui_kit::button_icon(ui, ph::BROOM, &lang.t("inv.strip_metadata"), ButtonKind::Secondary).on_hover_text(lang.t("inv.strip_metadata_tip")).clicked() {
                app.dialogs.export = true;
            }
        });
    });
}

/// Écart d'empreinte au-delà duquel la miniature n'est plus la même image (une miniature
/// avec bandes noires reste en dessous ; un recadrage ou une retouche visible le dépasse).
const THUMB_DIFFERENT: u32 = 14;

/// Filigranes invisibles de Stable Diffusion : verdict et bits conformes.
fn watermark_results(ui: &mut egui::Ui, lang: &crate::lang::Lang, checks: &[crate::forensics::watermark::Check; 2]) {
    use crate::forensics::watermark::Verdict;
    ui.add_space(tk::SPACE_2);
    ui.label(Text::BodyStrong.rich(lang.t("wm.title")).color(tk::TEXT_PRIMARY));
    for (c, name) in checks.iter().zip(["Stable Diffusion XL / Stability AI", "Stable Diffusion 1.x"]) {
        let color = match c.verdict {
            Verdict::VeryLikely | Verdict::Likely => tk::DANGER,
            Verdict::Partial => tk::WARNING,
            _ => tk::TEXT_SECONDARY,
        };
        let text = lang.tf(c.verdict.key(), &[("name", name), ("match", &c.matching.to_string()), ("total", &c.total.to_string())]);
        ui.add(egui::Label::new(Text::Body.rich(text).color(color)).wrap());
    }
    ui.label(Text::Caption.rich(lang.t("wm.caveat")).color(tk::TEXT_MUTED));
}

/// « Lire les données cachées » : bouton, puis ce qui a été trouvé et l'export des flux.
fn hidden_section(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.lang.clone();
    let running = app.investigation.hidden_rx.is_some();
    let mut export = false;
    ui_kit::card(ui, |ui| {
        ui.label(Text::Heading.rich(lang.t("hidden.title")).color(tk::TEXT_PRIMARY));
        ui.add(egui::Label::new(Text::Caption.rich(lang.t("hidden.help")).color(tk::TEXT_MUTED)).wrap());
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!running, |ui| {
                if ui_kit::button_icon(ui, ph::DETECTIVE, &lang.t("hidden.read"), ButtonKind::Secondary).clicked() {
                    start_hidden(app);
                }
            });
            if running {
                ui.spinner();
            }
        });
        let Some(h) = app.investigation.hidden.as_ref() else { return };
        let r = &h.report;
        let color = if r.hidden_pixels > 0 { tk::WARNING } else { tk::SUCCESS };
        ui.label(Text::Body.rich(lang.tf("hidden.pixels", &[("count", &r.hidden_pixels.to_string())])).color(color));
        for q in &h.qr {
            ui.label(Text::BodyStrong.rich(lang.tf("hidden.qr", &[("text", q)])).color(tk::DANGER));
        }
        if !h.text_lines.is_empty() {
            ui.label(Text::BodyStrong.rich(lang.t("hidden.ocr")).color(tk::DANGER));
            for l in h.text_lines.iter().take(20) {
                ui.add(egui::Label::new(Text::Body.rich(format!("« {l} »")).color(tk::TEXT_PRIMARY)).wrap());
            }
        }
        if h.injections > 0 {
            ui.label(Text::BodyStrong.rich(lang.tf("hidden.injections", &[("count", &h.injections.to_string())])).color(tk::DANGER));
        }
        if r.findings.is_empty() {
            ui.label(Text::Body.rich(lang.t("hidden.nothing")).color(tk::TEXT_SECONDARY));
        }
        for f in r.findings.iter().take(40) {
            let what = match &f.content {
                crate::forensics::hidden::Content::Text(t) => lang.tf("hidden.found_text", &[("text", t)]),
                crate::forensics::hidden::Content::File(name, pos) => lang.tf("hidden.found_file", &[("format", name), ("pos", &pos.to_string())]),
            };
            ui.label(Text::Caption.rich(format!("{} · {}", lang.t(f.source.key), f.source.detail)).color(tk::TEXT_MUTED));
            ui.add(egui::Label::new(Text::Body.rich(what).color(tk::TEXT_PRIMARY)).wrap());
        }
        if ui_kit::button_icon(ui, ph::DOWNLOAD_SIMPLE, &lang.t("hidden.export"), ButtonKind::Quiet).on_hover_text(lang.t("hidden.export_tip")).clicked() {
            export = true;
        }
    });
    if export {
        let Some(dir) = app.file_dialog().pick_folder() else { return };
        let Some(h) = app.investigation.hidden.as_ref() else { return };
        let mut written = 0;
        for (src, bytes) in &h.report.streams {
            let name: String = format!("{}-{}", src.key.trim_start_matches("hidden."), src.detail).chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
            if std::fs::write(dir.join(format!("{name}.bin")), bytes).is_ok() {
                written += 1;
            }
        }
        app.toasts.push(Tone::Success, lang.tf("hidden.exported", &[("count", &written.to_string())]), String::new());
    }
}

/// Détail du bruit (grain habituel, zones différentes) et des motifs répétés.
fn noise_results(ui: &mut egui::Ui, lang: &crate::lang::Lang, d: &Deep) {
    ui.add_space(tk::SPACE_2);
    ui.label(Text::BodyStrong.rich(lang.t("noise.title")).color(tk::TEXT_PRIMARY));
    ui.label(Text::Body.rich(lang.tf("noise.level", &[("level", &format!("{:.2}", d.noise_level * 100.0))])).color(tk::TEXT_SECONDARY));
    let share = format!("{:.0}", d.noise_irregular * 100.0);
    let (key, color) = if d.noise_irregular > 0.2 { ("noise.irregular", tk::WARNING) } else { ("noise.regular", tk::SUCCESS) };
    ui.label(Text::Body.rich(lang.tf(key, &[("share", &share)])).color(color));
    ui.label(Text::Caption.rich(lang.t("noise.map_hint")).color(tk::TEXT_MUTED));
    ui.add_space(tk::SPACE_1);
    ui.label(Text::BodyStrong.rich(lang.t("noise.patterns")).color(tk::TEXT_PRIMARY));
    if d.patterns.is_empty() {
        ui.label(Text::Body.rich(lang.t("noise.no_pattern")).color(tk::TEXT_SECONDARY));
    }
    for p in &d.patterns {
        let text = lang.tf("noise.pattern", &[("period", &format!("{:.1}", p.period_px)), ("angle", &format!("{:.0}", p.angle_deg)), ("strength", &format!("{:.1}", p.strength))]);
        ui.label(Text::Caption.rich(format!("• {text}")).color(tk::TEXT_SECONDARY));
    }
}

/// Générateurs d'IA possibles (trois au plus), avec la force de la piste et ses raisons.
fn generator_results(ui: &mut egui::Ui, lang: &crate::lang::Lang, guesses: &[crate::forensics::generator::Guess]) {
    use crate::forensics::generator::Reason;
    ui.add_space(tk::SPACE_2);
    ui.label(Text::BodyStrong.rich(lang.t("gen.title")).color(tk::TEXT_PRIMARY));
    if guesses.is_empty() {
        ui.label(Text::Body.rich(lang.t("gen.none")).color(tk::TEXT_SECONDARY));
    }
    for g in guesses.iter().take(3) {
        let color = match g.strength_key() {
            "gen.strong" => tk::DANGER,
            "gen.medium" => tk::WARNING,
            _ => tk::TEXT_SECONDARY,
        };
        ui.label(Text::BodyStrong.rich(format!("{} · {}", g.model, lang.t(g.strength_key()))).color(color));
        for r in &g.reasons {
            let text = match r {
                Reason::Metadata(t) => lang.tf("gen.reason_metadata", &[("text", t)]),
                Reason::Size(w, h) => lang.tf("gen.reason_size", &[("w", &w.to_string()), ("h", &h.to_string())]),
                Reason::Grid64 => lang.t("gen.reason_grid64"),
                Reason::Vae(r) => lang.tf("gen.reason_vae", &[("ratio", &format!("{r:.2}"))]),
            };
            ui.add(egui::Label::new(Text::Caption.rich(format!("• {text}")).color(tk::TEXT_SECONDARY)).wrap());
        }
    }
    ui.label(Text::Caption.rich(lang.t("gen.caveat")).color(tk::TEXT_MUTED));
}

fn deep_results(ui: &mut egui::Ui, lang: &crate::lang::Lang, d: &Deep) {
    ui_kit::card(ui, |ui| {
        ui.label(Text::Heading.rich(lang.t("inv.results")).color(tk::TEXT_PRIMARY));
        let line = |ui: &mut egui::Ui, ok: bool, text: String| {
            let (icon, color) = if ok { (ph::CHECK_CIRCLE, tk::SUCCESS) } else { (ph::WARNING, tk::WARNING) };
            ui.horizontal_wrapped(|ui| {
                ui.label(ui_kit::icons::rich(icon, 16.0).color(color));
                ui.add(egui::Label::new(Text::Body.rich(text).color(tk::TEXT_PRIMARY)).wrap());
            });
        };
        line(ui, d.copies.is_empty(), if d.copies.is_empty() { lang.t("inv.no_copy") } else { lang.tf("inv.copies", &[("count", &d.copies.len().to_string())]) });
        // Détail de chaque zone copiée : position, taille, décalage, force.
        for (i, c) in d.copies.iter().enumerate() {
            let [x, y, w, h] = c.rect;
            let text = lang.tf("inv.copy_detail", &[("n", &(i + 1).to_string()), ("x", &x.to_string()), ("y", &y.to_string()), ("w", &w.to_string()), ("h", &h.to_string()), ("dx", &c.shift.0.to_string()), ("dy", &c.shift.1.to_string()), ("blocks", &c.blocks.to_string())]);
            ui.label(Text::Caption.rich(format!("• {text}")).color(tk::TEXT_SECONDARY));
        }
        match d.printer.grid {
            Some(g) => line(ui, false, lang.tf("inv.printer_grid", &[("dx", &g.dx.abs().to_string()), ("dy", &g.dy.abs().to_string()), ("share", &format!("{:.0}", g.share * 100.0)), ("count", &d.printer.dots.to_string())])),
            None => line(ui, true, lang.tf("inv.printer_none", &[("count", &d.printer.dots.to_string())])),
        }
        line(ui, d.periodic < 3.0, lang.tf("inv.periodic", &[("score", &format!("{:.1}", d.periodic))]));
        for q in &d.qr {
            line(ui, false, lang.tf("inv.qr", &[("text", q)]));
        }
        if let Some(j) = &d.jpeg {
            line(ui, true, lang.tf("inv.jpeg", &[("quality", &j.quality.to_string()), ("tables", &j.tables.to_string())]));
            ui.label(Text::Caption.rich(lang.t(if j.standard { "inv.jpeg_standard" } else { "inv.jpeg_custom" })).color(tk::TEXT_MUTED));
        }
        let pct = |v: f32| format!("{:.0}", v * 100.0);
        line(ui, d.lsb.iter().all(|&p| p < 0.9), lang.tf("inv.lsb", &[("r", &pct(d.lsb[0])), ("g", &pct(d.lsb[1])), ("b", &pct(d.lsb[2]))]));
        if d.alpha_hidden > 0 {
            line(ui, false, lang.tf("inv.alpha_hidden", &[("count", &d.alpha_hidden.to_string())]));
        }
        match d.thumb_distance {
            Some(dist) if dist > THUMB_DIFFERENT => line(ui, false, lang.tf("inv.thumb_diff", &[("distance", &dist.to_string())])),
            Some(_) => line(ui, true, lang.t("inv.thumb_same")),
            None => {}
        }
        watermark_results(ui, lang, &d.watermarks);
        noise_results(ui, lang, d);
        generator_results(ui, lang, &d.generators);
        ui.label(Text::Caption.rich(lang.t("inv.phash")).color(tk::TEXT_MUTED));
        ui_kit::copy_value(ui, "inv_phash", &format!("{:016x}", d.phash));
        if !d.ocr {
            ui.label(Text::Caption.rich(lang.t("inv.no_ocr")).color(tk::TEXT_MUTED));
        }
        if d.injections.is_empty() {
            line(ui, true, lang.t("inv.no_injection"));
        }
        for (f, s) in &d.injections {
            let color = match f.severity {
                Severity::High => tk::DANGER,
                Severity::Medium => tk::WARNING,
                Severity::Low => tk::TEXT_SECONDARY,
            };
            ui.label(Text::BodyStrong.rich(format!("{} · {}", lang.t(f.severity.key()), lang.t(s.origin.key()))).color(color));
            ui.add(egui::Label::new(Text::Body.rich(format!("« {} »", f.excerpt)).color(tk::TEXT_PRIMARY)).wrap());
        }
    });
}

/// Colonne de droite : vue choisie de l'image (avec zones copiées entourées).
fn viewer(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.lang.clone();
    let mut labels = vec![lang.t("view.original")];
    labels.extend(View::ALL.iter().map(|v| lang.t(v.key())));
    let mut idx = match app.investigation.view {
        None => 0,
        Some(v) => View::ALL.iter().position(|x| std::mem::discriminant(x) == std::mem::discriminant(&v)).map_or(0, |i| i + 1),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(Text::Label.rich(lang.t("view.label")).color(tk::TEXT_SECONDARY));
        ui_kit::select(ui, "inv_view", &mut idx, &labels);
        super::tools::backdrop_picker(ui, &lang, &mut app.tools);
    });
    let chosen = if idx == 0 { None } else { Some(View::ALL[idx - 1]) };
    // Garde les réglages de la vue si on ne change pas de type.
    let mut view = match (app.investigation.view, chosen) {
        (Some(cur), Some(new)) if std::mem::discriminant(&cur) == std::mem::discriminant(&new) => Some(cur),
        (_, c) => c,
    };
    if let Some(v) = view.as_mut() {
        ui.horizontal_wrapped(|ui| match v {
            View::YellowDots { gain } | View::Noise { gain } | View::Edges { gain } => {
                ui.label(Text::Label.rich(lang.t("view.gain")).color(tk::TEXT_SECONDARY));
                ui.add(egui::Slider::new(gain, 1.0..=40.0));
            }
            View::Ela { quality, gain } => {
                ui.label(Text::Label.rich(lang.t("view.quality")).color(tk::TEXT_SECONDARY));
                ui.add(egui::Slider::new(quality, 50..=99));
                ui.label(Text::Label.rich(lang.t("view.gain")).color(tk::TEXT_SECONDARY));
                ui.add(egui::Slider::new(gain, 1.0..=60.0));
            }
            View::BitPlane { channel, bit } => {
                ui.label(Text::Label.rich(lang.t("view.channel")).color(tk::TEXT_SECONDARY));
                for (c, n) in [(0u8, "R"), (1, "G"), (2, "B"), (3, "A")] {
                    ui.selectable_value(channel, c, n);
                }
                ui.label(Text::Label.rich(lang.t("view.bit")).color(tk::TEXT_SECONDARY));
                ui.add(egui::Slider::new(bit, 0..=7));
            }
            View::Spectrum | View::Equalize | View::UnderAlpha | View::NoiseMap => {}
        });
        ui.label(Text::Caption.rich(lang.t(&format!("{}_help", v.key()))).color(tk::TEXT_MUTED));
    }
    app.investigation.view = view;
    let orig = original(app);
    let Some(ed) = app.editor.as_ref() else { return };
    let rev = ed.revision;
    let stale = app.investigation.view_tex.as_ref().is_none_or(|(_, v, r)| *v != view || *r != rev);
    if stale {
        let full = ed.doc.composite();
        let out = match view {
            // Bits et couleur sous la transparence : lus sur les pixels d'origine en pleine
            // taille, puis réduits sans mélange (une réduction lissée inventerait des
            // pixels semi-transparents et brouillerait les bits).
            Some(v @ (View::UnderAlpha | View::BitPlane { .. })) => {
                let src = orig.as_deref().unwrap_or(&full);
                let shown = v.apply(src);
                let (w, h) = shown.dimensions();
                let k = (1600.0 / w.max(h) as f32).min(1.0);
                image::imageops::resize(&shown, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), image::imageops::FilterType::Nearest)
            }
            // Image réduite à l'affichage (au plus 1600 px), sauf le spectre (déjà réduit).
            Some(v) => v.apply(&image::imageops::thumbnail(&full, 1600, 1600)),
            None => image::imageops::thumbnail(&full, 1600, 1600),
        };
        let ci = egui::ColorImage::from_rgba_unmultiplied([out.width() as usize, out.height() as usize], out.as_raw());
        let tex = ui.ctx().load_texture("inv_view", ci, egui::TextureOptions::LINEAR);
        app.investigation.view_tex = Some((tex, view, rev));
    }
    let Some((tex, _, _)) = &app.investigation.view_tex else { return };
    let (tid, size, doc_w) = (tex.id(), tex.size_vec2(), ed.doc.width as f32);
    let mut save = false;
    ui.horizontal(|ui| {
        let st = &mut app.investigation;
        let icon = if st.fullscreen { ph::CORNERS_IN } else { ph::CORNERS_OUT };
        if ui_kit::icon_button(ui, icon, &lang.t("view.fullscreen")).clicked() {
            st.fullscreen = !st.fullscreen;
        }
        if ui_kit::icon_button(ui, ph::FLOPPY_DISK, &lang.t("view.save")).clicked() {
            save = true;
        }
        ui.label(Text::Caption.rich(lang.t("view.zoom_hint")).color(tk::TEXT_MUTED));
    });
    let backdrop = (app.tools.backdrop, app.tools.backdrop_color);
    let copies: Vec<CopyZone> = if view.is_none() { app.investigation.deep.as_ref().map(|d| d.copies.clone()).unwrap_or_default() } else { vec![] };
    // Image zoomable ; zones copiées-collées entourées par-dessus (suivent le zoom).
    let draw = |ui: &mut egui::Ui, zoom: &mut rusty_ui::ZoomState, height: f32| {
        let (resp, img) = rusty_ui::zoomable_image(ui, tid, size, height, zoom, |painter, r| super::canvas::paint_backdrop(painter, r, backdrop.0, backdrop.1));
        let painter = ui.painter_at(resp.rect);
        let scale = img.width() / doc_w;
        for c in &copies {
            let [x, y, w, h] = c.rect;
            let r = egui::Rect::from_min_size(img.min + egui::vec2(x as f32 * scale, y as f32 * scale), egui::vec2(w as f32 * scale, h as f32 * scale));
            painter.rect_stroke(r, 0.0, egui::Stroke::new(2.0, tk::DANGER), egui::StrokeKind::Outside);
            let r2 = r.translate(egui::vec2(c.shift.0 as f32 * scale, c.shift.1 as f32 * scale));
            painter.rect_stroke(r2, 0.0, egui::Stroke::new(2.0, tk::WARNING), egui::StrokeKind::Outside);
        }
    };
    let st = &mut app.investigation;
    if st.fullscreen {
        let screen = ui.ctx().screen_rect();
        let zoom = &mut st.zoom;
        let mut close = false;
        egui::Area::new(egui::Id::new("inv_fullscreen")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
            ui.set_min_size(screen.size());
            ui.painter().rect_filled(screen, 0.0, tk::BG_WINDOW);
            egui::Frame::new().inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                ui.set_width(screen.width() - 24.0);
                if ui_kit::icon_button(ui, ph::CORNERS_IN, &lang.t("view.fullscreen")).clicked() {
                    close = true;
                }
                draw(ui, zoom, screen.height() - 70.0);
            });
        });
        if close || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            st.fullscreen = false;
        }
    } else {
        let height = (ui.available_height() - 8.0).clamp(280.0, 900.0);
        draw(ui, &mut st.zoom, height);
    }
    if save {
        save_view(app, view);
    }
}

#[cfg(test)]
pub fn start_deep_for_tests(app: &mut App) {
    start_deep(app);
}

#[cfg(test)]
pub fn deep_done(app: &App) -> bool {
    app.investigation.deep.is_some()
}

#[cfg(test)]
pub fn injection_count(app: &App) -> usize {
    app.investigation.deep.as_ref().map_or(0, |d| d.injections.len())
}

#[cfg(test)]
pub fn start_hidden_for_tests(app: &mut App) {
    start_hidden(app);
}

#[cfg(test)]
pub fn hidden_done(app: &App) -> bool {
    app.investigation.hidden.is_some()
}

#[cfg(test)]
pub fn hidden_texts(app: &App) -> Vec<String> {
    app.investigation.hidden.as_ref().map(|h| h.report.findings.iter().filter_map(|f| if let crate::forensics::hidden::Content::Text(t) = &f.content { Some(t.clone()) } else { None }).collect()).unwrap_or_default()
}
