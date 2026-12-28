use super::*;
use std::collections::{BTreeMap, HashMap};
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Repeat {
    #[serde(default)]
    pub(super) exceptions: BTreeSet<usize>,
    #[serde(default)]
    name: String,
    pub(super) original: Vec<usize>,
    pub(super) copies: Vec<usize>,
    pub(super) cols: usize,
    rows: usize,
    pub(super) pitch: [f32; 2],
    #[serde(default)]
    pub(super) offset: f32,
}
#[derive(Default)]
pub(super) struct Options {
    pub saved: HashMap<usize, (Drawing, Vec<Drawing>, Vec<Drawing>)>,
    pub align: bool,
    pub diagonal: bool,
    pub rounding: f32,
    pub bias: f32,
    spacing: f32,
    pub reverse: bool,
}
impl Drawing {
    fn reflow(&mut self, k: usize, pitch: [f32; 2], d: &Die) -> Result<(), String> {
        let r = &mut self.repeats[k];
        if (r.cols > 1 && pitch[0] <= 0.) || (r.rows > 1 && pitch[1] <= 0.) {
            return Err("피치는 0보다 커야 합니다".into());
        }
        let delta = Vec2::from(pitch) - Vec2::from(r.pitch);
        for (i, &id) in r.copies.iter().enumerate() {
            let j = i / r.original.len() + 1;
            self.items[id].translate(delta * vec2((j % r.cols) as f32, (j / r.cols) as f32));
            if !self.items[id].valid(d) {
                return Err("피치 변경 시 도면 범위를 벗어납니다".into());
            }
        }
        r.pitch = pitch;
        Ok(())
    }
    pub(super) fn record(
        &mut self,
        orig: &BTreeSet<usize>,
        cols: usize,
        rows: usize,
        pitch: Vec2,
        offset: f32,
    ) {
        self.repeats
            .retain(|r| !r.original.iter().chain(&r.copies).any(|i| orig.contains(i)));
        self.repeats.push(Repeat {
            name: String::new(),
            exceptions: Default::default(),
            original: orig.iter().copied().collect(),
            copies: self.selected.iter().copied().collect(),
            cols,
            rows,
            pitch: pitch.into(),
            offset,
        });
    }
    fn matches(&self, r: &Repeat) -> bool {
        let [x, y] = r.pitch;
        let n = r.original.len();
        if n == 0
            || r.copies.is_empty()
            || !x.is_finite()
            || !y.is_finite()
            || !r.offset.is_finite()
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
            a.translate(vec2(
                (k % r.cols) as f32 * x + ((k / r.cols) % 2) as f32 * r.offset,
                (k / r.cols) as f32 * y,
            ));
            self.items
                .get(idx)
                .is_some_and(|v| r.exceptions.contains(&i) || v == &a)
        })
    }
    pub(super) fn name_last(&mut self, name: &str) {
        if let Some(r) = self.repeats.last_mut() {
            r.name = name.trim().to_string();
        }
    }
    pub(super) fn remap_arrays(&mut self) {
        let mut removed = 0;
        let new: Vec<_> = (0..self.items.len())
            .map(|i| {
                if self.selected.contains(&i) {
                    removed += 1;
                    None
                } else {
                    Some(i - removed)
                }
            })
            .collect();
        self.cells.retain_mut(|c| {
            for id in &mut c.ids {
                let Some(Some(i)) = new.get(*id) else {
                    return false;
                };
                *id = *i;
            }
            true
        });
        self.rules.remap(&new);
        self.repeats.retain_mut(|r| {
            for i in r.original.iter_mut().chain(&mut r.copies) {
                let Some(Some(next)) = new.get(*i) else {
                    return false;
                };
                *i = *next;
            }
            true
        });
    }
    pub(super) fn store_array(&self, m: &mut Mask) {
        m.extra.remove("nativeArray");
        m.extra.remove("nativeArrays");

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
        self.rules.store(m, &remap);
        m.extra.remove("nativeCells");
        let mut cells = self.cells.clone();
        cells.retain_mut(|cell| {
            for i in &mut cell.ids {
                if !matches!(self.items.get(*i), Some(Item::Box(_))) {
                    return false;
                }
                *i = remap[*i];
            }
            true
        });
        if !cells.is_empty() {
            m.extra
                .insert("nativeCells".into(), serde_json::json!(cells));
        }
        let mut arrays: Vec<_> = self
            .repeats
            .iter()
            .filter(|r| self.matches(r))
            .cloned()
            .collect();
        for r in &mut arrays {
            for i in r.original.iter_mut().chain(&mut r.copies) {
                *i = remap[*i];
            }
        }
        if let Some(last) = arrays.pop() {
            m.extra
                .insert("nativeArray".into(), serde_json::json!(last));
        }
        if !arrays.is_empty() {
            m.extra
                .insert("nativeArrays".into(), serde_json::json!(arrays));
        }
    }
    pub(super) fn read_array(&mut self, m: &Mask) {
        self.rules.read(m, self.items.len());
        let mut used = BTreeSet::new();
        let others = m
            .extra
            .get("nativeArrays")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten();
        for v in others
            .chain(m.extra.get("nativeArray"))
            .take(self.items.len() / 2)
        {
            let Ok(r) = serde_json::from_value::<Repeat>(v.clone()) else {
                continue;
            };
            if r.original.iter().chain(&r.copies).any(|i| used.contains(i)) || !self.matches(&r) {
                continue;
            }
            used.extend(r.original.iter().chain(&r.copies).copied());
            self.repeats.push(r);
        }
    }
    #[cfg(test)]
    pub(super) fn unroll(&mut self) -> Result<(), String> {
        self.unroll_at(self.repeats.len().saturating_sub(1))
    }
    fn unroll_at(&mut self, index: usize) -> Result<(), String> {
        if !self.repeats.get(index).is_some_and(|r| self.matches(r)) {
            return Err("배열 도형이 바뀌었습니다".into());
        }
        let r = self.repeats.remove(index);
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
        self.rasterize(d, mode, reverse, 0.)
    }
    fn rasterize(&mut self, d: &Die, mode: u8, reverse: bool, bias: f32) -> Result<(), String> {
        self.raster_sets(d, mode, reverse, bias, &[])
    }
    pub(super) fn raster_sets(
        &mut self,
        d: &Die,
        mode: u8,
        reverse: bool,
        bias: f32,
        other: &[Item],
    ) -> Result<(), String> {
        let mut group = self.chosen();
        if group.is_empty() || other.is_empty() && group.len() < 2 && bias == 0. {
            return Err("두 도형 이상을 선택하세요".into());
        }
        if reverse {
            group.reverse();
        }
        let split = group.len();
        group.extend_from_slice(other);
        // Rasterise around the selection so negative drawing coordinates survive boolean operations.
        let mut raster = d.clone();
        let mut shift = Vec2::ZERO;
        if d.auto {
            let r = group
                .iter()
                .map(Item::bounds)
                .reduce(Rect::union)
                .unwrap()
                .expand(bias.max(0.));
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
            let b = item.bounds().expand(bias);
            if !b.is_positive() {
                return Err("축소 후 도형이 사라집니다".into());
            }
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
                        let h = ((r + bias).powi(2) - (j - q.y).powi(2)).max(0.).sqrt();
                        spans.push((q.x - h, q.x + h));
                    }
                    Item::Path(path) => path.spans(j, bias, &mut spans),
                }
                spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let mut last = 0;
                for &(l, r) in &spans {
                    let (l, r) = (mark(l).max(last), mark(r));
                    if l < r {
                        let sign = if !other.is_empty() {
                            if index >= split {
                                8192
                            } else {
                                1
                            }
                        } else if mode == 1 && index > 0 {
                            -1
                        } else {
                            1
                        };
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
        let inside = |count: i32| {
            if other.is_empty() {
                return count >= threshold;
            }
            let a = count % 8192 > 0;
            let b = count >= 8192;
            match mode {
                0 => a || b,
                1 => a && !b,
                2 => a && b,
                _ => b && !a,
            }
        };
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
                if !inside(old) && inside(count) {
                    left = x
                }
                if inside(old) && !inside(count) {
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
pub(super) fn gap(a: &Item, b: &Item) -> f32 {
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
        let mut consider = |key: Pos2| {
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
        };
        for (i, item) in self.drawing.items.iter().enumerate() {
            if (moving || self.tool == Tool::Select) && self.drawing.selected.contains(&i) {
                continue;
            }
            let r = item.bounds();
            for key in [r.min, r.center(), r.max] {
                consider(key);
            }
        }
        for i in self
            .ghost
            .into_iter()
            .chain(self.tools.layers.keys().copied())
            .filter(|&i| i != self.index && i < self.masks.len())
        {
            let ghost;
            let draw = if let Some(a) = self.draft(i) {
                a
            } else {
                ghost = Drawing::read(&self.masks[i]);
                &ghost
            };
            for item in &draw.items {
                let r = item.bounds();
                for key in [r.min, r.center(), r.max] {
                    consider(key);
                }
            }
        }
        if let Some(v) = &self.live.before {
            let stride = vec2(v.pitch[0], v.pitch[1]) / d.unit;
            let origin = vec2(
                (v.origin[0] - d.origin[0]) as f32,
                (v.origin[1] - d.origin[1]) as f32,
            ) / (10. * d.unit);
            let cell = (raw.to_vec2() - origin) / stride;
            if cell.x >= 0. && cell.y >= 0. && cell.x < v.w as f32 && cell.y < v.d as f32 {
                let (x, y) = (cell.x as usize, cell.y as usize);
                let top = |x, y| {
                    if let Some(z) = self.tools.slice() {
                        return (z, Some(v.at(x, y, z)));
                    }
                    let c = v.col(x, y);
                    (c.len(), c.last().copied())
                };
                let here = top(x, y);
                let mut l = x;
                let mut r = x + 1;
                let mut b = y;
                let mut t = y + 1;
                while l > 0 && top(l - 1, y) == here {
                    l -= 1;
                }
                while r < v.w && top(r, y) == here {
                    r += 1;
                }
                while b > 0 && top(x, b - 1) == here {
                    b -= 1;
                }
                while t < v.d && top(x, t) == here {
                    t += 1;
                }
                let min = origin + vec2(l as f32, b as f32) * stride;
                let max = origin + vec2(r as f32, t as f32) * stride;
                for key in [min, (min + max) * 0.5, max] {
                    consider(key.to_pos2());
                }
            }
        }
        if let Some(Gesture::Move(anchor, source)) = &self.gesture {
            if let Some(r) = source.bounds() {
                let moving = r.translate(raw - *anchor);
                for k in 0..2 {
                    let (mut lo, mut hi) = (f32::NEG_INFINITY, f32::INFINITY);
                    for (i, item) in source.items.iter().enumerate() {
                        if source.selected.contains(&i) {
                            continue;
                        }
                        let b = item.bounds();
                        if b.max[1 - k] <= moving.min[1 - k] || b.min[1 - k] >= moving.max[1 - k] {
                            continue;
                        }
                        if b.max[k] <= moving.center()[k] {
                            lo = lo.max(b.max[k]);
                        }
                        if b.min[k] >= moving.center()[k] {
                            hi = hi.min(b.min[k]);
                        }
                    }
                    let delta = (lo + hi) * 0.5 - moving.center()[k];
                    if hi - lo >= moving.size()[k] && delta.abs() < dist[k] {
                        q[k] = (raw[k] + delta).round();
                    }
                }
            }
        }
        edit_bounds(d).clamp(q)
    }
    pub(super) fn ops_panel(&mut self, ui: &mut Ui, d: &Die) {
        let n = self.drawing.selected.len();
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.options.align, "경계·중심 스냅")
                .on_hover_text(
                    "현재 도형, 겹친 마스크 및 미리보기 직전 표면의 재료·높이 경계에 맞춤",
                );
            ui.checkbox(&mut self.options.diagonal, "45°");
        });
        if n > 0 {
            if let Some(i) = self.ghost {
                let original = Drawing::read(&self.masks[i]);
                let ghost = self.draft(i).unwrap_or(&original);
                let size = |a: &Item| {
                    if let Item::Path(p) = a {
                        p.points.len()
                    } else {
                        4
                    }
                };
                let cost = ghost.items.iter().map(size).sum::<usize>()
                    * self
                        .drawing
                        .selected
                        .iter()
                        .map(|&i| size(&self.drawing.items[i]))
                        .sum::<usize>();
                if cost > 0 && cost <= 250_000 {
                    let mut dist = f32::INFINITY;
                    for &k in &self.drawing.selected {
                        for other in &ghost.items {
                            dist = dist.min(gap(&self.drawing.items[k], other));
                        }
                    }
                    ui.label(sub(format!("겹친 마스크와 간격  {:.2} nm", dist * d.unit)));
                } else if cost > 250_000 {
                    ui.label(sub("간격 측정 · 선택 범위를 줄이세요"));
                }
            }
            ui.collapsing("확대 · 축소", |ui| {
                self.options.bias = self.options.bias.max(1.);
                nm(
                    ui,
                    "한쪽 nm",
                    &mut self.options.bias,
                    d.unit,
                    1.,
                    1000. / d.unit,
                );
                let amount = self.options.bias.round();
                ui.horizontal(|ui| {
                    for (name, delta) in [("확대", amount), ("축소", -amount)] {
                        if ui.button(name).clicked() {
                            self.edit(|a| a.offset(d, delta));
                        }
                    }
                });
                ui.label(sub("다각형 포함 시 격자 사각형으로 변환"));
            });
        }
        if n >= 3 {
            ui.horizontal(|ui| {
                for (k, label) in ["가로 등간격", "세로 등간격"].iter().enumerate() {
                    if ui.button(*label).clicked() {
                        self.edit(|a| a.distribute(k, d));
                    }
                }
            });
        }
        if n > 1 {
            ui.horizontal(|ui| {
                ui.label("간격");
                ui.add(
                    DragValue::new(&mut self.options.spacing)
                        .range(0.0..=10000.)
                        .speed(d.unit)
                        .suffix(" nm"),
                );
                for (axis, name) in ["가로", "세로"].iter().enumerate() {
                    if ui
                        .small_button(*name)
                        .on_hover_text("왼쪽 또는 아래쪽 도형 기준 · 외곽 간격과 시작선 정렬")
                        .clicked()
                    {
                        let spacing = (self.options.spacing / d.unit).round();
                        self.edit(|a| a.arrange(axis, d, Some(spacing)));
                    }
                }
            });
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
            let size = |a: &Item| {
                if let Item::Path(p) = a {
                    p.points.len()
                } else {
                    4
                }
            };
            let items = &self.drawing.items;
            if items.len() > 1 && items.iter().map(size).sum::<usize>() * size(&items[i]) <= 250000
            {
                let min = items
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| i != j)
                    .map(|(_, o)| gap(&items[i], o))
                    .fold(f32::INFINITY, f32::min);
                ui.label(sub(format!("최근접 간격  {:.2} nm", min * d.unit)));
            }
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
        if !self.preview {
            self.array_list(ui, d);
        }
    }
    pub(super) fn array_list(&mut self, ui: &mut Ui, d: &Die) -> bool {
        let mut edit = None;
        let mut select = None;
        let mut reflow = None;
        let mut reset = None;
        for (k, r) in self.drawing.repeats.iter().enumerate() {
            if !self.drawing.matches(r) {
                continue;
            }
            ui.push_id(("array", k), |ui| {
                ui.horizontal(|ui| {
                    let mut pitch = r.pitch;
                    if nm(ui, "Px", &mut pitch[0], d.unit, 0., 10000.)
                        | nm(ui, "Py", &mut pitch[1], d.unit, 0., 10000.)
                    {
                        reflow = Some((k, pitch));
                    }
                })
                .response
                .on_hover_text("피치 nm · 개별 수정된 복사본의 상대 오프셋을 유지합니다");
                if !r.exceptions.is_empty() {
                    ui.label(sub(format!(
                        "개별 수정 {}개 · 복원 후 배열 재편집",
                        r.exceptions.len()
                    )));
                    if ui.button("예외를 원본과 동기화").clicked() {
                        reset = Some(k);
                    }
                }
                if !r.name.is_empty() {
                    ui.add(Label::new(sub(&r.name)).truncate());
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            r.exceptions.is_empty(),
                            Button::new(format!("{} × {} 배열 다시 편집", r.cols, r.rows)),
                        )
                        .clicked()
                    {
                        edit = Some(k);
                    }
                    if ui.button("선택").clicked() {
                        select = Some(k);
                    }
                });
            });
        }
        if let Some((k, pitch)) = reflow {
            self.edit(|a| a.reflow(k, pitch, d));
            return true;
        }
        if let Some(k) = reset {
            self.edit(|a| {
                let r = &a.repeats[k];
                for (i, &id) in r.copies.iter().enumerate() {
                    a.items[id] = r.member(i, &a.items);
                }
                a.repeats[k].exceptions.clear();
                Ok(())
            });
            return true;
        }
        if let Some(k) = select {
            let r = &self.drawing.repeats[k];
            self.drawing.selected = r.original.iter().chain(&r.copies).copied().collect();
            self.tool = Tool::Select;
            return true;
        }
        if let Some(k) = edit {
            let r = &self.drawing.repeats[k];
            self.rows = r.rows;
            self.cols = r.cols;
            self.pitch = r.pitch.into();
            self.tools.offset = r.offset;
            self.array_name = r.name.clone();
            self.edit(|a| a.unroll_at(k));
            if !self.error.is_empty() {
                return false;
            }
            self.tools.last = self.drawing.bounds();
            self.tools.tab = 1;
            self.preview = true;
            self.tool = Tool::Select;
            return true;
        }
        false
    }
}

