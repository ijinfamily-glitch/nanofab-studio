use super::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

struct Background {
    source: Weak<Volume>,
    z: Option<usize>,
    texture: TextureHandle,
}
pub(super) struct LayoutTools {
    pub tab: usize,
    pub size: Vec2,
    pub offset: f32,
    pub last: Option<Rect>,
    pub clone_drag: bool,
    pub final_view: bool,
    pub process: Option<Step>,
    angle: f32,
    pub diameter: f32,
    margin: f32,
    alpha: f32,
    plane: bool,
    z: usize,
    mat: u8,
    layers: BTreeMap<usize, Color32>,
    cd: f32,
    gap: f32,
    landing: bool,
    enclosure: f32,
    audit: Checks,
    bg: Option<Background>,
}
impl LayoutTools {
    pub fn new(unit: f32) -> Self {
        let cd = (20. / unit).round().max(1.);
        Self {
            tab: 0,
            size: Vec2::splat(cd),
            offset: 0.,
            last: None,
            clone_drag: false,
            final_view: false,
            process: None,
            angle: 45.,
            diameter: cd,
            margin: 0.,
            alpha: 0.52,
            plane: false,
            z: 0,
            mat: 2,
            layers: Default::default(),
            cd: 1.,
            gap: 1.,
            landing: false,
            enclosure: 0.,
            audit: Default::default(),
            bg: None,
        }
    }
    pub fn slice(&self) -> Option<usize> {
        self.plane.then_some(self.z)
    }
}

fn grid(v: &Volume, d: &Die) -> (Vec2, Vec2) {
    let start = vec2(
        (v.origin[0] - d.origin[0]) as f32,
        (v.origin[1] - d.origin[1]) as f32,
    ) / (10. * d.unit);
    (
        start.round(),
        (vec2(v.pitch[0], v.pitch[1]) / d.unit).round(),
    )
}
fn material(v: &Volume, x: usize, y: usize, z: Option<usize>) -> u8 {
    z.map_or_else(
        || v.col(x, y).last().copied().unwrap_or(0),
        |k| v.at(x, y, k),
    )
}
// Merge equal horizontal spans on consecutive rows, keeping simulation cell edges exact.
fn extract(v: &Volume, d: &Die, z: Option<usize>, mat: u8) -> Result<Vec<Item>, String> {
    let (start, stride) = grid(v, d);
    let mut shapes: Vec<Item> = vec![];
    let mut last = BTreeMap::new();
    for y in 0..v.d {
        let mut row = BTreeMap::new();
        let mut x = 0;
        while x < v.w {
            if material(v, x, y, z) != mat {
                x += 1;
                continue;
            }
            let a = x;
            while x < v.w && material(v, x, y, z) == mat {
                x += 1
            }
            let end = start + stride * vec2(x as f32, (y + 1) as f32);
            let index = if let Some(&k) = last.get(&(a, x)) {
                if let Item::Box(r) = &mut shapes[k] {
                    r.max.y = end.y;
                }
                k
            } else {
                if shapes.len() == 4096 {
                    return Err("추출 도형이 4,096개를 넘습니다. 다른 높이를 선택하세요".into());
                }
                let begin = start + stride * vec2(a as f32, y as f32);
                shapes.push(Item::Box(Rect::from_min_max(
                    begin.to_pos2(),
                    end.to_pos2(),
                )));
                shapes.len() - 1
            };
            row.insert((a, x), index);
        }
        last = row;
    }
    if shapes.is_empty() {
        return Err("이 높이에서 선택한 재료를 찾지 못했습니다".into());
    }
    Ok(shapes)
}

