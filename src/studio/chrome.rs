//! The Studio's look: colours, fonts, drawn icons and the few widgets built from them. Nothing here knows the engine.

use egui::{Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use std::sync::Arc;

pub const ACCENT: Color32 = Color32::from_rgb(0xb8, 0xf0, 0x7a);
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0x6f, 0xc2, 0x4a);
pub const WARN: Color32 = Color32::from_rgb(0xff, 0xd1, 0x66);
pub const BAD: Color32 = Color32::from_rgb(0xff, 0x7a, 0x6b);
pub const DIM: Color32 = Color32::from_rgb(0x93, 0xa0, 0xb2);
pub const TEXT: Color32 = Color32::from_rgb(0xe4, 0xe9, 0xf0);
pub const LINE: Color32 = Color32::from_rgb(0x25, 0x2e, 0x3b);
const PANEL: Color32 = Color32::from_rgb(0x11, 0x17, 0x20);
const FIELD: Color32 = Color32::from_rgb(0x0a, 0x0e, 0x14);
const RAISED: Color32 = Color32::from_rgb(0x1e, 0x27, 0x33);

/// Inter and JetBrains Mono (the game's own faces), with egui's fonts behind them for symbols.
fn fonts() -> egui::FontDefinitions {
    let mut f = egui::FontDefinitions::default();
    f.font_data.insert("inter".into(), Arc::new(egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-Medium.otf"))));
    f.font_data.insert("jbmono".into(), Arc::new(egui::FontData::from_static(include_bytes!("../../assets/fonts/JetBrainsMono-Medium.ttf"))));
    f.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    f.families.entry(FontFamily::Monospace).or_default().insert(0, "jbmono".into());
    f
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals(egui::Visuals::dark());
    ctx.global_style_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles.insert(Body, FontId::proportional(13.0));
        s.text_styles.insert(Button, FontId::proportional(13.0));
        s.text_styles.insert(Small, FontId::proportional(11.0));
        s.text_styles.insert(Heading, FontId::proportional(17.0));
        s.text_styles.insert(Monospace, FontId::monospace(12.0));
        s.spacing.item_spacing = Vec2::new(6.0, 5.0);
        s.spacing.button_padding = Vec2::new(8.0, 3.5);
        s.spacing.interact_size.y = 22.0;
        s.spacing.slider_width = 120.0;
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x32, 0x3d, 0x4d));
        v.extreme_bg_color = FIELD;
        v.text_edit_bg_color = Some(FIELD);
        v.faint_bg_color = Color32::from_rgb(0x15, 0x1c, 0x26);
        v.selection.bg_fill = Color32::from_rgb(0x35, 0x52, 0x2a);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        let r = CornerRadius::same(5);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = r;
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x2a, 0x36, 0x46);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x2a, 0x36, 0x46);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x4a, 0x5b, 0x70));
        v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        v.widgets.open.weak_bg_fill = Color32::from_rgb(0x2a, 0x36, 0x46);
        v.window_corner_radius = CornerRadius::same(9);
        v.menu_corner_radius = CornerRadius::same(7);
        v.slider_trailing_fill = true;
    });
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).size(12.0).color(TEXT).strong());
}

pub fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(11.5).color(DIM));
}

/// A field's label: a fixed width, so that the fields line up.
pub fn label(ui: &mut Ui, text: &str, width: f32, color: Color32) -> Response {
    ui.allocate_ui_with_layout(Vec2::new(width, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(width);
        ui.add(egui::Label::new(RichText::new(text).color(color)).truncate())
    })
    .inner
}

/// The one button that does the thing.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(text).color(Color32::from_rgb(0x0c, 0x16, 0x06)).strong()).fill(ACCENT))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Undo, Redo, Move, Rotate, Scale, Magnet, Grid, Play, Pause, Physics, Search, Save, Dice,
    Town, City, Building, Road, People, Person, Signal, Car, Scatter, Spark, Light, Planet, Mountain,
    ChevronRight, ChevronDown,
}

