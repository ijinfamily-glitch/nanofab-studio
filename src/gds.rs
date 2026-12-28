// Flatten hierarchical geometry into layer/datatype polygons, in grid units.
use crate::model::{Die, Mask};
use std::collections::{BTreeMap, BTreeSet};
type Point = [f64; 2];
type Layers = BTreeMap<(u16, u16), BTreeMap<usize, Vec<Vec<Point>>>>;
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Instance {
    pub path: String,
    pub cell: String,
    pub transform: [f64; 4],
    pub ids: Vec<usize>,
}

const BAD: &str = "GDSII 레코드와 좌표를 확인하세요";
#[derive(Default)]
struct Element {
    tag: u8,
    layer: u16,
    dt: u16,
    xy: Vec<Point>,
    name: String,
    cols: u16,
    rows: u16,
    mag: f64,
    angle: f64,
    mirror: bool,
    width: f64,
    cap: u16,
}
#[derive(Clone, Copy)]
struct Affine {
    p: Point,
    x: Point,
    y: Point,
}
impl Affine {
    fn vec(self, [x, y]: Point) -> Point {
        std::array::from_fn(|k| self.x[k] * x + self.y[k] * y)
    }
    fn at(self, q: Point) -> Point {
        let a = self.vec(q);
        [self.p[0] + a[0], self.p[1] + a[1]]
    }
    fn child(self, p: Point, e: &Element) -> Self {
        let (s, c) = e.angle.to_radians().sin_cos();
        let b = if e.mirror { -e.mag } else { e.mag };
        Self {
            p: self.at(p),
            x: self.vec([c * e.mag, s * e.mag]),
            y: self.vec([-s * b, c * b]),
        }
    }
}
fn real(b: &[u8]) -> Result<f64, String> {
    if b.len() != 8 {
        return Err(BAD.into());
    }
    let m = b[1..].iter().fold(0., |v, &c| v * 256. + c as f64);
    Ok(m * 16_f64.powi((b[0] & 127) as i32 - 78) * if b[0] & 128 == 0 { 1. } else { -1. })
}
fn name(b: &[u8]) -> Result<String, String> {
    let s = std::str::from_utf8(b)
        .map_err(|_| BAD)?
        .trim_end_matches('\0');
    if s.is_empty() || s.len() > 256 {
        return Err(BAD.into());
    }
    Ok(s.into())
}
#[derive(Default)]
struct Layout {
    cells: BTreeMap<String, Vec<Element>>,
    layers: Layers,
    points: usize,
    visits: usize,
    current: usize,
    instances: Vec<Instance>,
}
impl Layout {
    fn polygon(&mut self, e: &Element, v: Vec<Point>) -> Result<(), String> {
        self.points += v.len();
        if self.points > 120000 {
            return Err("평탄화 후 GDS 꼭짓점 한도 12만 개 초과".into());
        }
        if v.iter().flatten().any(|a| !a.is_finite() || a.abs() > 1e8) {
            return Err(BAD.into());
        }
        self.layers
            .entry((e.layer, e.dt))
            .or_default()
            .entry(self.current)
            .or_default()
            .push(v);
        Ok(())
    }
    fn path(&mut self, e: &Element, v: &[Point], scale: f64) -> Result<(), String> {
        if v.len() < 2 || e.width == 0. || e.cap > 2 {
            return Err("GDS PATH에 유효한 폭과 끝 형식 0, 1, 2가 필요합니다".into());
        }
        let r = e.width.abs() * 0.5 * if e.width < 0. { 1. } else { scale };
        let mut normals = Vec::new();
        for edge in v.windows(2) {
            let (dx, dy) = (edge[1][0] - edge[0][0], edge[1][1] - edge[0][1]);
            let l = dx.hypot(dy);
            if l == 0. {
                return Err(BAD.into());
            }
            normals.push([-dy / l, dx / l]);
        }
        let mut left = vec![];
        let mut right = vec![];
        for (i, &[mut x, mut y]) in v.iter().enumerate() {
            let a = normals[i.saturating_sub(1)];
            let b = normals[i.min(normals.len() - 1)];
            let dot = 1. + a[0] * b[0] + a[1] * b[1];
            if dot < 1e-8 {
                return Err("반전된 PATH를 분할하세요".into());
            }
            let (nx, ny) = (r * (a[0] + b[0]) / dot, r * (a[1] + b[1]) / dot);
            if i == 0 || i + 1 == v.len() {
                if e.cap == 2 {
                    let dir = if i == 0 { -1. } else { 1. };
                    x += dir * ny;
                    y -= dir * nx;
                }
                if e.cap == 1 {
                    self.polygon(
                        e,
                        (0..=32)
                            .map(|j| {
                                let (s, c) =
                                    ((j % 32) as f64 * std::f64::consts::TAU / 32.).sin_cos();
                                [x + r * c, y + r * s]
                            })
                            .collect(),
                    )?;
                }
            }
            left.push([x + nx, y + ny]);
            right.push([x - nx, y - ny]);
        }
        left.extend(right.into_iter().rev());
        left.push(left[0]);
        self.polygon(e, left)
    }
    fn visit(
        &mut self,
        cells: &BTreeMap<String, Vec<Element>>,
        id: &str,
        a: Affine,
        stack: &mut Vec<String>,
        used: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        self.visits += 1;
        if self.visits > 120000 || stack.len() >= 64 || stack.iter().any(|s| s == id) {
            return Err("GDS 계층이 순환하거나 전개 한도를 초과합니다".into());
        }
        stack.push(id.into());
        let index = self.instances.len();
        if stack.iter().map(String::len).sum::<usize>() > 1024 {
            return Err(BAD.into());
        }
        self.instances.push(Instance {
            path: format!("{} #{}", stack.join(" / "), index + 1),
            cell: id.into(),
            transform: [a.x[0], a.x[1], a.y[0], a.y[1]],
            ids: vec![],
        });
        used.insert(id.into());
        for e in cells.get(id).ok_or("GDS 참조 셀이 없습니다")? {
            if matches!(e.tag, 10 | 11) {
                let required_points = if e.tag == 10 { 1 } else { 3 };
                if e.xy.len() != required_points || e.cols == 0 || e.rows == 0 {
                    return Err(BAD.into());
                }
                for col in 0..e.cols {
                    for row in 0..e.rows {
                        let mut q = e.xy[0];
                        if e.tag == 11 {
                            for (k, v) in q.iter_mut().enumerate() {
                                *v += (e.xy[1][k] - e.xy[0][k]) * col as f64 / e.cols as f64
                                    + (e.xy[2][k] - e.xy[0][k]) * row as f64 / e.rows as f64;
                            }
                        }
                        self.visit(cells, &e.name, a.child(q, e), stack, used)?;
                    }
                }
            } else {
                self.current = index;
                let xy: Vec<_> = e.xy.iter().map(|&p| a.at(p)).collect();
                if e.tag == 9 {
                    self.path(e, &xy, a.x[0].hypot(a.x[1]))?;
                } else if xy.len() < 4 || xy.first() != xy.last() {
                    return Err(BAD.into());
                } else {
                    self.polygon(e, xy)?;
                }
            }
        }
        stack.pop();
        Ok(())
    }
}
pub fn decode(bytes: &[u8], die: &Die) -> Result<(Die, Vec<Mask>, [f64; 2]), String> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("GDS 한도 8 MiB".into());
    }
    let mut layout = Layout::default();
    let mut referenced = BTreeSet::new();
    let mut offset = 0;
    let (mut unit, mut inside, mut done) = (0., false, false);
    let mut cell = String::new();
    let mut elements = vec![];
    let mut element: Option<Element> = None;
    while offset + 4 <= bytes.len() {
        let n = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]) as usize;
        if n < 4 || !n.is_multiple_of(2) || offset + n > bytes.len() {
            return Err(BAD.into());
        }
        let tag = bytes[offset + 2];
        let data = &bytes[offset + 4..offset + n];
        offset += n;
        let short = || data.try_into().map(u16::from_be_bytes).map_err(|_| BAD);
        match tag {
            3 if data.len() == 16 && !inside => {
                unit = real(&data[8..])? * 1e9 / die.unit as f64;
                if !(1e-9..=1e7).contains(&unit) {
                    return Err(BAD.into());
                }
            }
            5 if !inside && unit > 0. => {
                inside = true;
                cell.clear();
            }
            6 if inside && element.is_none() => cell = name(data)?,
            7 if inside && element.is_none() => {
                if layout
                    .cells
                    .insert(cell.clone(), std::mem::take(&mut elements))
                    .is_some()
                {
                    return Err("중복된 GDS 셀 이름".into());
                }
                inside = false;
            }
            8..=11 | 45 if inside && element.is_none() => {
                element = Some(Element {
                    tag,
                    rows: u16::from(tag != 11),
                    cols: 1,
                    mag: 1.,
                    ..Default::default()
                })
            }
            17 if inside => {
                let e = element.take().ok_or(BAD)?;
                if e.xy.is_empty() {
                    return Err(BAD.into());
                }
                if matches!(e.tag, 10 | 11) {
                    referenced.insert(e.name.clone());
                }
                elements.push(e);
            }
            4 if !inside => {
                done = true;
                break;
            }
            12 | 20 | 21 => return Err("문자와 노드는 도형으로 변환하세요".into()),
            3..=11 | 45 => return Err(BAD.into()),
            13..=16 | 18 | 19 | 26..=28 | 33 | 46 => {
                let e = element.as_mut().ok_or(BAD)?;
                match tag {
                    13 => e.layer = short()?,
                    14 | 46 => e.dt = short()?,
                    15 => {
                        e.width =
                            i32::from_be_bytes(data.try_into().map_err(|_| BAD)?) as f64 * unit
                    }
                    16 if !data.is_empty() && data.len().is_multiple_of(8) && e.xy.is_empty() => {
                        e.xy = data
                            .chunks_exact(8)
                            .map(|v| {
                                std::array::from_fn(|k| {
                                    i32::from_be_bytes(v[k * 4..k * 4 + 4].try_into().unwrap())
                                        as f64
                                        * unit
                                })
                            })
                            .collect();
                    }
                    18 => e.name = name(data)?,
                    19 if data.len() == 4 && e.tag == 11 => {
                        e.cols = u16::from_be_bytes([data[0], data[1]]);
                        e.rows = u16::from_be_bytes([data[2], data[3]]);
                    }
                    26 => {
                        let f = short()?;
                        if f & 6 != 0 {
                            return Err("절대 각도·배율 참조는 평탄화하세요".into());
                        }
                        e.mirror = f & 0x8000 != 0;
                    }
                    27 => {
                        e.mag = real(data)?;
                        if !(1e-6..=1e6).contains(&e.mag) {
                            return Err(BAD.into());
                        }
                    }
                    28 => e.angle = real(data)?,
                    33 => e.cap = short()?,
                    _ => return Err(BAD.into()),
                }
            }
            _ => {}
        }
    }
    let cells = std::mem::take(&mut layout.cells);
    let roots: Vec<_> = cells.keys().filter(|n| !referenced.contains(*n)).collect();
    if !done || roots.len() != 1 {
        return Err("최상위 GDS 셀을 하나로 지정하고 순환 참조를 확인하세요".into());
    }
    let mut used = BTreeSet::new();
    layout.visit(
        &cells,
        roots[0],
        Affine {
            p: [0.; 2],
            x: [1., 0.],
            y: [0., 1.],
        },
        &mut vec![],
        &mut used,
    )?;
    if used.len() != cells.len() {
        return Err("GDS에 연결되지 않은 참조가 있습니다".into());
    }
    let layers = layout.layers;
    let start = die
        .origin
        .map(|v| v as f64 / crate::grid::ticks(die.unit) as f64);
    let mut lo = start;
    let mut hi = lo;
    for p in layers
        .values()
        .flat_map(|instances| instances.values())
        .flatten()
        .flatten()
    {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if !done || layers.is_empty() || layers.len() > 320 {
        return Err(BAD.into());
    }
    let [sx, sy] = die.strides();
    let mut d = die.layout();
    if die.auto || die.origin != [0, 0] {
        for (k, stride) in [sx, sy].into_iter().enumerate() {
            let cells = ((start[k] - lo[k]) / stride as f64 - 1e-7).ceil() as usize;
            if cells > 10000 {
                return Err("GDS 범위 초과".into());
            }
            lo[k] = start[k] - (cells * stride) as f64;
            d.origin[k] -= (cells * stride * crate::grid::ticks(die.unit)) as i64;
            if k == 0 {
                d.w += cells * stride;
            } else {
                d.d += cells * stride;
            }
        }
    }
    d.w = d.w.max((hi[0] - lo[0] - 1e-7).ceil() as usize);
    d.d = d.d.max((hi[1] - lo[1] - 1e-7).ceil() as usize);
    if d.w.div_ceil(sx) > 10000 || d.d.div_ceil(sy) > 10000 {
        return Err("GDS가 10,000칸을 초과합니다. 영역을 잘라 주세요".into());
    }
    let mut masks = vec![];
    let mut budget = 0usize;
    for ((l, t), polygons) in layers {
        let mut mask = Mask {
            name: format!("GDS {l}/{t}"),
            ..Default::default()
        };
        mask.extra.insert("layer".into(), l.into());
        mask.extra.insert("datatype".into(), t.into());
        let mut cells = vec![];
        for (id, polygons) in polygons {
            let start = mask.rects.len();
            let mut rows = BTreeMap::<usize, Vec<(usize, usize)>>::new();
            for poly in polygons {
                let bounds = poly.iter().fold((f64::INFINITY, 0f64), |(a, b), p| {
                    (a.min(p[1] - lo[1]), b.max(p[1] - lo[1]))
                });
                let first = bounds.0.floor() as usize;
                let last = d.d.min(bounds.1.ceil() as usize);
                budget += last.saturating_sub(first) * poly.len();
                if budget > 40_000_000 {
                    return Err("폴리곤 계산 한도 초과".into());
                }
                for j in first..last {
                    let row = rows.entry(j).or_default();
                    let y = j as f64 + 0.5 + lo[1];
                    let mut xs: Vec<usize> = poly
                        .windows(2)
                        .filter_map(|edge| {
                            let [x1, y1] = edge[0];
                            let [x2, y2] = edge[1];
                            if (y1 > y) == (y2 > y) {
                                None
                            } else {
                                Some(d.w.min(
                                    (x1 + (x2 - x1) * (y - y1) / (y2 - y1) - lo[0] - 0.5).ceil()
                                        as usize,
                                ))
                            }
                        })
                        .collect();
                    xs.sort_unstable();
                    for x in xs.chunks_exact(2) {
                        if x[0] < x[1] {
                            row.push((x[0], x[1]))
                        }
                    }
                }
            }
            let mut prev: BTreeMap<(usize, usize), usize> = BTreeMap::new();
            let mut previous = None;
            for (j, mut row) in rows {
                if previous != Some(j) {
                    prev.clear();
                }
                previous = Some(j + 1);
                row.sort_unstable();
                let mut spans = Vec::<(usize, usize)>::new();
                for (a, b) in row {
                    if let Some(last) = spans.last_mut().filter(|s| s.1 >= a) {
                        last.1 = last.1.max(b)
                    } else {
                        spans.push((a, b))
                    }
                }
                let mut next = BTreeMap::new();
                for (a, b) in spans {
                    let idx = if let Some(&idx) = prev.get(&(a, b)) {
                        mask.rects[idx][3] = j + 1;
                        idx
                    } else {
                        mask.rects.push([a, j, b, j + 1]);
                        mask.rects.len() - 1
                    };
                    next.insert((a, b), idx);
                }
                if mask.rects.len() > 4096 {
                    return Err(format!("{} 도형 4096개 초과", mask.name));
                }
                prev = next;
            }
            if start < mask.rects.len() {
                let mut instance = layout.instances[id].clone();
                instance.ids = (start..mask.rects.len()).collect();
                cells.push(instance);
            }
        }
        if !cells.is_empty() {
            mask.extra
                .insert("nativeCells".into(), serde_json::json!(cells));
        }
        if mask.rects.is_empty() {
            return Err(format!(
                "{} 마스크가 비었습니다. 더 작은 격자를 선택하세요",
                mask.name
            ));
        }
        masks.push(mask);
    }
    Ok((
        Die {
            origin: d.origin,
            w: d.w.div_ceil(sx),
            d: d.d.div_ceil(sy),
            ..die.clone()
        },
        masks,
        lo.map(|v| -v * die.unit as f64),
    ))
}
