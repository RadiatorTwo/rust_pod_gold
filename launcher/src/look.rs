//! The launcher's look: weathered metal in warm rust tones, bevelled plates held by screws, a
//! worn orange stripe, steel buttons with black capitals and dark displays with green text. It
//! suits the game's mood, but every part of it is drawn here from plain shapes and a noise of
//! our own: no picture, font, logo or other file of the game goes into the launcher, and none
//! of its screens is copied. The text is Inter (SIL Open Font License, assets/OFL.txt).

use launcher::Look;
use launcher::egui::text::{LayoutJob, TextFormat};
use launcher::egui::{
    self, Color32, CornerRadius, FontId, Frame, Galley, Margin, Painter, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, TextStyle, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

/// the window around the plate
const BLACK: Color32 = Color32::from_rgb(10, 8, 6);
const RUST_TOP: Color32 = Color32::from_rgb(150, 92, 42);
const RUST_BOTTOM: Color32 = Color32::from_rgb(104, 58, 24);
const RUST_DARK: Color32 = Color32::from_rgb(62, 32, 12);
const RUST_LIGHT: Color32 = Color32::from_rgb(206, 150, 84);
/// tabs: a pale brass plate
const BRASS_TOP: Color32 = Color32::from_rgb(236, 204, 140);
const BRASS_BOTTOM: Color32 = Color32::from_rgb(176, 124, 62);
/// buttons: steel
const STEEL_TOP: Color32 = Color32::from_rgb(240, 238, 232);
const STEEL_BOTTOM: Color32 = Color32::from_rgb(160, 156, 150);
const ORANGE: Color32 = Color32::from_rgb(255, 98, 18);
const ORANGE_HOT: Color32 = Color32::from_rgb(255, 150, 70);
/// the displays (choices, text fields) and their text
const DISPLAY: Color32 = Color32::from_rgb(28, 14, 24);
const GREEN: Color32 = Color32::from_rgb(56, 232, 72);
/// text on the plates
const CREAM: Color32 = Color32::from_rgb(250, 238, 214);
const CREAM_DIM: Color32 = Color32::from_rgb(232, 206, 168);
/// text on brass and steel
const INK: Color32 = Color32::from_rgb(20, 14, 8);

pub struct PodLook;

impl Look for PodLook {
    fn window_size(&self) -> ([f32; 2], [f32; 2]) {
        ([820.0, 620.0], [680.0, 520.0])
    }

    fn install(&self, ctx: &egui::Context) {
        let mut style = (*ctx.global_style()).clone();
        style.visuals = egui::Visuals::dark();
        let v = &mut style.visuals;
        v.panel_fill = BLACK;
        // popups (a choice's list, tooltips): a display
        v.window_fill = DISPLAY;
        v.window_stroke = Stroke::new(1.5, ORANGE);
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        // text fields: a display
        v.extreme_bg_color = DISPLAY;
        v.text_edit_bg_color = Some(DISPLAY);
        v.faint_bg_color = RUST_DARK;
        v.hyperlink_color = ORANGE_HOT;
        v.error_fg_color = self.error_colour();
        v.selection.bg_fill = ORANGE;
        v.selection.stroke = Stroke::new(1.0, INK);
        let w = &mut v.widgets;
        // labels cream on rust; choices and fields green on their displays
        for (wv, fill, stroke, text) in [
            (
                &mut w.noninteractive,
                RUST_DARK,
                alpha(RUST_LIGHT, 120),
                CREAM,
            ),
            (
                &mut w.inactive,
                DISPLAY,
                Color32::from_rgb(120, 112, 104),
                GREEN,
            ),
            (&mut w.hovered, Color32::from_rgb(40, 22, 34), ORANGE, GREEN),
            (
                &mut w.active,
                Color32::from_rgb(52, 28, 42),
                ORANGE_HOT,
                GREEN,
            ),
            (&mut w.open, Color32::from_rgb(40, 22, 34), ORANGE, GREEN),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.bg_stroke = Stroke::new(1.0, stroke);
            wv.fg_stroke = Stroke::new(1.0, text);
            wv.corner_radius = CornerRadius::ZERO;
            wv.expansion = 0.0;
        }
        use egui::FontFamily::{Monospace, Proportional};
        for (s, size, family) in [
            (TextStyle::Small, 12.0, Proportional),
            (TextStyle::Body, 14.0, Proportional),
            (TextStyle::Button, 14.0, Proportional),
            (TextStyle::Heading, 22.0, Proportional),
            (TextStyle::Monospace, 14.0, Monospace),
        ] {
            style.text_styles.insert(s, FontId::new(size, family));
        }
        ctx.set_global_style(style);
        let mut fonts = egui::FontDefinitions::default();
        for (name, bytes) in [
            ("inter", &include_bytes!("../assets/Inter-Medium.ttf")[..]),
            (
                "inter-bold",
                &include_bytes!("../assets/Inter-Bold.ttf")[..],
            ),
        ] {
            fonts
                .font_data
                .insert(name.into(), egui::FontData::from_static(bytes).into());
        }
        // Inter first, egui's fonts after it for what it lacks
        let proportional = fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default();
        proportional.insert(0, "inter".into());
        let mut heavy = vec!["inter-bold".to_string()];
        heavy.extend(proportional.iter().skip(1).cloned());
        fonts
            .families
            .insert(egui::FontFamily::Name(BOLD.into()), heavy);
        ctx.set_fonts(fonts);
        let _ =
            RUST.set(ctx.load_texture("rust", rust_texture(), egui::TextureOptions::LINEAR_REPEAT));
    }

    fn background(&self, painter: &Painter, rect: Rect) {
        painter.rect_filled(rect, 0, BLACK);
        let plate = rect.shrink(5.0);
        rusty(painter, plate, Color32::WHITE);
        // darker towards the bottom
        gradient(painter, plate, Color32::TRANSPARENT, alpha(BLACK, 90));
        // a raised plate: a light edge above and left, a dark one below and right, and a
        // second frame a little inside it
        bevel(painter, plate, alpha(RUST_LIGHT, 220), RUST_DARK, 2.0);
        bevel(
            painter,
            plate.shrink(9.0),
            RUST_DARK,
            alpha(RUST_LIGHT, 150),
            1.5,
        );
        for at in corners(plate.shrink(16.0)) {
            screw(painter, at, 7.0, hash(at.x as u32 ^ (at.y as u32) << 12));
        }
    }

    fn header(&self, ui: &mut Ui, title: &str, version: &str) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
        let p = ui.painter();

        // a worn orange stripe across the whole window, under the title
        let band = Rect::from_min_max(
            pos2(rect.left() - 20.0, rect.top() + 12.0),
            pos2(rect.right() + 20.0, rect.top() + 34.0),
        );
        stripe(p, band);

        // the title in spaced capitals with a shadow
        let name = text(p, &title.to_uppercase(), 34.0, CREAM, 6.0, false);
        let at = pos2(rect.left() + 18.0, rect.top() + 3.0);
        let plaque = Rect::from_min_size(at - vec2(12.0, 2.0), name.size() + vec2(18.0, 4.0));
        gradient(p, plaque, RUST_BOTTOM, RUST_DARK);
        bevel(p, plaque, alpha(RUST_LIGHT, 200), BLACK, 1.5);
        shadowed(p, at, &name, CREAM);

        // right, under the stripe: the version, small and orange
        let ver = text(
            p,
            &format!("launcher v{version}"),
            17.0,
            ORANGE_HOT,
            1.0,
            true,
        );
        let vat = pos2(rect.right() - ver.size().x - 8.0, band.bottom() + 3.0);
        shadowed(p, vat, &ver, ORANGE_HOT);
    }

    fn tab(&self, ui: &mut Ui, label: &str, size: Vec2, on: bool) -> Response {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let hot = response.hovered() && ui.is_enabled();
        let p = ui.painter();
        let plate = rect.shrink(2.0);
        if on {
            p.rect_filled(rect.expand(1.0), 0, ORANGE);
        }
        let (top, bottom) = if hot && !on {
            (Color32::from_rgb(248, 222, 166), BRASS_BOTTOM)
        } else {
            (BRASS_TOP, BRASS_BOTTOM)
        };
        gradient(p, plate, top, bottom);
        bevel(p, plate, alpha(Color32::WHITE, 170), INK, 1.5);
        let g = text(p, &label.to_uppercase(), 14.0, INK, 1.0, false);
        bold(p, rect.center() - g.size() / 2.0, &g, INK);
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn panel(&self, painter: &Painter, rect: Rect) {
        // a plate set into the one around it: dark edges above and left
        painter.rect_filled(rect, 0, alpha(RUST_DARK, 180));
        bevel(painter, rect, BLACK, alpha(RUST_LIGHT, 200), 2.0);
        bevel(
            painter,
            rect.shrink(4.0),
            alpha(BLACK, 90),
            alpha(RUST_LIGHT, 70),
            1.0,
        );
    }

    fn section(&self, ui: &mut Ui, title: &str) {
        ui.add_space(4.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let p = ui.painter();
        let g = text(p, &title.to_uppercase(), 16.0, CREAM, 2.0, false);
        let at = pos2(rect.left(), rect.center().y - g.size().y / 2.0 - 2.0);
        shadowed(p, at, &g, CREAM);
        // a thin orange line under the title, as painted on the metal
        let y = rect.bottom() - 2.0;
        p.hline(
            rect.left()..=rect.right(),
            y,
            Stroke::new(2.0, alpha(ORANGE, 210)),
        );
        ui.add_space(6.0);
    }

    fn note(&self, ui: &mut Ui, note: &str) {
        ui.label(RichText::new(note).size(13.0).color(CREAM_DIM));
    }

    fn button(&self, ui: &mut Ui, label: &str) -> Response {
        let g = text(ui.painter(), &label.to_uppercase(), 13.0, INK, 0.5, false);
        let (rect, response) =
            ui.allocate_exact_size(vec2(g.size().x + 36.0, 28.0), Sense::click());
        steel(ui, rect, &g, &response, None);
        pointing(ui, response)
    }

    fn big_button(&self, ui: &mut Ui, label: &str, size: Vec2, main: bool) -> Response {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let g = text(
            ui.painter(),
            &label.to_uppercase(),
            size.y * 0.46,
            INK,
            2.0,
            false,
        );
        // the one meant to be pressed has a green frame
        steel(ui, rect, &g, &response, main.then_some(GREEN));
        pointing(ui, response)
    }

    fn dialog_title(&self, ui: &mut Ui, title: &str) {
        ui.label(
            RichText::new(title.to_uppercase())
                .size(19.0)
                .color(ORANGE_HOT)
                .strong(),
        );
    }

    fn dialog_frame(&self, ctx: &egui::Context) -> Frame {
        Frame::popup(&ctx.global_style())
            .fill(RUST_BOTTOM)
            .stroke(Stroke::new(2.0, ORANGE))
            .corner_radius(0)
            .inner_margin(Margin::same(18))
    }

    fn error_colour(&self) -> Color32 {
        Color32::from_rgb(255, 80, 64)
    }
}

/// A steel button: lighter while pointed at, darker while pressed; `frame` around it (else
/// orange while pointed at).
fn steel(ui: &Ui, rect: Rect, g: &Arc<Galley>, response: &Response, frame: Option<Color32>) {
    let enabled = ui.is_enabled();
    let hot = response.hovered() && enabled;
    let down = hot && response.is_pointer_button_down_on();
    let dim = |c: Color32| if enabled { c } else { c.gamma_multiply(0.5) };
    let p = ui.painter();
    let frame = match frame {
        Some(c) if hot => Some(Color32::from_rgb(140, 255, 150).lerp_to_gamma(c, 0.4)),
        Some(c) => Some(c),
        None if hot => Some(ORANGE),
        None => None,
    };
    if let Some(c) = frame {
        p.rect_filled(rect, 0, dim(c));
    }
    // without a frame the steel goes to the edge: in line with the field or text above it
    let (inset, rim) = if frame.is_some() { (3.0, 2.0) } else { (0.0, 1.0) };
    let plate = rect.shrink(inset);
    // a dark rim, then the steel
    p.rect_filled(plate, 0, dim(Color32::from_rgb(60, 56, 52)));
    let face = plate.shrink(rim);
    let (top, bottom) = if down {
        (STEEL_BOTTOM, STEEL_TOP)
    } else if hot {
        (Color32::WHITE, Color32::from_rgb(184, 180, 174))
    } else {
        (STEEL_TOP, STEEL_BOTTOM)
    };
    gradient(p, face, dim(top), dim(bottom));
    bevel(
        p,
        face,
        dim(Color32::WHITE),
        dim(Color32::from_rgb(90, 86, 80)),
        1.0,
    );
    let at = rect.center() - g.size() / 2.0 + if down { vec2(1.0, 1.0) } else { Vec2::ZERO };
    bold(p, at, g, dim(INK));
}

fn pointing(ui: &Ui, response: Response) -> Response {
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// A vertical gradient over `rect`.
fn gradient(p: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(Shape::mesh(mesh));
}

/// An edge `light` above and left, `dark` below and right.
fn bevel(p: &Painter, r: Rect, light: Color32, dark: Color32, width: f32) {
    let h = width / 2.0;
    let (l, t, rt, b) = (r.left() + h, r.top() + h, r.right() - h, r.bottom() - h);
    p.line_segment([pos2(l, b), pos2(l, t)], Stroke::new(width, light));
    p.line_segment([pos2(l, t), pos2(rt, t)], Stroke::new(width, light));
    p.line_segment([pos2(rt, t), pos2(rt, b)], Stroke::new(width, dark));
    p.line_segment([pos2(rt, b), pos2(l, b)], Stroke::new(width, dark));
}

fn corners(r: Rect) -> [Pos2; 4] {
    [
        r.left_top(),
        r.right_top(),
        r.left_bottom(),
        r.right_bottom(),
    ]
}

/// A number from `x` that looks random (the same every frame).
fn hash(x: u32) -> u32 {
    let mut h = x.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ h >> 15
}

/// 0...1 from a hash.
fn unit(h: u32) -> f32 {
    (h & 0xffff) as f32 / 65535.0
}

/// A worn orange stripe: the metal's grain shows through the paint.
fn stripe(p: &Painter, band: Rect) {
    p.rect_filled(band, 0, ORANGE);
    rusty(p, band, alpha(Color32::WHITE, 70));
    p.hline(
        band.left()..=band.right(),
        band.top(),
        Stroke::new(1.0, alpha(ORANGE_HOT, 160)),
    );
    p.hline(
        band.left()..=band.right(),
        band.bottom(),
        Stroke::new(1.0, alpha(RUST_DARK, 160)),
    );
}

/// The rusty metal's picture (`rust_texture`), made once at start.
static RUST: std::sync::OnceLock<egui::TextureHandle> = std::sync::OnceLock::new();
/// Its side in pixels.
const TEX: usize = 512;

/// The rusty metal over `rect` (repeated), `tint` on it.
fn rusty(p: &Painter, rect: Rect, tint: Color32) {
    let Some(t) = RUST.get() else { return };
    let uv = Rect::from_min_size(
        pos2(rect.left() / TEX as f32, rect.top() / TEX as f32),
        rect.size() / TEX as f32,
    );
    p.image(t.id(), rect, uv, tint);
}

/// Smooth noise in 0...1 that repeats every `period` pixels (`period` divides `TEX`, so the
/// picture repeats without a seam).
fn noise(x: usize, y: usize, period: usize, seed: u32) -> f32 {
    let n = TEX / period;
    let corner = |i: usize, j: usize| unit(hash(((j % n) * n + i % n) as u32 ^ seed));
    let (i, j) = (x / period, y / period);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let fx = smooth((x % period) as f32 / period as f32);
    let fy = smooth((y % period) as f32 / period as f32);
    let top = corner(i, j) + (corner(i + 1, j) - corner(i, j)) * fx;
    let bottom = corner(i, j + 1) + (corner(i + 1, j + 1) - corner(i, j + 1)) * fx;
    top + (bottom - top) * fy
}

/// Rusty metal, made from noise: patches of darker and lighter rust, pits, streaks running
/// down and a fine grain.
fn rust_texture() -> egui::ColorImage {
    let palette = [
        (0.0, Color32::from_rgb(58, 28, 10)),
        (0.35, Color32::from_rgb(118, 62, 24)),
        (0.6, RUST_TOP),
        (0.8, Color32::from_rgb(196, 134, 66)),
        (1.0, Color32::from_rgb(222, 196, 150)),
    ];
    let colour = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        let k = palette
            .iter()
            .position(|e| e.0 >= t)
            .unwrap_or(palette.len() - 1)
            .max(1);
        let ((t0, a), (t1, b)) = (palette[k - 1], palette[k]);
        let f = (t - t0) / (t1 - t0);
        let m = |x: u8, y: u8| x as f32 + (y as f32 - x as f32) * f;
        [m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b())]
    };
    // pits: round dark spots with soft edges, wrapping around the picture's edges
    let mut pits = vec![0f32; TEX * TEX];
    for k in 0..1800u32 {
        let h = hash(k ^ 0x9175);
        let (cx, cy) = (unit(h) * TEX as f32, unit(hash(h)) * TEX as f32);
        let r = 1.2 + unit(hash(h ^ 3)).powi(3) * 5.0;
        let depth = 0.25 + unit(hash(h ^ 4)) * 0.35;
        let n = r.ceil() as i32 + 1;
        for dy in -n..=n {
            for dx in -n..=n {
                let d = ((dx as f32).powi(2) + (dy as f32).powi(2)).sqrt() / r;
                if d < 1.0 {
                    let x = (cx as i32 + dx).rem_euclid(TEX as i32) as usize;
                    let y = (cy as i32 + dy).rem_euclid(TEX as i32) as usize;
                    let v = &mut pits[y * TEX + x];
                    *v = v.max(depth * (1.0 - d * d));
                }
            }
        }
    }
    let mut pixels = Vec::with_capacity(TEX * TEX);
    for y in 0..TEX {
        for x in 0..TEX {
            let patches = noise(x, y, 128, 1) * 0.45
                + noise(x, y, 64, 2) * 0.25
                + noise(x, y, 32, 3) * 0.15
                + noise(x, y, 16, 4) * 0.1
                + noise(x, y, 8, 5) * 0.05;
            let mut t = (patches - 0.5) * 1.7 + 0.55;
            // streaks running down: noise stretched along y
            let streak = noise(x, y / 8, 4, 6) * noise(x, y, 64, 7);
            t -= (streak - 0.3).max(0.0) * 0.5;
            t -= pits[y * TEX + x];
            let [r, g, b] = colour(t);
            let grain = (unit(hash((y * TEX + x) as u32 ^ 0x51ed)) - 0.5) * 18.0;
            let c = |v: f32| (v + grain).clamp(0.0, 255.0) as u8;
            pixels.push(Color32::from_rgb(c(r), c(g), c(b)));
        }
    }
    egui::ColorImage::new([TEX, TEX], pixels)
}

/// A slotted screw head.
fn screw(p: &Painter, at: Pos2, r: f32, h: u32) {
    p.circle_filled(at + vec2(1.0, 1.5), r, alpha(BLACK, 140));
    p.circle_filled(at, r, Color32::from_rgb(150, 132, 112));
    p.circle_filled(
        at - vec2(1.0, 1.0),
        r * 0.75,
        Color32::from_rgb(196, 180, 158),
    );
    let angle = unit(h) * std::f32::consts::PI;
    let d = vec2(angle.cos(), angle.sin()) * r * 0.8;
    p.line_segment(
        [at - d, at + d],
        Stroke::new(r * 0.28, Color32::from_rgb(54, 44, 36)),
    );
}

/// The bold font's family.
const BOLD: &str = "bold";

/// Laid-out bold text: `spacing` between letters, leaning forward when `italic`.
fn text(
    p: &Painter,
    s: &str,
    size: f32,
    colour: Color32,
    spacing: f32,
    italic: bool,
) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.append(
        s,
        0.0,
        TextFormat {
            font_id: FontId::new(size, egui::FontFamily::Name(BOLD.into())),
            color: colour,
            italics: italic,
            extra_letter_spacing: spacing,
            ..Default::default()
        },
    );
    p.layout_job(job)
}