/// Draw an icon centred in `r`, designed on a 20 by 20 grid.
pub fn paint(p: &egui::Painter, r: Rect, icon: Icon, c: Color32) {
    let k = r.width().min(r.height()) / 20.0;
    let o = r.center() - Vec2::splat(10.0 * k);
    let at = |x: f32, y: f32| Pos2::new(o.x + x * k, o.y + y * k);
    let s = Stroke::new((1.5 * k).max(1.0), c);
    let line = |pts: &[(f32, f32)]| { p.add(Shape::line(pts.iter().map(|q| at(q.0, q.1)).collect(), s)); };
    let shut = |pts: &[(f32, f32)]| { p.add(Shape::closed_line(pts.iter().map(|q| at(q.0, q.1)).collect(), s)); };
    let fill = |pts: &[(f32, f32)]| { p.add(Shape::convex_polygon(pts.iter().map(|q| at(q.0, q.1)).collect(), c, Stroke::NONE)); };
    let boxy = |x0: f32, y0: f32, x1: f32, y1: f32| { p.rect_stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), 1.0 * k, s, StrokeKind::Middle); };
    let ring = |x: f32, y: f32, rad: f32| { p.circle_stroke(at(x, y), rad * k, s); };
    let dot = |x: f32, y: f32, rad: f32| { p.circle_filled(at(x, y), rad * k, c); };
    let arc = |x: f32, y: f32, rad: f32, a0: f32, a1: f32| {
        let pts: Vec<Pos2> = (0..=18).map(|i| { let a = (a0 + (a1 - a0) * i as f32 / 18.0).to_radians(); at(x + rad * a.cos(), y + rad * a.sin()) }).collect();
        p.add(Shape::line(pts, s));
    };
    match icon {
        Icon::Undo => { arc(10.5, 11.5, 5.0, -160.0, 90.0); line(&[(4.0, 5.5), (5.6, 10.2), (10.4, 8.8)]); }
        Icon::Redo => { arc(9.5, 11.5, 5.0, -20.0, -270.0); line(&[(16.0, 5.5), (14.4, 10.2), (9.6, 8.8)]); }
        Icon::Move => {
            line(&[(10.0, 3.0), (10.0, 17.0)]); line(&[(3.0, 10.0), (17.0, 10.0)]);
            line(&[(8.0, 5.0), (10.0, 3.0), (12.0, 5.0)]); line(&[(8.0, 15.0), (10.0, 17.0), (12.0, 15.0)]);
            line(&[(5.0, 8.0), (3.0, 10.0), (5.0, 12.0)]); line(&[(15.0, 8.0), (17.0, 10.0), (15.0, 12.0)]);
        }
        Icon::Rotate => { arc(10.0, 10.0, 6.3, -50.0, 240.0); line(&[(10.6, 4.6), (14.4, 5.2), (14.6, 1.6)]); }
        Icon::Scale => { boxy(3.5, 10.5, 9.5, 16.5); line(&[(11.0, 9.0), (16.5, 3.5)]); line(&[(12.0, 3.5), (16.5, 3.5), (16.5, 8.0)]); }
        Icon::Magnet => { arc(10.0, 10.5, 5.5, 0.0, 180.0); line(&[(4.5, 10.5), (4.5, 4.0)]); line(&[(15.5, 10.5), (15.5, 4.0)]); line(&[(3.0, 7.0), (6.0, 7.0)]); line(&[(14.0, 7.0), (17.0, 7.0)]); }
        Icon::Grid => { boxy(3.5, 3.5, 16.5, 16.5); line(&[(7.8, 3.5), (7.8, 16.5)]); line(&[(12.2, 3.5), (12.2, 16.5)]); line(&[(3.5, 7.8), (16.5, 7.8)]); line(&[(3.5, 12.2), (16.5, 12.2)]); }
        Icon::Play => fill(&[(6.0, 3.8), (16.0, 10.0), (6.0, 16.2)]),
        Icon::Pause => { fill(&[(5.5, 4.0), (8.7, 4.0), (8.7, 16.0), (5.5, 16.0)]); fill(&[(11.3, 4.0), (14.5, 4.0), (14.5, 16.0), (11.3, 16.0)]); }
        Icon::Physics => { ring(7.0, 13.0, 3.6); line(&[(10.5, 3.0), (10.5, 5.0)]); arc(12.8, 13.0, 3.8, -140.0, -30.0); line(&[(2.5, 17.0), (17.5, 17.0)]); }
        Icon::Search => { ring(8.6, 8.6, 5.0); line(&[(12.4, 12.4), (16.8, 16.8)]); }
        Icon::Save => { shut(&[(3.5, 3.5), (13.5, 3.5), (16.5, 6.5), (16.5, 16.5), (3.5, 16.5)]); line(&[(6.5, 3.5), (6.5, 7.5), (12.5, 7.5), (12.5, 3.5)]); line(&[(6.5, 16.5), (6.5, 11.5), (13.5, 11.5), (13.5, 16.5)]); }
        Icon::Dice => { boxy(3.5, 3.5, 16.5, 16.5); dot(7.0, 7.0, 1.3); dot(13.0, 13.0, 1.3); dot(10.0, 10.0, 1.3); }
        Icon::Town => { shut(&[(2.5, 10.0), (6.5, 6.0), (10.5, 10.0), (10.5, 16.5), (2.5, 16.5)]); line(&[(10.5, 9.0), (13.5, 5.5), (17.5, 9.5), (17.5, 16.5), (10.5, 16.5)]); line(&[(6.5, 16.5), (6.5, 13.0)]); }
        Icon::City => { boxy(3.0, 8.0, 7.5, 17.0); boxy(7.5, 3.0, 12.5, 17.0); boxy(12.5, 10.0, 17.0, 17.0); dot(10.0, 6.5, 0.8); dot(10.0, 10.0, 0.8); dot(10.0, 13.5, 0.8); }
        Icon::Building => { shut(&[(3.0, 9.0), (10.0, 3.5), (17.0, 9.0), (17.0, 16.5), (3.0, 16.5)]); boxy(8.3, 11.5, 11.7, 16.5); }
        Icon::Road => { line(&[(7.5, 3.0), (3.0, 17.0)]); line(&[(12.5, 3.0), (17.0, 17.0)]); line(&[(10.0, 4.0), (10.0, 6.5)]); line(&[(10.0, 9.0), (10.0, 11.5)]); line(&[(10.0, 14.0), (10.0, 17.0)]); }
        Icon::Person => { ring(10.0, 6.5, 3.0); arc(10.0, 17.5, 6.0, -180.0, 0.0); }
        Icon::People => { ring(7.0, 7.5, 2.5); arc(7.0, 16.5, 4.8, -180.0, 0.0); arc(13.2, 7.5, 2.5, -120.0, 120.0); arc(12.8, 16.5, 4.8, -65.0, 0.0); }
        Icon::Signal => { p.rect_stroke(Rect::from_min_max(at(6.5, 2.5), at(13.5, 17.5)), 3.0 * k, s, StrokeKind::Middle); dot(10.0, 6.0, 1.4); dot(10.0, 10.0, 1.4); dot(10.0, 14.0, 1.4); }
        Icon::Car => { line(&[(5.0, 14.0), (2.5, 14.0), (2.5, 10.0), (5.0, 9.5), (7.0, 6.0), (13.0, 6.0), (15.5, 9.5), (17.5, 10.2), (17.5, 14.0), (15.0, 14.0)]); line(&[(8.5, 14.0), (11.5, 14.0)]); ring(6.8, 14.2, 1.8); ring(13.2, 14.2, 1.8); }
        Icon::Scatter => { for (x, y, q) in [(5.0, 6.0, 1.6), (12.0, 4.5, 1.2), (16.0, 9.5, 1.7), (9.5, 10.0, 1.3), (4.5, 14.5, 1.3), (12.5, 15.5, 1.7)] { dot(x, y, q); } }
        Icon::Spark => { shut(&[(10.0, 2.5), (12.0, 8.0), (17.5, 10.0), (12.0, 12.0), (10.0, 17.5), (8.0, 12.0), (2.5, 10.0), (8.0, 8.0)]); }
        Icon::Light => { arc(10.0, 8.0, 4.8, 130.0, 410.0); line(&[(7.0, 11.7), (7.8, 14.0), (12.2, 14.0), (13.0, 11.7)]); line(&[(8.2, 16.7), (11.8, 16.7)]); }
        Icon::Planet => { ring(10.0, 10.0, 5.0); let pts: Vec<Pos2> = (0..=24).map(|i| { let a = i as f32 / 24.0 * std::f32::consts::TAU; let (x, y) = (8.5 * a.cos(), 2.4 * a.sin()); at(10.0 + x * 0.94 + y * 0.34, 10.0 - x * 0.34 + y * 0.94) }).collect(); p.add(Shape::line(pts, s)); }
        Icon::Mountain => { shut(&[(2.0, 16.0), (7.5, 5.5), (10.5, 11.0), (12.5, 8.0), (18.0, 16.0)]); }
        Icon::ChevronRight => line(&[(8.0, 6.0), (12.0, 10.0), (8.0, 14.0)]),
        Icon::ChevronDown => line(&[(6.0, 8.0), (10.0, 12.0), (14.0, 8.0)]),
    }
}

