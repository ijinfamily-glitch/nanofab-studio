use super::*;

#[derive(Clone, Copy)]
pub(super) struct SectionStart {
    cell: [usize; 2],
    overlap: bool,
}

fn pick_endpoint(start: &mut Option<SectionStart>, point: [usize; 2]) -> Option<[usize; 4]> {
    match start {
        None => {
            *start = Some(SectionStart {
                cell: point,
                overlap: false,
            });
            None
        }
        Some(a) if a.cell == point => {
            a.overlap = true;
            None
        }
        Some(_) => {
            let [ax, ay] = start.take().unwrap().cell;
            Some([ax, ay, point[0], point[1]])
        }
    }
}

fn section_coordinates(ui: &mut Ui, v: &Volume, line: &mut [usize; 4]) {
    for (i, point) in line.chunks_exact_mut(2).enumerate() {
        ui.columns(2, |cols| {
            for (axis, ui) in cols.iter_mut().enumerate() {
                let label = [["A · X (nm)", "A · Y (nm)"], ["B · X (nm)", "B · Y (nm)"]][i][axis];
                ui.label(sub(label));
                let origin = v.origin[axis] as f64 / 10.;
                let pitch = crate::grid::ticks(v.pitch[axis]) as f64 / 10.;
                let last = [v.w, v.d][axis] - 1;
                let mut nm = origin + point[axis] as f64 * pitch;
                if ui
                    .add_sized(
                        [ui.available_width(), 26.],
                        DragValue::new(&mut nm)
                            .speed(pitch)
                            .fixed_decimals(1)
                            .range(origin..=origin + last as f64 * pitch)
                            .update_while_editing(false),
                    )
                    .changed()
                {
                    point[axis] = (((nm - origin) / pitch).round() as usize).min(last);
                }
            }
        });
    }
}

