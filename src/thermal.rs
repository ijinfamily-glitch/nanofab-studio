use super::*;

// Surface relaxation on the uppermost film. Pairwise transfers conserve
// material after shrinkage. Pinned or covered columns do not exchange film.
impl Volume {
    pub(super) fn relax(&mut self, s: &Step, mask: &[bool]) -> Result<(), String> {
        let n = self.ids.len();
        let rounds = s.param("flowPasses", 4.) as usize;
        crate::distance::bound(n, 40)?;
        const SCALE: usize = 65536;
        if n.saturating_mul(rounds) > 300_000_000 {
            return Err("열처리 계산 한도 · ROI 또는 반복 수를 줄이세요".into());
        }
        let keep = 1. - s.param("shrinkPct", 0.) / 100.;
        let spans: Vec<_> = self
            .stacks
            .iter()
            .map(|c| {
                let count = c.iter().rev().take_while(|&&m| m == s.mat).count();
                (c.len() - count, count)
            })
            .collect();
        let mut height = Vec::with_capacity(n);
        let mut floor = Vec::with_capacity(n);
        for (i, &id) in self.ids.iter().enumerate() {
            let (bottom, m) = spans[id as usize];
            if m > 0 && (mask.is_empty() || mask[i]) {
                height.push((bottom + (m as f32 * keep).round() as usize) * SCALE);
                floor.push(bottom * SCALE);
            } else {
                height.push((bottom + m) * SCALE);
                floor.push(usize::MAX);
            }
        }
        for pass in 0..rounds {
            crate::runtime::check()?;
            let mut moved = false;
            for sub in 0..4 {
                let phase = (pass + sub) % 4;
                let axis = phase / 2;
                let stride = [1, self.w][axis];
                let len = [self.w, self.d][axis];
                for i in 0..n - stride {
                    let k = i / stride % len;
                    if k + 1 == len || k % 2 != phase % 2 {
                        continue;
                    }
                    let (a, b) = if height[i] > height[i + stride] {
                        (i, i + stride)
                    } else {
                        (i + stride, i)
                    };
                    if floor[b] == usize::MAX || height[a] <= floor[a] || height[a] <= height[b] + 1
                    {
                        continue;
                    }
                    let delta = ((height[a] - height[b]) / 2).min(height[a] - floor[a]);
                    height[a] -= delta;
                    height[b] += delta;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        // Quantize each connected film independently with error diffusion.
        // No material can leak between disconnected islands.
        let mut queue = Vec::new();
        for seed in 0..n {
            if seed % 65536 == 0 {
                crate::runtime::check()?;
            }
            if floor[seed] == usize::MAX {
                continue;
            }
            queue.clear();
            queue.push(seed);
            floor[seed] = usize::MAX;
            let mut j = 0;
            let mut remainder = SCALE / 2;
            while j < queue.len() {
                let i = queue[j];
                j += 1;
                let total = height[i] + remainder;
                height[i] = total / SCALE * SCALE;
                remainder = total % SCALE;
                for q in neighbors(i, self.w, n).into_iter().flatten() {
                    if floor[q] != usize::MAX {
                        floor[q] = usize::MAX;
                        queue.push(q);
                    }
                }
            }
        }
        drop(queue);
        drop(floor);
        let mut table = HashMap::new();
        let mut seen = HashMap::new();
        let mut bytes = 0;
        for (i, id) in self.ids.iter_mut().enumerate() {
            if i % 65536 == 0 {
                crate::runtime::check()?;
            }
            let key = (*id, height[i]);
            if let Some(&idx) = seen.get(&key) {
                *id = idx;
                continue;
            }
            let mut c = self.stacks[*id as usize].clone();
            c.resize(height[i] / SCALE, s.mat);
            trim(&mut c);
            *id = intern(&mut table, &c, &mut bytes)?;
            seen.insert(key, *id);
        }
        self.stacks = unpack(table);
        Ok(())
    }
}

// Separable box-filter approximation of the exposure footprint in the
// mask plane. Clip the kernel at the field boundary and renormalize there.
pub(super) fn exposure(a: &mut [bool], shape: [usize; 2], pitch: [f32; 2], s: &Step) {
    let blur = s.param("blurNm", 0.);
    if blur <= 0. {
        return;
    }
    let [w, h] = shape;
    let mut field: Vec<_> = a.iter().map(|&b| f32::from(b)).collect();
    let mut sums = vec![0f64; w.max(h) + 1];
    for _ in 0..2 {
        for axis in 0..2 {
            let radius = (blur / pitch[axis]).round() as usize;
            if radius == 0 {
                continue;
            }
            let len = shape[axis];
            for row in 0..shape[1 - axis] {
                if row % 128 == 0 && crate::runtime::check().is_err() {
                    return;
                }
                let index = |k| if axis == 0 { row * w + k } else { k * w + row };
                for i in 0..len {
                    sums[i + 1] = sums[i] + field[index(i)] as f64;
                }
                for i in 0..len {
                    let l = i.saturating_sub(radius);
                    let r = (i + radius + 1).min(len);
                    field[index(i)] = ((sums[r] - sums[l]) / (r - l) as f64) as f32;
                }
            }
        }
    }
    for (b, dose) in a.iter_mut().zip(field) {
        *b = dose >= s.param("thresholdPct", 50.) * 0.01;
    }
}