/// A square button with an icon; lit when `on`.
pub fn icon_button(ui: &mut Ui, icon: Icon, on: bool, enabled: bool, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), if enabled { Sense::click() } else { Sense::hover() });
    let bg = if on { Color32::from_rgb(0x35, 0x52, 0x2a) } else if resp.hovered() && enabled { Color32::from_rgb(0x2a, 0x36, 0x46) } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r, 5.0, bg);
    let c = if !enabled { Color32::from_rgb(0x4a, 0x55, 0x64) } else if on { ACCENT } else { TEXT };
    paint(ui.painter(), r.shrink(5.0), icon, c);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    resp.on_hover_text(tip)
}

/// A wide row with an icon and a title, as in the Create list.
pub fn card(ui: &mut Ui, icon: Icon, title: &str, on: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
    let bg = if on { Color32::from_rgb(0x35, 0x52, 0x2a) } else if resp.hovered() { Color32::from_rgb(0x2a, 0x36, 0x46) } else { Color32::from_rgb(0x18, 0x20, 0x2b) };
    ui.painter().rect_filled(r, 5.0, bg);
    let c = if on { ACCENT } else { TEXT };
    paint(ui.painter(), Rect::from_min_size(r.min + Vec2::new(8.0, 6.0), Vec2::splat(18.0)), icon, c);
    ui.painter().text(r.left_center() + Vec2::new(36.0, 0.0), egui::Align2::LEFT_CENTER, title, FontId::proportional(13.0), c);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    resp
}
