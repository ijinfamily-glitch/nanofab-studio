// Geometry-only checks. A floor shared by two nominal sites is a merged opening.
use crate::{
    engine::{neighbors, Volume},
    inspect::{self, Opening},
    model::Mask,
};
use std::collections::HashMap;
pub struct Finding {
    pub xyz: [usize; 3],
    pub label: String,
    pub bad: bool,
    pub hole: Option<Opening>,
}
impl Finding {
    pub fn text(&self, v: &Volume) -> String {
        let [x, y, z] = v.position_nm(self.xyz);
        let mut s = format!("{}  ·  {x}, {y}, {z} nm", self.label);
        if let Some(o) = &self.hole {
            let [a, b, c] = o.cd;
            s.push_str(&format!(
                "
CD {a} / {b} / {c} nm
깊이 {} nm  ·  {:.1}°",
                o.depth, o.angle
            ));
        }
        s
    }
}
pub fn holes(v: &Volume, m: &Mask, target: f32) -> Result<Vec<Finding>, String> {
    let height = v.height();
    let mut findings = vec![];
    let mut regions = vec![];
    let mut seen = vec![0u32; v.ids.len()];
    let mut counts = vec![0usize];
    let mut edges = vec![false];
    let mut todo = Vec::new();
    let level = (target / v.unit).round() as usize;
    let mut centers: Vec<_> = m
        .circles
        .iter()
        .map(|&[x, y, _]| (x, y))
        .chain(
            m.rects
                .iter()
                .map(|&[x, y, a, b]| ((x + a) as f32 / 2., (y + b) as f32 / 2.)),
        )
        .collect();
    for path in m.paths.iter().filter(|p| p.width == 0.) {
        let [l, b, r, t] = path.bounds();
        let y = (b + t) * 0.5;
        let mut runs = vec![];
        path.spans(y, 0., &mut runs);
        if let Some((x, a)) = runs
            .into_iter()
            .max_by(|(a, b), (c, d)| (b - a).total_cmp(&(d - c)))
        {
            centers.push(((x + a) / 2., y));
        } else {
            centers.push(((l + r) / 2., y))
        }
    }
    let pitch = crate::grid::mask_pitch(v.pitch);
    for (x, y) in centers {
        let (x, y) = (
            x / (v.pitch[0] / pitch).round(),
            y / (v.pitch[1] / pitch).round(),
        );
        if x < 0. || y < 0. || x >= v.w as f32 || y >= v.d as f32 {
            continue;
        }
        let (x, y) = (x as usize, y as usize);
        let hole = inspect::opening(v, x, y);
        let z = v.col(x, y).len();
        let label = match &hole {
            None => "미개구/경계",
            Some(h) if h.floor > target + 0.001 => "미달",
            Some(h) if h.floor < target - 0.001 => "과식각",
            _ => "목표 도달",
        };
        let i = y * v.w + x;
        if z <= level && level < height && seen[i] == 0 {
            let id = counts.len() as u32;
            edges.push(false);
            counts.push(0);
            todo.push(i);
            seen[i] = id;
            while let Some(j) = todo.pop() {
                for k in neighbors(j, v.w, v.ids.len()) {
                    if let Some(k) = k {
                        if seen[k] == 0
                            && v.stacks[v.ids[k] as usize].get(level).copied().unwrap_or(0) == 0
                        {
                            seen[k] = id;
                            todo.push(k);
                        }
                    } else {
                        edges[id as usize] = true;
                    }
                }
            }
        }
        let group = seen[i] as usize;
        counts[group] += 1;
        regions.push(group);
        findings.push(Finding {
            xyz: [x, y, z],
            label: label.into(),
            bad: label != "목표 도달",
            hole,
        });
    }
    if findings.is_empty() {
        return Err("검사할 홀 중심이 없습니다".into());
    }
    for (f, g) in findings.iter_mut().zip(regions) {
        if g != 0 && (counts[g] > 1 || edges[g]) {
            f.bad = true;
            let prefix = if counts[g] > 1 {
                "홀 합병"
            } else {
                "경계 연결"
            };
            if f.label == "목표 도달" {
                f.label = prefix.into()
            } else {
                f.label = format!("{prefix} · {}", f.label)
            }
        }
    }
    findings.sort_by_key(|f| !f.bad);
    Ok(findings)
}
// Minimum nonzero vertical run, per material. No claim about lateral isolation.
pub fn thinnest(v: &Volume, mat: u8, limit: f32) -> Option<Finding> {
    let mut positions = HashMap::new();
    for (i, &id) in v.ids.iter().enumerate() {
        positions.entry(id).or_insert(i);
    }
    let mut best = None;
    for (k, c) in v.stacks.iter().enumerate() {
        let Some(&i) = positions.get(&(k as u32)) else {
            continue;
        };
        let mut z = 0;
        while z < c.len() {
            if c[z] != mat {
                z += 1;
                continue;
            }
            let start = z;
            while z < c.len() && c[z] == mat {
                z += 1;
            }
            let n = z - start;
            if best.is_none_or(|(prev, _, _)| n < prev) {
                best = Some((n, i, start));
            }
        }
    }
    best.map(|(n, i, z)| {
        let t = n as f32 * v.unit;
        Finding {
            xyz: [i % v.w, i / v.w, z],
            label: format!(
                "남은 막 수직 최소 {t} nm · {}",
                if t < limit {
                    "미달"
                } else {
                    "막 누락 미검사"
                }
            ),
            bad: t < limit,
            hole: None,
        }
    })
}
#[derive(Clone)]
pub struct Net {
    pub a: [usize; 3],
    pub b: [usize; 3],
    pub expected: bool,
}
pub fn wiring(v: &Volume, pairs: &[Net]) -> Vec<Finding> {
    pairs
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let (msg, bad) = match inspect::connected(v, n.a, n.b) {
                Ok(val) if val == n.expected => ("정상", false),
                Ok(true) => ("Short 의심", true),
                Ok(false) => ("Open 의심", true),
                Err(_e)
                    if [n.a, n.b].iter().any(|&[x, y, z]| {
                        x >= v.w || y >= v.d || !inspect::conductive(v, v.at(x, y, z))
                    }) =>
                {
                    ("단자 없음", true)
                }
                Err(_) => ("검사 한도 초과", true),
            };
            Finding {
                xyz: n.a,
                label: format!("배선 {} · {msg}", i + 1),
                bad,
                hole: None,
            }
        })
        .collect()
}
