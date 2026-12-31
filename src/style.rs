//! Dark editor theme and hand drawn icons.
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Stroke, TextStyle, Vec2, pos2, vec2};

pub const BG: Color32 = Color32::from_rgb(56, 56, 56);
pub const DARK: Color32 = Color32::from_rgb(40, 40, 40);
pub const LINE: Color32 = Color32::from_rgb(25, 25, 25);
pub const FIELD: Color32 = Color32::from_rgb(42, 42, 42);
pub const HEAD: Color32 = Color32::from_rgb(62, 62, 62);
pub const SEL: Color32 = Color32::from_rgb(44, 93, 135);
pub const BTN: Color32 = Color32::from_rgb(88, 88, 88);
pub const TXT: Color32 = Color32::from_rgb(210, 210, 210);
pub const DIM: Color32 = Color32::from_rgb(150, 150, 150);
pub const BLUE: Color32 = Color32::from_rgb(58, 121, 187);
pub const RED: Color32 = Color32::from_rgb(235, 88, 75);
pub const YELLOW: Color32 = Color32::from_rgb(245, 193, 60);
pub const AXES: [Color32; 3] = [Color32::from_rgb(232, 80, 60), Color32::from_rgb(140, 210, 60), Color32::from_rgb(70, 130, 245)];

