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
        ui.set_width(432.);
        ui.label(title("격자와 관심 영역"));
        ui.label(sub(
            "해상도를 바꿀 때 도면과 마스크의 실제 크기를 유지합니다.",
        ));
        let d = &self.p.die;
        ui.horizontal(|ui| {
            for unit in [0.5, 1., 2.5, 5.] {
                ui.selectable_value(&mut self.detail, unit, format!("{unit} nm"));
            }
        });
        ui.label(format!(
            "현재 {} × {} nm   ·   {} nm / 칸",
            d.w as f32 * d.unit,
            d.d as f32 * d.unit,
            d.unit
        ));
        ui.separator();
        ui.label(title("ROI · 현재 격자 칸 단위"));
        ui.horizontal(|ui| {
            for (k, name) in ["X ", "Y ", "폭 ", "깊이 "].into_iter().enumerate() {
                let min = if k < 2 { 0 } else { 2 };
                let max = if k % 2 == 0 { d.w } else { d.d };
                ui.add(
                    DragValue::new(&mut self.roi[k])
                        .prefix(name)
                        .range(min..=max),
                );
            }
        });
        let [x, y, w, h] = self.roi;
        ui.label(sub(format!(
            "{} × {} nm  ·  바깥쪽 형상의 영향을 제외하고 다시 계산합니다.",
            w as f32 * d.unit,
            h as f32 * d.unit
        )));
        ui.label(sub(
            "ROI 적용은 현재 편집본에 반영되며 Ctrl+Z로 복원할 수 있습니다.",
        ));
        let mut next = None;
        ui.horizontal(|ui| {
            if button(ui, "전체 해상도 적용", true).clicked() {
                next = Some(self.p.resampled(self.detail))
            }
            if button(ui, "ROI만 계산", false).clicked() {
                next = Some(self.p.region([x, y, w, h], self.detail))
            }
            if button(ui, "닫기", false).clicked() {
                self.grid = false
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
                ui.label("높이 한도");
                if ui
                    .add(
                        DragValue::new(&mut d.max_z)
                            .range(100.0..=10000.)
                            .suffix(" nm"),
                    )
                    .changed()
                {
                    d.max_z = (d.max_z / d.unit).round() * d.unit
                }
            });
        });
        if let Some(result) = next {
            match result {
                Ok(p) => {
                    self.p = p;
                    self.grid = false;
                    self.cam = Camera::default();
                    self.set_line(None);
                    self.reference = None;
                    self.slice.pos = match self.slice.axis {
                        0 => self.p.die.w / 2,
                        1 => self.p.die.d / 2,
                        _ => 0,
                    };
                    self.view = None;
                }
                Err(e) => self.message(Err(e)),
            }
        }
    }
    pub(super) fn analysis(&mut self, ui: &mut Ui) {
        ui.add_space(5.);
        ui.label(title("자유 단면"));
        let Some(v) = self.view.as_ref().map(|ws| ws.v.clone()) else {
            ui.label("계산 결과 대기 중");
            return;
        };
        if self.pending {
            ui.label("계산 중");
            return;
        }
        ui.label(sub(if self.anchor.is_none() {
            "평면도에서 시작점 A를 찍으세요"
        } else {
            "끝점 B를 찍으세요"
        }));
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 138.), Sense::click());
        let scale = (r.width() / v.w as f32).min(r.height() / v.d as f32);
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
                            color(last),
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
        if let Some([a, b]) = self.anchor {
            p.circle_filled(at(a, b), 4., WHITE);
        }
        if let Some(pos) = response
            .interact_pointer_pos()
            .filter(|p| map.contains(*p) && response.clicked())
        {
            let x = (((pos.x - map.left()) / scale).floor() as usize).min(v.w - 1);
            let y = (((map.bottom() - pos.y) / scale).floor() as usize).min(v.d - 1);
            if let Some([a, b]) = self.anchor {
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
                self.reference = None;
            }
        } else if button(ui, "현재 단계를 기준으로 고정", false).clicked() {
            self.reference = Some((v.clone(), self.p.steps[self.index].name.clone()));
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
                self.report.clear()
            }
            ui.horizontal(|ui| {
                ui.label("목표 바닥 Z");
                if ui
                    .add(
                        DragValue::new(&mut self.target)
                            .speed(v.unit)
                            .range(0.0..=self.p.die.max_z)
                            .suffix(" nm"),
                    )
                    .changed()
                {
                    self.report.clear()
                }
            });
            if button(ui, "마스크 중심 검사", true).clicked() {
                self.report.clear();
                let mask = &self.p.masks[self.inspection_mask];
                let sites = mask
                    .circles
                    .iter()
                    .map(|&[x, y, _]| (x, y))
                    .chain(
                        mask.rects
                            .iter()
                            .map(|&[x, y, a, b]| ((x + a) as f32 / 2., (y + b) as f32 / 2.)),
                    )
                    .chain(mask.paths.iter().filter(|a| a.width == 0.).map(|path| {
                        let [l, b, r, t] = path.bounds();
                        ((l + r) * 0.5, (b + t) * 0.5)
                    }));
                let (mut blocked, mut over, mut total) = (0, 0, 0);
                for (x, y) in sites {
                    if x < 0. || y < 0. || x >= v.w as f32 || y >= v.d as f32 {
                        continue;
                    }
                    total += 1;
                    let (x, y) = (x as usize, y as usize);
                    if let Some(h) = inspect::opening(&v, x, y) {
                        if h.floor > self.target + 0.001 {
                            blocked += 1
                        } else if h.floor < self.target - 0.001 {
                            over += 1
                        }
                        if total == 1 {
                            let [a, b, c] = h.cd;
                            self.report.push(format!(
                                "첫 위치 X {} · Y {} nm",
                                x as f32 * v.unit,
                                y as f32 * v.unit
                            ));
                            self.report.push(format!("상·중·하 CD  {a} / {b} / {c} nm"));
                            self.report
                                .push(format!("깊이 {} nm · 측벽 {:.1}°", h.depth, h.angle));
                        }
                    } else {
                        blocked += 1
                    }
                }
                self.report.insert(
                    0,
                    format!("{total}곳 · 미개구/미달 {blocked} · 과식각 {over}"),
                );
            }
        }
        if button(ui, "3D 공극 · Seam 검사", false).clicked() {
            self.report = vec![match crate::compressed::voids(&v) {
                Ok((n, thin)) => format!(
                    "밀폐 공극 {:.2} nm³ · 1칸 틈 {thin}셀",
                    n as f64 * (v.unit as f64).powi(3)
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
