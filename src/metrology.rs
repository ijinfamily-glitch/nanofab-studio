use crate::{distance, engine::Volume};
use std::collections::HashMap;

#[derive(Clone, Copy, Default)]
pub struct Area {
    pub raw: f64,
    pub smooth: f64,
    pub landing: f64,
    pub site: Option<[usize; 3]>,
}
// XY interface length by four-direction Crofton quadrature, integrated over
// vertical runs. Purely axis-aligned contacts keep exact planar face areas.
pub fn area(v: &Volume, [a, b]: [u8; 2]) -> Area {
    let mut out = Area::default();
    if a == b || a == 0 || b == 0 {
        return out;
    }
    let touches = |x: u8, y: u8| (x == a && y == b) || (x == b && y == a);
    let vertical: Vec<_> = v
        .stacks
        .iter()
        .map(|c| {
            let mut it = c
                .windows(2)
                .enumerate()
                .filter(|(_, p)| touches(p[0], p[1]))
                .map(|(i, _)| i);
            let first = it.next();
            (it.count() + usize::from(first.is_some()), first)
        })
        .collect();
    let mut cache = HashMap::new();
    let mut counts = [0u64; 5];
    for (i, &id) in v.ids.iter().enumerate() {
        let x = i % v.w;
        let y = i / v.w;
        let (n, z) = vertical[id as usize];
        counts[4] += n as u64;
        if out.site.is_none() {
            out.site = z.map(|k| [x, y, k]);
        }
        for (axis, delta) in [1, v.w, v.w + 1, v.w - 1].into_iter().enumerate() {
            if axis > 0 && y == 0 || matches!(axis, 0 | 2) && x == 0 || axis == 3 && x + 1 == v.w {
                continue;
            }
            let other = v.ids[i - delta];
            if id == other {
                continue;
            }
            let pair = (id.min(other), id.max(other));
            let (n, z) = cache.get(&pair).copied().unwrap_or_else(|| {
                let mut it = v.stacks[id as usize]
                    .iter()
                    .zip(&v.stacks[other as usize])
                    .enumerate()
                    .filter(|(_, (&x, &y))| touches(x, y))
                    .map(|(i, _)| i);
                let z = it.next();
                let r = (it.count() + usize::from(z.is_some()), z);
                if cache.len() < 131072 {
                    cache.insert(pair, r);
                }
                r
            });
            counts[axis] += n as u64;
            if axis < 2 && out.site.is_none() {
                out.site = z.map(|k| [x, y, k]);
            }
        }
    }
    let [x, y, z] = v.pitch.map(f64::from);
    let [nx, ny, d1, d2, nz] = counts.map(|n| n as f64);
    out.landing = nz * x * y;
    let side = nx * y + ny * x;
    out.raw = out.landing + side * z;
    let angle = y.atan2(x);
    let curved = (nx * y * angle
        + ny * x * (std::f64::consts::FRAC_PI_2 - angle)
        + (d1 + d2) * x * y / x.hypot(y) * std::f64::consts::FRAC_PI_4)
        * 0.5;
    // Preserve exact box and isolated plane results when diagonal samples
    // carry no evidence of a curved boundary or cross a third material.
    let use_curve = nx > 0. && ny > 0. && d1 + d2 < 1.91 * (nx + ny) && curved > 0.64 * side;
    out.smooth = out.landing + if use_curve { curved.min(side) } else { side } * z;
    out
}

#[derive(Clone, Copy, Debug)]
pub struct Isolation {
    pub distance: f32,
    pub film: f32,
    pub missing: bool,
    pub xyz: [usize; 3],
    pub closest: [usize; 3],
}
pub fn isolation(v: &Volume, [a, b]: [u8; 2], film: u8) -> Result<Isolation, String> {
    if a == b || [a, b].contains(&film) || [a, b, film].contains(&0) {
        return Err("서로 다른 전극 두 개와 절연막을 선택하세요".into());
    }
    let mut lo = [v.w, v.d, v.height()];
    let mut hi = [0; 3];
    let mut seen = [false; 2];
    let spans: Vec<_> = v
        .stacks
        .iter()
        .map(|c| {
            let mut flag = [false; 2];
            let mut z0 = c.len();
            let mut z1 = 0;
            for (z, &m) in c.iter().enumerate() {
                if m == a || m == b {
                    flag[usize::from(m == b)] = true;
                    z0 = z0.min(z);
                    z1 = z + 1;
                }
            }
            (flag, z0, z1)
        })
        .collect();
    for (i, &k) in v.ids.iter().enumerate() {
        let (flag, z0, z1) = spans[k as usize];
        if z1 == 0 {
            continue;
        }
        for j in 0..2 {
            seen[j] |= flag[j];
        }
        let p = [i % v.w, i / v.w, z0];
        let q = [p[0] + 1, p[1] + 1, z1];
        for j in 0..3 {
            lo[j] = lo[j].min(p[j]);
            hi[j] = hi[j].max(q[j]);
        }
    }
    if !seen.into_iter().all(|v| v) {
        return Err("현재 단계에 전극 쌍이 없습니다".into());
    }
    let [w, d, h] = std::array::from_fn(|j| hi[j] - lo[j]);
    distance::bound(w * d * h, 10)?;
    let xyz = |k: usize| [lo[0] + k / h % w, lo[1] + k / h / w, lo[2] + k % h];
    let at = |k: usize| {
        let [x, y, z] = xyz(k);
        v.at(x, y, z)
    };
    let mut field: Vec<_> = (0..w * d * h)
        .map(|i| if at(i) == a { 0. } else { f32::INFINITY })
        .collect();
    distance::edt(&mut field, [w, d, h], v.pitch, true)?;
    let mut best = Isolation {
        distance: f32::INFINITY,
        film: f32::INFINITY,
        missing: false,
        xyz: lo,
        closest: lo,
    };
    for (i, &r) in field.iter().enumerate() {
        if r < best.distance && at(i) == b {
            best.distance = r;
            best.closest = xyz(i);
        }
    }
    best.distance = best.distance.sqrt();
    // Only runs bracketed by the selected electrodes are film candidates.
    // A complete absence of film is an explicit zero, never an ignored run.
    for (axis, (lines, len, stride)) in [(d * h, w, h), (w * h, d, w * h), (w * d, h, 1)]
        .into_iter()
        .enumerate()
    {
        for j in 0..lines {
            if j.is_multiple_of(16384) {
                crate::runtime::check()?;
            }
            let base = match axis {
                0 => j / h * w * h + j % h,
                1 => j,
                _ => j * h,
            };
            let mut prev = 0;
            let mut run = 0;
            let mut air = false;
            for k in 0..len {
                let i = base + k * stride;
                let m = at(i);
                if m == film {
                    run += 1;
                    continue;
                }
                if m == 0 {
                    air = true;
                    continue;
                }
                if (m == a && prev == b) || (m == b && prev == a) {
                    let t = run as f32 * v.pitch[axis];
                    if t < best.film {
                        best.film = t;
                        best.xyz = xyz(i);
                    }
                    best.missing |= air || run == 0;
                }
                run = 0;
                air = false;
                prev = m;
            }
        }
    }
    if !best.film.is_finite() {
        best.xyz = best.closest;
    }
    Ok(best)
}
