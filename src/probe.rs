use super::*;
use std::fmt::Write;

#[derive(Debug, PartialEq)]
struct Layer {
    mat: u8,
    bottom: usize,
    top: usize,
}

// A continuous run of identical material is one measurable layer. Interior
// voids remain visible. There is no artificial air layer above the surface.
fn layers(col: &[u8]) -> Vec<Layer> {
    let mut result = vec![];
    let mut top = col.len();
    for run in col.chunk_by(|a, b| a == b).rev() {
        result.push(Layer {
            mat: run[0],
            bottom: top - run.len(),
            top,
        });
        top -= run.len();
    }
    result
}

fn table(v: &Volume, x: usize, y: usize, runs: &[Layer]) -> String {
    let mut out = String::from("X_nm\tY_nm\tmaterial\tbottom_nm\ttop_nm\tthickness_nm\n");
    for a in runs {
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}\t{}",
            v.coordinate(0, x),
            v.coordinate(1, y),
            v.materials.name(a.mat as usize),
            v.coordinate(2, a.bottom),
            v.coordinate(2, a.top),
            v.coordinate(2, a.top - a.bottom)
        );
    }
    out
}

impl Studio {
    pub(super) fn through(&mut self, axis: usize, xyz: [usize; 3]) {
        self.set_line(None);
        self.mode = 0;
        self.slice.axis = axis;
        self.slice.pos = xyz[axis];
        self.slice.cut = true;
        self.review.box_xy = None;
        self.review.marker = Some(xyz);
        self.probe = Some(xyz);
        self.tab = 2;
    }

    pub(super) fn layers_panel(&mut self, ui: &mut Ui) {
        ui.add_space(10.);
        let Some(v) = self
            .view
            .as_ref()
            .filter(|_| !self.pending)
            .map(|w| w.v.clone())
        else {
            ui.label(sub("계산 결과 대기 중"));
            return;
        };
        ui.label(title("수직 적층"));
        ui.label(sub("3D나 단면에서 한 점을 클릭하세요."));
        let Some([x, y, z]) = self
            .probe
            .or(self.review.marker)
            .filter(|a| a[0] < v.w && a[1] < v.d)
        else {
            ui.add_space(12.);
            if button(ui, "현재 단면 중앙 보기", true).clicked() {
                let plane = Plane {
                    s: self.slice,
                    ab: self.ab,
                };
                let (w, h) = plane.size(&v);
                self.probe = Some(plane.xyz(w / 2, h / 2));
                self.review.marker = self.probe;
            }
            return;
        };
        let col = v.col(x, y);
        let runs = layers(col);
        ui.add_space(9.);
        Frame::NONE
            .fill(SOFT)
            .inner_margin(10)
            .corner_radius(9)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(title(format!(
                    "X {}   Y {} nm",
                    v.coordinate(0, x),
                    v.coordinate(1, y)
                )));
                ui.label(sub(format!(
                    "표면 {} nm    ·    {} 구간",
                    v.coordinate(2, col.len()),
                    runs.len()
                )));
            });
        ui.add_space(6.);
        ui.horizontal(|ui| {
            for (name, axis) in [("XZ", 1), ("YZ", 0)] {
                if ui
                    .button(name)
                    .on_hover_text("이 위치를 지나는 단면")
                    .clicked()
                {
                    self.through(axis, [x, y, z]);
                }
            }
            if ui
                .add_enabled(!runs.is_empty(), Button::new("표 복사"))
                .on_hover_text("엑셀에 붙여넣을 수 있는 탭 구분 표")
                .clicked()
            {
                ui.ctx().copy_text(table(&v, x, y, &runs));
                self.message(Ok(format!(
                    "{}개 구간 복사 완료 · 표에 붙여넣으세요",
                    runs.len()
                )));
            }
        });
        ui.add_space(10.);
        ui.label(sub("층을 누르면 해당 높이의 XY를 봅니다."));
        if runs.is_empty() {
            ui.label("빈 영역입니다.");
            return;
        }
        ui.add_space(4.);
        let row_h = 47.;
        let mut scroll = ScrollArea::vertical()
            .id_salt("layer-list")
            .auto_shrink([false, false]);
        if self.reveal_layer {
            if let Some(i) = runs.iter().position(|a| (a.bottom..a.top).contains(&z)) {
                scroll = scroll.vertical_scroll_offset(
                    (i as f32 - 2.).max(0.) * (row_h + ui.spacing().item_spacing.y),
                );
            }
            self.reveal_layer = false;
        }
        scroll.show_rows(ui, row_h, runs.len(), |ui, range| {
            for i in range {
                let a = &runs[i];
                let selected = (a.bottom..a.top).contains(&z);
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let p = ui.painter();
                if selected || resp.hovered() {
                    p.rect_filled(r, 8, if selected { PALE } else { SOFT });
                }
                p.rect_filled(
                    Rect::from_min_size(r.min + vec2(6., 8.), vec2(6., 31.)),
                    3,
                    if a.mat == 0 {
                        LINE
                    } else {
                        v.materials.color(a.mat)
                    },
                );
                txt(
                    p,
                    r.min + vec2(21., 14.),
                    Align2::LEFT_CENTER,
                    if a.mat == 0 {
                        "공극"
                    } else {
                        v.materials.name(a.mat as usize)
                    },
                    13.,
                    true,
                    INK,
                );
                txt(
                    p,
                    r.right_top() + vec2(-6., 14.),
                    Align2::RIGHT_CENTER,
                    format!("{} nm", v.coordinate(2, a.top - a.bottom)),
                    13.,
                    true,
                    if selected { BLUE } else { INK },
                );
                txt(
                    p,
                    r.min + vec2(21., 33.),
                    Align2::LEFT_CENTER,
                    format!(
                        "Z  {} – {} nm",
                        v.coordinate(2, a.bottom),
                        v.coordinate(2, a.top)
                    ),
                    12.,
                    false,
                    MUTED,
                );
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.through(2, [x, y, (a.bottom + a.top) / 2]);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn top_down_runs_include_voids_and_single_cells() {
        assert!(layers(&[]).is_empty());
        assert_eq!(
            layers(&[1, 1, 0, 8, 8, 1]),
            vec![
                Layer {
                    mat: 1,
                    bottom: 5,
                    top: 6
                },
                Layer {
                    mat: 8,
                    bottom: 3,
                    top: 5
                },
                Layer {
                    mat: 0,
                    bottom: 2,
                    top: 3
                },
                Layer {
                    mat: 1,
                    bottom: 0,
                    top: 2
                }
            ]
        );
    }
    #[test]
    fn table_uses_world_origin_and_z_pitch() {
        let p: Project =
            serde_json::from_str(include_str!("../examples/Auto-Canvas.json")).unwrap();
        let p = p.regrid([2.5, 2.5, 0.1]).unwrap();
        let v = Engine::default().run(&p, 2).unwrap();
        let t = table(&v, 15, 18, &layers(v.col(15, 18)));
        assert_eq!(t.lines().nth(1), Some("-37.5\t7.5\tCu\t110\t130\t20"));
        assert_eq!(t.lines().count(), 4);
    }
}
