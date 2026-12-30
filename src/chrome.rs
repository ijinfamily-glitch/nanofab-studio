// Shared controls for the toolbar, process list and add sheet.
use super::*;

pub(super) const SYMBOL: Color32 = Color32::from_rgb(59, 73, 94);
pub(super) const ACCENT_STROKE: Color32 = Color32::from_rgb(0, 98, 203);
pub(super) const CANVAS: Color32 = Color32::from_rgb(246, 248, 251);

pub(super) fn glyph(p: &Painter, center: Pos2, points: &[[f32; 2]], color: Color32) {
    p.add(Shape::line(
        points.iter().map(|&[x, y]| center + vec2(x, y)).collect(),
        Stroke::new(1.65, color),
    ));
}

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Grid,
    Search,
    Undo,
    Redo,
    Panels,
    Close,
}
pub(super) fn icon(p: &Painter, a: Pos2, kind: Icon, color: Color32) {
    let stroke = Stroke::new(1.55, color);
    match kind {
        Icon::Grid | Icon::Panels => {
            p.rect_stroke(
                Rect::from_center_size(a, vec2(16., 14.)),
                3,
                stroke,
                StrokeKind::Inside,
            );
            if matches!(kind, Icon::Grid) {
                p.line_segment([a - vec2(0., 6.), a + vec2(0., 6.)], stroke);
                p.line_segment([a - vec2(7., 0.), a + vec2(7., 0.)], stroke);
            } else {
                for x in [-3.5, 3.5] {
                    p.line_segment([a + vec2(x, -6.), a + vec2(x, 6.)], stroke);
                }
            }
        }
        Icon::Search => {
            p.circle_stroke(a - vec2(1.5, 1.5), 5.25, stroke);
            glyph(p, a, &[[2.5, 2.5], [7.5, 7.5]], color);
        }
        Icon::Undo | Icon::Redo => {
            let d = if matches!(kind, Icon::Undo) { 1. } else { -1. };
            glyph(
                p,
                a,
                &[[-2. * d, -7.], [-7. * d, -2.], [-2. * d, 3.]],
                color,
            );
            glyph(
                p,
                a,
                &[
                    [-6.5 * d, -2.],
                    [2.5 * d, -2.],
                    [5. * d, -1.],
                    [6.5 * d, 1.],
                    [6.5 * d, 4.],
                    [5. * d, 6.],
                    [3. * d, 6.5],
                    [0., 6.5],
                ],
                color,
            );
        }
        Icon::Close => {
            glyph(p, a, &[[-5., -5.], [5., 5.]], color);
            glyph(p, a, &[[5., -5.], [-5., 5.]], color);
        }
    }
}

// Let egui resolve keyboard focus, shortcuts and disabled state. A drawn
// symbol has its own space instead of relying on the width of blank text.
pub(super) fn tool(ui: &mut Ui, kind: Icon, name: &str, show_name: bool) -> Response {
    let label = ui.painter().layout_no_wrap(name.to_owned(), bold(13.), INK);
    let width = if show_name { label.size().x + 43. } else { 33. };
    let (r, response) = ui.allocate_exact_size(vec2(width, 33.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    let hot = response.hovered() || response.has_focus();
    let p = ui.painter();
    if hot {
        p.rect_filled(
            r,
            9,
            if response.is_pointer_button_down_on() {
                PALE
            } else {
                SOFT
            },
        );
    }
    if response.has_focus() {
        p.rect_stroke(r, 9, Stroke::new(1.5, ACCENT_STROKE), StrokeKind::Inside);
    }
    let c = if hot { ACCENT_STROKE } else { SYMBOL };
    let origin = if show_name {
        r.left_center() + vec2(17., 0.)
    } else {
        r.center()
    };
    icon(p, origin, kind, c);
    if show_name {
        p.galley_with_override_text_color(
            r.left_center() + vec2(31., -label.size().y * 0.5),
            label,
            if hot { BLUE } else { INK },
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn fitted_line(
    p: &Painter,
    at: Pos2,
    text: &str,
    width: f32,
    font: FontId,
    color: Color32,
) -> bool {
    let mut job = text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = width.max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = p.layout_job(job);
    let short = galley.elided;
    p.galley(at - vec2(0., galley.size().y * 0.5), galley, color);
    short
}

pub(super) fn op_button(ui: &mut Ui, op: &str, selected: bool, width: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 30.), Sense::click());
    let name = label(op);
    resp.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), selected, name)
    });
    let p = ui.painter();
    if selected || resp.hovered() {
        p.rect_filled(r, 8, if selected { PALE } else { SOFT });
    }
    if resp.has_focus() {
        p.rect_stroke(r, 8, Stroke::new(1.5, ACCENT_STROKE), StrokeKind::Inside);
    }
    if selected {
        glyph(
            p,
            r.right_center() - vec2(15., 0.),
            &[[-5., 0.], [-1.5, 3.5], [5., -4.5]],
            ACCENT_STROKE,
        );
    }
    let short = fitted_line(
        p,
        r.left_center() + vec2(10., 0.),
        name,
        width - if selected { 37. } else { 17. },
        if selected {
            bold(13.5)
        } else {
            FontId::proportional(13.5)
        },
        if selected { BLUE } else { INK },
    );
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if short {
        resp.on_hover_text(name)
    } else {
        resp
    }
}