/// Text drawn at whole pixels (sharp), in `colour`.
fn bold(p: &Painter, at: Pos2, g: &Arc<Galley>, colour: Color32) {
    let ppp = p.pixels_per_point();
    let at = pos2((at.x * ppp).round() / ppp, (at.y * ppp).round() / ppp);
    p.galley_with_override_text_color(at, g.clone(), colour);
}

/// Bold text with a dark shadow below and right.
fn shadowed(p: &Painter, at: Pos2, g: &Arc<Galley>, colour: Color32) {
    bold(p, at + vec2(1.5, 1.5), g, alpha(BLACK, 200));
    bold(p, at, g, colour);
}

/// The window's icon: a rusty plate with an orange stripe and a screw.
pub fn icon() -> egui::IconData {
    const N: usize = 64;
    let mut rgba = vec![0u8; N * N * 4];
    let lerp = |a: Color32, b: Color32, t: f32| {
        let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
        Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
    };
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - 32.0).powi(2) + (fy - 40.0).powi(2)).sqrt();
            let edge = x < 3 || y < 3 || x >= N - 3 || y >= N - 3;
            let px = if edge {
                if x + y < N { RUST_LIGHT } else { RUST_DARK }
            } else if (12..22).contains(&y) {
                ORANGE
            } else if d < 12.0 {
                // the screw and its slot
                if (fx - fy + 8.0).abs() < 2.5 {
                    Color32::from_rgb(54, 44, 36)
                } else {
                    lerp(
                        Color32::from_rgb(210, 196, 176),
                        Color32::from_rgb(130, 116, 98),
                        d / 12.0,
                    )
                }
            } else {
                let noise = unit(hash((y * N + x) as u32)) * 0.25;
                lerp(RUST_TOP, RUST_BOTTOM, y as f32 / N as f32 + noise - 0.12)
            };
            rgba[(y * N + x) * 4..][..4].copy_from_slice(&[px.r(), px.g(), px.b(), 255]);
        }
    }
    egui::IconData {
        rgba,
        width: N as u32,
        height: N as u32,
    }
}
