use crate::model::*;
fn integer(x: f64) -> Result<usize, String> {
    if (x - x.round()).abs() > 1e-6 {
        return Err("이 격자로는 원래 치수를 정확히 유지할 수 없습니다".into());
    }
    Ok(x.round() as usize)
}
impl Project {
    pub fn resampled(&self, unit: f32) -> Result<Self, String> {
        if ![0.5, 1., 2.5, 5.].contains(&unit) {
            return Err("지원하지 않는 격자".into());
        }
        let k = self.die.unit as f64 / unit as f64;
        let mut next = self.clone();
        let scale = |n: usize| integer(n as f64 * k);
        next.die.w = scale(self.die.w)?;
        next.die.d = scale(self.die.d)?;
        next.die.unit = unit;
        for m in &mut next.masks {
            for xy in m.rects.iter_mut().flatten() {
                *xy = scale(*xy)?;
            }
            for path in &mut m.paths {
                for xy in path.points.iter_mut().flatten() {
                    *xy = (*xy as f64 * k) as f32;
                }
                path.width = (path.width as f64 * k) as f32;
            }
            for xy in m.circles.iter_mut().flatten() {
                *xy = (*xy as f64 * k) as f32;
            }
        }
        for s in &mut next.steps {
            if !has_nm(&s.op) && s.nm % unit != 0. {
                s.nm = unit
            }
            if s.nm % unit != 0. || s.op == "stack" && s.param("secondNm", 10.) % unit != 0. {
                return Err(format!(
                    "{}의 막 두께를 {} nm 격자로 표현할 수 없습니다",
                    s.name, unit
                ));
            }
        }
        next.validate()?;
        Ok(next)
    }
    pub fn region(&self, [x, y, w, d]: [usize; 4], unit: f32) -> Result<Self, String> {
        if w < 2 || d < 2 || x + w > self.die.w || y + d > self.die.d {
            return Err("영역이 도면 범위를 벗어납니다".into());
        }
        let mut p = self.clone();
        p.name = format!("{} · ROI", p.name);
        p.die.w = w;
        p.die.d = d;
        for m in &mut p.masks {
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
        p.resampled(unit)
    }
}
