use crate::model::*;

pub const UNITS: [f32; 6] = [0.1, 0.2, 0.5, 1., 2.5, 5.];
pub const MAX_CELLS: usize = 1_000_000_000_000;

// Work in integer tenths of a nanometre. Remainder on binary f32 fails at 0.1 nm.
pub fn ticks(n: f32) -> usize {
    (n * 10.).round() as usize
}
pub fn snap(n: f32, u: f32) -> f32 {
    ((n / u).round() as usize * ticks(u)) as f32 / 10.
}
pub fn aligned(n: f32, u: f32) -> bool {
    let t = ticks(n);
    u > 0.
        && ticks(u) > 0
        && n.is_finite()
        && (n - t as f32 / 10.).abs() < 0.0001
        && t.is_multiple_of(ticks(u))
}
pub fn mask_pitch([x, y, _]: [f32; 3]) -> f32 {
    let (mut a, mut b) = (ticks(x), ticks(y));
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a as f32 / 10.
}
fn convert(n: usize, old: f32, new: f32) -> Result<usize, String> {
    let a = n * ticks(old);
    if !a.is_multiple_of(ticks(new)) {
        return Err(format!(
            "{} nm 길이를 {new} nm 격자로 나눌 수 없습니다",
            a as f32 / 10.
        ));
    }
    Ok(a / ticks(new))
}
impl Die {
    pub fn label(&self) -> String {
        let [x, y, z] = self.axes();
        if self.pitch.is_some() {
            format!("{x} × {y} × {z}")
        } else {
            x.to_string()
        }
    }
    pub fn axes(&self) -> [f32; 3] {
        self.pitch.unwrap_or([self.unit; 3])
    }
    pub fn cells(&self) -> usize {
        self.w * self.d * (ticks(self.max_z) / ticks(self.axes()[2]).max(1))
    }
    pub fn strides(&self) -> [usize; 2] {
        let [x, y, _] = self.axes();
        [x, y].map(|a| ticks(a) / ticks(self.unit).max(1))
    }
    pub fn layout(&self) -> Self {
        let [x, y] = self.strides();
        Self {
            w: self.w * x,
            d: self.d * y,
            pitch: None,
            ..self.clone()
        }
    }
}
impl Project {
    pub fn resampled(&self, unit: f32) -> Result<Self, String> {
        self.regrid([unit; 3])
    }
    pub fn regrid(&self, axes: [f32; 3]) -> Result<Self, String> {
        if !axes.iter().all(|a| UNITS.contains(a)) {
            return Err("지원하지 않는 격자".into());
        }
        let [x, y, z] = axes;
        let unit = mask_pitch(axes);
        let old = self.die.axes();
        let mut next = self.clone();
        let d = &mut next.die;
        d.w = convert(d.w, old[0], x)?;
        d.d = convert(d.d, old[1], y)?;
        d.unit = unit;
        d.pitch = (axes != [unit; 3]).then_some(axes);
        next.version = if d.pitch.is_some() { 2 } else { 1 };
        if d.w > 10000 || d.d > 10000 || d.w < 2 || d.d < 2 {
            return Err(format!(
                "{} × {}칸 · X와 Y는 각 2~10,000칸입니다. ROI를 줄이세요",
                d.w, d.d
            ));
        }
        if d.cells() > MAX_CELLS {
            return Err("1조 칸 한도 초과 · 높이 한도나 ROI를 줄이세요".into());
        }
        if !aligned(d.max_z, z) {
            return Err("높이 한도가 Z 격자의 배수가 아닙니다".into());
        }
        let k = ticks(self.die.unit) as f64 / ticks(unit) as f64;
        for m in &mut next.masks {
            for xy in m.rects.iter_mut().flatten() {
                *xy = convert(*xy, self.die.unit, unit)?;
            }
            let scale = |a: &mut f32| *a = (*a as f64 * k) as f32;
            for path in &mut m.paths {
                path.points.iter_mut().flatten().for_each(scale);
                scale(&mut path.width);
            }
            m.circles.iter_mut().flatten().for_each(scale);
            if let Some(v) = m
                .extra
                .get_mut("nativeArray")
                .and_then(|v| v.get_mut("pitch"))
                .and_then(|v| v.as_array_mut())
            {
                for a in v {
                    if let Some(n) = a.as_f64() {
                        *a = (n * k).into();
                    }
                }
            }
        }
        for s in &mut next.steps {
            if !has_nm(&s.op) && !aligned(s.nm, z) {
                s.nm = z;
            }
            if !aligned(s.nm, z) || s.op == "stack" && !aligned(s.param("secondNm", 10.), z) {
                return Err(format!(
                    "{}의 막 두께를 {z} nm 격자로 표현할 수 없습니다",
                    s.name
                ));
            }
        }
        next.validate()?;
        Ok(next)
    }
    pub fn region(&self, roi: [usize; 4], unit: f32) -> Result<Self, String> {
        self.region_xyz(roi, [unit; 3])
    }
    pub fn region_xyz(&self, [x, y, w, d]: [usize; 4], axes: [f32; 3]) -> Result<Self, String> {
        if w < 2 || d < 2 || x.saturating_add(w) > self.die.w || y.saturating_add(d) > self.die.d {
            return Err("영역이 도면 범위를 벗어납니다".into());
        }
        let mut p = self.clone();
        p.name = format!("{} · ROI", p.name);
        p.extra.remove("nativeBookmarks");
        p.die.w = w;
        p.die.d = d;
        let [sx, sy] = self.die.strides();
        let (x, y, w, d) = (x * sx, y * sy, w * sx, d * sy);
        for m in &mut p.masks {
            m.extra.remove("nativeArray");
            m.rects.retain_mut(|r| {
                for (i, coord) in r.iter_mut().enumerate() {
                    let (off, n) = if i % 2 == 0 { (x, w) } else { (y, d) };
                    *coord = coord.saturating_sub(off).min(n)
                }
                r[0] < r[2] && r[1] < r[3]
            });
            for [cx, cy, _] in &mut m.circles {
                *cx -= x as f32;
                *cy -= y as f32;
            }
            m.circles.retain(|&[a, b, r]| {
                a + r > 0. && b + r > 0. && a - r < w as f32 && b - r < d as f32
            });
            m.paths.retain_mut(|path| {
                for [a, b] in &mut path.points {
                    *a -= x as f32;
                    *b -= y as f32;
                }
                let [l, b, r, t] = path.bounds();
                r > 0. && t > 0. && l < w as f32 && b < d as f32
            });
            // Retain the original centers for circles crossing the ROI boundary.
            m.extra.insert("clipToRegion".into(), true.into());
        }
        p.regrid(axes)
    }
}

