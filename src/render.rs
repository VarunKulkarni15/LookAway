use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use std::fs;
use std::path::Path;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, PathBuilder,
    Pixmap, Point, RadialGradient, SpreadMode, Stroke, Transform,
};

// Compact, gracefully vertical-ish Cloud Porcelain top-left overlay card.
pub const CARD_W: f32 = 248.0;
pub const CARD_H: f32 = 198.0;
pub const PAD: f32 = 20.0;
pub const WIN_W: f32 = CARD_W + PAD * 2.0; // 288 logical px
pub const WIN_H: f32 = CARD_H + PAD * 2.0; // 238 logical px

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiState {
    WaitingForClick,
    Resting { remaining_ms: u32, total_ms: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitZone {
    None,
    Hero,
    Snooze,
    Start,
    Skip,
}

pub struct Fonts {
    regular: FontArc,
    semibold: FontArc,
    bold: FontArc,
}

fn load_font_file(candidates: &[&str]) -> FontArc {
    for p in candidates {
        if Path::new(p).exists() {
            if let Ok(bytes) = fs::read(p) {
                if let Ok(font) = FontArc::try_from_vec(bytes) {
                    return font;
                }
            }
        }
    }
    panic!("No suitable Windows sans-serif font found in C:\\Windows\\Fonts");
}

impl Fonts {
    pub fn load_system() -> Self {
        Self {
            regular: load_font_file(&[r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\arial.ttf"]),
            semibold: load_font_file(&[
                r"C:\Windows\Fonts\seguisb.ttf",
                r"C:\Windows\Fonts\segoeuib.ttf",
                r"C:\Windows\Fonts\arialbd.ttf",
            ]),
            bold: load_font_file(&[r"C:\Windows\Fonts\segoeuib.ttf", r"C:\Windows\Fonts\arialbd.ttf"]),
        }
    }
}

pub struct Layout {
    pub hero: [f32; 4], // x, y, w, h (logical)
    pub snooze: [f32; 4],
    pub start: [f32; 4],
    pub skip: [f32; 4],
}

pub fn card_layout() -> Layout {
    let bx = PAD;
    let by = PAD;
    let outer_pad = 6.0;
    let cx = bx + outer_pad;
    let cy = by + outer_pad;
    let cw = CARD_W - outer_pad * 2.0; // 236
    let ch = CARD_H - outer_pad * 2.0; // 186

    let inner_pad = 6.0;
    let ix = cx + inner_pad;
    let iy = cy + inner_pad;
    let iw = cw - inner_pad * 2.0; // 224
    let ih = ch - inner_pad * 2.0; // 174

    let btn_h = 36.0;
    let gap = 6.0;
    let hero_h = ih - btn_h - gap; // 132

    let snooze_w = (iw - gap) * 0.44;
    let start_w = (iw - gap) - snooze_w;
    let btn_y = iy + hero_h + gap;

    Layout {
        hero: [ix, iy, iw, hero_h],
        snooze: [ix, btn_y, snooze_w, btn_h],
        start: [ix + snooze_w + gap, btn_y, start_w, btn_h],
        skip: [ix, btn_y, iw, btn_h],
    }
}

pub fn hit_test(lx: f32, ly: f32, state: UiState) -> HitZone {
    let lay = card_layout();
    let inside = |r: [f32; 4]| lx >= r[0] && lx <= r[0] + r[2] && ly >= r[1] && ly <= r[1] + r[3];

    match state {
        UiState::WaitingForClick => {
            if inside(lay.start) {
                HitZone::Start
            } else if inside(lay.snooze) {
                HitZone::Snooze
            } else if inside(lay.hero) {
                HitZone::Hero
            } else {
                HitZone::None
            }
        }
        UiState::Resting { .. } => {
            if inside(lay.skip) {
                HitZone::Skip
            } else {
                HitZone::None
            }
        }
    }
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_rgba8(r, g, b, a)
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> tiny_skia::Path {
    let r = r.min(w * 0.5).min(h * 0.5);
    // Smooth Apple-inspired continuous-feel corner kappa slightly higher than circular 0.55228
    let k = r * 0.60;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish().expect("valid rounded rect path")
}

fn fill_solid(pm: &mut Pixmap, path: &tiny_skia::Path, color: Color, mask: Option<&Mask>) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pm.fill_path(path, &paint, FillRule::Winding, Transform::identity(), mask);
}

fn stroke_solid(pm: &mut Pixmap, path: &tiny_skia::Path, color: Color, width: f32, mask: Option<&Mask>) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pm.stroke_path(path, &paint, &stroke, Transform::identity(), mask);
}

fn fill_linear(
    pm: &mut Pixmap,
    path: &tiny_skia::Path,
    p0: (f32, f32),
    p1: (f32, f32),
    stops: Vec<GradientStop>,
    mask: Option<&Mask>,
) {
    let shader = LinearGradient::new(
        Point::from_xy(p0.0, p0.1),
        Point::from_xy(p1.0, p1.1),
        stops,
        SpreadMode::Pad,
        Transform::identity(),
    )
    .expect("valid linear gradient");
    let mut paint = Paint::default();
    paint.shader = shader;
    paint.anti_alias = true;
    pm.fill_path(path, &paint, FillRule::Winding, Transform::identity(), mask);
}

fn fill_radial(
    pm: &mut Pixmap,
    path: &tiny_skia::Path,
    center: (f32, f32),
    rx: f32,
    ry: f32,
    inner_color: Color,
    outer_color: Color,
    mask: Option<&Mask>,
) {
    // Use unit circle radial gradient scaled into ellipse (rx, ry) centered at (cx, cy).
    let shader = RadialGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(0.0, 0.0),
        1.0,
        vec![
            GradientStop::new(0.0, inner_color),
            GradientStop::new(0.55, Color::from_rgba(inner_color.red(), inner_color.green(), inner_color.blue(), inner_color.alpha() * 0.42).unwrap()),
            GradientStop::new(1.0, outer_color),
        ],
        SpreadMode::Pad,
        Transform::from_scale(rx, ry).post_translate(center.0, center.1),
    )
    .expect("valid radial gradient");
    let mut paint = Paint::default();
    paint.shader = shader;
    paint.anti_alias = true;
    pm.fill_path(path, &paint, FillRule::Winding, Transform::identity(), mask);
}

fn measure_text(font: &FontArc, text: &str, px: f32, tracking: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px));
    let mut width = 0.0_f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid);
        }
        width += scaled.h_advance(gid) + tracking;
        prev = Some(gid);
    }
    if !text.is_empty() {
        width -= tracking;
    }
    width
}

