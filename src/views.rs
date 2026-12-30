use super::*;
use rayon::prelude::*;

pub(super) fn section_image(v: &Volume, s: Slice, [w, h]: [usize; 2], height: usize) -> ColorImage {
    let (nx, ny) = s.size(v);
    let mut im = ColorImage::new([w, h], SOFT);
    im.pixels
        .par_chunks_mut(w)
        .enumerate()
        .for_each(|(row, line)| {
            let j = (h - row - 1) * height / h;
            if j < ny {
                for (i, p) in line.iter_mut().enumerate() {
                    let m = s.visible(s.raw(v, i * nx / w, j));
                    if m != 0 {
                        *p = v.materials.color(m);
                    }
                }
            }
        });
    im
}
impl Studio {
    pub(super) fn four(&mut self, ui: &mut Ui, ws: &mut Workspace) {
        let b = ui.max_rect().shrink(4.);
        let cell = (b.size() - vec2(8., 8.)) * 0.5;
        if cell.x < 72. || cell.y < 72. {
            return;
        }
        let panel = |i: usize| {
            Rect::from_min_size(
                b.min + (cell + vec2(8., 8.)) * vec2((i % 2) as f32, (i / 2) as f32),
                cell,
            )
        };
        let r = panel(0);
        ui.painter().rect_filled(r, 10, WHITE);
        let mut scene = r.shrink(4.);
        scene.min.y += 27.;
        // A 3D measurement is independent of the three linked 2D sections.
        let mut cursor = ws
            .quad_cursor
            .or(self.probe)
            .unwrap_or_else(|| self.slice.dims(&ws.v).map(|n| n / 2));
        let mut selected = false;
        self.scene(ui, scene, ws);
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    r.min + vec2(8., 3.),
                    vec2(cell.x - 16., 24.),
                ))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.label(title("3D"));
                ui.checkbox(&mut self.slice.cut, "절단");
                if ui.available_width() > 124. {
                    ui.label(sub("Shift+클릭 · 공정 추적"));
                }
            },
        );
        let v = &ws.v;
        let dims = self.slice.dims(v);
        cursor[self.slice.axis] = self.slice.pos;
        for k in 0..3 {
            cursor[k] = cursor[k].min(dims[k] - 1);
        }
        for (i, (axis, label)) in [(1, "XZ"), (0, "YZ"), (2, "XY")].into_iter().enumerate() {
            let mut r = panel(i + 1);
            ui.painter().rect_filled(r, 10, WHITE);
            r = r.shrink(8.);
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt(axis)
                    .max_rect(Rect::from_min_size(r.min, vec2(r.width(), 23.)))
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    if ui
                        .selectable_label(self.slice.axis == axis, label)
                        .clicked()
                    {
                        self.slice.axis = axis;
                        self.ab = None;
                    }
                    ui.spacing_mut().slider_width = (r.width() - 139.).max(32.);
                    if ui
                        .add(Slider::new(&mut cursor[axis], 0..=dims[axis] - 1).show_value(false))
                        .changed()
                    {
                        selected = true;
                        self.slice.axis = axis;
                        self.ab = None;
                    }
                    ui.label(sub(format!("{} nm", v.coordinate(axis, cursor[axis]))));
                },
            );
            r.min.y += 31.;
            let s = Slice {
                axis,
                pos: cursor[axis],
                cut: true,
                hidden: self.slice.hidden,
            };
            let (nx, ny) = s.size(v);
            let a = usize::from(axis == 0);
            let c = if axis == 2 { 1 } else { 2 };
            let extent = vec2(nx as f32 * v.pitch[a], ny as f32 * v.pitch[c]);
            let fit = Rect::from_center_size(r.center(), extent * (r.size() / extent).min_elem());
            let size = [fit.width(), fit.height()].map(|n| (n.ceil() as usize).clamp(1, 1600));
            let slot = &mut ws.quad[axis];
            if slot
                .as_ref()
                .is_none_or(|(k, t)| *k != s || t.size() != size)
            {
                *slot = Some((
                    s,
                    ui.ctx().load_texture(
                        "quad",
                        section_image(v, s, size, ny),
                        TextureOptions::NEAREST,
                    ),
                ));
            }
            ui.painter().image(
                slot.as_ref().unwrap().1.id(),
                fit,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                WHITE,
            );
            let resp = ui
                .interact(fit, ui.id().with(("quad", i)), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::Crosshair);
            if resp.dragged() || resp.clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    selected = true;
                    let q = (p - fit.min) / fit.size();
                    cursor = s.xyz(
                        ((q.x * nx as f32) as usize).min(nx - 1),
                        (((1. - q.y) * ny as f32) as usize).min(ny - 1),
                    );
                    ui.ctx().request_repaint();
                }
            }
            let p = fit.min
                + fit.size()
                    * vec2(
                        (cursor[a] as f32 + 0.5) / nx as f32,
                        1. - (cursor[c] as f32 + 0.5) / ny as f32,
                    );
            let ink = Color32::from_rgba_unmultiplied(255, 85, 43, 175);
            line(
                ui.painter(),
                pos2(p.x, fit.top()),
                pos2(p.x, fit.bottom()),
                ink,
            );
            line(
                ui.painter(),
                pos2(fit.left(), p.y),
                pos2(fit.right(), p.y),
                ink,
            );
        }
        ws.quad_cursor = Some(cursor);
        if selected {
            self.probe = Some(cursor);
            self.review.marker = Some(cursor);
        }
        self.slice.pos = cursor[self.slice.axis];
    }
}