impl Studio {
    pub(super) fn set_line(&mut self, line: Option<[usize; 4]>) {
        self.ab = line;
        self.points.clear();
        self.anchor = None;
        self.section_zoom = 1.;
        self.section_pan = Vec2::ZERO;
        if self.mode == 1 {
            self.mode = 0
        }
    }
    pub(super) fn grid_panel(&mut self, ui: &mut Ui) {
        ui.set_width(554.);
        ui.label(title("격자와 관심 영역"));
        let mut auto = self.p.die.auto;
        if ui
            .checkbox(&mut auto, "자동 확장 · 마스크 XY와 공정 높이 Z")
            .changed()
        {
            self.p.set_auto(auto);
        }
        let d = &self.p.die;
        let [px, py, _] = d.axes();
        ui.label(sub(format!(
            "현재 {:.1} × {:.1} nm    ·    {} nm 격자    ·    최대 1조 칸",
            d.w as f32 * px,
            d.d as f32 * py,
            d.label()
        )));
        ui.label(sub(format!(
            "원점 ({}, {}) nm    ·    {} {} nm    ·    Z 상한 {} nm",
            d.offset(0),
            d.offset(1),
            if d.auto {
                "확보 높이"
            } else {
                "고정 높이"
            },
            d.max_z,
            (d.z_limit() * crate::grid::ticks(d.axes()[2])) as f32 / 10.
        )));
        ui.horizontal(|ui| {
            for (i, name) in ["X", "Y", "Z"].into_iter().enumerate() {
                ui.label(name);
                ComboBox::from_id_salt(("pitch", i))
                    .width(79.)
                    .selected_text(format!("{} nm", self.detail[i]))
                    .show_ui(ui, |ui| {
                        for u in crate::grid::UNITS {
                            ui.selectable_value(&mut self.detail[i], u, format!("{u} nm"));
                        }
                    });
            }
            if ui.button("XYZ 동일").clicked() {
                self.detail = [self.detail[0]; 3];
            }
            if ui.button("Z 0.1 nm").clicked() {
                self.detail[2] = 0.1;
            }
        });
        ui.horizontal(|ui| {
            ui.label(sub("빠른 설정"));
            for u in crate::grid::UNITS {
                if ui
                    .selectable_label(self.detail == [u; 3], format!("{u} nm"))
                    .clicked()
                {
                    self.detail = [u; 3];
                }
            }
        });
        ui.separator();
        ui.label(title("ROI · 현재 도면의 칸 번호"));
        ui.horizontal(|ui| {
            for (k, name) in ["X ", "Y ", "폭 ", "깊이 "].into_iter().enumerate() {
                let dim = if k % 2 == 0 { d.w } else { d.d };
                let range = if k < 2 {
                    0..=dim - 2
                } else {
                    2..=dim - self.roi[k - 2]
                };
                ui.add(DragValue::new(&mut self.roi[k]).prefix(name).range(range));
            }
            if ui.button("중앙 ¼").clicked() {
                let (w, h) = ((d.w / 4).max(2), (d.d / 4).max(2));
                self.roi = [(d.w - w) / 2, (d.d - h) / 2, w, h];
            }
            if ui.button("전체").clicked() {
                self.roi = [0, 0, d.w, d.d];
            }
        });
        let [x, y, w, h] = self.roi;
        ui.label(sub(format!(
            "{:.1} × {:.1} nm    ·    자유 단면에서 3D 영역을 지정하면 이곳에 반영됩니다.",
            w as f32 * px,
            h as f32 * py
        )));
        ui.separator();
        ui.label(title("적용 전 예상 사용량"));
        let [a, b, c] = self.detail;
        let full = if a == b && b == c {
            self.p.resampled(a)
        } else {
            self.p.regrid(self.detail)
        };
        let local = if a == b && b == c {
            self.p.region(self.roi, a)
        } else {
            self.p.region_xyz(self.roi, self.detail)
        };
        let mut show = |name: &str, r: &Result<Project, String>| match r {
            Ok(p) => {
                let est = p.estimate();
                let n = est.cells;
                let count = if n == crate::grid::MAX_CELLS {
                    "1조".to_owned()
                } else if n >= 100_000_000 {
                    format!("{:.2}억", n as f64 / 1e8)
                } else if n >= 10000 {
                    format!("{:.1}만", n as f64 / 1e4)
                } else {
                    n.to_string()
                };
                let text = format!(
                    "{name}   {} × {} × {}칸   ·   {count}   ·   약 {:.0} MiB   ·   약 {:.0} ms",
                    p.die.w,
                    p.die.d,
                    n / (p.die.w * p.die.d),
                    est.mib,
                    est.ms.ceil()
                );
                ui.label(RichText::new(text).size(13.).color(if est.pressure {
                    Color32::DARK_RED
                } else {
                    INK
                }));
                if est.risk_16gb {
                    ui.colored_label(
                        Color32::DARK_RED,
                        "조합이 많으면 16 GB 이상 필요할 수 있습니다. ROI를 줄이세요.",
                    );
                } else if est.pressure {
                    ui.colored_label(
                        Color32::DARK_RED,
                        "적층 조합이 많아 한도를 넘을 수 있습니다. ROI 축소를 권장합니다.",
                    );
                }
            }
            Err(e) => {
                ui.colored_label(Color32::DARK_RED, format!("{name}   {e}"));
            }
        };
        show("전체", &full);
        show("ROI", &local);
        ui.label(sub(
            "4스레드 기준 단독 계산 추정치입니다. 렌더링과 기존 캐시는 제외합니다.",
        ));
        ui.label(sub(
            "정밀 비교는 전체 도면을 유지합니다. ROI 계산은 경계 밖 구조의 영향을 제외합니다.",
        ));
        let mut next = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    local.is_ok(),
                    Button::new(RichText::new("정밀 ROI 비교").color(WHITE)).fill(BLUE),
                )
                .clicked()
            {
                self.focus.start(&self.p, [x, y, w, h], self.detail);
                self.grid = false;
                self.run();
            }
            if ui
                .add_enabled(full.is_ok(), Button::new("전체 해상도 적용"))
                .clicked()
            {
                next = full.ok();
            }
            if ui
                .add_enabled(local.is_ok(), Button::new("ROI로 자르기"))
                .on_hover_text("현재 프로젝트를 선택 영역으로 교체합니다. Ctrl+Z로 복원")
                .clicked()
            {
                next = local.ok();
            }
            if ui.button("닫기").clicked() {
                self.grid = false;
            }
        });
        ui.collapsing("도면 크기 직접 편집", |ui| {
            let d = &mut self.p.die;
            ui.horizontal(|ui| {
                ui.label("X 칸");
                ui.add(DragValue::new(&mut d.w).range(2..=10000));
                ui.label("Y 칸");
                ui.add(DragValue::new(&mut d.d).range(2..=10000));
            });
            ui.horizontal(|ui| {
                ui.label(if d.auto {
                    "확보 높이"
                } else {
                    "높이 한도"
                });
                if ui
                    .add_enabled(
                        !d.auto,
                        DragValue::new(&mut d.max_z)
                            .range(1.0..=30000.)
                            .suffix(" nm"),
                    )
                    .changed()
                {
                    let z = d.axes()[2];
                    d.max_z = crate::grid::snap(d.max_z, z).max(z)
                }
            });
        });
        if let Some(p) = next {
            self.grid = false;
            if self.p != p {
                self.probe = None;
                self.grid_state = p.die.clone();
                self.p = p;
                self.focus = Default::default();
                self.cam = Camera::default();
                self.set_line(None);
                self.reference = None;
                self.slice.pos = match self.slice.axis {
                    0 => self.p.die.w / 2,
                    1 => self.p.die.d / 2,
                    _ => 0,
                };
                self.review.dimensions_changed();
                self.view = None;
            }
        }
    }
    pub(super) fn analysis(&mut self, ui: &mut Ui) {
        ui.add_space(5.);
        let Some(v) = self.view.as_ref().map(|ws| ws.v.clone()) else {
            ui.label("계산 결과 대기 중");
            return;
        };
        if self.pending {
            ui.label("계산 중");
            return;
        }
        if ui
            .checkbox(&mut self.smooth, "3D 곡면 음영")
            .on_hover_text("정지 시 표면 보간 · 단면과 계측은 원본 격자 유지 · 반투명 모드 제외")
            .changed()
        {
            if let Some(ws) = self.view.as_mut() {
                ws.frame = None;
            }
        }
        ui.label(title("자유 단면"));
        self.view_tools(ui);
        ui.label(if self.review.box_mode {
            sub("영역의 두 모서리를 찍으세요")
        } else if self.anchor.is_some_and(|a| a.overlap) {
            sub("A와 B가 겹칩니다. B를 다시 찍으세요.").color(WARN)
        } else if self.anchor.is_some() {
            sub("끝점 B를 찍으세요")
        } else {
            sub("평면도에서 시작점 A를 찍으세요")
        });
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 138.), Sense::click());
        let pitch = vec2(v.pitch[0], v.pitch[1]);
        let bounds = vec2(v.w as f32, v.d as f32) * pitch;
        let scale = pitch * (r.size() / bounds).min_elem();
        let map = Rect::from_center_size(r.center(), vec2(v.w as f32, v.d as f32) * scale);
        let p = ui.painter();
        p.rect_filled(r, 6, SOFT);
        let at = |x: usize, y: usize| map.left_bottom() + vec2(x as f32, -(y as f32)) * scale;
        // Sample the uncut top view and merge adjacent pixels of equal material.
        let nx = map.width().ceil().max(1.) as usize;
        let ny = map.height().ceil().max(1.) as usize;
        let point = |x: usize, y: usize| {
            map.left_bottom()
                + vec2(
                    x as f32 / nx as f32 * map.width(),
                    -(y as f32) / ny as f32 * map.height(),
                )
        };
        for y in 0..ny {
            let mut start = 0;
            let mut last = 0;
            for x in 0..=nx {
                let m = if x == nx {
                    0
                } else {
                    v.col(x * v.w / nx, y * v.d / ny)
                        .last()
                        .copied()
                        .unwrap_or(0)
                };
                if m != last {
                    if last != 0 {
                        p.rect_filled(
                            Rect::from_two_pos(point(start, y), point(x, y + 1)),
                            0,
                            v.materials.color(last),
                        );
                    }
                    start = x;
                    last = m;
                }
            }
        }
        if let Some([a, b, x, y]) = self.ab.filter(|_| self.anchor.is_none()) {
            p.line_segment([at(a, b), at(x, y)], Stroke::new(2., INK));
            for (pt, label) in [(at(a, b), "A"), (at(x, y), "B")] {
                p.circle_filled(pt, 7., INK);
                txt(p, pt, Align2::CENTER_CENTER, label, 10., true, WHITE);
            }
        }
        if let Some(([x, y, w, h], _)) = self.focus.target {
            p.rect_stroke(
                Rect::from_two_pos(at(x, y), at(x + w, y + h)),
                0,
                Stroke::new(2., BLUE),
                StrokeKind::Inside,
            );
        }
        if let Some([x, y, x1, y1]) = self.review.box_xy {
            p.rect_stroke(
                Rect::from_two_pos(at(x, y), at(x1, y1)),
                0,
                Stroke::new(2., BLUE),
                StrokeKind::Inside,
            );
        }
        if let Some([a, b]) = self.review.start {
            p.circle_filled(at(a, b), 4., BLUE);
        }
        if let Some(start) = self.anchor {
            let [x, y] = start.cell;
            let pt = at(x, y);
            p.circle(pt, 8., BLUE, Stroke::new(1.5, WHITE));
            txt(p, pt, Align2::CENTER_CENTER, "A", 11., true, WHITE);
        }
        if let Some(pos) = response
            .interact_pointer_pos()
            .filter(|p| map.contains(*p) && response.clicked())
        {
            let x = (((pos.x - map.left()) / scale.x).floor() as usize).min(v.w - 1);
            let y = (((map.bottom() - pos.y) / scale.y).floor() as usize).min(v.d - 1);
            if self.review.box_mode {
                if let Some([a, b]) = self.review.start.take() {
                    self.review.box_xy = Some([a.min(x), b.min(y), a.max(x) + 1, b.max(y) + 1]);
                    self.cam = Camera::default();
                    self.review.box_mode = false;
                    self.slice.cut = false;
                } else {
                    self.review.start = Some([x, y]);
                }
            } else {
                if let Some(line) = pick_endpoint(&mut self.anchor, [x, y]) {
                    self.set_line(Some(line));
                }
                ui.ctx().request_repaint();
            }
        }
        if let Some(mut line) = self.ab.filter(|_| self.anchor.is_none()) {
            section_coordinates(ui, &v, &mut line);
            if line[..2] == line[2..] {
                self.message(Err("A와 B가 겹칩니다. 좌표를 다르게 입력하세요.".into()));
                line = self.ab.unwrap();
            } else if Some(line) != self.ab {
                self.set_line(Some(line))
            }
            if ui.link("A와 B 바꾸기 · 반대쪽 절단").clicked() {
                self.set_line(Some([line[2], line[3], line[0], line[1]]));
            }
            if ui.link("직교 단면 복원").clicked() {
                self.set_line(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_endpoints_keep_a_and_allow_retrying_b() {
        let mut start = None;
        assert_eq!(pick_endpoint(&mut start, [3, 4]), None);
        assert!(!start.unwrap().overlap);
        for _ in 0..2 {
            assert_eq!(pick_endpoint(&mut start, [3, 4]), None);
            assert!(start.unwrap().overlap);
            assert_eq!(start.unwrap().cell, [3, 4]);
        }
        assert_eq!(pick_endpoint(&mut start, [3, 9]), Some([3, 4, 3, 9]));
        assert!(start.is_none());
    }

    #[test]
    fn distinct_endpoints_complete_a_section_and_reset_the_next_pick() {
        let mut start = None;
        for [ax, ay, bx, by] in [[0, 0, 8, 3], [7, 6, 0, 6], [1, 9, 1, 8]] {
            assert!(pick_endpoint(&mut start, [ax, ay]).is_none());
            assert_eq!(start.unwrap().cell, [ax, ay]);
            assert_eq!(pick_endpoint(&mut start, [bx, by]), Some([ax, ay, bx, by]));
            assert!(start.is_none());
        }
    }

    #[test]
    fn endpoint_fields_show_named_world_coordinates_in_nm() {
        let ctx = Context::default();
        style(&ctx);
        let v = Volume::new(&Die {
            w: 32,
            d: 32,
            unit: 0.5,
            pitch: Some([0.5, 2.5, 1.]),
            origin: [-40, 70],
            ..Default::default()
        });
        let mut line = [2, 3, 14, 5];
        let out = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| section_coordinates(ui, &v, &mut line));
        });
        let strings: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|shape| {
                if let Shape::Text(t) = &shape.shape {
                    Some(t.galley.text().replace('−', "-"))
                } else {
                    None
                }
            })
            .collect();
        for label in [
            "A · X (nm)",
            "A · Y (nm)",
            "B · X (nm)",
            "B · Y (nm)",
            "-3.0",
            "14.5",
            "3.0",
            "19.5",
        ] {
            assert!(
                strings.iter().any(|s| s == label),
                "missing {label} in {strings:?}"
            );
        }
        assert_eq!(line, [2, 3, 14, 5]);
    }
}