impl Editor {
    pub(super) fn underlay(&mut self, p: &Painter, map: Map, d: &Die) {
        let t = &mut self.tools;
        if let Some(v) = self.live.before.as_ref().filter(|_| t.alpha > 0.) {
            let z = t.slice();
            if t.bg
                .as_ref()
                .is_none_or(|b| b.z != z || b.source.as_ptr() != Arc::as_ptr(v))
            {
                let size = [v.w.min(1536), v.d.min(1536)];
                let mut pixels = Vec::with_capacity(size[0] * size[1]);
                let peak = v.height().max(1) as f32;
                for j in (0..size[1]).rev() {
                    let y = j * v.d / size[1];
                    for i in 0..size[0] {
                        let x = i * v.w / size[0];
                        let id = material(v, x, y, z);
                        let shade = if z.is_some() {
                            1.
                        } else {
                            0.57 + 0.43 * v.col(x, y).len() as f32 / peak
                        };
                        pixels.push(if id == 0 {
                            Color32::TRANSPARENT
                        } else {
                            let [r, g, b] = v.materials.rgb(id).map(|c| (c as f32 * shade) as u8);
                            Color32::from_rgb(r, g, b)
                        });
                    }
                }
                let texture = p.ctx().load_texture(
                    "mask-surface",
                    ColorImage { size, pixels },
                    TextureOptions::NEAREST,
                );
                t.bg = Some(Background {
                    source: Arc::downgrade(v),
                    z,
                    texture,
                });
            }
            let (start, stride) = grid(v, d);
            let r = Rect::from_min_size(start.to_pos2(), stride * vec2(v.w as f32, v.d as f32));
            p.image(
                t.bg.as_ref().unwrap().texture.id(),
                map.rect(r),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                WHITE.gamma_multiply(t.alpha),
            );
        }
        for (&idx, &color) in &self.tools.layers {
            if idx == self.index || self.ghost == Some(idx) {
                continue;
            }
            let mask;
            let draw = if let Some(a) = self.draft(idx) {
                a
            } else {
                mask = Drawing::read(&self.masks[idx]);
                &mask
            };
            for item in &draw.items {
                paint_tinted(p, item, map, false, color.gamma_multiply(0.28), color);
            }
        }
    }
    pub(super) fn layers(&mut self, ui: &mut Ui, d: &Die) {
        ui.label(title("하부 구조 · 공정 직전"));
        let Some(v) = self.live.before.clone() else {
            ui.label(sub("구조 계산 중…"));
            return;
        };
        let t = &mut self.tools;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut t.plane, false, "표면");
            if ui.selectable_value(&mut t.plane, true, "XY 단면").clicked() {
                t.z = v.height().saturating_sub(1);
            }
        });
        if t.plane {
            t.z = t.z.min(v.height().saturating_sub(1));
            let mut z = v.coordinate(2, t.z);
            if ui
                .add(
                    Slider::new(&mut z, 0.0..=v.coordinate(2, v.height().saturating_sub(1)))
                        .step_by(v.pitch[2] as f64)
                        .suffix(" nm"),
                )
                .changed()
            {
                t.z = (z / v.pitch[2]).round() as usize;
            }
        }
        ui.add(Slider::new(&mut t.alpha, 0.0..=1.).text("불투명도"));
        ui.checkbox(&mut self.options.align, "경계·중심 스냅");
        ui.separator();
        ui.label(title("재료 영역 가져오기"));
        metrics::choose(ui, &v.materials, "from-surface", &mut t.mat, 203.);
        let z = t.slice();
        let mat = t.mat;
        if ui
            .button("현재 마스크에 도형 추가")
            .on_hover_text("선택한 재료의 영역을 사각형으로 합쳐 가져옵니다")
            .clicked()
        {
            self.edit(|a| a.insert(extract(&v, d, z, mat)?, d));
            self.tool = Tool::Select;
        }
        ui.separator();
        ui.label(title("참조 마스크 · 읽기 전용"));
        ui.label(sub("색상과 표시 여부를 개별 지정"));
        for (idx, m) in self.masks.iter().enumerate() {
            if idx == self.index {
                continue;
            }
            ui.horizontal(|ui| {
                let mut show = self.tools.layers.contains_key(&idx);
                if ui.checkbox(&mut show, "").changed() {
                    if show {
                        self.tools.layers.insert(
                            idx,
                            [
                                Color32::from_rgb(20, 163, 129),
                                Color32::from_rgb(201, 100, 33),
                                Color32::from_rgb(148, 85, 197),
                            ][idx % 3],
                        );
                    } else {
                        self.tools.layers.remove(&idx);
                    }
                }
                if let Some(c) = self.tools.layers.get_mut(&idx) {
                    ui.color_edit_button_srgba(c);
                }
                ui.add(Label::new(&m.name).truncate());
            });
        }
    }
    pub(super) fn process_panel(&mut self, ui: &mut Ui, p: &Project, step: usize) {
        ui.label(title(format!(
            "{}단계  ·  {}",
            step + 1,
            label(&p.steps[step].op)
        )));
        if step + 1 < p.steps.len()
            && ui
                .checkbox(&mut self.tools.final_view, "마지막 공정까지 미리보기")
                .changed()
        {
            self.live = Default::default();
            self.live.follow = self.tools.final_view.then_some(step);
        }
        let s = self.tools.process.as_mut().unwrap();
        if ui.button("공정 조건 복원").clicked() {
            *s = p.steps[step].clone();
        }
        ui.add(
            TextEdit::singleline(&mut s.name)
                .char_limit(50)
                .desired_width(207.),
        );
        s.mask = self.index as i32;
        ui.checkbox(&mut s.invert, "마스크 반전");
        ui.separator();
        conditions::basic(
            ui,
            &p.materials,
            s,
            p.die.axes()[2],
            self.live
                .before
                .as_ref()
                .map(|v| v.coordinate(2, v.height())),
        );
        conditions::advanced(ui, &p.materials, s);
    }
    pub(super) fn stamp(&self, q: Pos2, d: &Die) -> Option<Item> {
        let size = self.tools.size;
        match self.tool {
            Tool::Circle => Some(Item::Circle(q, size.x * 0.5)),
            Tool::Box | Tool::Oval => {
                let a = if self.tool == Tool::Box {
                    (q - size * 0.5).round()
                } else {
                    q - size * 0.5
                };
                make(self.tool, a, a + size, d)
            }
            _ => None,
        }
    }
    pub(super) fn dimensions(&mut self, ui: &mut Ui, d: &Die) {
        let max = edit_bounds(d).size().max_elem();
        if matches!(self.tool, Tool::Circle | Tool::Box | Tool::Oval) {
            ui.label(title("클릭 배치  ·  nm"));
            ui.horizontal(|ui| {
                let circle = self.tool == Tool::Circle;
                nm(
                    ui,
                    if circle { "지름" } else { "폭" },
                    &mut self.tools.size.x,
                    d.unit,
                    1.,
                    max,
                );
                if !circle {
                    nm(ui, "높이", &mut self.tools.size.y, d.unit, 1., max);
                }
            });
            ui.label(sub("클릭으로 반복 배치 · 드래그로 직접 그리기"));
            ui.separator();
        }
        let a = &self.drawing;
        if a.selected.len() > 1
            && a.selected
                .iter()
                .all(|&i| matches!(a.items[i], Item::Circle(..)))
        {
            ui.horizontal(|ui| {
                nm(ui, "지름 nm", &mut self.tools.diameter, d.unit, 1., max);
                if ui.button("일괄 적용").clicked() {
                    let r = self.tools.diameter * 0.5;
                    self.edit(|a| {
                        for &i in &a.selected {
                            if let Item::Circle(_, radius) = &mut a.items[i] {
                                *radius = r
                            }
                            if !a.items[i].valid(d) {
                                return Err("지름이 도면을 벗어납니다".into());
                            }
                        }
                        Ok(())
                    });
                }
            });
        }
    }
    pub(super) fn rotate(&mut self, ui: &mut Ui, d: &Die) {
        if self.drawing.selected.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.add(
                DragValue::new(&mut self.tools.angle)
                    .range(-360.0..=360.)
                    .suffix("°"),
            );
            if ui
                .button("중심 회전")
                .on_hover_text("사각형은 다각형으로 변환합니다")
                .clicked()
            {
                let (sin, cos) = self.tools.angle.to_radians().sin_cos();
                self.edit(|a| {
                    let center = a.bounds().unwrap().center();
                    for &k in &a.selected {
                        let item = &mut a.items[k];
                        if let Item::Box(r) = item {
                            *item = Item::Path(Outline {
                                points: corners(*r).into_iter().map(Into::into).collect(),
                                width: 0.,
                            });
                        }
                        item.map(|p| {
                            let v = p - center;
                            center + vec2(cos * v.x - sin * v.y, sin * v.x + cos * v.y)
                        });
                        if !item.valid(d) {
                            return Err("회전 범위가 도면을 벗어납니다".into());
                        }
                    }
                    Ok(())
                });
            }
        });
    }
    pub(super) fn array_controls(&mut self, ui: &mut Ui, d: &Die) {
        ui.horizontal(|ui| {
            if ui.button("직교").clicked() {
                self.tools.offset = 0.;
            }
            if ui.button("엇갈림").clicked() {
                self.tools.offset = (self.pitch.x / 2.).round();
            }
            if ui.button("육각").clicked() {
                self.tools.offset = (self.pitch.x / 2.).round();
                self.pitch.y = (self.pitch.x.abs() * 0.8660254).round().max(1.);
            }
        });
        ui.horizontal(|ui| {
            nm(
                ui,
                "짝수 행 이동 X",
                &mut self.tools.offset,
                d.unit,
                -500000.,
                500000.,
            );
        });
        ui.horizontal(|ui| {
            nm(
                ui,
                "여백",
                &mut self.tools.margin,
                d.unit,
                0.,
                d.w.min(d.d) as f32,
            );
            if ui
                .button("자동 채움")
                .on_hover_text("선택 위치에서 피치 방향으로 도면 안쪽까지 채웁니다")
                .clicked()
            {
                if let Some(b) = self.drawing.bounds() {
                    let area = die_rect(d).shrink(self.tools.margin);
                    let count = |k: usize, extra: f32| {
                        let available = if self.pitch[k] > 0. {
                            area.max[k] - b.max[k]
                        } else {
                            b.min[k] - area.min[k]
                        };
                        if self.pitch[k] == 0. {
                            1
                        } else {
                            (1. + ((available - extra) / self.pitch[k].abs()).floor())
                                .clamp(1., 4096.) as usize
                        }
                    };
                    self.rows = count(1, 0.);
                    let shift = if self.rows > 1 { self.tools.offset } else { 0. };
                    self.cols = count(0, (shift * self.pitch.x.signum()).max(0.));
                    if !area.contains_rect(b.union(b.translate(vec2(shift, 0.)))) {
                        self.error = "원본이나 이동한 행이 여백 안에 들어오지 않습니다".into();
                        self.preview = false;
                    } else {
                        self.preview = true;
                        self.error.clear();
                    }
                }
            }
        });
        if let Some(r) = self.drawing.bounds() {
            let dx = self.pitch.x.abs() - r.width();
            let dy = self.pitch.y.abs() - r.height();
            let warn = self.cols > 1 && dx < 0. || self.rows > 1 && dy < 0.;
            ui.label(
                sub(format!(
                    "외곽 여유 X {:.1} / Y {:.1} nm",
                    dx * d.unit,
                    dy * d.unit
                ))
                .color(if warn { Color32::DARK_RED } else { MUTED }),
            )
            .on_hover_text("음수이면 경계 상자가 겹칩니다. 실제 간격은 검사 탭에서 확인하세요");
        }
    }
}