impl Drawing {
    pub(super) fn offset(&mut self, d: &Die, amount: f32) -> Result<(), String> {
        if self
            .selected
            .iter()
            .any(|&i| matches!(&self.items[i],Item::Path(p) if p.width==0.))
        {
            return self.rasterize(d, 0, false, amount);
        }
        for &i in &self.selected {
            let item = &mut self.items[i];
            match item {
                Item::Box(r) => *r = r.expand(amount),
                Item::Circle(_, r) => *r += amount,
                Item::Path(path) => {
                    path.width += 2. * amount;
                    if path.width <= 0. {
                        return Err("축소 후 배선 폭이 사라집니다".into());
                    }
                }
            }
            if !item.valid(d) {
                return Err("도형 크기 또는 경계를 확인하세요".into());
            }
        }
        Ok(())
    }
    fn distribute(&mut self, k: usize, d: &Die) -> Result<(), String> {
        self.arrange(k, d, None)
    }
    fn arrange(&mut self, k: usize, d: &Die, spacing: Option<f32>) -> Result<(), String> {
        let mut ids: Vec<_> = self.selected.iter().copied().collect();
        if ids.len() < if spacing.is_some() { 2 } else { 3 } {
            return Err("도형을 3개 이상 선택하세요".into());
        }
        ids.sort_by(|&a, &b| {
            self.items[a].bounds().min[k].total_cmp(&self.items[b].bounds().min[k])
        });
        let start = self.items[ids[0]].bounds().min[k];
        let end = self.items[*ids.last().unwrap()].bounds().max[k];
        let total = ids
            .iter()
            .map(|&i| self.items[i].bounds().size()[k])
            .sum::<f32>();
        let space = spacing.unwrap_or((end - start - total) / (ids.len() - 1) as f32);
        let line = self.items[ids[0]].bounds().min[1 - k];
        if space < 0. {
            return Err("도형이 겹칩니다. 양 끝 간격을 넓히세요".into());
        }
        let mut pos = start;
        for &i in &ids {
            let item = &mut self.items[i];
            let r = item.bounds();
            let mut delta = Vec2::ZERO;
            delta[k] = (pos - r.min[k]).round();
            if spacing.is_some() {
                delta[1 - k] = (line - r.min[1 - k]).round();
            }
            item.translate(delta);
            if !item.valid(d) {
                return Err("도면 경계를 확인하세요".into());
            }
            pos += r.size()[k] + space;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn align_offset_and_gap_use_layout_grid() {
        let p = example(0);
        let mut e = Editor::new(&p, 0);
        e.drawing.items = [10., 16., 40.]
            .into_iter()
            .map(|x| Item::Box(Rect::from_min_size(pos2(x, 10.), vec2(4., 8.))))
            .collect();
        e.drawing.selected = (0..3).collect();
        e.edit(|a| a.distribute(0, &p.die));
        assert_eq!(e.drawing.items[1].bounds().min.x, 25.);
        e.edit(|a| a.offset(&p.die, 1.));
        assert_eq!(gap(&e.drawing.items[0], &e.drawing.items[1]), 9.);
        e.edit(|a| a.offset(&p.die, -4.));
        assert!(!e.error.is_empty());
        assert_eq!(e.drawing.items[0].bounds().width(), 6.);
        e.history(false);
        assert_eq!(e.drawing.items[0].bounds().width(), 4.);
        e.options.align = true;
        e.ghost = Some(1);
        let q = pos2(33., 74.);
        assert_eq!(e.snap_edges(q, q, 3., &p.die).x, 34.);
        e.ghost = None;
        let mut engine = Engine::default();
        e.live.before = Some(engine.run(&p, 3).unwrap());
        let q = pos2(51., 12.);
        assert_eq!(e.snap_edges(q, q, 3., &p.die).y, 13.);
    }
    #[test]
    fn gap_and_edge_alignment() {
        let mut d = Drawing::default();
        for p in [pos2(20., 13.), pos2(3., 7.), pos2(30., 4.)] {
            d.items
                .push(Item::Box(Rect::from_min_size(p, vec2(4., 3.))));
        }
        d.selected.extend([0, 1, 2]);
        d.arrange(0, &Die::default(), Some(6.)).unwrap();
        assert_eq!(gap(&d.items[1], &d.items[0]), 6.);
        assert_eq!(gap(&d.items[0], &d.items[2]), 6.);
        assert!(d.items.iter().all(|i| i.bounds().min.y == 7.));
    }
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
    fn independent_array_roundtrip_and_reindex() {
        let mut a = Drawing::default();
        let d = example(0).die;
        a.insert(
            vec![Item::Box(Rect::from_min_size(pos2(5., 5.), vec2(5., 6.)))],
            &d,
        )
        .unwrap();
        a.array_shifted(3, 2, vec2(14., 12.), 7., &d).unwrap();
        a.name_last("A");
        a.insert(vec![Item::Circle(pos2(60., 30.), 4.)], &d)
            .unwrap();
        a.array(2, 2, vec2(20., 20.), &d).unwrap();
        a.name_last("B");
        let mut m = Mask::default();
        a.write(&mut m);
        let mut saved = Drawing::read(&m);
        assert_eq!(saved.repeats.len(), 2);
        saved.unroll_at(0).unwrap();
        assert_eq!(saved.repeats[0].name, "B");
        saved.unroll_at(0).unwrap();
        assert_eq!(saved.items.len(), 2);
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
#[test]
fn pitch_reflows_copies_preserving_manual_offsets() {
    let d = Die::default();
    let mut a = Drawing::default();
    a.insert(vec![Item::Circle(pos2(8., 8.), 2.)], &d).unwrap();
    a.array(3, 1, vec2(10., 10.), &d).unwrap();
    let old = a.clone();
    a.items[1].translate(Vec2::Y);
    a.reconcile(&old).unwrap();
    let old = a.clone();
    a.reflow(0, [15., 10.], &d).unwrap();
    a.reconcile(&old).unwrap();
    assert_eq!(a.items[1].bounds().center(), pos2(23., 9.));
    assert_eq!(a.items[2].bounds().center(), pos2(38., 8.));
    assert!(a.repeats[0].exceptions.contains(&0));
}
