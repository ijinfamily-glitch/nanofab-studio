// Empirical top/middle/bottom CD model. Distances use physical nm, not cell
// indices. Each connected mask aperture has its own rotation and tilt centre.
use super::*;
use crate::distance;

struct Footprint {
    sdf: Vec<f32>,
    w: usize,
    h: usize,
    pitch: [f32; 2],
}
impl Footprint {
    fn at(&self, x: f32, y: f32) -> f32 {
        let [sx, sy] = self.pitch;
        let (x, y) = (
            x / sx + (self.w - 1) as f32 * 0.5,
            y / sy + (self.h - 1) as f32 * 0.5,
        );
        let u = x.clamp(0., self.w as f32 - 1.);
        let v = y.clamp(0., self.h as f32 - 1.);
        let (i, j) = (u as usize, v as usize);
        let sample = |r| {
            let k: usize = r * self.w + i;
            self.sdf[k] + (self.sdf[k + usize::from(i + 1 < self.w)] - self.sdf[k]) * u.fract()
        };
        let a = sample(j);
        let b = sample((j + 1).min(self.h - 1));
        a + (b - a) * v.fract() - ((x - u) * sx).hypot((y - v) * sy)
    }
}
#[derive(Clone, Copy)]
struct Layer {
    dx: f32,
    dy: f32,
    sin: f32,
    cos: f32,
    bias: f32,
}
fn layers(s: &Step, n: usize, u: f32, cd: f32) -> Vec<Layer> {
    let top = s.param("topCd", 0.);
    let top = if top > 0. { top } else { cd };
    let bottom = s.param("bottomCd", 0.);
    let bottom = if bottom > 0. {
        bottom
    } else {
        (top - 2. * n as f32 * u * (90. - s.param("angle", 90.)).to_radians().tan()).max(0.)
    };
    let middle = s.param("midCd", 0.);
    let middle = if middle > 0. {
        middle
    } else {
        (top + bottom) / 2.
    };
    let [tx, ty] = ["tiltX", "tiltY"].map(|k| s.param(k, 0.).to_radians().tan());
    let twist = s.param("twist", 0.).to_radians();
    let round = s.param("roundNm", 0.).min(n as f32 * u);
    let neck = s.param("neckNm", 0.);
    let neck_at = s.param("neckAt", 15.) / 100.;
    let bow = s.param("bow", 0.);
    let peak = (s.param("bowAt", 50.) / 100.).clamp(0.001, 0.999);
    let notch = s.param("notch", 0.);
    (0..n)
        .map(|z| {
            let t = z as f32 / n.saturating_sub(1).max(1) as f32;
            let width = if t < 0.5 {
                top + (middle - top) * 2. * t
            } else {
                middle + (bottom - middle) * (2. * t - 1.)
            };
            let b = if t < peak {
                t / peak
            } else {
                (1. - t) / (1. - peak)
            };
            let d = (round - (n - 1 - z) as f32 * u).max(0.);
            let bias = (width - cd) * 0.5 + bow * b * (2. - b)
                - neck * (1. - ((t - neck_at) / 0.15).abs()).max(0.)
                + notch * (6. * t - 5.).max(0.)
                - round
                + (round * round - d * d).max(0.).sqrt();
            let (sin, cos) = (twist * t).sin_cos();
            Layer {
                dx: z as f32 * u * tx,
                dy: z as f32 * u * ty,
                sin,
                cos,
                bias,
            }
        })
        .collect()
}

