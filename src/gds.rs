// Flattened GDSII BOUNDARY and BOX. Sample scan lines through cell centers.
use crate::model::{Die, Mask};
use std::collections::BTreeMap;
type Point = [f64; 2];
type Layers = BTreeMap<(u16, u16), Vec<Vec<Point>>>;
const BAD: &str = "단일 셀 GDSII 도면의 레코드를 확인하세요";
pub fn decode(bytes: &[u8], die: &Die) -> Result<(Die, Vec<Mask>, [f64; 2]), String> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("GDS 한도 8 MiB".into());
    }
    let mut layers = Layers::new();
    let mut offset = 0;
    let (mut unit, mut cell, mut inside, mut done, mut closed) = (0., false, false, false, false);
    let (mut layer, mut datatype, mut boundary, mut count) = (0, 0, false, 0);
    let mut lo = [0f64; 2];
    let mut hi = lo;
    while offset + 4 <= bytes.len() {
        let n = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]) as usize;
        if n < 4 || !n.is_multiple_of(2) || offset + n > bytes.len() {
            return Err(BAD.into());
        }
        let tag = bytes[offset + 2];
        let data = &bytes[offset + 4..offset + n];
        offset += n;
        match tag {
            3 if data.len() == 16 && data[8] < 128 => {
                let mantissa = data[9..].iter().fold(0., |v, &b| v * 256. + b as f64);
                unit = mantissa * 16_f64.powi(data[8] as i32 - 64 - 14) * 1e9 / die.unit as f64;
                if !(1e-9..=1e7).contains(&unit) {
                    return Err(BAD.into());
                }
            }
            5 => {
                if cell {
                    return Err("여러 셀은 하나로 평탄화 후 불러오세요".into());
                }
                cell = true;
                inside = true
            }
            7 if inside && !boundary => {
                closed = true;
                inside = false
            }
            8 | 45 if inside && !boundary => {
                boundary = true;
                datatype = 0;
                layer = 0;
            }
            9..=12 | 20 | 21 => return Err("PATH·문자·참조를 BOUNDARY로 변환하세요".into()),
            13 | 14 | 46 if boundary && data.len() == 2 => {
                let val = u16::from_be_bytes([data[0], data[1]]);
                if tag == 13 {
                    layer = val
                } else {
                    datatype = val
                }
            }
            16 if boundary && data.len() >= 32 && data.len().is_multiple_of(8) && unit > 0. => {
                count += data.len() / 8;
                if count > 120000 {
                    return Err("GDS 꼭짓점 한도 12만 개".into());
                }
                let polygon: Vec<Point> = data
                    .chunks_exact(8)
                    .map(|chunk| {
                        std::array::from_fn(|i| {
                            let v = i32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap())
                                as f64
                                * unit;
                            lo[i] = lo[i].min(v);
                            hi[i] = hi[i].max(v);
                            v
                        })
                    })
                    .collect();
                if polygon.first() != polygon.last() {
                    return Err(BAD.into());
                }
                layers.entry((layer, datatype)).or_default().push(polygon);
                boundary = false;
            }
            4 if closed => {
                done = true;
                break;
            }
            3 | 4 | 7 | 8 | 13 | 14 | 16 | 45 | 46 => return Err(BAD.into()),
            _ => {}
        }
    }
    if !done || layers.is_empty() || layers.len() > 320 {
        return Err(BAD.into());
    }
    let mut d = die.clone();
    d.w = d.w.max((hi[0] - lo[0] - 1e-7).ceil() as usize);
    d.d = d.d.max((hi[1] - lo[1] - 1e-7).ceil() as usize);
    if d.w > 10000 || d.d > 10000 {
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
        let mut rows = vec![Vec::<(usize, usize)>::new(); d.d];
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
            for (j, row) in rows.iter_mut().enumerate().take(last).skip(first) {
                let y = j as f64 + 0.5 + lo[1];
                let mut xs: Vec<usize> =
                    poly.windows(2)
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
        for (j, mut row) in rows.into_iter().enumerate() {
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
        if mask.rects.is_empty() {
            return Err(format!(
                "{} 마스크가 비었습니다. 더 작은 격자를 선택하세요",
                mask.name
            ));
        }
        masks.push(mask);
    }
    Ok((d, masks, lo.map(|v| -v * die.unit as f64)))
}
