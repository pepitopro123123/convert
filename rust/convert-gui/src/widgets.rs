//! Painting helpers shared by the custom-drawn egui widgets.
//!
//! The desktop GUI mimics the original web app's box model (border-box, inside
//! strokes, soft shadows, dashed rounded outlines) with plain `Painter` calls.

use eframe::egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    Align2, Color32, CornerRadius, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2,
};
use std::sync::Arc;

pub fn corner_radius(r: f32) -> CornerRadius {
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

/// Solid rounded rectangle.
pub fn fill(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    if color.a() == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    painter.rect_filled(rect, corner_radius(radius), color);
}

/// Filled rounded rectangle with a 1px-inside style border.
pub fn fill_stroke(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    fill_color: Color32,
    stroke: Stroke,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    painter.rect(
        rect,
        corner_radius(radius),
        fill_color,
        stroke,
        eframe::egui::StrokeKind::Inside,
    );
}

/// Border only, stroked inside the rect like CSS `border` with `box-sizing: border-box`.
pub fn outline(painter: &Painter, rect: Rect, radius: f32, stroke: Stroke) {
    if stroke.width <= 0.0 || stroke.color.a() == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    painter.rect_stroke(
        rect,
        corner_radius(radius),
        stroke,
        eframe::egui::StrokeKind::Inside,
    );
}

/// Approximates a CSS box-shadow with `0 offset_y blur spread color`.
///
/// Painted as a stack of expanding rounded rects with constant per-layer alpha so
/// overlapping layers accumulate into a soft falloff.
pub fn soft_shadow(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    offset_y: f32,
    blur: f32,
    spread: f32,
    color: Color32,
) {
    if color.a() == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let layers = 10usize;
    let per_layer = ((color.a() as f32) / layers as f32)
        .round()
        .clamp(1.0, 255.0) as u8;
    let layer_color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), per_layer);
    for i in (0..layers).rev() {
        let t = (i as f32 + 1.0) / layers as f32;
        let grow = spread + blur * t;
        let r = Rect::from_min_max(
            rect.min + vec2(-grow, -grow + offset_y),
            rect.max + vec2(grow, grow + offset_y),
        );
        painter.rect_filled(r, corner_radius(radius + grow * 0.6), layer_color);
    }
}

