use super::*;
use crate::inspect;

impl Studio {
    pub(super) fn set_line(&mut self, line: Option<[usize; 4]>) {
        self.ab = line;
        self.report.clear();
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
            "{:.1} × {:.1} nm    ·    구조 분석에서 3D 영역을 지정하면 이곳에 반영됩니다.",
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
        ui.label(title("검사와 계측"));
        let Some(v) = self.view.as_ref().map(|ws| ws.v.clone()) else {
            ui.label("계산 결과 대기 중");
            return;
        };
        if self.pending {
            ui.label("계산 중");
            return;
        }
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 6.) / 2.;
            if ui
                .add_enabled(
                    self.p.steps.iter().any(|s| s.mask >= 0 && !s.off),
                    Button::new("공정 마진").min_size(vec2(w, 30.)).fill(PALE),
                )
                .clicked()
            {
                self.margins = Some(margins::Margins::new(&self.p, self.index));
            }
            if ui
                .add_sized([w, 30.], Button::new("SEM 대조").fill(PALE))
                .clicked()
            {
                self.cal = Some(calibrate::Overlay::new(self, &v));
            }
        });
        if ui
            .checkbox(&mut self.smooth, "3D 곡면 음영")
            .on_hover_text("정지 시 표면 보간 · 단면과 계측은 원본 격자 유지 · 반투명 모드 제외")
            .changed()
        {
            if let Some(ws) = self.view.as_mut() {
                ws.frame = None;
            }
        }
        self.metrics(ui, &v);
        if self.review.integrated {
            self.finding_ui(ui, &v);
        }
        ui.separator();
        ui.label(title("자유 단면"));
        self.view_tools(ui, &v);
        ui.label(sub(if self.review.box_mode {
            "영역의 두 모서리를 찍으세요"
        } else if self.anchor.is_none() {
            "평면도에서 시작점 A를 찍으세요"
        } else {
            "끝점 B를 찍으세요"
        }));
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
        if let Some([a, b, x, y]) = self.ab {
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
        if let Some([a, b]) = self.anchor {
            p.circle_filled(at(a, b), 4., WHITE);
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
            } else if let Some([a, b]) = self.anchor {
                if [a, b] != [x, y] {
                    self.set_line(Some([a, b, x, y]))
                }
            } else {
                self.anchor = Some([x, y])
            }
        }
        if let Some(mut line) = self.ab {
            ui.horizontal(|ui| {
                for (k, label) in ["Ax", "Ay", "Bx", "By"].iter().enumerate() {
                    ui.add(
                        DragValue::new(&mut line[k])
                            .range(0..=if k % 2 == 0 { v.w - 1 } else { v.d - 1 }),
                    )
                    .on_hover_text(*label);
                }
            });
            if line[..2] != line[2..] && Some(line) != self.ab {
                self.set_line(Some(line))
            }
            if ui.link("A와 B 바꾸기 · 반대쪽 절단").clicked() {
                self.set_line(Some([line[2], line[3], line[0], line[1]]));
            }
            if ui.link("직교 단면 복원").clicked() {
                self.set_line(None)
            }
        }
        ui.separator();
        ui.label(title("공정 전후 비교"));
        if let Some((_, name)) = &self.reference {
            ui.label(sub(format!("기준 · {name}")));
            ui.label(sub("녹색 추가   빨강 제거   주황 재료 변경"));
            if button(ui, "비교 종료", false).clicked() {
                if self.sequence.mode == 2 {
                    self.sequence.mode = 0;
                }
                self.reference = None;
            }
        } else if button(ui, "현재 단계를 기준으로 고정", false).clicked() {
            self.reference = Some((v.clone(), self.p.steps[self.end()].name.clone()));
            if self.mode == 1 {
                self.mode = 0
            }
        }
        ui.separator();
        ui.label(title("홀 계측과 검사"));
        if !self.p.masks.is_empty() {
            self.inspection_mask = self.inspection_mask.min(self.p.masks.len() - 1);
            let prev = self.inspection_mask;
            ComboBox::from_id_salt("sites")
                .width(ui.available_width() - 5.)
                .selected_text(&self.p.masks[self.inspection_mask].name)
                .show_ui(ui, |ui| {
                    for (i, m) in self.p.masks.iter().enumerate() {
                        ui.selectable_value(&mut self.inspection_mask, i, &m.name);
                    }
                });
            if prev != self.inspection_mask {
                self.review.clear();
                self.report.clear()
            }
            ui.horizontal(|ui| {
                ui.label("목표 바닥 Z");
                if ui
                    .add(
                        DragValue::new(&mut self.target)
                            .speed(v.unit)
                            .range(0.0..=self.p.die.z_limit() as f32 * self.p.die.axes()[2])
                            .suffix(" nm"),
                    )
                    .changed()
                {
                    self.review.clear();
                    self.report.clear()
                }
            });
            if button(ui, "마스크 중심 검사", true).clicked() {
                self.report.clear();
                let mask = &self.p.masks[self.inspection_mask];
                self.review.clear();
                match crate::audit::holes(&v, mask, self.target) {
                    Ok(rows) => self.review.findings = rows,
                    Err(e) => self.report.push(e),
                }
            }
        }
        if !self.review.integrated {
            self.finding_ui(ui, &v);
        }
        self.electrical(ui, &v);
        if button(ui, "3D 공극 · Seam 검사", false).clicked() {
            self.report = vec![match crate::compressed::voids(&v) {
                Ok((n, thin)) => format!(
                    "밀폐 공극 {:.2} nm³ · 1칸 틈 {thin}셀",
                    n as f64 * v.pitch.map(f64::from).iter().product::<f64>()
                ),
                Err(e) => e,
            }];
        }
        if button(ui, "두 점 사이 금속 연결 검사", false).clicked() {
            let plane = Plane {
                s: self.slice,
                ab: self.ab,
            };
            self.report = vec![if self.points.len() == 2 {
                let [a, b] = self.point_cells.map(|[x, y]| plane.xyz(x, y));
                match inspect::connected(&v, a, b) {
                    Ok(true) => "금속 연결 · 별도 배선이면 단락 의심".into(),
                    Ok(false) => "금속 경로 없음".into(),
                    Err(e) => e,
                }
            } else {
                "단면에서 두 금속 내부를 찍으세요".into()
            }];
        }
        for msg in &self.report {
            ui.label(RichText::new(msg).color(BLUE).size(12.));
        }
    }
}
