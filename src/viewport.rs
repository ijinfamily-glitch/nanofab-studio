use super::*;
use std::f32::consts::{FRAC_PI_2, PI};

fn cube(ui: &mut Ui, r: Rect, frame: &render::Frame, cam: &mut Camera) {
    let center = r.right_top() + vec2(-47., 46.);
    let axes = [0, 1, 2].map(|i| frame.proj.direction(i));
    let side = |i: usize| vec2(axes[i][0], axes[i][1]) * 20.;
    let p = ui.painter();
    let mouse = ui.input(|i| i.pointer.hover_pos());
    let hit = ui
        .interact(
            Rect::from_center_size(center, Vec2::splat(72.)),
            ui.id().with("cube"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("면을 눌러 정렬 · 더블클릭으로 기본 시점");
    for i in 0..3 {
        let sign = axes[i][2].signum();
        if axes[i][2].abs() < 0.01 {
            continue;
        }
        let c = center + side(i) * sign;
        let (a, b) = (side((i + 1) % 3), side((i + 2) % 3));
        let points = vec![c + a + b, c - a + b, c - a - b, c + a - b];
        let hover = hit.hovered()
            && mouse.is_some_and(|pos| {
                let q = pos - c;
                let det = a.x * b.y - a.y * b.x;
                (q.x * b.y - q.y * b.x).abs() <= det.abs()
                    && (a.x * q.y - a.y * q.x).abs() <= det.abs()
            });
        p.add(Shape::convex_polygon(
            points,
            if hover { PALE } else { [LINE, SOFT, WHITE][i] },
            Stroke::new(1., if hover { BLUE } else { MUTED }),
        ));
        if axes[i][2].abs() > 0.33 {
            txt(
                p,
                c,
                Align2::CENTER_CENTER,
                if sign > 0. {
                    ["우", "뒤", "위"][i]
                } else {
                    ["좌", "앞", "아래"][i]
                },
                10.,
                true,
                if hover { BLUE } else { INK },
            );
        }
        if hover && hit.clicked() {
            (cam.az, cam.el) = match i {
                0 => (sign * FRAC_PI_2, 0.),
                1 => (if sign > 0. { PI } else { 0. }, 0.),
                _ => (0., sign * FRAC_PI_2),
            };
        }
    }
    if hit.double_clicked() {
        *cam = Camera::default();
    }
}
impl Studio {
    pub(super) fn gizmos(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        frame: &render::Frame,
        v: &Volume,
        part: usize,
    ) {
        if r.width() < 218. || r.height() < 165. {
            return;
        }
        cube(ui, r, frame, &mut self.cam);
        if part == 3 {
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(r.min + vec2(10., 55.), vec2(184., 28.))),
                |ui| {
                    Frame::NONE
                        .fill(WHITE)
                        .inner_margin(5)
                        .corner_radius(6)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (name, col) in [
                                    ("추가", [0, 154, 112]),
                                    ("제거", [217, 55, 88]),
                                    ("치환", [199, 114, 16]),
                                ] {
                                    ui.colored_label(
                                        Color32::from_rgb(col[0], col[1], col[2]),
                                        name,
                                    );
                                }
                            });
                        });
                },
            );
            return;
        }
        if part != 0 {
            return;
        }
        let project = |q: [f32; 3]| {
            let a = frame.proj.project(q);
            r.min + vec2(a[0] / frame.w as f32, a[1] / frame.h as f32) * r.size()
        };
        let dims = self.slice.dims(v);
        let k = self.slice.axis;
        if self.slice.cut && self.ab.is_none() && dims[k] > 1 {
            let mut a = [0., 0., v.height() as f32];
            a[k] = 0.;
            let mut b = a;
            b[k] = dims[k] as f32;
            let d = project(b) - project(a);
            let mid = r
                .shrink2(vec2(24., 28.))
                .clamp(project(a) + d * ((self.slice.pos + 1) as f32 / dims[k] as f32));
            let id = ui.id().with("cut-plane");
            let grip = ui
                .interact(
                    Rect::from_center_size(mid, vec2(38., 25.)),
                    id,
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text("드래그로 절단면 이동");
            let paint = ui.painter();
            let dir = if d.length() > 18. {
                d
            } else if k == 2 {
                vec2(0., -r.height())
            } else {
                vec2(r.width(), 0.)
            };
            if grip.hovered() || grip.dragged() {
                paint.add(Shape::dashed_line(
                    &[project(a), project(b)],
                    Stroke::new(1.5, BLUE),
                    5.,
                    4.,
                ));
            }
            paint.rect(
                grip.rect,
                9,
                if grip.dragged() { PALE } else { WHITE },
                Stroke::new(1., BLUE),
                StrokeKind::Inside,
            );
            txt(
                paint,
                mid,
                Align2::CENTER_CENTER,
                ["↔ X", "↔ Y", "↕ Z"][k],
                11.,
                true,
                BLUE,
            );
            if grip.drag_started() {
                ui.data_mut(|m| m.insert_temp(id, self.slice.pos as f32));
            }
            if grip.dragged() {
                let delta = grip.drag_delta().dot(dir) / dir.length_sq() * dims[k] as f32;
                let val = ui.data_mut(|m| {
                    let val = m.get_temp_mut_or_insert_with(id, || self.slice.pos as f32);
                    *val = (*val + delta).clamp(0., (dims[k] - 1) as f32);
                    *val
                });
                self.slice.pos = val.round() as usize;
                ui.ctx().request_repaint();
            }
        }
        let Some(xyz) = self
            .review
            .marker
            .or(self.probe)
            .filter(|a| (0..3).all(|k| a[k] < dims[k]))
        else {
            return;
        };
        let [x, y, z] = xyz;
        let m = v.at(x, y, z);
        let pivot = xyz.map(|n| n as f32 + 0.5);
        let center = project(pivot);
        let yz = k == 0;
        let (i, j) = if yz { (y, x) } else { (x, y) };
        let plane = Plane {
            s: Slice {
                axis: usize::from(!yz),
                pos: j,
                ..self.slice
            },
            ab: None,
        };
        let (_, width, thickness) = plane.span(v, i, z);
        let text = if let Some(h) = crate::inspect::opening_axis(v, i, j, yz) {
            format!("바닥 CD {:.1}  ·  깊이 {:.1} nm", h.cd[2], h.depth)
        } else {
            format!(
                "{}  ·  폭 {width:.1}  ·  두께 {thickness:.1} nm",
                v.materials.name(m as usize)
            )
        };
        let width = (r.width() - 24.).min(282.);
        let pos = r
            .shrink2(vec2(width * 0.5 + 7., 48.))
            .clamp(center + vec2(0., if center.y > r.center().y { -81. } else { 81. }));
        line(ui.painter(), center, pos, BLUE);
        let label = Rect::from_center_size(pos, vec2(width, 69.));
        ui.painter()
            .rect(label, 10, WHITE, Stroke::new(1., LINE), StrokeKind::Inside);
        ui.scope_builder(
            UiBuilder::new().max_rect(label.shrink2(vec2(9., 6.))),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(5., 4.);
                ui.spacing_mut().button_padding.x = 5.;
                ui.add(Label::new(sub(text).color(INK)).truncate());
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            m != 0,
                            Button::new(if self.slice.hidden == 0 {
                                "재료만"
                            } else {
                                "전체"
                            }),
                        )
                        .clicked()
                    {
                        self.slice.hidden = if self.slice.hidden == 0 { !(1 << m) } else { 0 };
                    }
                    if ui
                        .selectable_label(self.cam.pivot.is_some(), "회전 중심")
                        .clicked()
                    {
                        self.cam.pivot = if self.cam.pivot == Some(pivot) {
                            None
                        } else {
                            Some(pivot)
                        };
                        self.cam.pan = [0.; 2];
                    }
                    if ui.small_button("이력").clicked() {
                        self.lab.open = true;
                        self.lab.tab = 6;
                    }
                    if ui.small_button("닫기").clicked() {
                        self.probe = None;
                        self.review.marker = None;
                    }
                });
            },
        );
    }
}