/// Linear interpolation.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// CSS `filter: brightness(x)` for a solid colour.
pub fn brighten(color: Color32, factor: f32) -> Color32 {
    let ch = |c: u8| ((c as f32 * factor).round()).clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(ch(color.r()), ch(color.g()), ch(color.b()), color.a())
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// Single-line text, anchored to `anchor` (top-left, center, ...). Returns its rect.
pub fn text(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
) -> Rect {
    if text.is_empty() {
        return Rect::from_min_size(anchor, vec2(0.0, 0.0));
    }
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    let rect = align.anchor_size(anchor, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

/// Paints a pre-laid-out galley with its top-left at `pos`.
pub fn galley(painter: &Painter, pos: Pos2, galley: Arc<Galley>, color: Color32) -> Rect {
    let size = galley.size();
    painter.galley(pos, galley, color);
    Rect::from_min_size(pos, size)
}

/// Lays out text wrapped at `max_width`; optional fixed line height (px).
pub fn wrap_galley(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
    line_height: Option<f32>,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font, color, max_width.max(1.0));
    if let Some(height) = line_height {
        if let Some(section) = job.sections.first_mut() {
            section.format.line_height = Some(height);
        }
    }
    painter.layout_job(job)
}

/// Text format with CSS `letter-spacing` and optional fixed line height.
pub fn fmt_ls(
    font: FontId,
    color: Color32,
    letter_spacing: f32,
    line_height: Option<f32>,
) -> TextFormat {
    TextFormat {
        font_id: font,
        color,
        extra_letter_spacing: letter_spacing,
        line_height,
        ..Default::default()
    }
}

/// Single-line text with an explicit [`TextFormat`] (letter spacing, weight...).
pub fn text_styled(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    text: &str,
    format: TextFormat,
) -> Rect {
    if text.is_empty() {
        return Rect::from_min_size(anchor, vec2(0.0, 0.0));
    }
    let color = format.color;
    let galley = painter.layout_job(LayoutJob::single_section(text.to_owned(), format));
    let rect = align.anchor_size(anchor, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

/// Wrapped layout of a single styled section (line height honoured).
pub fn layout_styled(
    painter: &Painter,
    text: &str,
    format: TextFormat,
    max_width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap = TextWrapping {
        max_width: max_width.max(1.0),
        ..Default::default()
    };
    painter.layout_job(job)
}

/// Wrapped layout of mixed-style sections (e.g. bold lead-in + italic word).
pub fn layout_sections(
    painter: &Painter,
    sections: &[(String, TextFormat)],
    max_width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap = TextWrapping {
        max_width: max_width.max(1.0),
        ..Default::default()
    };
    job.break_on_newline = true;
    for (text, format) in sections {
        job.append(text, 0.0, format.clone());
    }
    painter.layout_job(job)
}

fn measure_width(painter: &Painter, text: &str, format: TextFormat) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    painter
        .layout_job(LayoutJob::single_section(text.to_owned(), format))
        .size()
        .x
}

/// Single-line layout truncated with a real ellipsis (`…`) to fit `max_width`.
///
/// CSS `text-overflow` clips by pixels, so a binary search over the character
/// count finds the widest prefix that still fits together with the ellipsis.
pub fn truncate_galley(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Arc<Galley> {
    truncate_styled(painter, text, fmt(font, color), max_width)
}

/// [`truncate_galley`] with an explicit [`TextFormat`].
pub fn truncate_styled(
    painter: &Painter,
    text: &str,
    format: TextFormat,
    max_width: f32,
) -> Arc<Galley> {
    let max_width = max_width.max(0.0);
    if measure_width(painter, text, format.clone()) <= max_width {
        return painter.layout_job(LayoutJob::single_section(text.to_owned(), format));
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if measure_width(painter, &candidate, format.clone()) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut candidate: String = chars[..low].iter().collect();
    while candidate.ends_with(char::is_whitespace) {
        candidate.pop();
    }
    candidate.push('…');
    painter.layout_job(LayoutJob::single_section(candidate, format))
}

/// Paints single-line text at `pos` truncated to `max_width` with an ellipsis.
pub fn text_truncated(
    painter: &Painter,
    pos: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Rect {
    let g = truncate_galley(painter, text, font, color, max_width);
    galley(painter, pos, g, color)
}

/// Text format helper for mixed-style [`LayoutJob`]s.
pub fn fmt(font: FontId, color: Color32) -> TextFormat {
    TextFormat {
        font_id: font,
        color,
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// Dashed rounded rectangles
// ---------------------------------------------------------------------------

fn push_unique(points: &mut Vec<Pos2>, p: Pos2) {
    if let Some(last) = points.last() {
        if (*last - p).length_sq() < 1e-8 {
            return;
        }
    }
    points.push(p);
}

fn push_arc(points: &mut Vec<Pos2>, center: Pos2, radius: f32, a0_deg: f32, a1_deg: f32) {
    if radius <= 0.01 {
        return;
    }
    let sweep = (a1_deg - a0_deg).abs();
    let steps = ((radius * sweep.to_radians() / 1.5).ceil() as usize).max(2);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let angle = (a0_deg + (a1_deg - a0_deg) * t).to_radians();
        push_unique(
            points,
            pos2(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            ),
        );
    }
}

fn push_edge(points: &mut Vec<Pos2>, from: Pos2, to: Pos2) {
    let length = (to - from).length();
    let steps = ((length / 1.5).ceil() as usize).max(1);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        push_unique(points, from + (to - from) * t);
    }
}

fn perimeter_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius
        .max(0.0)
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5);
    let (x0, y0, x1, y1) = (rect.min.x, rect.min.y, rect.max.x, rect.max.y);
    let mut pts: Vec<Pos2> = Vec::new();
    push_unique(&mut pts, pos2(x0 + r, y0));
    // top edge, left -> right
    push_edge(&mut pts, pos2(x0 + r, y0), pos2(x1 - r, y0));
    // top-right corner
    push_arc(&mut pts, pos2(x1 - r, y0 + r), r, -90.0, 0.0);
    // right edge
    push_edge(&mut pts, pos2(x1, y0 + r), pos2(x1, y1 - r));
    // bottom-right corner
    push_arc(&mut pts, pos2(x1 - r, y1 - r), r, 0.0, 90.0);
    // bottom edge, right -> left
    push_edge(&mut pts, pos2(x1 - r, y1), pos2(x0 + r, y1));
    // bottom-left corner
    push_arc(&mut pts, pos2(x0 + r, y1 - r), r, 90.0, 180.0);
    // left edge, bottom -> top
    push_edge(&mut pts, pos2(x0, y1 - r), pos2(x0, y0 + r));
    // top-left corner
    push_arc(&mut pts, pos2(x0 + r, y0 + r), r, 180.0, 270.0);
    pts
}

/// Dashed outline of a rounded rectangle (CSS `border: Npx dashed`).
pub fn dashed_rounded_rect(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    stroke: Stroke,
    dash: f32,
    gap: f32,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 || stroke.width <= 0.0 {
        return;
    }
    let pts = perimeter_points(rect, radius);
    let mut on = true;
    let mut remain = dash;
    let mut current: Vec<Pos2> = Vec::new();
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let seg_len = (b - a).length();
        if seg_len <= 1e-5 {
            continue;
        }
        let mut t = 0.0_f32;
        while t < seg_len - 1e-6 {
            let step = remain.min(seg_len - t);
            if on {
                let p0 = a + (b - a) * (t / seg_len);
                let p1 = a + (b - a) * ((t + step) / seg_len);
                if current.is_empty() {
                    current.push(p0);
                }
                current.push(p1);
            }
            t += step;
            remain -= step;
            if remain <= 1e-4 {
                if on && current.len() >= 2 {
                    painter.add(Shape::line(std::mem::take(&mut current), stroke));
                } else {
                    current.clear();
                }
                on = !on;
                remain = if on { dash } else { gap };
            }
        }
    }
    if on && current.len() >= 2 {
        painter.add(Shape::line(current, stroke));
    }
}