impl Volume {
    pub(super) fn contour(&mut self, s: &Step, n: usize, mask: &[bool]) -> Result<(), String> {
        let w = self.w;
        let [sx, sy, u] = self.pitch;
        let col = |i: usize| &self.stacks[self.ids[i] as usize];
        let active = |i| mask.is_empty() || mask[i];
        let mut table = HashMap::new();
        let mut bytes = 0;
        if s.op == "expose" {
            let outline: Vec<_> = (0..self.ids.len()).map(active).collect();
            let sdf = distance::signed(&outline, w, self.pitch)?;
            let slope = (90. - s.param("prAngle", 90.)).to_radians().tan();
            let depth = (s.param("exposeNm", f32::INFINITY) / u).round() as usize;
            for (i, id) in self.ids.iter_mut().enumerate() {
                let mut c = self.stacks[*id as usize].clone();
                for (k, m) in c
                    .iter_mut()
                    .rev()
                    .take(depth)
                    .take_while(|m| matches!(**m, 9 | 14))
                    .enumerate()
                {
                    if sdf[i] >= k as f32 * u * slope {
                        *m = 14;
                    }
                }
                *id = intern(&mut table, &c, &mut bytes)?;
            }
            self.stacks = unpack(table);
            return Ok(());
        }
        let rates = material_rates(s);
        let multi = s.op == "multi";
        let mut open: Vec<_> = (0..self.ids.len())
            .map(|i| {
                active(i)
                    && col(i).last().is_some_and(|&m| {
                        if multi {
                            rates[m as usize] > 0.
                        } else {
                            m == s.mat
                        }
                    })
            })
            .collect();
        let total = open.len();
        let h = self.height();
        let mut changes: HashMap<usize, Vec<u8>> = HashMap::new();
        let mut work = 0usize;
        let mut reserved = 0usize;
        let residual = (s.param("residualNm", 0.) / u).round() as usize;
        let mut points = vec![];
        let mut budgets = HashMap::new();
        let rate = s.param("loadingPct", 0.) / 100.;
        let opening = open.clone();
        for first in 0..total {
            if !open[first] {
                continue;
            }
            crate::runtime::check()?;
            points.clear();
            points.push(first);
            open[first] = false;
            let mut lo = [w, self.d];
            let mut hi = [0, 0];
            let mut index = 0;
            while index < points.len() {
                let i = points[index];
                index += 1;
                for (k, num) in [i % w, i / w].into_iter().enumerate() {
                    lo[k] = lo[k].min(num);
                    hi[k] = hi[k].max(num + 1);
                }
                for j in neighbors(i, w, total).into_iter().flatten() {
                    if open[j] {
                        open[j] = false;
                        points.push(j);
                    }
                }
            }
            let (nx, ny) = (hi[0] - lo[0], hi[1] - lo[1]);
            let (wx, wy) = (nx as f32 * sx, ny as f32 * sy);
            let cd = wx.min(wy);
            let (cx, cy) = ((lo[0] + hi[0]) as f32 * 0.5, (lo[1] + hi[1]) as f32 * 0.5);
            let pad_x = (50. / sx).ceil() as usize;
            let pad_y = (50. / sy).ceil() as usize;
            let mut density = 0.;
            if rate > 0. {
                let l = lo[0].saturating_sub(pad_x);
                let r = (hi[0] + pad_x).min(w);
                let b = lo[1].saturating_sub(pad_y);
                let t = (hi[1] + pad_y).min(self.d);
                work = work.saturating_add((r - l) * (t - b));
                if work > 180_000_000 {
                    return Err("패턴 밀도 분석 한도 · ROI를 줄이세요".into());
                }
                density = (b..t)
                    .map(|y| opening[y * w + l..y * w + r].iter().filter(|&&v| v).count())
                    .sum::<usize>() as f32
                    / ((t - b) * (r - l)) as f32;
            }
            let drag = s.param("arde", 0.) * u / cd;
            let scale = 1. - rate * density;
            let mut recipe = s.clone();
            if multi {
                recipe
                    .params
                    .insert("seconds".into(), s.param("seconds", 60.) * scale);
            }
            let depth = (scale * n as f32 / (1. + drag * n as f32)).round() as usize;
            budgets.clear();
            let mut allowed = |id: u32| {
                *budgets.entry(id).or_insert_with(|| {
                    let old = &self.stacks[id as usize];
                    let mut c = old.clone();
                    if multi {
                        timed_etch(&mut c, &recipe, u, &rates, usize::MAX, drag as f64);
                    } else {
                        modify(&mut c, s, depth, 0, h, u);
                    }
                    old.len().saturating_sub(c.len() + residual)
                })
            };
            let height = points
                .iter()
                .map(|&i| allowed(self.ids[i]))
                .max()
                .unwrap_or(0);
            if height == 0 {
                continue;
            }
            let plan = layers(s, height, u, cd);
            let mut extra = s.param("interfaceNm", 0.);
            for f in &plan {
                extra = extra.max(f.bias + f.dx.abs().max(f.dy.abs()) + s.param("interfaceNm", 0.));
            }
            if s.param("twist", 0.) != 0. {
                extra += wx.hypot(wy) * 0.5;
            }
            let px = (extra / sx).ceil() as usize;
            let py = (extra / sy).ceil() as usize;
            let (x0, x1) = (lo[0].saturating_sub(px), (hi[0] + px).min(w));
            let (y0, y1) = (lo[1].saturating_sub(py), (hi[1] + py).min(self.d));
            work = work.saturating_add((x1 - x0) * (y1 - y0) * height);
            if work > 180_000_000 {
                return Err("정밀 프로파일 한도 · ROI를 줄이세요".into());
            }
            let width = nx + 2;
            let mut bits = vec![false; width * (ny + 2)];
            for &i in &points {
                bits[(i / w - lo[1] + 1) * width + i % w - lo[0] + 1] = true;
            }
            let fp = Footprint {
                sdf: distance::signed(&bits, width, self.pitch)?,
                w: width,
                h: ny + 2,
                pitch: [sx, sy],
            };
            for y in y0..y1 {
                crate::runtime::check()?;
                for x in x0..x1 {
                    let i = y * w + x;
                    let c = col(i);
                    let limit = allowed(self.ids[i]);
                    if limit == 0 {
                        continue;
                    }
                    let mut out = None;
                    for (z, f) in plan.iter().enumerate().take(limit) {
                        let j = c.len() - 1 - z;
                        let dx = (x as f32 + 0.5 - cx) * sx - f.dx;
                        let dy = (y as f32 + 0.5 - cy) * sy - f.dy;
                        let interface = if j > 0 && c[j] != c[j - 1] {
                            s.param("interfaceNm", 0.)
                        } else {
                            0.
                        };
                        if fp.at(dx * f.cos + dy * f.sin, dy * f.cos - dx * f.sin)
                            + f.bias
                            + interface
                            >= 0.
                        {
                            if out.is_none() {
                                if !changes.contains_key(&i) {
                                    reserved += c.len() + 64;
                                    if reserved > MAX_STACK_BYTES {
                                        return Err(
                                            "식각 형상 메모리 한도 초과 · ROI를 줄이세요".into()
                                        );
                                    }
                                }
                                out = Some(changes.remove(&i).unwrap_or_else(|| c.clone()));
                            }
                            out.as_mut().unwrap()[j] = 0;
                        }
                    }
                    if let Some(out) = out {
                        changes.insert(i, out);
                    }
                }
            }
        }
        for (i, id) in self.ids.iter_mut().enumerate() {
            let old = &self.stacks[*id as usize];
            let mut c = changes.remove(&i).unwrap_or_else(|| old.clone());
            if active(i) && matches!(old.last(), Some(9 | 14)) && s.param("prRatio", 0.) > 0. {
                modify(&mut c, s, n, 0, h, u);
            }
            trim(&mut c);
            *id = intern(&mut table, &c, &mut bytes)?;
        }
        self.stacks = unpack(table);
        Ok(())
    }
}