pub fn apply(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    f.font_data.insert("inter".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/Inter-Regular.otf"))));
    f.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    ctx.set_fonts(f);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(10.0)),
            (TextStyle::Body, FontId::proportional(12.0)),
            (TextStyle::Button, FontId::proportional(12.0)),
            (TextStyle::Heading, FontId::proportional(18.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(4.0, 3.0);
        s.spacing.button_padding = vec2(6.0, 2.0);
        s.spacing.interact_size = vec2(24.0, 20.0);
        s.spacing.icon_width = 14.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = BG;
        v.extreme_bg_color = FIELD;
        v.faint_bg_color = DARK;
        v.window_corner_radius = CornerRadius::same(4);
        v.menu_corner_radius = CornerRadius::same(3);
        v.window_stroke = Stroke::new(1.0, LINE);
        v.selection.bg_fill = SEL;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.hyperlink_color = Color32::from_rgb(110, 170, 230);
        let w = &mut v.widgets;
        for (x, fill) in [(&mut w.noninteractive, BG), (&mut w.inactive, BTN), (&mut w.hovered, Color32::from_rgb(103, 103, 103)), (&mut w.active, BLUE), (&mut w.open, HEAD)] {
            x.bg_fill = fill;
            x.weak_bg_fill = fill;
            x.fg_stroke = Stroke::new(1.0, TXT);
            x.corner_radius = CornerRadius::same(3);
            x.expansion = 0.0;
            x.bg_stroke = Stroke::NONE;
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    });
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Cube,
    Light,
    Camera,
    Script,
    Folder,
    Material,
    Prefab,
    Scene,
    Particles,
    Ui,
    Terrain,
    Body,
    Collider,
    Animation,
    Hand,
    Move,
    Rotate,
    Scale,
    Play,
    Pause,
    Step,
    Stop,
    Info,
    Warn,
    Error,
    Empty,
}

pub fn icon(p: &egui::Painter, r: Rect, i: Icon, c: Color32) {
    let (o, s) = (r.center(), r.width().min(r.height()) * 0.5);
    let at = |x: f32, y: f32| o + vec2(x, y) * s;
    let st = Stroke::new((s * 0.17).max(1.0), c);
    let line = |a: Pos2, b: Pos2| {
        p.line_segment([a, b], st);
    };
    let poly = |v: Vec<Pos2>, f: Color32| {
        p.add(egui::Shape::convex_polygon(v, f, Stroke::NONE));
    };
    let path = |v: Vec<Pos2>| {
        p.add(egui::Shape::closed_line(v, st));
    };
    let bx = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));
    match i {
        Icon::Cube | Icon::Prefab => {
            poly(vec![at(0., -0.9), at(0.8, -0.45), at(0., 0.), at(-0.8, -0.45)], c);
            poly(vec![at(-0.8, -0.35), at(-0.06, 0.08), at(-0.06, 0.92), at(-0.8, 0.5)], c.gamma_multiply(0.75));
            poly(vec![at(0.8, -0.35), at(0.06, 0.08), at(0.06, 0.92), at(0.8, 0.5)], c.gamma_multiply(0.5));
        }
        Icon::Empty => path(vec![at(0., -0.8), at(0.7, -0.4), at(0.7, 0.4), at(0., 0.8), at(-0.7, 0.4), at(-0.7, -0.4)]),
        Icon::Light => {
            p.circle_filled(o, s * 0.4, c);
            for k in 0..8 {
                let d = Vec2::angled(k as f32 * std::f32::consts::FRAC_PI_4);
                line(o + d * s * 0.6, o + d * s * 0.9);
            }
        }
        Icon::Camera => {
            p.rect_filled(bx(-0.9, -0.35, 0.35, 0.65), 1.0, c);
            poly(vec![at(0.45, 0.15), at(0.95, -0.25), at(0.95, 0.55)], c);
            p.circle_filled(at(-0.55, -0.6), s * 0.27, c);
            p.circle_filled(at(0.05, -0.6), s * 0.27, c);
        }
        Icon::Script => {
            p.rect_filled(bx(-0.7, -0.9, 0.7, 0.9), 1.5, c);
            for (k, w) in [(-0.5, 0.3), (-0.1, 0.45), (0.3, 0.1)] {
                p.line_segment([at(-0.45, k), at(w, k)], Stroke::new((s * 0.16).max(1.0), DARK));
            }
        }
        Icon::Folder => {
            p.rect_filled(bx(-0.9, -0.65, 0.0, 0.2), 1.0, c.gamma_multiply(0.8));
            p.rect_filled(bx(-0.9, -0.4, 0.9, 0.65), 1.5, c);
        }
        Icon::Material => {
            p.circle_filled(o, s * 0.85, c);
            p.circle_filled(at(-0.28, -0.3), s * 0.25, Color32::from_white_alpha(130));
        }
        Icon::Scene => {
            path(vec![at(0., -0.85), at(0.75, -0.42), at(0.75, 0.42), at(0., 0.85), at(-0.75, 0.42), at(-0.75, -0.42)]);
            for q in [at(0., 0.85), at(0.75, -0.42), at(-0.75, -0.42)] {
                line(o, q);
            }
        }
        Icon::Particles => {
            for (x, y, k) in [(0., 0.6, 0.28), (-0.5, 0.1, 0.2), (0.45, 0., 0.22), (0., -0.4, 0.16), (-0.3, -0.75, 0.1), (0.4, -0.7, 0.12)] {
                p.circle_filled(at(x, y), s * k, c);
            }
        }
        Icon::Ui => {
            p.rect_stroke(bx(-0.85, -0.65, 0.85, 0.65), 1.0, st, egui::StrokeKind::Middle);
            p.text(o, egui::Align2::CENTER_CENTER, "T", FontId::proportional(s * 1.1), c);
        }
        Icon::Terrain => {
            poly(vec![at(-0.95, 0.7), at(-0.3, -0.7), at(0.35, 0.7)], c);
            poly(vec![at(-0.1, 0.7), at(0.45, -0.2), at(0.95, 0.7)], c.gamma_multiply(0.7));
        }
        Icon::Body => {
            p.circle_stroke(at(0., -0.35), s * 0.45, st);
            line(at(0., 0.2), at(0., 0.85));
            line(at(0., 0.85), at(-0.3, 0.5));
            line(at(0., 0.85), at(0.3, 0.5));
        }
        Icon::Collider => p.rect_stroke(bx(-0.7, -0.7, 0.7, 0.7), 1.0, Stroke::new(st.width, Color32::from_rgb(130, 220, 120)), egui::StrokeKind::Middle).idx_ignore(),
        Icon::Animation => {
            for k in 0..3 {
                let x = -0.6 + k as f32 * 0.6;
                poly(vec![at(x, -0.4), at(x + 0.28, 0.), at(x, 0.4), at(x - 0.28, 0.)], c);
            }
        }
        Icon::Hand => {
            p.rect_filled(bx(-0.45, -0.1, 0.5, 0.8), s * 0.3, c);
            for k in 0..4 {
                let x = -0.36 + k as f32 * 0.25;
                p.line_segment([at(x, 0.2), at(x, -0.75 + (k as f32 - 1.5).abs() * 0.12)], Stroke::new(s * 0.19, c));
            }
            p.line_segment([at(-0.35, 0.45), at(-0.8, 0.0)], Stroke::new(s * 0.2, c));
        }
        Icon::Move => {
            for k in 0..4 {
                let d = Vec2::angled(k as f32 * std::f32::consts::FRAC_PI_2);
                let n = d.rot90();
                line(o, o + d * s * 0.7);
                poly(vec![o + d * s, o + d * s * 0.62 + n * s * 0.26, o + d * s * 0.62 - n * s * 0.26], c);
            }
        }
        Icon::Rotate => {
            for k in 0..2 {
                let a0 = k as f32 * std::f32::consts::PI + 0.35;
                let v: Vec<_> = (0..12).map(|j| o + Vec2::angled(a0 + j as f32 * 0.2) * s * 0.72).collect();
                let (e, d) = (v[11], (v[11] - v[10]).normalized());
                p.add(egui::Shape::line(v, st));
                poly(vec![e + d * s * 0.38, e + d.rot90() * s * 0.28, e - d.rot90() * s * 0.28], c);
            }
        }
        Icon::Scale => {
            p.rect_stroke(bx(-0.8, -0.8, 0.8, 0.8), 0.0, st, egui::StrokeKind::Middle);
            p.rect_filled(bx(-0.8, 0.0, 0.0, 0.8), 0.0, c);
            line(at(0.05, -0.05), at(0.5, -0.5));
        }
        Icon::Play => poly(vec![at(-0.55, -0.75), at(0.8, 0.), at(-0.55, 0.75)], c),
        Icon::Pause => {
            p.rect_filled(bx(-0.6, -0.7, -0.15, 0.7), 0.0, c);
            p.rect_filled(bx(0.15, -0.7, 0.6, 0.7), 0.0, c);
        }
        Icon::Step => {
            poly(vec![at(-0.7, -0.7), at(0.35, 0.), at(-0.7, 0.7)], c);
            p.rect_filled(bx(0.4, -0.7, 0.7, 0.7), 0.0, c);
        }
        Icon::Stop => {
            p.rect_filled(bx(-0.6, -0.6, 0.6, 0.6), 1.0, c);
        }
        Icon::Info | Icon::Error => {
            let f = if i == Icon::Error { RED } else { c };
            p.circle_filled(o, s * 0.85, f);
            p.text(o, egui::Align2::CENTER_CENTER, if i == Icon::Error { "!" } else { "i" }, FontId::proportional(s * 1.4), DARK);
        }
        Icon::Warn => {
            poly(vec![at(0., -0.85), at(0.95, 0.8), at(-0.95, 0.8)], YELLOW);
            p.text(at(0., 0.25), egui::Align2::CENTER_CENTER, "!", FontId::proportional(s * 1.1), DARK);
        }
    }
}
trait Ignore {
    fn idx_ignore(self);
}
impl Ignore for egui::layers::ShapeIdx {
    fn idx_ignore(self) {}
}

/// A square button with an icon; highlighted when `on`.
pub fn icon_button(ui: &mut egui::Ui, i: Icon, on: bool, size: f32, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(size + 6.0, size), egui::Sense::click());
    let fill = if on { SEL } else if resp.hovered() { BTN } else { HEAD };
    ui.painter().rect_filled(r, 3.0, fill);
    icon(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(size * 0.62)), i, if on { Color32::WHITE } else { TXT });
    resp.on_hover_text(tip)
}
/// Fits long text on one line, ending with an ellipsis.
pub fn clipped_text(ui: &egui::Ui, r: Rect, t: &str, font: f32, c: Color32, center: bool) {
    let mut job = egui::text::LayoutJob::single_section(t.into(), egui::TextFormat::simple(FontId::proportional(font), c));
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width());
    let g = ui.painter().layout_job(job);
    let x = if center { r.center().x - g.size().x * 0.5 } else { r.left() };
    ui.painter().galley(pos2(x, r.center().y - g.size().y * 0.5), g, c);
}