fn draw_text(
    pm: &mut Pixmap,
    font: &FontArc,
    text: &str,
    x: f32,
    baseline_y: f32,
    px: f32,
    tracking: f32,
    color: Color,
) {
    let scaled = font.as_scaled(PxScale::from(px));
    let cr = color.red();
    let cg = color.green();
    let cb = color.blue();
    let ca = color.alpha();

    let pw = pm.width() as i32;
    let ph = pm.height() as i32;
    let data = pm.data_mut();

    let mut pen_x = x;
    let mut prev = None;

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            pen_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(PxScale::from(px), ab_glyph::point(pen_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            let ox = bounds.min.x.floor() as i32;
            let oy = bounds.min.y.floor() as i32;
            outlined.draw(|gx, gy, cov| {
                let dst_x = ox + gx as i32;
                let dst_y = oy + gy as i32;
                if dst_x < 0 || dst_y < 0 || dst_x >= pw || dst_y >= ph {
                    return;
                }
                let src_a = (cov * ca).clamp(0.0, 1.0);
                if src_a <= 0.001 {
                    return;
                }
                let idx = ((dst_y * pw + dst_x) * 4) as usize;
                // tiny-skia Pixmap stores premultiplied RGBA
                let dst_r = data[idx] as f32 / 255.0;
                let dst_g = data[idx + 1] as f32 / 255.0;
                let dst_b = data[idx + 2] as f32 / 255.0;
                let dst_a = data[idx + 3] as f32 / 255.0;

                let inv = 1.0 - src_a;
                let out_r = (cr * src_a + dst_r * inv).clamp(0.0, 1.0);
                let out_g = (cg * src_a + dst_g * inv).clamp(0.0, 1.0);
                let out_b = (cb * src_a + dst_b * inv).clamp(0.0, 1.0);
                let out_a = (src_a + dst_a * inv).clamp(0.0, 1.0);

                data[idx] = (out_r * 255.0 + 0.5) as u8;
                data[idx + 1] = (out_g * 255.0 + 0.5) as u8;
                data[idx + 2] = (out_b * 255.0 + 0.5) as u8;
                data[idx + 3] = (out_a * 255.0 + 0.5) as u8;
            });
        }
        pen_x += scaled.h_advance(gid) + tracking;
        prev = Some(gid);
    }
}

/// Draw a soft blurred rounded rectangle shadow directly into the pixmap via fast layered passes.
fn draw_soft_shadow(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, scale: f32, spread: f32, rgb: (u8, u8, u8), max_alpha: f32) {
    let layers = 14usize;
    let step_a = max_alpha / (layers as f32 * 0.55);
    for i in 0..layers {
        let t = (i + 1) as f32 / layers as f32;
        let expand = t * spread;
        let alpha = (step_a * (1.0 - t * 0.85)).clamp(0.0, 1.0);
        let a_u8 = (alpha * 255.0).round() as u8;
        if a_u8 == 0 {
            continue;
        }
        let path = rounded_rect_path(
            (x - expand) * scale,
            (y - expand * 0.55) * scale,
            (w + expand * 2.0) * scale,
            (h + expand * 1.55) * scale,
            (r + expand * 0.7) * scale,
        );
        fill_solid(pm, &path, rgba(rgb.0, rgb.1, rgb.2, a_u8), None);
    }
}