// Screening estimates for planning, not a memory reservation. Count XY passes,
// additional temporary maps, and the cost of a representative stack dictionary.
pub struct Estimate {
    pub cells: usize,
    pub mib: f64,
    pub ms: f64,
    pub pressure: bool,
}
impl Project {
    pub fn estimate(&self) -> Estimate {
        let d = &self.die;
        let [x, y, z] = d.axes();
        let area = d.w * d.d;
        let nz = ticks(d.max_z) / ticks(z);
        let mut passes = 1.;
        let mut per_site = 16usize;
        let mut combinations = 1usize;
        let mut height = 0usize;
        let mut unique = std::collections::BTreeSet::new();
        for s in self.steps.iter().filter(|s| !s.off) {
            let n = (s.nm / z).round() as usize;
            if s.mask >= 0
                && unique.insert((
                    s.mask,
                    s.param("dx", 0.).to_bits(),
                    s.param("dy", 0.).to_bits(),
                    s.param("bias", 0.).to_bits(),
                ))
            {
                combinations = (combinations * 2).min(area);
            }
            let surface = matches!(
                s.op.as_str(),
                "cvd"
                    | "pvd"
                    | "coat"
                    | "ald"
                    | "spacer"
                    | "metal"
                    | "wet"
                    | "strip"
                    | "release"
                    | "lateral"
            );
            if surface {
                let growing = matches!(
                    s.op.as_str(),
                    "cvd" | "pvd" | "coat" | "ald" | "spacer" | "metal"
                );
                let steps = if growing {
                    let quantum = ticks(d.unit);
                    let rounds = n * ticks(z) / quantum;
                    let span = [ticks(x) / quantum, ticks(y) / quantum]
                        .into_iter()
                        .filter(|a| *a <= rounds)
                        .max()
                        .unwrap_or(1);
                    per_site = per_site.max(16 + 4 * (span + 1));
                    rounds.max(1)
                } else if s.op == "strip" {
                    1
                } else {
                    (s.nm / x.min(y).min(z)).round().max(1.) as usize
                };
                passes += steps as f64
                    * if matches!(s.op.as_str(), "wet" | "release" | "strip" | "lateral") {
                        6.
                    } else {
                        1.5
                    };
                combinations = combinations.saturating_mul(steps.min(32) + 1).min(area);
                per_site = per_site.max(32);
            }
            if s.params.contains_key("bow")
                || s.params.contains_key("notch")
                || s.params.contains_key("arde")
                || s.param("angle", 90.) < 90.
            {
                per_site = per_site.max(48);
                passes += 10.;
                combinations = (combinations * 32).min(area);
            }
            height = match s.op.as_str() {
                "stack" => {
                    height
                        + ((s.nm + s.param("secondNm", 10.)) * s.param("cycles", 2.) / z).round()
                            as usize
                }
                "fill" => height.max(n),
                "deposit" | "resist" | "epi" | "selective" | "oxide" | "base" => height + n,
                _ if surface => height + n,
                _ => height,
            };
            passes += if combinations == 1 && s.mask < 0 {
                0.05
            } else {
                1.
            };
        }
        let stacks = combinations * (height.min(nz) + 128);
        let bytes = area * per_site + stacks.min(384 << 20) * 3;
        let mib = 128. + bytes as f64 / 1048576.;
        Estimate {
            cells: d.cells(),
            mib,
            ms: 0.3 + area as f64 / 1e6 * passes * 3.5,
            pressure: stacks > 384 << 20 || mib > 12000.,
        }
    }
}
