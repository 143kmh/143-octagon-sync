//! The desktop interpretation of the 143 visual system: etched geometry, cool ink,
//! a single luminous action, and native focusable widgets (no webview or assets).
use eframe::egui::{self, Color32 as C, FontFamily, RichText, Stroke};
use std::{io::Read, path::PathBuf};

pub(super) const BG: C = C::from_rgb(20, 18, 25);
pub(super) const PANEL: C = C::from_rgb(33, 28, 42);
pub(super) const SINK: C = C::from_rgb(25, 22, 32);
pub(super) const LINE: C = C::from_rgb(65, 57, 78);
pub(super) const INK: C = C::from_rgb(237, 228, 244);
pub(super) const TEXT: C = C::from_rgb(216, 213, 231);
pub(super) const DIM: C = C::from_rgb(189, 178, 202);
pub(super) const VIOLET: C = C::from_rgb(96, 81, 155);
pub(super) const LILAC: C = C::from_rgb(199, 173, 223);
pub(super) const GOOD: C = C::from_rgb(173, 207, 188);
pub(super) const WARN: C = C::from_rgb(227, 187, 145);

pub(super) fn install(ctx: &egui::Context) -> FontFamily {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = SINK;
    v.faint_bg_color = SINK;
    v.hyperlink_color = LILAC;
    v.selection.bg_fill = VIOLET;
    v.selection.stroke = Stroke::new(1.0_f32, C::WHITE);
    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    for (item, bg, edge, ink) in [
        (&mut v.widgets.inactive, C::from_rgb(49, 42, 61), LINE, TEXT),
        (
            &mut v.widgets.hovered,
            C::from_rgb(65, 53, 83),
            C::from_rgb(138, 114, 162),
            INK,
        ),
        (
            &mut v.widgets.active,
            C::from_rgb(75, 62, 94),
            LILAC,
            C::WHITE,
        ),
        (
            &mut v.widgets.open,
            C::from_rgb(55, 46, 68),
            C::from_rgb(120, 99, 141),
            INK,
        ),
    ] {
        item.bg_fill = bg;
        item.weak_bg_fill = bg;
        item.bg_stroke = Stroke::new(1.0_f32, edge);
        item.fg_stroke = Stroke::new(1.4_f32, ink);
        item.corner_radius = 5.into();
        item.expansion = 0.;
    }
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.animation_time = 0.12;
        s.spacing.item_spacing = egui::vec2(8., 6.);
        s.spacing.button_padding = egui::vec2(10., 5.);
        s.spacing.interact_size.y = 29.;
        s.text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(14.));
        s.text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.));
    });
    // Local OS face only: never download fonts or redistribute Georgia.
    // The layout is valid with the bundled egui font if no serif is installed.
    let mut paths = Vec::<PathBuf>::new();
    #[cfg(windows)]
    if let Some(w) = std::env::var_os("WINDIR") {
        paths.push(PathBuf::from(w).join("Fonts/georgia.ttf"));
    }
    #[cfg(target_os = "linux")]
    for p in [
        "/usr/share/fonts/truetype/liberation2/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
    ] {
        paths.push(p.into());
    }
    for path in paths {
        let Ok(f) = std::fs::File::open(path) else {
            continue;
        };
        let mut bytes = Vec::new();
        if f.take(2_097_153).read_to_end(&mut bytes).is_err()
            || bytes.len() > 2_097_152
            || bytes.len() < 4
        {
            continue;
        }
        let mut defs = egui::FontDefinitions::default();
        let name = "octagon-title";
        let family = FontFamily::Name(name.into());
        defs.font_data
            .insert(name.into(), egui::FontData::from_owned(bytes).into());
        let mut list = vec![name.to_owned()];
        list.extend(defs.families[&FontFamily::Proportional].iter().cloned());
        defs.families.insert(family.clone(), list);
        ctx.set_fonts(defs);
        return family;
    }
    FontFamily::Proportional
}
pub(super) fn overline(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).monospace().size(11.).color(LILAC));
}
pub(super) fn muted(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).color(DIM).size(13.));
}
pub(super) fn panel(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui);
        });
}
pub(super) fn primary(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let b =
        egui::Button::new(RichText::new(label).color(INK).strong()).min_size(egui::vec2(110., 32.));
    ui.scope(|ui| {
        let idle = &mut ui.style_mut().visuals.widgets.inactive;
        idle.weak_bg_fill = VIOLET;
        idle.bg_fill = VIOLET;
        ui.style_mut().visuals.widgets.hovered.weak_bg_fill = C::from_rgb(112, 92, 166);
        ui.style_mut().visuals.widgets.active.weak_bg_fill = C::from_rgb(82, 68, 128);
        let r = ui.add_enabled(enabled, b);
        if r.has_focus() {
            ui.painter().rect_stroke(
                r.rect.expand(2.),
                6.,
                Stroke::new(2.0_f32, LILAC),
                egui::StrokeKind::Outside,
            );
        }
        r
    })
    .inner
}
pub(super) fn masthead(ui: &mut egui::Ui, family: FontFamily, caption: &str) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 77.), egui::Sense::hover());
    let p = ui.painter_at(rect);
    let c = rect.right_center() - egui::vec2(41., -4.);
    // The unit's schematic, not an animated background. Four octagons pick up
    // the engraved floor of the Octagon arena without rendering a texture.
    if rect.width() > 330. {
        for (r, clr) in [
            (42., LINE),
            (33., C::from_rgb(81, 67, 96)),
            (24., C::from_rgb(105, 88, 124)),
            (15., C::from_rgb(141, 119, 162)),
        ] {
            let pts = (0..8)
                .map(|i| {
                    let a = (i as f32 + 0.5) * std::f32::consts::TAU / 8.;
                    c + egui::vec2(a.cos(), a.sin()) * r
                })
                .collect();
            p.add(egui::Shape::closed_line(pts, Stroke::new(1.0_f32, clr)));
        }
        p.line_segment(
            [c - egui::vec2(53., 0.), c - egui::vec2(36., 0.)],
            Stroke::new(1.0_f32, LINE),
        );
        p.line_segment(
            [c + egui::vec2(36., 0.), c + egui::vec2(52., 0.)],
            Stroke::new(1.0_f32, LINE),
        );
        p.circle_filled(c, 2.5, LILAC);
    }
    p.text(
        rect.left_top(),
        egui::Align2::LEFT_TOP,
        "143 AIM CLUB   /   DESKTOP",
        egui::FontId::monospace(11.),
        LILAC,
    );
    p.text(
        rect.left_top() + egui::vec2(0., 16.),
        egui::Align2::LEFT_TOP,
        "Octagon Sync",
        egui::FontId::new(34., family),
        INK,
    );
    p.text(
        rect.left_bottom() - egui::vec2(0., 2.),
        egui::Align2::LEFT_BOTTOM,
        caption,
        egui::FontId::proportional(13.),
        DIM,
    );
}