/// Enlarged, closer single-card "Rest Lid" brand mark (no nested double boxes).
fn draw_rest_lid_mark(pm: &mut Pixmap, x: f32, y: f32, size: f32, dark_on_light: bool) {
    let r = size * 0.30;
    let bg = rounded_rect_path(x, y, size, size, r);
    if dark_on_light {
        fill_linear(
            pm,
            &bg,
            (x, y),
            (x + size, y + size),
            vec![
                GradientStop::new(0.0, rgba(226, 240, 255, 255)),
                GradientStop::new(1.0, rgba(190, 218, 255, 255)),
            ],
            None,
        );
        stroke_solid(pm, &bg, rgba(255, 255, 255, 220), (size * 0.032).max(0.8), None);
    } else {
        fill_linear(
            pm,
            &bg,
            (x, y),
            (x + size, y + size),
            vec![
                GradientStop::new(0.0, rgba(122, 176, 255, 255)),
                GradientStop::new(1.0, rgba(46, 110, 232, 255)),
            ],
            None,
        );
        stroke_solid(pm, &bg, rgba(255, 255, 255, 190), (size * 0.036).max(0.9), None);
    }

    let stroke_col = if dark_on_light {
        rgba(19, 23, 34, 255)
    } else {
        rgba(255, 255, 255, 255)
    };
    let bar_col = if dark_on_light {
        rgba(42, 114, 232, 255)
    } else {
        rgba(220, 236, 255, 245)
    };

    let s = size / 32.0;
    let cy = y + 13.6 * s;
    let w_arc = 5.4 * s;
    let drop = 4.6 * s;
    let stroke_w = 2.65 * s;

    // Left resting lid arc (larger, closer)
    let mut pb_l = PathBuilder::new();
    let lx = x + 9.2 * s;
    pb_l.move_to(lx - w_arc * 0.5, cy);
    pb_l.cubic_to(lx - w_arc * 0.25, cy + drop, lx + w_arc * 0.25, cy + drop, lx + w_arc * 0.5, cy);
    if let Some(p) = pb_l.finish() {
        stroke_solid(pm, &p, stroke_col, stroke_w, None);
    }

    // Right resting lid arc (larger, closer)
    let mut pb_r = PathBuilder::new();
    let rx = x + 22.8 * s;
    pb_r.move_to(rx - w_arc * 0.5, cy);
    pb_r.cubic_to(rx - w_arc * 0.25, cy + drop, rx + w_arc * 0.25, cy + drop, rx + w_arc * 0.5, cy);
    if let Some(p) = pb_r.finish() {
        stroke_solid(pm, &p, stroke_col, stroke_w, None);
    }

    // Calm horizontal bar below
    let bar = rounded_rect_path(x + 11.2 * s, y + 21.8 * s, 9.6 * s, 2.9 * s, 1.45 * s);
    fill_solid(pm, &bar, bar_col, None);
}

/// Tiny circular clock icon inside badge cluster.
fn draw_clock_icon(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.push_circle(cx, cy, 4.1 * s);
    if let Some(c) = pb.finish() {
        stroke_solid(pm, &c, col, 1.3 * s, None);
    }
    let mut h = PathBuilder::new();
    h.move_to(cx, cy - 2.2 * s);
    h.line_to(cx, cy);
    h.line_to(cx + 1.6 * s, cy + 1.1 * s);
    if let Some(hp) = h.finish() {
        stroke_solid(pm, &hp, col, 1.3 * s, None);
    }
}

/// Tiny distance arrow icon inside badge cluster.
fn draw_distance_icon(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 3.6 * s, cy);
    pb.line_to(cx + 3.4 * s, cy);
    pb.move_to(cx + 1.2 * s, cy - 2.4 * s);
    pb.line_to(cx + 3.6 * s, cy);
    pb.line_to(cx + 1.2 * s, cy + 2.4 * s);
    if let Some(p) = pb.finish() {
        stroke_solid(pm, &p, col, 1.3 * s, None);
    }
}

/// Tiny refresh / snooze icon inside `5m later` button.
fn draw_snooze_icon(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, col: Color) {
    let mut pb = PathBuilder::new();
    // 270° circular arc starting near top-right
    let r = 3.8 * s;
    pb.move_to(cx + r * 0.72, cy - r * 0.72);
    pb.cubic_to(cx + r * 1.1, cy + r * 0.3, cx + r * 0.35, cy + r * 1.1, cx - r * 0.45, cy + r * 0.95);
    pb.cubic_to(cx - r * 1.15, cy + r * 0.65, cx - r * 1.15, cy - r * 0.5, cx - r * 0.55, cy - r * 0.9);
    pb.cubic_to(cx - r * 0.1, cy - r * 1.15, cx + r * 0.4, cy - r * 1.0, cx + r * 0.72, cy - r * 0.72);
    if let Some(p) = pb.finish() {
        stroke_solid(pm, &p, col, 1.25 * s, None);
    }
    let mut ah = PathBuilder::new();
    ah.move_to(cx + r * 0.25, cy - r * 0.78);
    ah.line_to(cx + r * 0.85, cy - r * 0.62);
    ah.line_to(cx + r * 0.72, cy - r * 1.22);
    if let Some(p) = ah.finish() {
        stroke_solid(pm, &p, col, 1.2 * s, None);
    }
}

/// Crisp right arrow for `Start break →`.
fn draw_arrow_right(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 4.0 * s, cy);
    pb.line_to(cx + 3.8 * s, cy);
    pb.move_to(cx + 1.1 * s, cy - 3.0 * s);
    pb.line_to(cx + 4.0 * s, cy);
    pb.line_to(cx + 1.1 * s, cy + 3.0 * s);
    if let Some(p) = pb.finish() {
        stroke_solid(pm, &p, col, 1.55 * s, None);
    }
}

