// Independent local replay keeps the overview intact. Never splice a cropped
// simulation back into the parent, since boundary conditions may differ.
use super::*;
pub(super) type Target = ([usize; 4], [f32; 3]);
#[derive(Default)]
pub(super) struct Focus {
    pub target: Option<Target>,
    pub data: Option<Result<Arc<Volume>, String>>,
    pub parent: Option<(usize, usize, [f32; 3])>,
    axis: usize,
    pos: [Option<usize>; 3],
    zoom: f32,
    pan: Vec2,
    texture: Option<(Slice, Rect, TextureHandle)>,
    cam: Camera,
    model: bool,
    mesh: Option<(Slice, Mesh)>,
    frame: Option<(Camera, [usize; 2], TextureHandle)>,
}
impl Focus {
    pub fn start(&mut self, p: &Project, roi: [usize; 4], axes: [f32; 3]) {
        *self = Self {
            parent: Some((p.die.w, p.die.d, p.die.axes())),
            target: Some((roi, axes)),
            axis: 1,
            zoom: 1.,
            ..Default::default()
        };
    }
    pub fn refresh(&mut self, p: &Project) {
        if self.parent != Some((p.die.w, p.die.d, p.die.axes())) {
            *self = Self::default();
        }
        self.data = None;
        self.texture = None;
        self.mesh = None;
        self.frame = None;
    }
}
impl Studio {
    pub(super) fn focus_window(&mut self, ctx: &Context) {
        let f = &mut self.focus;
        let Some(([ox, oy, _, _], [x, y, z])) = f.target else {
            return;
        };
        let [px, py, _] = self.p.die.axes();
        let origin = [
            self.p.die.offset(0) + ox as f32 * px,
            self.p.die.offset(1) + oy as f32 * py,
            0.,
        ];
        let mut open = true;
        let mut point = None;
        Window::new("정밀 ROI")
            .id(Id::new("local-detail"))
            .open(&mut open)
            .default_pos(pos2(256., 120.))
            .default_size(vec2(474., 372.))
            .show(ctx, |ui| {
                ui.label(sub(format!(
                    "격자 {x} × {y} × {z} nm    ·    원점 X {}  Y {} nm",
                    origin[0], origin[1]
                )));
                let Some(data) = &f.data else {
                    ui.label(if self.pending {
                        "계산 중"
                    } else {
                        "계산 중단"
                    });
                    return;
                };
                let v = match data {
                    Ok(v) => v,
                    Err(e) => {
                        ui.colored_label(Color32::DARK_RED, e);
                        return;
                    }
                };
                ui.horizontal(|ui| {
                    for (i, label) in [(1, "XZ"), (0, "YZ"), (2, "XY")] {
                        if ui.selectable_value(&mut f.axis, i, label).changed() {
                            f.zoom = 1.;
                            f.pan = Vec2::ZERO;
                        }
                    }
                    ui.separator();
                    ui.selectable_value(&mut f.model, false, "단면");
                    ui.selectable_value(&mut f.model, true, "3D");
                    if ui.small_button("맞춤").clicked() {
                        f.zoom = 1.;
                        f.pan = Vec2::ZERO;
                        f.cam = Camera::default();
                    }
                });
                let dim = f.axis;
                let n = [v.w, v.d, v.height().max(1)][dim];
                let pos = f.pos[dim].get_or_insert(n / 2);
                *pos = (*pos).min(n - 1);
                ui.horizontal(|ui| {
                    ui.label(["X", "Y", "Z"][dim]);
                    ui.add(Slider::new(pos, 0..=n - 1).show_value(false));
                    let mut nm = origin[dim] + *pos as f32 * v.pitch[dim];
                    if ui
                        .add(
                            DragValue::new(&mut nm)
                                .speed(v.pitch[dim])
                                .suffix(" nm")
                                .range(origin[dim]..=origin[dim] + (n - 1) as f32 * v.pitch[dim]),
                        )
                        .changed()
                    {
                        *pos = (((nm - origin[dim]) / v.pitch[dim]).round() as usize).min(n - 1);
                    }
                    if ui.small_button("중앙").clicked() {
                        *pos = n / 2;
                    }
                });
                let s = Slice {
                    axis: dim,
                    pos: *pos,
                    hidden: self.slice.hidden,
                    cut: true,
                };
                let (space, response) = ui.allocate_exact_size(
                    (ui.available_size() - vec2(0., 28.)).max(vec2(240., 130.)),
                    Sense::click_and_drag(),
                );
                let p = ui.painter_at(space);
                p.rect_filled(space, 6, SOFT);
                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
                let resolution =
                    |r: Rect| [r.width(), r.height()].map(|a| (a.ceil() as usize).clamp(1, 1200));
                if f.model {
                    if response.dragged() {
                        let d = response.drag_delta();
                        f.cam.az -= d.x * 0.009;
                        f.cam.el = (f.cam.el + d.y * 0.008).clamp(-1.57, 1.57);
                    }
                    if response.hovered() {
                        f.cam.zoom = (f.cam.zoom
                            * ui.input(|i| i.smooth_scroll_delta.y * 0.003).exp())
                        .clamp(0.25, 25.);
                    }
                    if response.double_clicked() {
                        f.cam = Camera::default();
                    }
                    if f.mesh.as_ref().is_none_or(|(key, _)| *key != s) {
                        match Mesh::build(v, s) {
                            Ok(m) => {
                                f.mesh = Some((s, m));
                                f.frame = None;
                            }
                            Err(e) => {
                                ui.colored_label(Color32::DARK_RED, e);
                                return;
                            }
                        }
                    }
                    let size = resolution(space);
                    if f.frame
                        .as_ref()
                        .is_none_or(|(c, r, _)| *c != f.cam || *r != size)
                    {
                        let (im, _) = render::render(
                            v,
                            &f.mesh.as_ref().unwrap().1,
                            f.cam,
                            size[0],
                            size[1],
                            false,
                        );
                        f.frame = Some((
                            f.cam,
                            size,
                            ctx.load_texture("roi3d", im, TextureOptions::LINEAR),
                        ));
                    }
                    p.image(f.frame.as_ref().unwrap().2.id(), space, uv, WHITE);
                    ui.label(sub("드래그 회전    ·    휠 확대    ·    더블클릭 복원"));
                } else {
                    let plane = Plane { s, ab: None };
                    let (nx, ny) = s.size(v);
                    let [a, b] = plane.spacing(v);
                    let bounds = vec2(nx as f32 * a, ny as f32 * b);
                    if response.double_clicked() {
                        f.zoom = 1.;
                        f.pan = Vec2::ZERO;
                    }
                    f.pan += response.drag_delta();
                    if let Some(cursor) = response.hover_pos() {
                        let old = f.zoom;
                        f.zoom = (old * ui.input(|i| i.smooth_scroll_delta.y * 0.004).exp())
                            .clamp(1., 500.);
                        f.pan += (cursor - space.center() - f.pan) * (1. - f.zoom / old);
                    }
                    let size = bounds * (space.size() / bounds).min_elem() * f.zoom;
                    let max = (size - space.size()).max(Vec2::ZERO) * 0.5;
                    f.pan = f.pan.clamp(-max, max);
                    let rect = Rect::from_center_size(space.center() + f.pan, size);
                    let visible = rect.intersect(space);
                    // Sample only the visible part at display resolution, even at 500x.
                    let local = rect.translate(-space.min.to_vec2());
                    let key = Rect::from_min_max(
                        (local.min.to_vec2() / space.size()).to_pos2(),
                        (local.max.to_vec2() / space.size()).to_pos2(),
                    );
                    let [w, h] = resolution(visible);
                    if f.texture
                        .as_ref()
                        .is_none_or(|(k, r, t)| *k != s || *r != key || t.size() != [w, h])
                    {
                        let mut im = ColorImage::new([w, h], SOFT);
                        let start = (visible.min - rect.min) / rect.size();
                        let delta = visible.size() / rect.size() / vec2(w as f32, h as f32);
                        for (k, p) in im.pixels.iter_mut().enumerate() {
                            let x =
                                ((start.x + delta.x * ((k % w) as f32 + 0.5)) * nx as f32) as usize;
                            let y = (((1. - start.y) - delta.y * ((k / w) as f32 + 0.5))
                                * ny as f32) as usize;
                            let m = s.visible(s.raw(v, x.min(nx - 1), y.min(ny - 1)));
                            if m != 0 {
                                *p = v.materials.color(m);
                            }
                        }
                        f.texture =
                            Some((s, key, ctx.load_texture("roi", im, TextureOptions::NEAREST)));
                    }
                    p.image(f.texture.as_ref().unwrap().2.id(), visible, uv, WHITE);
                    if let Some(at) = response.hover_pos().filter(|p| rect.contains(*p)) {
                        let q = (at - rect.min) / rect.size();
                        let (i, j) = (
                            ((q.x * nx as f32) as usize).min(nx - 1),
                            (((1. - q.y) * ny as f32) as usize).min(ny - 1),
                        );
                        let (m, width, height) = plane.span(v, i, j);
                        let mut value = v.position_nm(s.xyz(i, j));
                        for k in 0..3 {
                            value[k] += origin[k] - v.coordinate(k, 0);
                        }
                        let [x, y, z] = value;
                        ui.label(sub(format!(
                            "{}   ({x:.1}, {y:.1}, {z:.1})    ·    {width:.1} × {height:.1} nm",
                            v.materials.name(m as usize)
                        )));
                        if response.clicked() && !response.double_clicked() {
                            point = Some(value);
                        }
                    } else {
                        ui.label(sub(format!(
                            "{} × {}칸   ·   휠 확대   ·   드래그 이동   ·   클릭 위치 연동",
                            nx, ny
                        )));
                    }
                }
            });
        if !open {
            self.focus = Focus::default();
        }
        if let (Some(p), Some(ws)) = (point, &self.view) {
            let v = ws.v.clone();
            let dims = self.slice.dims(&v);
            let xyz = std::array::from_fn(|i| {
                (((p[i] * 10.).round() as i64 - v.origin.get(i).copied().unwrap_or(0)).max(0)
                    as usize
                    / crate::grid::ticks(v.pitch[i]))
                .min(dims[i] - 1)
            });
            self.focus_location(xyz, &v);
            ctx.request_repaint();
        }
    }
}
