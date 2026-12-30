use super::*;
use crate::distance;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
type Result<T> = std::result::Result<T, String>;
fn silicon(m: u8) -> bool {
    matches!(m, 1 | 3 | 12 | 13)
}
impl Volume {
    pub(super) fn precise(&mut self, s: &Step, n: usize, mask: &[bool], max: usize) -> Result<()> {
        let wet = matches!(s.op.as_str(), "wet" | "release");
        let oxide = s.op == "oxide";
        let u = self.unit;
        let depth = n as f32 * u;
        let consume = if oxide {
            s.param("consumePct", 44.) / 100.
        } else {
            0.
        };
        let side = if oxide { s.param("wallNm", 0.) } else { depth };
        let h = self.height();
        let (outside, keys) = crate::compressed::outside(self)?;
        let low = outside
            .iter()
            .map(|c| c.iter().position(|&m| m == 255).unwrap_or(c.len()))
            .min()
            .unwrap_or(0);
        let reach = if wet {
            depth * s.ratios.values().copied().fold(100., f32::max) / 100.
        } else {
            consume * depth
        };
        let start = low.saturating_sub(2 + (reach / u).ceil() as usize);
        let nz = h - start + if wet { 1 } else { n.max(1) + 1 };
        let capacity = distance::capacity(if wet { 26 } else { 14 }) / nz;
        if self.ids.len() > capacity {
            drop(outside);
            drop(keys);
            return self.split_field(mask, capacity, side.max(reach), true, |v, bits| {
                v.precise(s, n, bits, max)
            });
        }
        let size = nz * self.ids.len();
        let dims = [self.w, self.d, nz];
        let source = |i: usize, z: usize| {
            outside[keys[i] as usize]
                .get(z + start)
                .copied()
                .unwrap_or(255)
        };
        let exposed = |i, z| source(i, z) == 255;
        let active = |i| mask.is_empty() || mask[i];
        let mut field = vec![f32::INFINITY; size];
        if wet {
            self.wet_front(s, dims, &mut field, source, active, depth)?;
        } else {
            field.par_chunks_mut(nz).enumerate().for_each(|(i, line)| {
                for (z, x) in line.iter_mut().enumerate() {
                    let m = source(i, z);
                    if if oxide {
                        silicon(m)
                    } else {
                        m != 0 && m != 255
                    } {
                        *x = 0.;
                    }
                }
            });
            let mut pitch = self.pitch;
            if oxide {
                pitch[0] *= depth / side.max(1e-6);
                pitch[1] *= depth / side.max(1e-6);
            }
            distance::edt(&mut field, dims, pitch, false)?;
            if oxide && consume > 0. {
                let mut inward = vec![f32::INFINITY; size];
                inward.par_chunks_mut(nz).enumerate().for_each(|(i, line)| {
                    for (z, x) in line.iter_mut().enumerate() {
                        if exposed(i, z) {
                            *x = 0.;
                        }
                    }
                });
                distance::edt(&mut inward, dims, pitch, false)?;
                for (x, dist) in field.iter_mut().zip(inward) {
                    if *x == 0. && dist <= (depth * consume).powi(2) {
                        *x = -1.;
                    }
                }
            }
        }
        let deep = s.param("deepPct", 100.) / 100.;
        let blend = s.param("blendNm", 0.);
        let mut table = HashMap::new();
        let mut bytes = 0;

        for (i, id) in self.ids.iter_mut().enumerate() {
            if i.is_multiple_of(8192) {
                crate::runtime::check()?;
            }
            let mut c = self.stacks[*id as usize].clone();
            if active(i) || wet {
                for (z, &val) in field[i * nz..(i + 1) * nz].iter().enumerate() {
                    let level = z + start;
                    if wet {
                        if level < c.len() && val <= depth + 1e-5 && source(i, z) != 255 {
                            c[level] = 0;
                        }
                    } else {
                        let below = h.saturating_sub(level) as f32 * u;
                        let t = if blend > 0. {
                            (below / blend).min(1.)
                        } else {
                            f32::from(below > 0.)
                        };
                        let thick = depth * (1. - consume) * (1. - t * (1. - deep));
                        if (exposed(i, z) && val <= thick * thick + 1e-6)
                            || (oxide && val < 0. && silicon(source(i, z)))
                        {
                            if level >= max {
                                return Err("정밀 증착 높이 한도 초과".into());
                            }
                            if c.len() <= level {
                                c.resize(level + 1, 0);
                            }
                            c[level] = s.mat;
                        }
                    }
                }
                trim(&mut c);
            }
            // Reuse the compressed column dictionary after the boundary pass.
            *id = intern(&mut table, &c, &mut bytes)?;
        }
        self.stacks = unpack(table);
        Ok(())
    }