/// Renders the exact Cloud Porcelain card into a `tiny_skia::Pixmap` (premultiplied RGBA).
pub fn render_card(fonts: &Fonts, state: UiState, hover: HitZone, rest_display_secs: u32, scale: f32) -> Pixmap {
    let pw = (WIN_W * scale).round() as u32;
    let ph = (WIN_H * scale).round() as u32;
    let mut pm = Pixmap::new(pw, ph).expect("pixmap allocation");

    let lay = card_layout();

    // 1. Soft layered porcelain drop shadows (ambient + tight contact)
    draw_soft_shadow(&mut pm, PAD, PAD + 7.0, CARD_W, CARD_H, 24.0, scale, 13.0, (42, 62, 108), 0.16);
    draw_soft_shadow(&mut pm, PAD, PAD + 2.5, CARD_W, CARD_H, 24.0, scale, 5.5, (20, 30, 55), 0.10);

    // 2. Outer concentric porcelain bezel (#FFFFFF -> #F1F3F8)
    let outer_path = rounded_rect_path(PAD * scale, PAD * scale, CARD_W * scale, CARD_H * scale, 24.0 * scale);
    fill_linear(
        &mut pm,
        &outer_path,
        (PAD * scale, PAD * scale),
        (PAD * scale, (PAD + CARD_H) * scale),
        vec![
            GradientStop::new(0.0, rgba(255, 255, 255, 255)),
            GradientStop::new(1.0, rgba(240, 243, 248, 255)),
        ],
        None,
    );
    stroke_solid(&mut pm, &outer_path, rgba(17, 24, 39, 14), 1.0 * scale, None);

    // Crisp inner white specular ring
    let outer_rim = rounded_rect_path(
        (PAD + 1.0) * scale,
        (PAD + 1.0) * scale,
        (CARD_W - 2.0) * scale,
        (CARD_H - 2.0) * scale,
        23.0 * scale,
    );
    stroke_solid(&mut pm, &outer_rim, rgba(255, 255, 255, 235), 1.0 * scale, None);

    // 3. Inner pure white rounded card frame
    let cx = PAD + 6.0;
    let cy = PAD + 6.0;
    let cw = CARD_W - 12.0;
    let ch = CARD_H - 12.0;
    let inner_path = rounded_rect_path(cx * scale, cy * scale, cw * scale, ch * scale, 19.0 * scale);
    fill_solid(&mut pm, &inner_path, rgba(255, 255, 255, 255), None);
    stroke_solid(&mut pm, &inner_path, rgba(228, 233, 242, 235), 1.0 * scale, None);

    // 4. Hero diffused sky-mist mesh gradient panel
    let [hx, hy, hw, hh] = lay.hero;
    let hero_path = rounded_rect_path(hx * scale, hy * scale, hw * scale, hh * scale, 14.5 * scale);
    let mut hero_mask = Mask::new(pw, ph).expect("mask");
    hero_mask.fill_path(&hero_path, FillRule::Winding, true, Transform::identity());

    // Base soft cloud-white vertical gradient
    fill_linear(
        &mut pm,
        &hero_path,
        (hx * scale, hy * scale),
        (hx * scale, (hy + hh) * scale),
        vec![
            GradientStop::new(0.0, rgba(241, 245, 252, 255)),
            GradientStop::new(0.68, rgba(248, 249, 252, 255)),
            GradientStop::new(1.0, rgba(244, 246, 250, 255)),
        ],
        Some(&hero_mask),
    );
    // Mesh blob 1: top-right sky blue
    fill_radial(
        &mut pm,
        &hero_path,
        ((hx + hw * 0.78) * scale, (hy + hh * 0.14) * scale),
        hw * 0.76 * scale,
        hh * 0.85 * scale,
        rgba(162, 198, 255, 212),
        rgba(162, 198, 255, 0),
        Some(&hero_mask),
    );
    // Mesh blob 2: top-left ice cyan
    fill_radial(
        &mut pm,
        &hero_path,
        ((hx + hw * 0.20) * scale, (hy + hh * 0.06) * scale),
        hw * 0.68 * scale,
        hh * 0.75 * scale,
        rgba(196, 232, 255, 175),
        rgba(196, 232, 255, 0),
        Some(&hero_mask),
    );
    // Mesh blob 3: subtle center periwinkle mist
    fill_radial(
        &mut pm,
        &hero_path,
        ((hx + hw * 0.50) * scale, (hy + hh * 0.44) * scale),
        hw * 0.62 * scale,
        hh * 0.58 * scale,
        rgba(214, 219, 255, 112),
        rgba(214, 219, 255, 0),
        Some(&hero_mask),
    );

    // Subtle hover brightness lift on hero in WaitingForClick state
    if matches!(state, UiState::WaitingForClick) && hover == HitZone::Hero {
        fill_solid(&mut pm, &hero_path, rgba(255, 255, 255, 26), Some(&hero_mask));
    }

    // Hero crisp top specular edge
    let hero_rim = rounded_rect_path((hx + 0.5) * scale, (hy + 0.5) * scale, (hw - 1.0) * scale, (hh - 1.0) * scale, 14.0 * scale);
    stroke_solid(&mut pm, &hero_rim, rgba(255, 255, 255, 180), 0.9 * scale, Some(&hero_mask));

    // 5. Top-right enlarged single-card Rest Lid brand mark
    let gx = hx + hw - 13.0 - 30.0;
    let gy = hy + 12.0;

    match state {
        UiState::WaitingForClick => {
            draw_rest_lid_mark(&mut pm, gx * scale, gy * scale, 30.0 * scale, true);

            // Eyebrow & headline
            draw_text(
                &mut pm,
                &fonts.regular,
                "20-20-20 Eye Rule",
                (hx + 14.0) * scale,
                (hy + 22.5) * scale,
                9.8 * scale,
                -0.05 * scale,
                rgba(104, 118, 144, 255),
            );
            draw_text(
                &mut pm,
                &fonts.semibold,
                "Time to look away",
                (hx + 14.0) * scale,
                (hy + 37.0) * scale,
                11.8 * scale,
                -0.15 * scale,
                rgba(24, 30, 46, 255),
            );

            // Big hero numeral `20` + `sec` (dynamic from configured duration!)
            let num_text = format!("{}", rest_display_secs);
            let num_x = (hx + 14.0) * scale;
            let num_y = (hy + 79.0) * scale;
            draw_text(&mut pm, &fonts.bold, &num_text, num_x, num_y, 38.0 * scale, -1.2 * scale, rgba(19, 23, 34, 255));
            let nw = measure_text(&fonts.bold, &num_text, 38.0 * scale, -1.2 * scale);
            draw_text(
                &mut pm,
                &fonts.semibold,
                "sec",
                num_x + nw + 3.0 * scale,
                num_y - 1.0 * scale,
                17.5 * scale,
                -0.3 * scale,
                rgba(102, 112, 133, 255),
            );

            // Overlapping 3-circle badge cluster
            let by_c = hy + hh - 20.5;
            let c1x = hx + 24.0;
            let c2x = c1x + 15.0;
            let c3x = c2x + 15.0;
            let draw_cluster_dot = |pm: &mut Pixmap, x: f32, bg: Color| {
                let mut pb = PathBuilder::new();
                pb.push_circle(x * scale, by_c * scale, 10.2 * scale);
                if let Some(p) = pb.finish() {
                    fill_solid(pm, &p, bg, None);
                    stroke_solid(pm, &p, rgba(245, 247, 251, 255), 1.8 * scale, None);
                }
            };
            draw_cluster_dot(&mut pm, c1x, rgba(184, 196, 220, 255));
            draw_clock_icon(&mut pm, c1x * scale, by_c * scale, scale * 0.92, rgba(255, 255, 255, 255));

            draw_cluster_dot(&mut pm, c2x, rgba(155, 176, 212, 255));
            draw_distance_icon(&mut pm, c2x * scale, by_c * scale, scale * 0.92, rgba(255, 255, 255, 255));

            draw_cluster_dot(&mut pm, c3x, rgba(255, 255, 255, 255));
            let plus_w = measure_text(&fonts.bold, "+", 10.5 * scale, 0.0);
            draw_text(
                &mut pm,
                &fonts.bold,
                "+",
                c3x * scale - plus_w * 0.5,
                (by_c + 3.6) * scale,
                10.5 * scale,
                0.0,
                rgba(92, 104, 128, 255),
            );

            // Soft mint `Due now` status chip
            let chip_w = 56.0;
            let chip_h = 20.5;
            let chip_x = hx + hw - 13.0 - chip_w;
            let chip_y = by_c - chip_h * 0.5;
            let chip_path = rounded_rect_path(chip_x * scale, chip_y * scale, chip_w * scale, chip_h * scale, 10.0 * scale);
            fill_solid(&mut pm, &chip_path, rgba(206, 240, 222, 240), None);
            let dw = measure_text(&fonts.semibold, "Due now", 9.6 * scale, -0.1 * scale);
            draw_text(
                &mut pm,
                &fonts.semibold,
                "Due now",
                (chip_x + chip_w * 0.5) * scale - dw * 0.5,
                (chip_y + 13.8) * scale,
                9.6 * scale,
                -0.1 * scale,
                rgba(30, 138, 85, 255),
            );

            // Lower buttons: `5m later` + glossy obsidian `Start break →`
            let [sx, sy, sw, sh] = lay.snooze;
            let s_path = rounded_rect_path(sx * scale, sy * scale, sw * scale, sh * scale, 11.5 * scale);
            let s_bg = if hover == HitZone::Snooze {
                rgba(235, 239, 246, 255)
            } else {
                rgba(244, 246, 250, 255)
            };
            fill_solid(&mut pm, &s_path, s_bg, None);
            stroke_solid(&mut pm, &s_path, rgba(17, 24, 39, 10), 0.9 * scale, None);

            // White mini circle for snooze icon
            let ic_cx = sx + 20.0;
            let ic_cy = sy + sh * 0.5;
            let mut pb = PathBuilder::new();
            pb.push_circle(ic_cx * scale, ic_cy * scale, 9.2 * scale);
            if let Some(cp) = pb.finish() {
                fill_solid(&mut pm, &cp, rgba(255, 255, 255, 255), None);
                stroke_solid(&mut pm, &cp, rgba(17, 24, 39, 12), 0.8 * scale, None);
            }
            draw_snooze_icon(&mut pm, ic_cx * scale, ic_cy * scale, scale * 0.92, rgba(91, 101, 120, 255));
            draw_text(
                &mut pm,
                &fonts.semibold,
                "5m later",
                (sx + 34.5) * scale,
                (sy + 21.8) * scale,
                10.6 * scale,
                -0.15 * scale,
                rgba(26, 32, 48, 255),
            );

            // Glossy obsidian primary button `Start break →`
            let [tx, ty, tw, th] = lay.start;
            draw_soft_shadow(&mut pm, tx, ty + 2.5, tw, th, 11.5, scale, 4.5, (17, 24, 39), 0.24);
            let t_path = rounded_rect_path(tx * scale, ty * scale, tw * scale, th * scale, 11.5 * scale);
            let (top_c, bot_c) = if hover == HitZone::Start {
                (rgba(54, 61, 76, 255), rgba(24, 29, 39, 255))
            } else {
                (rgba(42, 48, 61, 255), rgba(20, 24, 33, 255))
            };
            fill_linear(
                &mut pm,
                &t_path,
                (tx * scale, ty * scale),
                (tx * scale, (ty + th) * scale),
                vec![GradientStop::new(0.0, top_c), GradientStop::new(1.0, bot_c)],
                None,
            );
            let t_rim = rounded_rect_path((tx + 0.6) * scale, (ty + 0.6) * scale, (tw - 1.2) * scale, (th - 1.2) * scale, 11.0 * scale);
            stroke_solid(&mut pm, &t_rim, rgba(255, 255, 255, 48), 0.85 * scale, None);

            let label = "Start break";
            let lw = measure_text(&fonts.semibold, label, 10.9 * scale, -0.15 * scale);
            let total_w = lw + 16.0 * scale;
            let start_x = (tx + tw * 0.5) * scale - total_w * 0.5;
            draw_text(
                &mut pm,
                &fonts.semibold,
                label,
                start_x,
                (ty + 21.8) * scale,
                10.9 * scale,
                -0.15 * scale,
                rgba(255, 255, 255, 255),
            );
            draw_arrow_right(
                &mut pm,
                start_x + lw + 11.0 * scale,
                (ty + 18.0) * scale,
                scale * 0.90,
                rgba(255, 255, 255, 250),
            );
        }
        UiState::Resting { remaining_ms, total_ms } => {
            draw_rest_lid_mark(&mut pm, gx * scale, gy * scale, 30.0 * scale, false);

            draw_text(
                &mut pm,
                &fonts.regular,
                "Resting your eyes",
                (hx + 14.0) * scale,
                (hy + 22.5) * scale,
                9.8 * scale,
                -0.05 * scale,
                rgba(104, 118, 144, 255),
            );
            draw_text(
                &mut pm,
                &fonts.semibold,
                "Focus 20 feet away",
                (hx + 14.0) * scale,
                (hy + 37.0) * scale,
                11.8 * scale,
                -0.15 * scale,
                rgba(24, 30, 46, 255),
            );

            let secs_left = ((remaining_ms as f32) / 1000.0).ceil().clamp(0.0, 99.0) as u32;
            let time_str = format!("00:{:02}", secs_left);
            draw_text(
                &mut pm,
                &fonts.bold,
                &time_str,
                (hx + 14.0) * scale,
                (hy + 78.5) * scale,
                34.5 * scale,
                -1.0 * scale,
                rgba(19, 23, 34, 255),
            );

            // Row above progress track: caption + blue `Resting` badge
            let mid_y = hy + hh - 26.0;
            draw_text(
                &mut pm,
                &fonts.regular,
                "Chime plays when done",
                (hx + 14.0) * scale,
                (mid_y + 3.2) * scale,
                9.5 * scale,
                -0.05 * scale,
                rgba(110, 120, 140, 255),
            );

            let chip_w = 50.0;
            let chip_h = 19.0;
            let chip_x = hx + hw - 13.0 - chip_w;
            let chip_y = mid_y - chip_h * 0.5;
            let chip_path = rounded_rect_path(chip_x * scale, chip_y * scale, chip_w * scale, chip_h * scale, 9.5 * scale);
            fill_solid(&mut pm, &chip_path, rgba(214, 229, 255, 240), None);
            let rw = measure_text(&fonts.semibold, "Resting", 9.3 * scale, -0.05 * scale);
            draw_text(
                &mut pm,
                &fonts.semibold,
                "Resting",
                (chip_x + chip_w * 0.5) * scale - rw * 0.5,
                (chip_y + 12.8) * scale,
                9.3 * scale,
                -0.05 * scale,
                rgba(36, 87, 184, 255),
            );

            // Smooth liquid progress bar
            let px = hx + 14.0;
            let py = hy + hh - 11.5;
            let pw_bar = hw - 28.0;
            let ph_bar = 4.0;
            let track = rounded_rect_path(px * scale, py * scale, pw_bar * scale, ph_bar * scale, 2.0 * scale);
            fill_solid(&mut pm, &track, rgba(17, 24, 39, 18), None);

            let frac = if total_ms > 0 {
                (1.0 - remaining_ms as f32 / total_ms as f32).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let fill_w = (pw_bar * frac).max(6.0);
            let fill_p = rounded_rect_path(px * scale, py * scale, fill_w * scale, ph_bar * scale, 2.0 * scale);
            fill_linear(
                &mut pm,
                &fill_p,
                (px * scale, py * scale),
                ((px + fill_w) * scale, py * scale),
                vec![
                    GradientStop::new(0.0, rgba(91, 150, 255, 255)),
                    GradientStop::new(1.0, rgba(62, 123, 242, 255)),
                ],
                None,
            );

            // Full-width subtle `Skip this break` button
            let [bx, by, bw, bh] = lay.skip;
            let b_path = rounded_rect_path(bx * scale, by * scale, bw * scale, bh * scale, 11.5 * scale);
            let bg = if hover == HitZone::Skip {
                rgba(236, 240, 247, 255)
            } else {
                rgba(246, 248, 251, 255)
            };
            fill_solid(&mut pm, &b_path, bg, None);
            stroke_solid(&mut pm, &b_path, rgba(17, 24, 39, 10), 0.9 * scale, None);

            let lbl = "Skip this break";
            let lw = measure_text(&fonts.semibold, lbl, 10.6 * scale, -0.1 * scale);
            draw_text(
                &mut pm,
                &fonts.semibold,
                lbl,
                (bx + bw * 0.5) * scale - lw * 0.5,
                (by + 21.8) * scale,
                10.6 * scale,
                -0.1 * scale,
                rgba(90, 100, 117, 255),
            );
        }
    }

    pm
}

/// Converts tiny-skia premultiplied RGBA buffer into Win32 BGRA buffer with global opacity applied.
pub fn to_bgra_with_opacity(pm: &Pixmap, opacity: f32) -> Vec<u8> {
    let op = opacity.clamp(0.0, 1.0);
    let src = pm.data();
    let mut dst = Vec::with_capacity(src.len());
    for px in src.chunks_exact(4) {
        let r = (px[0] as f32 * op) as u8;
        let g = (px[1] as f32 * op) as u8;
        let b = (px[2] as f32 * op) as u8;
        let a = (px[3] as f32 * op) as u8;
        dst.push(b);
        dst.push(g);
        dst.push(r);
        dst.push(a);
    }
    dst
}

/// Renders a crisp 32x32 enlarged Rest Lid icon for the Windows system tray (returns BGRA).
pub fn render_tray_icon_bgra() -> Vec<u8> {
    let size = 32u32;
    let mut pm = Pixmap::new(size, size).expect("tray pixmap");
    draw_rest_lid_mark(&mut pm, 1.0, 1.0, 30.0, false);
    to_bgra_with_opacity(&pm, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitHit {
    Outside,
    Card,
    Cancel,
    ConfirmQuit,
}

pub const QUIT_CARD_W: f32 = 388.0;
pub const QUIT_CARD_H: f32 = 236.0;

pub fn quit_card_rects(screen_w: f32, screen_h: f32) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let cx = (screen_w - QUIT_CARD_W) * 0.5;
    let cy = (screen_h - QUIT_CARD_H) * 0.5;
    let btn_y = cy + QUIT_CARD_H - 18.0 - 40.0;
    let inner_x = cx + 18.0;
    let inner_w = QUIT_CARD_W - 36.0;
    let gap = 10.0;
    let cancel_w = (inner_w - gap) * 0.46;
    let quit_w = inner_w - gap - cancel_w;
    (
        [cx, cy, QUIT_CARD_W, QUIT_CARD_H],
        [inner_x, btn_y, cancel_w, 40.0],
        [inner_x + cancel_w + gap, btn_y, quit_w, 40.0],
    )
}

pub fn quit_hit_test(lx: f32, ly: f32, screen_w: f32, screen_h: f32) -> QuitHit {
    let (card, cancel, confirm) = quit_card_rects(screen_w, screen_h);
    let inside = |r: [f32; 4]| lx >= r[0] && lx <= r[0] + r[2] && ly >= r[1] && ly <= r[1] + r[3];
    if inside(confirm) {
        QuitHit::ConfirmQuit
    } else if inside(cancel) {
        QuitHit::Cancel
    } else if inside(card) {
        QuitHit::Card
    } else {
        QuitHit::Outside
    }
}

/// Renders the centered Cloud Porcelain quit confirmation card (sized just around its shadow).
pub fn render_quit_card(fonts: &Fonts, hover: QuitHit, scale: f32) -> Pixmap {
    let pad = 28.0_f32;
    let lw = QUIT_CARD_W + pad * 2.0;
    let lh = QUIT_CARD_H + pad * 2.0;
    let pw = (lw * scale).round() as u32;
    let ph = (lh * scale).round() as u32;
    let mut pm = Pixmap::new(pw, ph).expect("quit pixmap");

    // Soft layered drop shadow
    draw_soft_shadow(&mut pm, pad, pad + 10.0, QUIT_CARD_W, QUIT_CARD_H, 26.0, scale, 18.0, (12, 18, 34), 0.28);
    draw_soft_shadow(&mut pm, pad, pad + 3.0, QUIT_CARD_W, QUIT_CARD_H, 26.0, scale, 7.0, (12, 18, 34), 0.14);

    // Outer porcelain bezel
    let outer = rounded_rect_path(pad * scale, pad * scale, QUIT_CARD_W * scale, QUIT_CARD_H * scale, 26.0 * scale);
    fill_linear(
        &mut pm,
        &outer,
        (pad * scale, pad * scale),
        (pad * scale, (pad + QUIT_CARD_H) * scale),
        vec![
            GradientStop::new(0.0, rgba(255, 255, 255, 255)),
            GradientStop::new(1.0, rgba(240, 243, 248, 255)),
        ],
        None,
    );
    stroke_solid(&mut pm, &outer, rgba(17, 24, 39, 20), 1.0 * scale, None);

    // Inner white panel
    let ix = pad + 6.0;
    let iy = pad + 6.0;
    let iw = QUIT_CARD_W - 12.0;
    let ih = QUIT_CARD_H - 12.0;
    let inner = rounded_rect_path(ix * scale, iy * scale, iw * scale, ih * scale, 20.0 * scale);
    let mut imask = Mask::new(pw, ph).expect("quit mask");
    imask.fill_path(&inner, FillRule::Winding, true, Transform::identity());
    fill_solid(&mut pm, &inner, rgba(255, 255, 255, 255), None);

    // Subtle soft warm-amber + sky diffused wash at top
    fill_radial(
        &mut pm,
        &inner,
        ((ix + iw * 0.82) * scale, (iy + ih * 0.10) * scale),
        iw * 0.65 * scale,
        ih * 0.60 * scale,
        rgba(255, 224, 198, 130),
        rgba(255, 224, 198, 0),
        Some(&imask),
    );
    fill_radial(
        &mut pm,
        &inner,
        ((ix + iw * 0.18) * scale, (iy + ih * 0.12) * scale),
        iw * 0.55 * scale,
        ih * 0.55 * scale,
        rgba(202, 224, 255, 110),
        rgba(202, 224, 255, 0),
        Some(&imask),
    );
    stroke_solid(&mut pm, &inner, rgba(226, 232, 242, 240), 1.0 * scale, None);

    // Centered single-card Rest Lid logo mark
    let logo_sz = 42.0_f32;
    let logo_x = pad + (QUIT_CARD_W - logo_sz) * 0.5;
    let logo_y = iy + 18.0;
    draw_rest_lid_mark(&mut pm, logo_x * scale, logo_y * scale, logo_sz * scale, true);

    // Heading
    let title = "Quit Look Away?";
    let tw = measure_text(&fonts.bold, title, 18.5 * scale, -0.45 * scale);
    draw_text(
        &mut pm,
        &fonts.bold,
        title,
        (pad + QUIT_CARD_W * 0.5) * scale - tw * 0.5,
        (logo_y + logo_sz + 26.0) * scale,
        18.5 * scale,
        -0.45 * scale,
        rgba(19, 23, 34, 255),
    );

    // Two-line honest warning copy
    let line1 = "Are you sure you want to quit? Screen time tracking,";
    let line2 = "eye break reminders, and audio tracking will stop.";
    let l1w = measure_text(&fonts.regular, line1, 11.4 * scale, -0.08 * scale);
    let l2w = measure_text(&fonts.regular, line2, 11.4 * scale, -0.08 * scale);
    draw_text(
        &mut pm,
        &fonts.regular,
        line1,
        (pad + QUIT_CARD_W * 0.5) * scale - l1w * 0.5,
        (logo_y + logo_sz + 49.0) * scale,
        11.4 * scale,
        -0.08 * scale,
        rgba(96, 106, 124, 255),
    );
    draw_text(
        &mut pm,
        &fonts.regular,
        line2,
        (pad + QUIT_CARD_W * 0.5) * scale - l2w * 0.5,
        (logo_y + logo_sz + 65.5) * scale,
        11.4 * scale,
        -0.08 * scale,
        rgba(96, 106, 124, 255),
    );

    // Buttons
    let btn_y = pad + QUIT_CARD_H - 18.0 - 40.0;
    let bx = pad + 18.0;
    let bw_tot = QUIT_CARD_W - 36.0;
    let gap = 10.0;
    let cw = (bw_tot - gap) * 0.46;
    let qw = bw_tot - gap - cw;

    // Cancel button (soft porcelain)
    let c_path = rounded_rect_path(bx * scale, btn_y * scale, cw * scale, 40.0 * scale, 12.5 * scale);
    let c_bg = if hover == QuitHit::Cancel {
        rgba(232, 237, 245, 255)
    } else {
        rgba(243, 246, 250, 255)
    };
    fill_solid(&mut pm, &c_path, c_bg, None);
    stroke_solid(&mut pm, &c_path, rgba(17, 24, 39, 14), 0.9 * scale, None);
    let clw = measure_text(&fonts.semibold, "Keep running", 11.8 * scale, -0.15 * scale);
    draw_text(
        &mut pm,
        &fonts.semibold,
        "Keep running",
        (bx + cw * 0.5) * scale - clw * 0.5,
        (btn_y + 24.0) * scale,
        11.8 * scale,
        -0.15 * scale,
        rgba(26, 32, 48, 255),
    );

    // Quit app button (deep crimson-obsidian warning button)
    let qx = bx + cw + gap;
    draw_soft_shadow(&mut pm, qx, btn_y + 2.5, qw, 40.0, 12.5, scale, 4.5, (140, 30, 38), 0.24);
    let q_path = rounded_rect_path(qx * scale, btn_y * scale, qw * scale, 40.0 * scale, 12.5 * scale);
    let (qt, qb) = if hover == QuitHit::ConfirmQuit {
        (rgba(218, 56, 62, 255), rgba(168, 30, 38, 255))
    } else {
        (rgba(198, 46, 52, 255), rgba(148, 24, 32, 255))
    };
    fill_linear(
        &mut pm,
        &q_path,
        (qx * scale, btn_y * scale),
        (qx * scale, (btn_y + 40.0) * scale),
        vec![GradientStop::new(0.0, qt), GradientStop::new(1.0, qb)],
        None,
    );
    let q_rim = rounded_rect_path((qx + 0.6) * scale, (btn_y + 0.6) * scale, (qw - 1.2) * scale, 38.8 * scale, 12.0 * scale);
    stroke_solid(&mut pm, &q_rim, rgba(255, 255, 255, 52), 0.9 * scale, None);

    let qlw = measure_text(&fonts.semibold, "Quit app", 11.8 * scale, -0.15 * scale);
    draw_text(
        &mut pm,
        &fonts.semibold,
        "Quit app",
        (qx + qw * 0.5) * scale - qlw * 0.5,
        (btn_y + 24.0) * scale,
        11.8 * scale,
        -0.15 * scale,
        rgba(255, 255, 255, 255),
    );

    pm
}
