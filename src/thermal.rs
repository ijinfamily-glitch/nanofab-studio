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
                // Pairs in one phase are disjoint. Process whole rows or
                // pairs of rows together, keeping the four phases ordered.
                let parity = phase % 2;
                let w = self.w;
                let (offset, chunk, stride) = if phase < 2 {
                    (0, w, 1)
                } else {
                    (parity * w, 2 * w, w)
                };
                moved |= height[offset..]
                    .par_chunks_exact_mut(chunk)
                    .zip(floor[offset..].par_chunks_exact(chunk))
                    .map(|(row, pinned)| {
                        let mut changed = false;
                        let (first, step) = if phase < 2 { (parity, 2) } else { (0, 1) };
                        for i in (first..chunk - stride).step_by(step) {
                            let (a, b) = if row[i] > row[i + stride] {
                                (i, i + stride)
                            } else {
                                (i + stride, i)
                            };
                            if pinned[b] == usize::MAX
                                || row[a] <= pinned[a]
                                || row[a] <= row[b] + 1
                            {
                                continue;
                            }
                            let delta = ((row[a] - row[b]) / 2).min(row[a] - pinned[a]);
                            row[a] -= delta;
                            row[b] += delta;
                            changed = true;
                        }
                        changed
                    })
                    .reduce(|| false, |a, b| a || b);
            }
            if !moved {
                break;
            }
        }
        // Quantize each connected film independently with error diffusion.
        // No material can leak between disconnected islands.
        let fractional = height.iter().any(|&h| h % SCALE != 0);
        if fractional && !floor.contains(&usize::MAX) {
            // On a full film the neighbour queue visits increasing x+y,
            // then increasing y. Prefix the rounding error per diagonal
            // to reproduce that order in two cache-friendly row scans.
            let mut errors = vec![0; self.w + self.d - 1];
            for (y, row) in height.chunks_exact(self.w).enumerate() {
                for (x, &h) in row.iter().enumerate() {
                    errors[x + y] += h % SCALE;
                }
            }
            let mut remainder = SCALE / 2;
            for error in &mut errors {
                let next = (remainder + *error) % SCALE;
                *error = remainder;
                remainder = next;
            }
            for (y, row) in height.chunks_exact_mut(self.w).enumerate() {
                for (x, h) in row.iter_mut().enumerate() {
                    let total = *h + errors[x + y];
                    *h = total / SCALE * SCALE;
                    errors[x + y] = total % SCALE;
                }
            }
        } else if fractional {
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
        }
        drop(floor);
        let mut table = HashMap::new();
        let mut seen = HashMap::new();
        let mut last = None;
        let mut bytes = 0;
        for (i, id) in self.ids.iter_mut().enumerate() {
            if i % 65536 == 0 {
                crate::runtime::check()?;
            }
            let key = (*id, height[i]);
            if let Some((prior, idx)) = last {
                if prior == key {
                    *id = idx;
                    continue;
                }
            }
            if let Some(&idx) = seen.get(&key) {
                last = Some((key, idx));
                *id = idx;
                continue;
            }
            let mut c = self.stacks[*id as usize].clone();
            c.resize(height[i] / SCALE, s.mat);
            trim(&mut c);
            *id = intern(&mut table, &c, &mut bytes)?;
            seen.insert(key, *id);
            last = Some((key, *id));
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
