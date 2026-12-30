use super::*;
use crate::{distance, kinetics, runtime};
type Result<T> = std::result::Result<T, String>;
impl Volume {
    pub(super) fn mechanical(&mut self, s: &Step, mask: &[bool], max: usize) -> Result<()> {
        // Identical columns under identical conditions share the solution,
        // including stop layers and consumption through an existing oxide.
        if self.ids.len() > 1 && self.stacks.len() == 1 && mask.iter().all(|&b| b) {
            let mut plane = Volume {
                w: 1,
                d: 1,
                ids: vec![0],
                stacks: self.stacks.clone(),
                unit: self.unit,
                pitch: self.pitch,
                materials: self.materials.clone(),
                origin: self.origin,
                peak: self.peak,
                seal_nm: None,
                carry: None,
                physics_note: String::new(),
            };
            plane.mechanical(s, &[], max)?;
            self.stacks = plane.stacks;
            self.physics_note = plane.physics_note;
            return Ok(());
        }
        match s.op.as_str() {
            "cmp" => self.pad(s),
            "oxide" => self.oxidation(s, mask, max),
            "epi" => self.rounded_growth(s, mask, max),
            _ => Err("물리 모델 미지원".into()),
        }
    }
    // Preston removal, elastic pad referenced to a local moving average.
    // Normalize contact pressure over the whole field at each time slice.
    fn pad(&mut self, s: &Step) -> Result<()> {
        let w = self.w;
        let d = self.d;
        let n = w * d;
        let capacity = distance::capacity(40);
        if n > capacity {
            return self.split_field(&[], capacity, s.param("windowNm", 50.), false, |v, _| {
                v.pad(s)
            });
        }
        let target = s.nominal();
        if target <= 0. {
            return Ok(());
        }
        // Keep the surface in fractional cell indices. Casting a tall 0.1 nm
        // stack to f32 nanometres and back can select a nonexistent top cell.
        let unit = f64::from(self.unit);
        let mut height: Vec<f64> = self
            .ids
            .iter()
            .map(|&id| self.stacks[id as usize].len() as f64)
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
        let mut elapsed = 0f64;
        let mut rounds = 0usize;
        while elapsed < f64::from(target) - 1e-5 {
            runtime::check()?;
            // Track the actual exposed pattern as polishing reveals buried materials.
            for y in 0..d {
                let mut exposed_row = 0.;
                let mut sum = 0.;
                for x in 0..w {
                    sum += height[y * w + x];
                    let i = (y + 1) * (w + 1) + x + 1;
                    integral[i] = integral[i - w - 1] + sum;
                    if !exposed.is_empty() {
                        let j = y * w + x;
                        let z = (height[j] - 0.00001).ceil() as usize;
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
                let mean = (at(r, t) + at(l, b) - at(l, t) - at(r, b)) / ((r - l) * (t - b)) as f64;
                *p = (1. + ((height[i] - mean) * unit) as f32 / compliance).max(0.);
                if !exposed.is_empty() {
                    let count = |a: usize, b: usize| exposed[b * (w + 1) + a];
                    let area = count(r, t) + count(l, b) - count(l, t) - count(r, b);
                    let fraction = (area / ((r - l) * (t - b)) as f64) as f32;
                    *p *= (1. + density * fraction).max(0.01);
                    let z = (height[i] - 0.00001).ceil() as usize;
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
                let mut z = (height[i] - 0.00001).ceil() as usize;
                z = z.min(c.len());
                while z > 0 && c[z - 1] == 0 {
                    z -= 1;
                    height[i] = z as f64;
                }
                let m = if z > 0 { c[z - 1] } else { 0 };
                *p *= scale * coeff[m as usize];
                peak = peak.max(*p);
            }
            if peak == 0. {
                break;
            }
            let dt = ((f64::from(target) - elapsed) as f32)
                .min(self.unit / peak * if s.physics() == 2 { 0.25 } else { 1. });
            for (i, h) in height.iter_mut().enumerate() {
                if pressure[i] <= 0. {
                    continue;
                }
                let z = (*h - 0.00001).ceil() as usize;
                let floor = z.saturating_sub(1) as f64;
                let c = &self.stacks[self.ids[i] as usize];
                let m = c.get(z.saturating_sub(1)).copied();
                let lower = if z >= 2 && c.get(z - 2).copied() == m {
                    0.
                } else {
                    floor
                };
                *h = (*h - f64::from(dt) * f64::from(pressure[i]) / unit).max(lower);
            }
            if elapsed + f64::from(dt) == elapsed {
                return Err("연마 속도에 비해 시간 간격이 너무 작습니다".into());
            }
            elapsed += f64::from(dt);
            rounds += 1;
        }
        self.physics_note = format!("패드 압력 갱신 {rounds}회 · 기준 {:.2} nm 제거", target);
        self.physics_columns(usize::MAX, |i, c| {
            c.truncate(height[i].round() as usize);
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
        let solution = std::mem::take(&mut self.physics_note);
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
        if !solution.is_empty() {
            self.physics_note.push_str(" · ");
            self.physics_note.push_str(&solution);
        }
        Ok(())
    }
}