    // Arrival time in equivalent target nm. Rates are assigned to destination
    // cells. Closed pores cannot initiate etching. Don't jump over a barrier.
    fn wet_front(
        &self,
        s: &Step,
        [w, d, h]: [usize; 3],
        f: &mut [f32],
        source: impl Fn(usize, usize) -> u8,
        active: impl Fn(usize) -> bool,
        depth: f32,
    ) -> Result<()> {
        let mut speed = [0.; 256];
        speed[s.mat as usize] = 1.;
        for (&m, &r) in &s.ratios {
            speed[m as usize] = r / 100.;
        }
        let under = s.op == "release" && s.param("undercut", 0.) == 1.;
        let eligible = |i: usize| under || active(i);
        let pitch = self.pitch;
        let mut heap = BinaryHeap::new();
        let moves: Vec<_> = (-1i32..=1)
            .flat_map(|z| (-1i32..=1).flat_map(move |y| (-1i32..=1).map(move |x| [x, y, z])))
            .filter(|p| *p != [0; 3])
            .map(|p| {
                let dist = (0..3)
                    .map(|k| (p[k] as f32 * pitch[k]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                (p.map(|n| n as isize), dist)
            })
            .collect();
        let strides = [h, w * h, 1];
        for i in 0..w * d {
            if i.is_multiple_of(4096) {
                crate::runtime::check()?;
            }
            if !eligible(i) {
                continue;
            }
            for z in 0..h {
                let rate = speed[source(i, z) as usize];
                if rate <= 0. {
                    continue;
                }
                let mut dist = f32::INFINITY;
                if active(i)
                    && (z + 1 < h && source(i, z + 1) == 255 || z > 0 && source(i, z - 1) == 255)
                {
                    dist = pitch[2];
                }
                for (k, j) in neighbors(i, w, w * d).into_iter().enumerate() {
                    if j.is_some_and(|j| active(j) && source(j, z) == 255) {
                        dist = dist.min(pitch[k / 2]);
                    }
                }
                let t = dist / rate;
                if t <= depth + 1e-5 {
                    f[i * h + z] = t;
                    if heap.len() >= 16_000_000 {
                        return Err("습식 식각 전선 한도 초과 · ROI를 줄이세요".into());
                    }
                    heap.push(Reverse((t.to_bits(), i * h + z)));
                }
            }
        }
        let mut iter = 0usize;
        while let Some(Reverse((cost, k))) = heap.pop() {
            iter += 1;
            if iter.is_multiple_of(32768) {
                crate::runtime::check()?;
                if heap.len() > 16_000_000 {
                    return Err("습식 식각 전선 한도 초과 · ROI를 줄이세요".into());
                }
            }
            if cost != f[k].to_bits() {
                continue;
            }
            let point = [k / h % w, k / h / w, k % h];
            for &(delta, length) in &moves {
                let mut to = k;
                let mut ok = true;
                for a in 0..3 {
                    if delta[a] == 0 {
                        continue;
                    }
                    if point[a].wrapping_add_signed(delta[a]) >= [w, d, h][a] {
                        ok = false;
                        break;
                    }
                    let step = delta[a] * strides[a] as isize;
                    to = to.wrapping_add_signed(step);
                    let edge = k.wrapping_add_signed(step);
                    if !eligible(edge / h) || speed[source(edge / h, edge % h) as usize] <= 0. {
                        ok = false;
                        break;
                    }
                }
                if !ok || !eligible(to / h) {
                    continue;
                }
                let rate = speed[source(to / h, to % h) as usize];
                if rate <= 0. {
                    continue;
                }
                let t = f[k] + length / rate;
                if t < f[to] && t <= depth + 1e-5 {
                    f[to] = t;
                    heap.push(Reverse((t.to_bits(), to)));
                }
            }
        }
        Ok(())
    }
}