#[derive(Default)]
struct Checks {
    small: usize,
    tight: usize,
    missed: usize,
    partial: bool,
    marked: BTreeSet<usize>,
}
impl LayoutTools {
    fn checks(&self, a: &Drawing, v: Option<&Volume>, d: &Die) -> Checks {
        let mut report = Checks::default();
        let mut indices: Vec<_> = a
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| (i, item.bounds()))
            .collect();
        indices.sort_unstable_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
        for &(i, b) in &indices {
            let cd = match &a.items[i] {
                Item::Path(p) if p.width > 0. => p.width,
                _ => b.size().min_elem(),
            };
            if cd + 1e-4 < self.cd {
                report.small += 1;
                report.marked.insert(i);
            }
            if let Some(v) = v.filter(|_| self.landing) {
                let (start, step) = grid(v, d);
                let sample = |pt: Pos2| {
                    let c = (pt.to_vec2() - start) / step;
                    c.x >= 0.
                        && c.y >= 0.
                        && c.x < v.w as f32
                        && c.y < v.d as f32
                        && material(v, c.x as usize, c.y as usize, self.slice()) == self.mat
                };
                let center = b.center();
                let radius =
                    (b.size() * 0.5 + Vec2::splat(self.enclosure - 0.0001)).max(Vec2::ZERO);
                if !sample(center)
                    || (0..8).any(|k| {
                        let (sy, sx) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                        let mut dir = vec2(sx, sy);
                        if !matches!(a.items[i], Item::Circle(..)) {
                            dir /= dir.abs().max_elem();
                        }
                        !sample(center + dir * radius)
                    })
                {
                    report.missed += 1;
                    report.marked.insert(i);
                }
            }
        }
        let mut budget = 400000usize;
        let cost = |item: &Item| match item {
            Item::Path(p) => p.points.len(),
            Item::Box(_) => 4,
            _ => 1,
        };
        'pairs: for (k, &(i, b)) in indices.iter().enumerate() {
            for &(j, c) in &indices[k + 1..] {
                if c.left() > b.right() + self.gap {
                    break;
                }
                if budget == 0 {
                    report.partial = true;
                    break 'pairs;
                }
                budget -= 1;
                if !b.expand(self.gap).intersects(c) {
                    continue;
                }
                let work = cost(&a.items[i]) * cost(&a.items[j]);
                if budget < work {
                    report.partial = true;
                    break 'pairs;
                }
                budget -= work;
                let dist = ops::gap(&a.items[i], &a.items[j]);
                if dist <= 0.0001 || dist + 0.0001 < self.gap {
                    report.tight += 1;
                    report.marked.extend([i, j]);
                }
            }
        }
        report
    }
}
impl Editor {
    pub(super) fn mark_checks(&mut self, p: &Painter, map: Map, d: &Die) {
        let preview = if self.preview {
            self.proposed(d).ok()
        } else {
            None
        };
        let a = preview.as_ref().unwrap_or(&self.drawing);
        let mut result = self.tools.checks(a, self.live.before.as_deref(), d);
        result.partial |=
            self.preview && preview.is_none() || self.tools.landing && self.live.before.is_none();
        for &i in &result.marked {
            p.rect_stroke(
                map.rect(a.items[i].bounds()).expand(2.),
                3,
                Stroke::new(2., Color32::from_rgb(229, 63, 67)),
                StrokeKind::Outside,
            );
        }
        self.tools.audit = result;
    }
    pub(super) fn check_panel(&mut self, ui: &mut Ui, d: &Die) {
        let t = &mut self.tools;
        ui.label(title("마스크 검사  ·  nm"));
        ui.horizontal(|ui| {
            nm(ui, "최소 CD", &mut t.cd, d.unit, 0., 500000.);
        });
        ui.horizontal(|ui| {
            nm(ui, "최소 간격", &mut t.gap, d.unit, 0., 500000.);
        });
        ui.checkbox(&mut t.landing, "하부 재료 위에 놓였는지 검사");
        if t.landing {
            if let Some(v) = self.live.before.as_ref() {
                metrics::choose(ui, &v.materials, "check-target", &mut t.mat, 200.);
                ui.label(sub(if let Some(z) = t.slice() {
                    format!("XY  ·  Z {} nm", v.coordinate(2, z))
                } else {
                    "직전 공정 표면".into()
                }));
                ui.horizontal(|ui| {
                    nm(ui, "포함 여유", &mut t.enclosure, d.unit, 0., 500000.);
                });
            }
        }
        ui.separator();
        let r = &t.audit;
        ui.label(title(format!("주의 도형 {}개", r.marked.len())));
        if r.partial {
            ui.colored_label(Color32::DARK_RED, "일부만 검사했습니다");
        }
        ui.label(format!(
            "CD 부족  {}개\n겹침·접촉·간격 부족  {}쌍\n하부 재료 이탈  {}개",
            r.small, r.tight, r.missed
        ));
        ui.label(sub("원은 지름, 배선은 폭, 나머지는 외곽 상자의 짧은 변 기준입니다. 하부 재료는 중심과 외곽 8점을 표본 검사합니다. 공정 보정 전 도형 기준입니다."));
        if !self.preview && !r.marked.is_empty() && ui.button("주의 도형 모두 선택").clicked()
        {
            self.drawing.selected = r.marked.clone();
            self.tool = Tool::Select;
        }
    }
    pub(in crate::ui) fn capture(
        &mut self,
        v: &Volume,
        d: &Die,
        z: usize,
        mat: u8,
    ) -> Result<(), String> {
        let shapes = extract(v, d, Some(z), mat)?;
        self.drawing.insert(shapes, d)?;
        self.tools.mat = mat;
        self.tools.plane = true;
        self.tools.z = z;
        self.tool = Tool::Select;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stamp_shifted_preview_and_commit_are_identical() {
        let p = Project::automatic_example(0);
        let before = p.clone();
        let step = p.steps.len() - 1;
        let d = p.die.layout();
        let mut e = Editor::new(&p, p.masks.len());
        e.tool = Tool::Circle;
        e.tools.size = vec2(7., 8.);
        let center = pos2(12., 14.);
        e.click(center, center, 2., false, false, &d);
        assert!(e.drawing.items == vec![Item::Circle(center, 3.5)]);
        let mut s = p.steps[step].clone();
        s.name = "Edited".into();
        e.tools.process = Some(s);
        e.cols = 3;
        e.rows = 3;
        e.pitch = vec2(16., 14.);
        e.tools.offset = 8.;
        e.preview = true;
        let next = e.commit(&p, step).unwrap();
        assert_eq!(p, before);
        assert_eq!(next.steps[step].name, "Edited");
        assert_eq!(e.drawing.items.len(), 1);
        let m = next.masks.last().unwrap();
        assert_eq!(m.circles.len(), 9);
        assert_eq!(m.circles[3], [20., 28., 3.5]);
        assert_eq!(m.circles[6], [12., 42., 3.5]);
        let mut saved = Drawing::read(m);
        saved.unroll().unwrap();
        assert!(saved.items == e.drawing.items);
        e.rows = 4096;
        assert!(e.commit(&p, step).is_err());
        assert_eq!(e.drawing.items.len(), 1);
    }
    #[test]
    fn extraction_matches_all_cells_on_rectangular_grid() {
        let p = Project::automatic_example(0)
            .regrid([5., 2.5, 0.5])
            .unwrap();
        let v = Engine::default().run(&p, 3).unwrap();
        let d = p.die.layout();
        let shapes = extract(&v, &d, None, 3).unwrap();
        assert_eq!(shapes.len(), 5);
        let (start, stride) = grid(&v, &d);
        for y in 0..v.d {
            for x in 0..v.w {
                let q = (start + (vec2(x as f32, y as f32) + Vec2::splat(0.5)) * stride).to_pos2();
                assert_eq!(
                    shapes.iter().any(|s| s.hit(q, 0.)),
                    material(&v, x, y, None) == 3
                );
            }
        }
        assert_eq!(extract(&v, &d, Some(0), 1).unwrap().len(), 1);
        assert!(extract(&v, &d, Some(0), 3).is_err());
    }
    #[test]
    fn gap_cd_and_sampled_landing_are_independent() {
        let p = example(0);
        let d = p.die.layout();
        let v = Engine::default().run(&p, 0).unwrap();
        let mut a = Drawing::default();
        a.insert(
            vec![
                Item::Circle(pos2(8., 8.), 3.),
                Item::Circle(pos2(15., 8.), 3.),
            ],
            &d,
        )
        .unwrap();
        let mut t = LayoutTools::new(d.unit);
        t.mat = 1;
        t.landing = true;
        t.cd = 7.;
        t.gap = 2.;
        let r = t.checks(&a, Some(&v), &d);
        assert_eq!((r.small, r.tight, r.missed), (2, 1, 0));
        t.enclosure = 6.;
        t.gap = 1.;
        t.cd = 6.;
        let r = t.checks(&a, Some(&v), &d);
        assert_eq!((r.small, r.tight, r.missed), (0, 0, 2));
    }
    #[test]
    fn alt_drag_and_undo_retain_the_source() {
        let p = example(0);
        let d = p.die.layout();
        let mut e = Editor::new(&p, p.masks.len());
        let q = pos2(16., 16.);
        e.drawing.insert(vec![Item::Circle(q, 5.)], &d).unwrap();
        e.tool = Tool::Select;
        e.tools.clone_drag = true;
        e.start_drag(q, q, 5., false);
        e.gesture(q + vec2(15., 0.), false, &d);
        e.gesture(q + vec2(21., 0.), true, &d);
        assert_eq!(e.drawing.items.len(), 2);
        assert_eq!(e.drawing.items[1].bounds().center(), q + vec2(21., 0.));
        e.history(false);
        assert!(e.drawing.items == vec![Item::Circle(q, 5.)]);
    }
}
