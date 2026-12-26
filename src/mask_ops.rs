use super::*;
use std::collections::{BTreeMap, HashMap};
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Repeat {
    original: Vec<usize>,
    copies: Vec<usize>,
    cols: usize,
    rows: usize,
    pitch: [f32; 2],
}
#[derive(Default)]
pub(super) struct Options {
    pub saved: HashMap<usize, (Drawing, Vec<Drawing>, Vec<Drawing>)>,
    pub align: bool,
    pub diagonal: bool,
    pub rounding: f32,
    pub reverse: bool,
}
impl Drawing {
    pub(super) fn record(&mut self, orig: &BTreeSet<usize>, cols: usize, rows: usize, pitch: Vec2) {
        self.repeat = Some(Repeat {
            original: orig.iter().copied().collect(),
            copies: self.selected.iter().copied().collect(),
            cols,
            rows,
            pitch: pitch.into(),
        });
    }
    fn matches(&self, r: &Repeat) -> bool {
        let [x, y] = r.pitch;
        let n = r.original.len();
        if n == 0
            || r.copies.is_empty()
            || !x.is_finite()
            || !y.is_finite()
            || r.cols == 0
            || r.rows == 0
            || r.cols > 4096
            || r.rows > 4096
            || n * r.cols * r.rows > 4096
            || r.copies.len() != n * (r.cols * r.rows - 1)
            || r.original
                .iter()
                .chain(&r.copies)
                .copied()
                .collect::<BTreeSet<_>>()
                .len()
                != r.copies.len() + n
        {
            return false;
        }
        r.copies.iter().enumerate().all(|(i, &idx)| {
            let Some(mut a) = self.items.get(r.original[i % n]).cloned() else {
                return false;
            };
            let k = 1 + i / n;
            a.translate(vec2((k % r.cols) as f32 * x, (k / r.cols) as f32 * y));
            self.items.get(idx) == Some(&a)
        })
    }
    pub(super) fn store_array(&self, m: &mut Mask) {
        m.extra.remove("nativeArray");
        if let Some(mut r) = self.repeat.clone().filter(|r| self.matches(r)) {
            let mut keys = [0, m.rects.len(), m.rects.len() + m.circles.len()];
            let remap: Vec<_> = self
                .items
                .iter()
                .map(|v| {
                    let i = match v {
                        Item::Box(_) => 0,
                        Item::Circle(..) => 1,
                        Item::Path(_) => 2,
                    };
                    keys[i] += 1;
                    keys[i] - 1
                })
                .collect();
            for i in r.original.iter_mut().chain(&mut r.copies) {
                *i = remap[*i];
            }
            m.extra.insert("nativeArray".into(), serde_json::json!(r));
        }
    }
    pub(super) fn read_array(&mut self, m: &Mask) {
        self.repeat = m
            .extra
            .get("nativeArray")
            .and_then(|j| serde_json::from_value(j.clone()).ok())
            .filter(|r| self.matches(r));
    }
    pub(super) fn unroll(&mut self) -> Result<(), String> {
        let r = self
            .repeat
            .take()
            .filter(|r| self.matches(r))
            .ok_or("배열 도형이 바뀌었습니다")?;
        self.selected = r.copies.into_iter().collect();
        let orig = r
            .original
            .into_iter()
            .map(|i| i - self.selected.range(..i).count())
            .collect();
        self.delete();
        self.selected = orig;
        Ok(())
    }
    // Raster booleans use exactly the process grid. Merge consecutive spans
    // vertically to retain the existing editable rectangle representation.
    pub(super) fn combine(&mut self, d: &Die, mode: u8, reverse: bool) -> Result<(), String> {
        let mut group = self.chosen();
        if group.len() < 2 {
            return Err("두 도형 이상을 선택하세요".into());
        }
        if reverse {
            group.reverse();
        }
        // Rasterise around the selection so negative drawing coordinates survive boolean operations.
        let mut raster = d.clone();
        let mut shift = Vec2::ZERO;
        if d.auto {
            let r = group.iter().map(Item::bounds).reduce(Rect::union).unwrap();
            shift = -r.min.floor().to_vec2();
            raster.w = (r.max.x.ceil() - r.min.x.floor()) as usize;
            raster.d = (r.max.y.ceil() - r.min.y.floor()) as usize;
            if raster.w > 500000 || raster.d > 500000 {
                return Err("도형 연산 범위 초과".into());
            }
            for item in &mut group {
                item.translate(shift);
            }
        }
        let d = &raster;
        let mut rows = vec![vec![]; d.d];
        let mut events = 0;
        let mark = |x: f32| (x - 0.5).ceil().clamp(0., d.w as f32) as usize;
        let mut spans = vec![];
        for (index, item) in group.iter().enumerate() {
            let b = item.bounds();
            for (y, row) in rows
                .iter_mut()
                .enumerate()
                .take(b.max.y.ceil() as usize)
                .skip(b.min.y.floor() as usize)
            {
                let j = y as f32 + 0.5;
                spans.clear();
                match item {
                    Item::Box(_) => spans.push((b.min.x, b.max.x)),
                    Item::Circle(q, r) => {
                        let h = (r * r - (j - q.y).powi(2)).max(0.).sqrt();
                        spans.push((q.x - h, q.x + h));
                    }
                    Item::Path(path) => path.spans(j, 0., &mut spans),
                }
                spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let mut last = 0;
                for &(l, r) in &spans {
                    let (l, r) = (mark(l).max(last), mark(r));
                    if l < r {
                        let sign = if mode == 1 && index > 0 { -1 } else { 1 };
                        row.push((l, sign));
                        row.push((r, -sign));
                        last = r;
                        events += 2;
                        if events > 4_000_000 {
                            return Err("도형 연산 범위를 줄이세요".into());
                        }
                    }
                }
            }
        }
        let mut out: Vec<Item> = vec![];
        let mut prev = BTreeMap::<(usize, usize), usize>::new();
        let threshold = if mode == 2 { group.len() as i32 } else { 1 };
        for (y, mut row) in rows.into_iter().enumerate() {
            row.sort_unstable_by_key(|a| a.0);
            let mut next = BTreeMap::new();
            let (mut count, mut left, mut j) = (0, 0, 0);
            while j < row.len() {
                let x = row[j].0;
                let old = count;
                while j < row.len() && row[j].0 == x {
                    count += row[j].1;
                    j += 1;
                }
                if old < threshold && count >= threshold {
                    left = x
                }
                if old >= threshold && count < threshold {
                    let k = if let Some(&idx) = prev.get(&(left, x)) {
                        if let Item::Box(r) = &mut out[idx] {
                            r.max.y = (y + 1) as f32;
                        }
                        idx
                    } else {
                        if out.len() >= 4096 {
                            return Err("결과 도형이 4,096개를 넘습니다".into());
                        }
                        out.push(Item::Box(Rect::from_min_max(
                            pos2(left as f32, y as f32),
                            pos2(x as f32, y as f32 + 1.),
                        )));
                        out.len() - 1
                    };
                    next.insert((left, x), k);
                }
            }
            prev = next;
        }
        if out.is_empty() {
            return Err("결과가 비어 원본을 유지했습니다".into());
        }
        for item in &mut out {
            item.translate(-shift);
        }
        self.delete();
        self.insert(out, d)
    }
}
fn segments(a: &Item) -> (Vec<Pos2>, f32) {
    match a {
        Item::Box(b) => {
            let mut pts = corners(*b).to_vec();
            pts.push(pts[0]);
            (pts, 0.)
        }
        Item::Circle(c, r) => (vec![*c, *c], *r),
        Item::Path(p) => {
            let mut pts: Vec<_> = p.points.iter().map(|&a| a.into()).collect();
            if p.width == 0. {
                pts.push(pts[0]);
            }
            (pts, p.width / 2.)
        }
    }
}
fn gap(a: &Item, b: &Item) -> f32 {
    let (p, r) = segments(a);
    let (q, s) = segments(b);
    if a.hit(q[0], 0.) || b.hit(p[0], 0.) {
        return 0.;
    }
    let mut best = f32::INFINITY;
    let dist = |a: Pos2, b: Pos2, c: Pos2| {
        let v = b - a;
        (a + v * ((c - a).dot(v) / v.length_sq().max(1e-12)).clamp(0., 1.)).distance(c)
    };
    for x in p.windows(2) {
        for y in q.windows(2) {
            let (a, b, c, d) = (x[0], x[1], y[0], y[1]);
            let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
            if cross(b - a, c - a) * cross(b - a, d - a) < 0.
                && cross(d - c, a - c) * cross(d - c, b - c) < 0.
            {
                return 0.;
            }
            best = best
                .min(dist(a, b, c))
                .min(dist(a, b, d))
                .min(dist(c, d, a))
                .min(dist(c, d, b));
        }
    }
    (best - r - s).max(0.)
}
impl Editor {
    pub(super) fn snap_edges(&self, raw: Pos2, mut q: Pos2, scale: f32, d: &Die) -> Pos2 {
        if !self.options.align {
            return q;
        }
        let mut dist = Vec2::splat(6. / scale);
        let mut offsets = vec![Vec2::ZERO];
        let moving = matches!(self.gesture, Some(Gesture::Move(..)));
        if let Some(Gesture::Move(a, b)) = &self.gesture {
            if let Some(r) = b.bounds() {
                offsets = vec![r.min - *a, r.center() - *a, r.max - *a];
            }
        }
        for (i, item) in self.drawing.items.iter().enumerate() {
            if (moving || self.tool == Tool::Select) && self.drawing.selected.contains(&i) {
                continue;
            }
            let r = item.bounds();
            for key in [r.min, r.center(), r.max] {
                for &off in &offsets {
                    for k in 0..2 {
                        let v = key[k] - off[k];
                        let error = (v - raw[k]).abs();
                        if error < dist[k] {
                            dist[k] = error;
                            q[k] = v.round();
                        }
                    }
                }
            }
        }
        edit_bounds(d).clamp(q)
    }
    pub(super) fn ops_panel(&mut self, ui: &mut Ui, d: &Die) {
        let n = self.drawing.selected.len();
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.options.align, "중심·모서리 스냅");
            ui.checkbox(&mut self.options.diagonal, "45°");
        });
        if n > 1 {
            if n == 2 {
                let mut pair = self
                    .drawing
                    .selected
                    .iter()
                    .map(|&i| &self.drawing.items[i]);
                let distance = gap(pair.next().unwrap(), pair.next().unwrap()) * d.unit;
                ui.label(RichText::new(format!("최소 간격  {distance:.2} nm")).color(BLUE));
            }
            ui.collapsing("도형 연산 · 현재 격자", |ui| {
                ui.label(sub("빼기는 목록에서 가장 앞선 도형이 기준입니다. 결과는 사각형 조각으로 변환됩니다."));
                ui.checkbox(&mut self.options.reverse,"마지막 도형 기준");
                ui.horizontal(|ui|{
                    for (i,name) in ["합치기","빼기","교집합"].iter().enumerate(){
                        if ui.button(*name).clicked(){
                            let rev=self.options.reverse;self.edit(|a|a.combine(d,i as u8,rev));
                        }
                    }
                });
            });
        } else if n == 1 {
            let i = *self.drawing.selected.first().unwrap();
            if let Item::Box(rect) = self.drawing.items[i] {
                ui.collapsing("모서리 가공", |ui| {
                    let max = (rect.width().min(rect.height()) / 2.).floor();
                    if max < 1. {
                        ui.label("도형을 더 크게 그려 주세요");
                        return;
                    }
                    self.options.rounding = self.options.rounding.clamp(1., max);
                    ui.horizontal(|ui| {
                        nm(
                            ui,
                            "반경·들여쓰기 nm",
                            &mut self.options.rounding,
                            d.unit,
                            1.,
                            max,
                        );
                    });
                    let radius = self.options.rounding;
                    ui.horizontal(|ui| {
                        for (k, text) in ["둥글게", "사다리꼴"].iter().enumerate() {
                            if ui.button(*text).clicked() {
                                let mut pts = vec![];
                                if k == 0 {
                                    for (j, c) in corners(rect.shrink(radius)).iter().enumerate() {
                                        for i in 0..=8 {
                                            let (s, cx) = ((j as f32 + 2. + i as f32 / 8.)
                                                * std::f32::consts::FRAC_PI_2)
                                                .sin_cos();
                                            pts.push((*c + vec2(cx, s) * radius).into());
                                        }
                                    }
                                } else {
                                    let [a, b, c, e] = corners(rect);
                                    pts = vec![
                                        a.into(),
                                        b.into(),
                                        (c - Vec2::X * radius).into(),
                                        (e + Vec2::X * radius).into(),
                                    ];
                                }
                                self.edit(|a| {
                                    a.items[i] = Item::Path(Outline {
                                        points: pts,
                                        width: 0.,
                                    });
                                    Ok(())
                                });
                            }
                        }
                    });
                });
            }
        }
        if let Some(r) = self
            .drawing
            .repeat
            .as_ref()
            .filter(|r| self.drawing.matches(r))
        {
            if ui
                .button(format!("{} × {} 배열 다시 편집", r.cols, r.rows))
                .clicked()
            {
                self.rows = r.rows;
                self.cols = r.cols;
                self.pitch = r.pitch.into();
                self.edit(Drawing::unroll);
                self.preview = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_logic() {
        let d = Die::default();
        for (k, expected) in [150., 50., 50.].into_iter().enumerate() {
            let mut a = Drawing::default();
            for x in [10., 15.] {
                a.items
                    .push(Item::Box(Rect::from_min_size(pos2(x, 0.), vec2(10., 10.))));
            }
            a.selected.extend([0, 1]);
            a.combine(&d, k as u8, false).unwrap();
            assert_eq!(
                a.items.iter().map(|s| s.bounds().area()).sum::<f32>(),
                expected
            );
        }
        assert_eq!(
            gap(
                &Item::Circle(pos2(0., 0.), 2.),
                &Item::Circle(pos2(10., 0.), 3.)
            ),
            5.
        );
    }
    #[test]
    fn persistent_array_and_history() {
        let p = example(0);
        let mut e = Editor::new(&p, 0);
        e.drawing = Drawing::default();
        e.drawing
            .insert(
                vec![
                    Item::Circle(pos2(10., 10.), 4.),
                    Item::Box(Rect::from_min_size(pos2(11., 11.), vec2(5., 6.))),
                ],
                &p.die,
            )
            .unwrap();
        e.edit(|a| a.array(3, 2, vec2(20., 20.), &p.die));
        e.switch(1);
        assert_eq!(e.masks[0], p.masks[0]);
        let applied = e.commit(&p, p.steps.len() - 1).unwrap();
        let mut reloaded = Drawing::read(&applied.masks[0]);
        reloaded.unroll().unwrap();
        assert_eq!(reloaded.items.len(), 2);
        e.switch(0);
        e.history(false);
        assert_eq!(e.drawing.items.len(), 2);
    }
}
