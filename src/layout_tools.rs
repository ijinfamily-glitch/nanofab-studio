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
    pub show_size: bool,
    pub process: Option<Step>,
    angle: f32,
    pub diameter: f32,
    margin: f32,
    alpha: f32,
    plane: bool,
    z: usize,
    mat: u8,
    shift: Vec2,
    pub(super) layers: BTreeMap<usize, Color32>,
    cd: f32,
    gap: f32,
    join: bool,
    landing: bool,
    enclosure: f32,
    audit: Checks,
    cache: Option<(Vec<Item>, Settings)>,
    confirmed: Option<(usize, Vec<Item>, Settings)>,
    opacity: BTreeMap<usize, f32>,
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
            show_size: true,
            process: None,
            angle: 45.,
            diameter: cd,
            margin: 0.,
            alpha: 0.52,
            plane: false,
            z: 0,
            mat: 2,
            layers: Default::default(),
            shift: Vec2::ZERO,
            cd: 1.,
            gap: 1.,
            join: true,
            landing: false,
            enclosure: 0.,
            audit: Default::default(),
            cache: None,
            confirmed: None,
            opacity: Default::default(),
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
            if self.live.local_only() {
                p.rect_stroke(
                    map.rect(r),
                    0,
                    Stroke::new(1.5, Color32::from_rgb(23, 156, 121)),
                    StrokeKind::Inside,
                );
            }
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
            let color = color.gamma_multiply(self.tools.opacity.get(&idx).copied().unwrap_or(1.));
            for item in &draw.items {
                paint_tinted(p, item, map, false, color.gamma_multiply(0.28), color);
            }
        }
    }
    pub(super) fn link_to_drawing(&mut self, s: &Step, pitch: f32) {
        self.tools.tab = 2;
        self.tools.mat = s.param("followMat", 1.) as u8;
        self.tools.plane = s.params.contains_key("followZ");
        self.tools.z = (s.param("followZ", 0.) / pitch + 0.00001).floor() as usize;
    }
    pub(super) fn layers(&mut self, ui: &mut Ui, d: &Die) {
        self.cell_panel(ui, d);
        ui.label(title("하부 구조 · 공정 직전"));
        let Some(v) = self.live.before.clone() else {
            ui.label(sub("구조 계산 중…"));
            return;
        };
        if self.live.local_only() {
            ui.label(sub("부분 보기 · 전체 영역에서 추출하세요").color(BLUE));
        }
        let t = &mut self.tools;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut t.plane, false, "표면");
            if ui.selectable_value(&mut t.plane, true, "XY 단면").clicked() {
                t.z = v.height().saturating_sub(1);
            }
        });
        if t.plane {
            if t.z >= v.height() {
                ui.label(sub("구조 위 높이입니다 · 재료 없음").color(BLUE));
            }
            let mut z = v.coordinate(2, t.z);
            if ui
                .add(
                    Slider::new(
                        &mut z,
                        0.0..=v.coordinate(2, v.height().saturating_sub(1).max(t.z)),
                    )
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
            .add_enabled(
                !self.live.local_only() && self.live.ready(),
                Button::new("현재 마스크에 도형 추가"),
            )
            .on_hover_text("선택한 재료의 영역을 사각형으로 합쳐 가져옵니다")
            .clicked()
        {
            self.edit(|a| a.insert(extract(&v, d, z, mat)?, d));
            self.tool = Tool::Select;
        }
        if ui
            .add_enabled(
                !self.live.local_only() && self.live.ready() && !self.drawing.selected.is_empty(),
                Button::new("하부 재료에 중심 맞춤"),
            )
            .on_hover_text("추출된 가장 가까운 사각 영역의 중심으로 선택을 이동합니다.")
            .clicked()
        {
            self.edit(|a| {
                let center = a.bounds().ok_or("도형을 선택하세요")?.center();
                let target = extract(&v, d, z, mat)?
                    .iter()
                    .map(|r| r.bounds().center())
                    .min_by(|x, y| x.distance_sq(center).total_cmp(&y.distance_sq(center)))
                    .ok_or("해당 재료 없음")?;
                let delta = (target - center).round();
                for &i in &a.selected {
                    a.items[i].translate(delta);
                    if !a.items[i].valid(d) {
                        return Err("정렬 결과가 도면을 벗어납니다".into());
                    }
                }
                Ok(())
            });
        }
        ui.separator();
        ui.label(title("참조 마스크 · 다중 편집"));
        ui.label(sub("표시한 모든 참조 층의 경계와 중심에 스냅합니다."));
        if self.tools.layers.keys().any(|&i| i != self.index) {
            ui.horizontal(|ui| {
                nm(ui, "ΔX", &mut self.tools.shift.x, d.unit, -10000., 10000.);
                nm(ui, "ΔY", &mut self.tools.shift.y, d.unit, -10000., 10000.);
            });
            if ui.button("현재 + 표시 마스크 전체 이동").on_hover_text("잠금 또는 범위 오류 시 모든 변경을 취소합니다. 실행 후에는 마스크마다 되돌릴 수 있습니다.").clicked(){
                if let Err(e)=self.translate_layers(d,self.tools.shift){self.error=e;}else{self.error.clear();self.tools.shift=Vec2::ZERO;}
            }
        }
        ui.label(sub("표시 · 색상 · 불투명도 · 편집 잠금"));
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
            ui.horizontal(|ui| {
                ui.spacing_mut().slider_width = 76.;
                ui.add(
                    Slider::new(self.tools.opacity.entry(idx).or_insert(1.), 0.0..=1.0)
                        .fixed_decimals(2),
                );
                if m.extra.contains_key("nativeLocked") {
                    ui.label(sub("잠김"));
                }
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
            let local = self.live.local;
            self.live = Default::default();
            self.live.local = local;
            self.live.follow = self.tools.final_view.then_some(step);
        }
        ui.checkbox(&mut self.live.local,"선택 주변만 빠르게 계산").on_hover_text("대형 구조는 자동으로 부분 계산합니다. 경계의 영향이 있는 공정은 전체 결과와 다를 수 있습니다.");
        let uses: Vec<_> = p
            .steps
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != step && s.mask == self.index as i32)
            .map(|(i, s)| format!("{}단계  {}", i + 1, s.name))
            .collect();
        if !uses.is_empty() {
            ui.collapsing(
                format!("이 마스크를 공유하는 {}단계", uses.len()),
                |ui| {
                    for name in uses {
                        ui.label(sub(name));
                    }
                    if ui.button("이 단계만 사본으로 분리").clicked() {
                        self.copy_mask();
                    }
                },
            );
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
    features: usize,
    bad: usize,
    nearest: Option<f32>,
    small: usize,
    tight: usize,
    missed: usize,
    partial: bool,
    marked: BTreeSet<usize>,
}
// Join only rectangle edges of positive length. Corner contacts and
// intersections between separately drawn features remain reportable.
fn components(
    a: &Drawing,
    sorted: &[(usize, Rect)],
    join: bool,
    remaining: &mut usize,
) -> Vec<usize> {
    fn root(ids: &mut [usize], mut i: usize) -> usize {
        while ids[i] != i {
            ids[i] = ids[ids[i]];
            i = ids[i];
        }
        i
    }
    let mut ids: Vec<_> = (0..a.items.len()).collect();
    if !join {
        return ids;
    }
    'outer: for (k, &(i, b)) in sorted.iter().enumerate() {
        if !matches!(a.items[i], Item::Box(_)) {
            continue;
        }
        for &(j, c) in &sorted[k + 1..] {
            if c.left() > b.right() {
                break;
            }
            if *remaining == 0 {
                break 'outer;
            }
            *remaining -= 1;
            if !matches!(a.items[j], Item::Box(_)) {
                continue;
            }
            let overlap = b.intersect(c).size();
            if (overlap.x == 0. && overlap.y > 0.) || (overlap.x > 0. && overlap.y == 0.) {
                let l = root(&mut ids, i);
                let r = root(&mut ids, j);
                ids[r] = l;
            }
        }
    }
    for i in 0..ids.len() {
        ids[i] = root(&mut ids, i);
    }
    ids
}
fn separation(a: &Item, b: &Item) -> f32 {
    match (a, b) {
        (Item::Box(left), Item::Box(right)) => {
            left.intersect(*right).size().min(Vec2::ZERO).length()
        }
        (Item::Circle(p, r), Item::Circle(q, s)) => (p.distance(*q) - r - s).max(0.),
        (Item::Circle(p, r), Item::Box(b)) | (Item::Box(b), Item::Circle(p, r)) => {
            (p.distance(b.clamp(*p)) - r).max(0.)
        }
        _ => ops::gap(a, b),
    }
}
impl LayoutTools {
    // Scan occupied simulation cell centres, including the requested enclosure.
    // An out-of-window region must not be classified as a missing film.
    fn landed(&self, item: &Item, v: &Volume, d: &Die, budget: &mut usize) -> Option<bool> {
        let (start, step) = grid(v, d);
        let b = item.bounds().expand(self.enclosure);
        let end = start + step * vec2(v.w as f32, v.d as f32);
        if !Rect::from_min_max(start.to_pos2(), end.to_pos2()).contains_rect(b) {
            if !die_rect(d).contains_rect(b) && !d.auto {
                return Some(false);
            }
            if start == Vec2::ZERO && end == vec2(d.w as f32, d.d as f32) {
                return Some(false);
            }
            return None;
        }
        let mark = |x: f32, k: usize| ((x - start[k]) / step[k] - 0.5).ceil().max(0.) as usize;
        let mut spans = Vec::new();
        let mut visited = false;
        let row_cost = if let Item::Path(p) = item {
            p.points.len()
        } else {
            1
        };
        for y in mark(b.min.y, 1)..mark(b.max.y, 1).min(v.d) {
            *budget = budget.checked_sub(row_cost)?;
            let y0 = start.y + (y as f32 + 0.5) * step.y;
            spans.clear();
            match item {
                Item::Box(_) => spans.push((b.min.x, b.max.x)),
                Item::Circle(c, r) => {
                    let dx = ((r + self.enclosure).powi(2) - (y0 - c.y).powi(2))
                        .max(0.)
                        .sqrt();
                    spans.push((c.x - dx, c.x + dx));
                }
                Item::Path(p) => p.spans(y0, self.enclosure, &mut spans),
            }
            for &(l, r) in &spans {
                for x in mark(l, 0)..mark(r, 0).min(v.w) {
                    *budget = budget.checked_sub(1)?;
                    visited = true;
                    if material(v, x, y, self.slice()) != self.mat {
                        return Some(false);
                    }
                }
            }
        }
        visited.then_some(true)
    }
    fn checks(&self, a: &Drawing, v: Option<&Volume>, d: &Die) -> Checks {
        self.scan(a, v, d, false)
    }
    fn scan(&self, a: &Drawing, v: Option<&Volume>, d: &Die, full: bool) -> Checks {
        let mut report = Checks::default();
        let mut indices: Vec<_> = a
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| (i, item.bounds()))
            .collect();
        indices.sort_unstable_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
        let mut join_budget = if full { usize::MAX } else { 500_000 };
        let ids = components(a, &indices, self.join, &mut join_budget);
        report.partial = join_budget == 0;
        let mut bounds = vec![Rect::NOTHING; ids.len()];
        let mut bad = vec![false; ids.len()];
        let mut missed = BTreeSet::new();
        let mut samples = if full { usize::MAX } else { 2_000_000 };
        for &(i, b) in &indices {
            let key = ids[i];
            bounds[key] = bounds[key].union(b);
            if self.landing && !missed.contains(&key) {
                match v.and_then(|v| self.landed(&a.items[i], v, d, &mut samples)) {
                    Some(false) => {
                        missed.insert(key);
                        bad[key] = true;
                    }
                    None => report.partial = true,
                    _ => (),
                }
            }
        }
        report.missed = missed.len();
        for (key, b) in bounds.iter().enumerate().filter(|(_, b)| b.is_positive()) {
            report.features += 1;
            let cd = match &a.items[key] {
                Item::Path(p) if p.width > 0. => p.width,
                _ => b.size().min_elem(),
            };
            if cd + 1e-4 < self.cd {
                report.small += 1;
                bad[key] = true;
            }
        }
        let mut pairs = BTreeSet::new();
        let mut bitmap = if full {
            vec![false; ids.len() * ids.len()]
        } else {
            vec![]
        };
        let mut budget = if full { usize::MAX } else { 600_000usize };
        let cost = |item: &Item| match item {
            Item::Path(p) => p.points.len(),
            Item::Box(_) => 4,
            _ => 1,
        };
        let mut nearest = f32::INFINITY;
        'pairs: for (k, &(i, b)) in indices.iter().enumerate() {
            if full && crate::runtime::check().is_err() {
                report.partial = true;
                break;
            }
            for &(j, c) in &indices[k + 1..] {
                let reach = nearest.max(self.gap);
                if c.left() > b.right() + reach {
                    break;
                }
                if budget == 0 {
                    report.partial = true;
                    break 'pairs;
                }
                budget -= 1;
                if ids[i] == ids[j] || !b.expand(reach).intersects(c) {
                    continue;
                }
                let work =
                    if matches!(a.items[i], Item::Path(_)) || matches!(a.items[j], Item::Path(_)) {
                        cost(&a.items[i]) * cost(&a.items[j])
                    } else {
                        1
                    };
                if budget < work {
                    report.partial = true;
                    break 'pairs;
                }
                budget -= work;
                let dist = separation(&a.items[i], &a.items[j]);
                nearest = nearest.min(dist);
                if dist < 0.0001 || dist + 0.0001 < self.gap {
                    let key = (ids[i].min(ids[j]), ids[i].max(ids[j]));
                    if full {
                        let cell = &mut bitmap[key.0 * ids.len() + key.1];
                        if !*cell {
                            *cell = true;
                            report.tight += 1;
                        }
                    } else {
                        pairs.insert(key);
                    }
                    bad[ids[i]] = true;
                    bad[ids[j]] = true;
                    if pairs.len() >= 32768 {
                        report.partial = true;
                        break 'pairs;
                    }
                }
            }
        }
        report.tight += pairs.len();
        if nearest.is_finite() && !report.partial {
            report.nearest = Some(nearest * d.unit);
        }
        report.bad = bad.iter().filter(|&&b| b).count();
        report
            .marked
            .extend((0..ids.len()).filter(|&i| bad[ids[i]]));
        report
    }
}
impl Editor {
    pub(super) fn confirm_drc(&mut self, d: &Die) -> Result<(), String> {
        let candidate = if self.preview {
            Some(self.proposed(d)?)
        } else {
            None
        };
        let a = candidate.as_ref().unwrap_or(&self.drawing);
        let r = self.tools.checks(a, self.live.before.as_deref(), d);
        if r.bad > 0 || r.partial {
            let key = (self.index, a.items.clone(), self.tools.settings());
            if self.tools.confirmed.take().as_ref() != Some(&key) {
                self.tools.confirmed = Some(key);
                self.tools.tab = 4;
                return Err(format!(
                    "주의 {}개{} · 확인 후 같은 적용 버튼을 다시 누르세요",
                    r.bad,
                    if r.partial {
                        " · 일부 미검사"
                    } else {
                        ""
                    }
                ));
            }
        }
        Ok(())
    }
    fn marks(&self, p: &Painter, map: Map, a: &Drawing, r: &Checks, area: Rect) {
        for &i in &r.marked {
            p.rect_stroke(
                map.rect(a.items[i].bounds()).expand(2.),
                3,
                Stroke::new(2., Color32::from_rgb(229, 63, 67)),
                StrokeKind::Outside,
            );
        }
        if r.bad > 0 || r.partial {
            let b = Rect::from_center_size(area.center_bottom() - vec2(0., 20.), vec2(254., 28.));
            p.rect_filled(b, 8, WHITE);
            txt(
                p,
                b.center(),
                Align2::CENTER_CENTER,
                format!(
                    "주의 {}개  ·  겹침/간격 {}쌍  {}",
                    r.bad,
                    r.tight,
                    if r.partial {
                        "일부 미검사"
                    } else {
                        "검사 탭"
                    }
                ),
                12.,
                true,
                WARN,
            );
        }
    }
    pub(super) fn mark_checks(&mut self, p: &Painter, map: Map, d: &Die, area: Rect) {
        let preview = if self.preview {
            self.proposed(d).ok()
        } else {
            None
        };
        let a = preview.as_ref().unwrap_or(&self.drawing);
        if let Some(job) = &self.full {
            if let Some(Ok(Completed::Audit(r))) = &job.answer {
                if a.items == job.drawing.items && job.settings == self.tools.settings() {
                    self.marks(p, map, a, r, area);
                    return;
                }
            }
        }
        let settings = self.tools.settings();
        if !settings.landing
            && !self.preview
            && self
                .tools
                .cache
                .as_ref()
                .is_some_and(|(items, s)| settings == *s && a.items == *items)
        {
            self.marks(p, map, a, &self.tools.audit, area);
            return;
        }
        self.tools.cache = if !settings.landing && !self.preview {
            Some((a.items.clone(), settings))
        } else {
            None
        };
        let mut result = self.tools.checks(a, self.live.before.as_deref(), d);
        result.partial |=
            self.preview && preview.is_none() || self.tools.landing && self.live.before.is_none();
        self.marks(p, map, a, &result, area);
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
        ui.checkbox(&mut t.join, "변을 공유하는 사각형 합치기")
            .on_hover_text(
                "검사에서만 연결된 영역을 한 패턴으로 봅니다. 모서리만 닿은 경우는 구분합니다.",
            );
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
        let r = self
            .full
            .as_ref()
            .and_then(|j| match &j.answer {
                Some(Ok(Completed::Audit(r))) if j.settings == t.settings() => Some(r),
                _ => None,
            })
            .unwrap_or(&t.audit);
        ui.label(title(format!("패턴 {}개  ·  주의 {}개", r.features, r.bad)));
        if let Some(g) = r.nearest {
            ui.label(sub(format!("가장 좁은 간격  {g:.2} nm")).color(BLUE));
        }
        if r.partial {
            ui.colored_label(Color32::DARK_RED, "일부만 검사했습니다");
        }
        ui.label(format!(
            "CD 부족  {}개\n겹침·접촉·간격 부족  {}쌍\n하부 재료 이탈  {}개",
            r.small, r.tight, r.missed
        ));
        ui.label(sub("CD는 지름·배선 폭·패턴 외곽의 짧은 변 기준입니다. 하부 재료는 공정 보정 전 도형 안의 격자 중심을 검사합니다."));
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

#[cfg(test)]
mod rules_tests {
    use super::*;
    #[test]
    fn extracted_hexagons_have_no_internal_gap_violations() {
        let p: Project = serde_json::from_str(include_str!("../examples/Hex-Array.json")).unwrap();
        let a = Drawing::read(&p.masks[2]);
        let mut t = LayoutTools::new(p.die.unit);
        let r = t.checks(&a, None, &p.die.layout());
        assert_eq!((r.features, r.tight, r.bad), (6, 0, 0));
        assert!((r.nearest.unwrap() - 9.433981).abs() < 0.0001);
        t.gap = 10.;
        assert!(t.checks(&a, None, &p.die.layout()).tight > 0);
        t.join = false;
        t.gap = 1.;
        assert_eq!(t.checks(&a, None, &p.die.layout()).tight, 60);
    }
    #[test]
    fn corner_contacts_overlaps_and_internal_voids_are_detected() {
        let p = example(0);
        let d = p.die.layout();
        let mut t = LayoutTools::new(d.unit);
        let mut a = Drawing::default();
        let rect = |x, y| Item::Box(Rect::from_min_size(pos2(x, y), Vec2::splat(12.)));
        a.insert(vec![rect(0., 0.), rect(12., 12.), rect(15., 15.)], &d)
            .unwrap();
        assert_eq!(t.checks(&a, None, &d).tight, 2);
        let mut v = (*Engine::default().run(&p, 0).unwrap()).clone();
        v.ids[2 * v.w + 4] = v.stacks.len() as u32;
        v.stacks.push(vec![]);
        t.landing = true;
        t.mat = 1;
        assert_eq!(t.checks(&a, Some(&v), &d).missed, 1);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Settings {
    cd: f32,
    gap: f32,
    join: bool,
    landing: bool,
    mat: u8,
    enclosure: f32,
    z: Option<usize>,
}
impl LayoutTools {
    fn settings(&self) -> Settings {
        Settings {
            cd: self.cd,
            gap: self.gap,
            join: self.join,
            landing: self.landing,
            mat: self.mat,
            enclosure: self.enclosure,
            z: self.slice(),
        }
    }
}
enum Completed {
    Audit(Checks),
    Shapes(Vec<Item>),
}
type ResultFull = Result<Completed, String>;
pub(super) struct Full {
    input: Project,
    drawing: Drawing,
    settings: Settings,
    extracting: bool,
    ticket: crate::runtime::Ticket,
    rx: mpsc::Receiver<ResultFull>,
    answer: Option<ResultFull>,
}
impl Drop for Full {
    fn drop(&mut self) {
        self.ticket
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}
impl Editor {
    pub(super) fn whole(
        &mut self,
        ui: &mut Ui,
        p: &Project,
        step: usize,
        d: &Die,
        extracting: bool,
    ) {
        let settings = self.tools.settings();
        if let Some(job) = self.full.take() {
            if job.settings == settings
                && job.extracting == extracting
                && self.commit(p, step).is_ok_and(|q| job.input == q)
            {
                self.full = Some(job)
            }
        }
        if extracting && !self.live.local_only() {
            return;
        }
        if let Some(job) = &mut self.full {
            if job.answer.is_none() {
                match job.rx.try_recv() {
                    Ok(v) => job.answer = Some(v),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        job.answer = Some(Err("전체 계산 중단".into()))
                    }
                    _ => ui.ctx().request_repaint_after(Duration::from_millis(100)),
                }
            }
            let mut clear = false;
            let mut insert = None;
            ui.horizontal_wrapped(|ui| {
                match &job.answer {
                    None => {
                        ui.spinner();
                        ui.label(sub("전체 도면 계산 중"));
                    }
                    Some(Err(e)) => {
                        ui.colored_label(Color32::DARK_RED, e);
                    }
                    Some(Ok(Completed::Audit(r))) => {
                        ui.label(
                            sub(if r.partial {
                                "미확인 영역 있음"
                            } else {
                                "전체 검사 완료"
                            })
                            .color(BLUE),
                        );
                    }
                    Some(Ok(Completed::Shapes(v))) => {
                        if ui.button(format!("전체 {}개 추가", v.len())).clicked() {
                            insert = Some(v.clone());
                            clear = true;
                        }
                    }
                }
                clear |= ui
                    .small_button(if job.answer.is_some() {
                        "닫기"
                    } else {
                        "취소"
                    })
                    .clicked();
            });
            if clear {
                self.full = None;
            }
            if let Some(items) = insert {
                self.edit(|a| a.insert(items, d));
                self.tool = Tool::Select;
            }
        } else if ui
            .button(if extracting {
                "전체 영역 재료 추출"
            } else {
                "백그라운드 전체 검사"
            })
            .clicked()
        {
            let input = match self.commit(p, step) {
                Ok(q) => q,
                Err(e) => {
                    self.error = e;
                    return;
                }
            };
            let drawing = if self.preview {
                match self.proposed(d) {
                    Ok(a) => a,
                    Err(e) => {
                        self.error = e;
                        return;
                    }
                }
            } else {
                self.drawing.clone()
            };
            let a = drawing.clone();
            let die = d.clone();
            let ticket = crate::runtime::Ticket::default();
            let sig = ticket.clone();
            let (tx, rx) = mpsc::channel();
            let ctx = ui.ctx().clone();
            let q = input.clone();
            std::thread::spawn(move || {
                crate::runtime::begin(sig, 0);
                let work = || -> ResultFull {
                    let v = if settings.landing || extracting {
                        Some(Engine::default().run(&q, step.saturating_sub(1))?)
                    } else {
                        None
                    };
                    if extracting {
                        return extract(
                            v.as_deref().ok_or("직전 공정 없음")?,
                            &die,
                            settings.z,
                            settings.mat,
                        )
                        .map(Completed::Shapes);
                    }
                    let mut t = LayoutTools::new(die.unit);
                    t.cd = settings.cd;
                    t.gap = settings.gap;
                    t.join = settings.join;
                    t.mat = settings.mat;
                    t.landing = settings.landing;
                    t.enclosure = settings.enclosure;
                    t.plane = settings.z.is_some();
                    t.z = settings.z.unwrap_or(0);
                    Ok(Completed::Audit(t.scan(&a, v.as_deref(), &die, true)))
                };
                let _ = tx.send(work());
                ctx.request_repaint();
            });
            self.full = Some(Full {
                input,
                drawing,
                settings,
                extracting,
                ticket,
                rx,
                answer: None,
            });
        }
        ui.separator();
    }
}

#[test]
fn complete_check_counts_pairs_beyond_interactive_limit() {
    let a = Drawing {
        items: vec![Item::Circle(pos2(10., 10.), 4.); 300],
        ..Default::default()
    };
    let t = LayoutTools::new(1.);
    let d = example(0).die;
    assert!(t.checks(&a, None, &d).partial);
    let result = t.scan(&a, None, &d, true);
    assert!(!result.partial);
    assert_eq!(result.tight, 44850);
}
impl Editor {
    fn translate_layers(&mut self, d: &Die, shift: Vec2) -> Result<(), String> {
        let mut changes = vec![];
        for i in std::iter::once(self.index).chain(
            self.tools
                .layers
                .keys()
                .copied()
                .filter(|&i| i != self.index),
        ) {
            let mask = self.masks.get(i).ok_or("참조 마스크 없음")?;
            if mask.extra.contains_key("nativeLocked") {
                return Err(format!("{} 잠김", mask.name));
            }
            let old = self
                .draft(i)
                .cloned()
                .unwrap_or_else(|| Drawing::read(mask));
            let mut a = old.clone();
            for item in &mut a.items {
                item.translate(shift);
                if !item.valid(d) {
                    return Err(format!("{} 도면 범위 초과", mask.name));
                }
            }
            a.reconcile(&old)?;
            changes.push((i, old, a));
        }
        for (i, old, new) in changes {
            let (draw, undo, redo) = if i == self.index {
                (&mut self.drawing, &mut self.undo, &mut self.redo)
            } else {
                let saved = self.options.saved.entry(i).or_default();
                (&mut saved.0, &mut saved.1, &mut saved.2)
            };
            *draw = new;
            if undo.len() >= 48 {
                undo.remove(0);
            }
            undo.push(old);
            redo.clear();
        }
        Ok(())
    }
    fn cell_panel(&mut self, ui: &mut Ui, d: &Die) {
        if self.drawing.cells.is_empty() {
            return;
        }
        ui.collapsing(format!("GDS 셀 · 인스턴스 {}",self.drawing.cells.len()),|ui|{
            let mut action=None;
            ScrollArea::vertical().id_salt("instances").max_height(156.).show_rows(ui,26.,self.drawing.cells.len(),|ui,range|{
                for k in range{
                    let cell=&self.drawing.cells[k];let selected=cell.ids.iter().all(|i|self.drawing.selected.contains(i));
                    if ui.selectable_label(selected,&cell.path).clicked(){self.drawing.selected=cell.ids.iter().copied().collect();self.tool=Tool::Select;self.drawing.expand_groups();}
                }
            });
            let active=self.drawing.cells.iter().position(|c|c.ids.iter().all(|i|self.drawing.selected.contains(i)));
            if let Some(k)=active{
                if ui.button("같은 셀에 형상 반영").on_hover_text("이 층에서 방향, 배율, 사각형 수가 같은 인스턴스에 복사합니다. 왼쪽 아래 위치는 유지합니다.").clicked(){action=Some((k,true));}
                if ui.button("인스턴스 연결 해제").clicked(){action=Some((k,false));}
            }
            if let Some((k,sync))=action{self.edit(|a|{
                if !sync{a.cells.remove(k);return Ok(())}
                let src=&a.cells[k];
                let origin=|ids:&[usize],items:&[Item]|ids.iter().map(|&i|items[i].bounds().min).reduce(|a,b|a.min(b)).unwrap();
                let mut count=0;
                for (j,target) in a.cells.iter().enumerate(){
                    if j==k||src.cell!=target.cell||src.ids.len()!=target.ids.len()||src.transform!=target.transform{continue}
                    let delta=origin(&target.ids,&a.items)-origin(&src.ids,&a.items);
                    for (&i,&to) in src.ids.iter().zip(&target.ids){
                        a.items[to]=a.items[i].clone();a.items[to].translate(delta);
                        if !a.items[to].valid(d){return Err("복사할 셀이 범위를 벗어납니다".into())}
                    }
                    count+=1;
                }
                if count==0{return Err("방향과 도형 수가 일치하는 다른 셀이 없습니다".into())}
                Ok(())
            });}
        });
    }
}
#[test]
fn linked_layer_translation_is_atomic() {
    let p = example(0);
    let mut e = Editor::new(&p, 0);
    e.tools.layers.insert(1, BLUE);
    let a = e.drawing.clone();
    let b = Drawing::read(&e.masks[1]);
    let mut d = p.die.layout();
    d.auto = true;
    e.masks[1].extra.insert("nativeLocked".into(), true.into());
    assert!(e.translate_layers(&d, Vec2::X).is_err());
    assert!(e.drawing == a);
    e.masks[1].extra.remove("nativeLocked");
    e.translate_layers(&d, Vec2::X).unwrap();
    assert_eq!(
        e.drawing.items[0].bounds(),
        a.items[0].bounds().translate(Vec2::X)
    );
    assert_eq!(
        e.draft(1).unwrap().items[0].bounds(),
        b.items[0].bounds().translate(Vec2::X)
    );
}
