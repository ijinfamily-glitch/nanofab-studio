use super::*;
use crate::{distance, kinetics, runtime};
type Result<T> = std::result::Result<T, String>;
impl Volume {
    pub(super) fn mechanical(&mut self, s: &Step, mask: &[bool], max: usize) -> Result<()> {
        match s.op.as_str() {
            "cmp" => self.pad(s),
            "oxide" => self.oxidation(s, mask, max),
            "epi" => self.crystal(s, mask, max),
            _ => Err("물리 모델 미지원".into()),
        }
    }
    // Preston removal, elastic pad referenced to a local moving average.
    // Normalize contact pressure over the whole field at each time slice.
    fn pad(&mut self, s: &Step) -> Result<()> {
        let w = self.w;
        let d = self.d;
        let n = w * d;
        distance::bound(n, 40)?;
        let target = s.nominal();
        if target <= 0. {
            return Ok(());
        }
        let mut height: Vec<f32> = self
            .ids
            .iter()
            .map(|&id| self.stacks[id as usize].len() as f32 * self.unit)
            .collect();
        let mut integral = vec![0f64; (w + 1) * (d + 1)];
        let mut pressure = vec![0f32; n];
        let mix = s.param("padMix", 0.);
        let density = s.param("densityPct", 0.) * 0.01;
        let dish = s.param("padDish", 0.);
        let erosion = s.param("padErosion", 0.);
        let mut exposed = if mix == 0. && density == 0. && dish == 0. && erosion == 0. {
            Vec::new()
        } else {
            vec![0f64; integral.len()]
        };
        let [rx, ry] = [0, 1].map(|i| (s.param("windowNm", 50.) / self.pitch[i]).round() as usize);
        let compliance = s.param("compliance", 10.);
        let coeff: [f32; MATERIAL_CAP] = std::array::from_fn(|i| {
            if i == 0 || i == s.param("stopMat", 0.) as usize {
                0.
            } else {
                s.ratios.get(&(i as u8)).map_or_else(
                    || {
                        self.materials.reaction(i as u8).preston
                            / self.materials.reaction(s.mat).preston
                    },
                    |x| x * 0.01,
                )
            }
        });
        let mut elapsed = 0.;
        let mut rounds = 0usize;
        while elapsed < target - 1e-5 {
            runtime::check()?;
            if rounds >= 25000 || rounds * n > 500_000_000 {
                return Err("CMP 계산 한도 · 시간이나 ROI를 줄이세요".into());
            }
            // Track the actual exposed pattern as polishing reveals buried materials.
            for y in 0..d {
                let mut exposed_row = 0.;
                let mut sum = 0.;
                for x in 0..w {
                    sum += height[y * w + x] as f64;
                    let i = (y + 1) * (w + 1) + x + 1;
                    integral[i] = integral[i - w - 1] + sum;
                    if !exposed.is_empty() {
                        let j = y * w + x;
                        let z = (height[j] / self.unit - 0.00001).ceil() as usize;
                        if z > 0 && self.stacks[self.ids[j] as usize].get(z - 1) == Some(&s.mat) {
                            exposed_row += 1.;
                        }
                        exposed[i] = exposed[i - w - 1] + exposed_row;
                    }
                }
            }
            let mut total = 0f64;
            for (i, p) in pressure.iter_mut().enumerate() {
                let (x, y) = (i % w, i / w);
                let (l, b) = (x.saturating_sub(rx), y.saturating_sub(ry));
                let (r, t) = ((x + rx + 1).min(w), (y + ry + 1).min(d));
                let at = |a: usize, b: usize| integral[b * (w + 1) + a];
                let mean = ((at(r, t) + at(l, b) - at(l, t) - at(r, b))
                    / ((r - l) * (t - b)) as f64) as f32;
                *p = (1. + (height[i] - mean) / compliance).max(0.);
                if !exposed.is_empty() {
                    let count = |a: usize, b: usize| exposed[b * (w + 1) + a];
                    let area = count(r, t) + count(l, b) - count(l, t) - count(r, b);
                    let fraction = (area / ((r - l) * (t - b)) as f64) as f32;
                    *p *= (1. + density * fraction).max(0.01);
                    let z = (height[i] / self.unit - 0.00001).ceil() as usize;
                    let film =
                        z > 0 && self.stacks[self.ids[i] as usize].get(z - 1) == Some(&s.mat);
                    *p *= (1. + mix * if film { 1. - fraction } else { fraction }).max(0.01);
                    // Weight pad contact before normalization. The stop-layer
                    // coefficient is applied afterwards and stays exactly zero.
                    *p *= 1.
                        + if film {
                            dish * fraction * fraction
                        } else {
                            erosion * fraction
                        };
                }
                total += *p as f64;
            }
            let mut peak = 0f32;
            let scale = (n as f64 / total.max(1e-10)) as f32;
            for (i, p) in pressure.iter_mut().enumerate() {
                let c = &self.stacks[self.ids[i] as usize];
                let mut z = (height[i] / self.unit - 0.00001).ceil() as usize;
                z = z.min(c.len());
                while z > 0 && c[z - 1] == 0 {
                    z -= 1;
                    height[i] = z as f32 * self.unit;
                }
                let m = if z > 0 { c[z - 1] } else { 0 };
                *p *= scale * coeff[m as usize];
                peak = peak.max(*p);
            }
            if peak == 0. {
                break;
            }
            let dt =
                (target - elapsed).min(self.unit / peak * if s.physics() == 2 { 0.25 } else { 1. });
            for (i, h) in height.iter_mut().enumerate() {
                if pressure[i] <= 0. {
                    continue;
                }
                let z = (*h / self.unit - 0.00001).ceil() as usize;
                let floor = z.saturating_sub(1) as f32 * self.unit;
                let c = &self.stacks[self.ids[i] as usize];
                let m = c.get(z.saturating_sub(1)).copied();
                let lower = if z >= 2 && c.get(z - 2).copied() == m {
                    0.
                } else {
                    floor
                };
                *h = (*h - dt * pressure[i]).max(lower);
            }
            elapsed += dt;
            rounds += 1;
        }
        self.physics_note = format!("패드 압력 갱신 {rounds}회 · 기준 {:.2} nm 제거", target);
        let unit = self.unit;
        self.physics_columns(usize::MAX, |i, c| {
            c.truncate((height[i] / unit).round() as usize);
            trim(c);
        })
    }
    fn physics_columns(&mut self, max: usize, change: impl Fn(usize, &mut Vec<u8>)) -> Result<()> {
        let mut table = HashMap::new();
        let mut bytes = 0;
        for (i, id) in self.ids.iter_mut().enumerate() {
            if i % 16384 == 0 {
                runtime::check()?;
            }
            let mut c = self.stacks[*id as usize].clone();
            change(i, &mut c);
            if c.len() > max {
                return Err("높이 한도 초과 · 자동 확장을 켜세요".into());
            }
            *id = intern(&mut table, &c, &mut bytes)?;
        }
        self.stacks = unpack(table);
        Ok(())
    }
    fn oxidation(&mut self, s: &Step, mask: &[bool], max: usize) -> Result<()> {
        let u = self.unit;
        let silicon = |m: u8| matches!(m, 1 | 3 | 12 | 13);
        let consume = s.param("consumePct", 44.) / 100.;
        let mut q = s.clone();
        let growth = s.nominal();
        q.params.insert("wallNm".into(), growth);
        let n = (growth / u).round() as usize;
        let old = self.clone();
        if n > 0 {
            self.precise(&q, n, mask, max)?;
        }
        // Extend planar oxide through an existing film using the shifted
        // Deal–Grove solution. Preserve sidewall conversion at patterned edges.
        self.physics_columns(max, |i, c| {
            if !mask.is_empty() && !mask[i] {
                return;
            }
            let src = &old.stacks[old.ids[i] as usize];
            let film = src.iter().rev().take_while(|&&m| m == s.mat).count();
            let base = src.len() - film;
            if base == 0 || !silicon(src[base - 1]) {
                return;
            }
            let dx = kinetics::oxide_delta(s, film as f32 * u) / u;
            let take = (dx * consume).round() as usize;
            let available = src[..base]
                .iter()
                .rev()
                .take(take)
                .take_while(|&&m| silicon(m))
                .count();
            let add = if available < take {
                (available as f32 / consume).round() as usize
            } else {
                dx.round() as usize
            };
            let start = base - available;
            c.truncate(start);
            c.resize(start + film + add, s.mat);
        })?;
        self.physics_note = format!(
            "산화막 없는 Si 기준 {growth:.2} nm · Si 소모 {:.2} nm",
            growth * consume
        );
        Ok(())
    }
    // Kinetic Wulff construction. The growth envelope is the intersection
    // of {100}, {110}, {111} half-spaces translated to each exposed seed.
    fn crystal(&mut self, s: &Step, mask: &[bool], max: usize) -> Result<()> {
        let seed = s.param("seedMat", 1.) as u8;
        let active = |i: usize| mask.is_empty() || mask[i];
        let radius = s.nominal();
        let [sx, sy, u] = self.pitch;
        let d110 = radius * s.param("r110", 0.85) * 2f32.sqrt();
        let d111 = radius * s.param("r111", 0.72) * 3f32.sqrt();
        let mut tops: Vec<usize> = self
            .ids
            .iter()
            .map(|&id| self.stacks[id as usize].len())
            .collect();
        let rx = (radius / sx).floor() as usize;
        let ry = (radius / sy).floor() as usize;
        let mut work = 0;
        for (i, &id) in self.ids.iter().enumerate() {
            if !active(i) || self.stacks[id as usize].last() != Some(&seed) {
                continue;
            }
            runtime::check()?;
            let (x, y) = (i % self.w, i / self.w);
            let z = self.stacks[id as usize].len();
            let x0 = x.saturating_sub(rx);
            let x1 = (x + rx + 1).min(self.w);
            let y0 = y.saturating_sub(ry);
            let y1 = (y + ry + 1).min(self.d);
            work += (x1 - x0) * (y1 - y0);
            if work > 180_000_000 {
                return Err("에피 계산 범위 초과 · ROI를 줄이세요".into());
            }
            for b in y0..y1 {
                let dy = y.abs_diff(b) as f32 * sy;
                for a in x0..x1 {
                    let j = b * self.w + a;
                    if !active(j) {
                        continue;
                    }
                    let dx = x.abs_diff(a) as f32 * sx;
                    if dx + dy > d110 {
                        continue;
                    }
                    let growth = radius.min(d110 - dx.max(dy)).min(d111 - dx - dy);
                    if growth > 0. {
                        tops[j] = tops[j].max(z + (growth / u).round() as usize);
                    }
                }
            }
        }
        self.physics_columns(max, |i, c| c.resize(tops[i], s.mat))?;
        self.physics_note = format!("결정면 3종 · 기준 성장 {radius:.2} nm");
        Ok(())
    }
}
