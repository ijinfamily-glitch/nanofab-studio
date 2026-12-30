// Growth starts at exposed faces, including sidewalls. Propagate the centre
// and radius of each winning front through face-connected cells. Distance
// is measured from the source in nm, not by counting Manhattan steps.
use super::*;
use crate::{distance, kinetics, runtime};
use std::collections::BinaryHeap;

fn silicon(m: u8) -> bool {
    matches!(m, 1 | 3 | 12 | 13)
}

struct Front {
    pitch: [f32; 3],
    facets: Option<[f32; 2]>,
    stride: usize,
    area: usize,
    material: Vec<u8>,
    remaining: Vec<f32>,
    // Non-negative float bits sort in the same order as the values.
    queue: BinaryHeap<(u32, u32, u32, u32)>,
}

impl Front {
    fn distance(&self, [x, y, z]: [f32; 3]) -> f32 {
        if let Some([d110, d111]) = self.facets {
            // Kinetic Wulff envelope in 3D. A site must be inside all
            // translated {100}, {110} and {111} half spaces of its seed.
            let sum = x + y + z;
            x.max(y)
                .max(z)
                .max((sum - x.min(y).min(z)) / d110)
                .max(sum / d111)
        } else {
            (x * x + y * y + z * z).sqrt()
        }
    }
    fn offer(&mut self, k: usize, origin: usize, radius: f32, distance: f32) {
        let left = radius - distance;
        if left >= -1e-5 && left.max(0.) > self.remaining[k] {
            self.remaining[k] = left.max(0.);
            self.queue.push((
                left.max(0.).to_bits(),
                k as u32,
                origin as u32,
                radius.to_bits(),
            ));
        }
    }
    // A larger remaining radius means the film occupied this gas cell
    // earlier. Find the last time each site can still receive gas from the
    // roof, taking the best of all paths, including lateral vents.
    fn stop_at_closure(&mut self) -> Result<(), String> {
        use std::cmp::Reverse;
        let mut seen = vec![false; self.material.len()];
        let mut open = BinaryHeap::new();
        let roof = self.material.len() - 2 * self.area;
        for (k, visited) in seen.iter_mut().enumerate().skip(roof).take(self.area) {
            if self.material[k] == AIR {
                *visited = true;
                open.push(Reverse((self.remaining[k].max(0.).to_bits(), k as u32)));
            }
        }
        let mut count = 0usize;
        while let Some(Reverse((closed, cell))) = open.pop() {
            if count.is_multiple_of(32768) {
                runtime::check()?;
            }
            count += 1;
            let k = cell as usize;
            for offset in [1, self.stride, self.area] {
                for q in [k - offset, k + offset] {
                    if seen[q] || self.material[q] != AIR {
                        continue;
                    }
                    // The lowest bottleneck is popped first. Entering q has
                    // the same cost from every face, so one visit suffices.
                    seen[q] = true;
                    let arrival = self.remaining[q].max(0.).to_bits();
                    if closed > arrival {
                        self.remaining[q] = -1.;
                    }
                    open.push(Reverse((closed.max(arrival), q as u32)));
                }
            }
        }
        Ok(())
    }
    fn advance(&mut self) -> Result<(), String> {
        let mut count = 0usize;
        while let Some((score, cell, source, radius)) = self.queue.pop() {
            if count.is_multiple_of(32768) {
                runtime::check()?;
            }
            count += 1;
            let k = cell as usize;
            if self.remaining[k].to_bits() != score || score == 0 {
                continue;
            }
            let source = source as usize;
            let (w, area) = (self.stride, self.area);
            let xyz = |j| [j % w, j % area / w, j / area];
            let a = xyz(source);
            let b = xyz(k);
            for (axis, step) in [1, self.stride, self.area].into_iter().enumerate() {
                for q in [k - step, k + step] {
                    // Only move outwards. A wall cannot be crossed by taking
                    // a detour and coming back down behind it.
                    if (q < k && b[axis] > a[axis]) || (q > k && b[axis] < a[axis]) {
                        continue;
                    }
                    let m = self.material[q];
                    if !(m == AIR && self.material[k] == AIR
                        || silicon(m) && silicon(self.material[k]))
                        || self.remaining[q] >= self.remaining[k]
                    {
                        continue;
                    }
                    let c = xyz(q);
                    let delta = std::array::from_fn(|i| a[i].abs_diff(c[i]) as f32 * self.pitch[i]);
                    self.offer(q, source, f32::from_bits(radius), self.distance(delta));
                }
            }
        }
        Ok(())
    }
}

impl Volume {
    // An unmasked isotropic coating on solid columns is a dilation by a
    // sphere. A column of height h contributes h + floor(sqrt(r²-dx²-dy²))
    // to the new surface, including the vertical wall below the rounded rim.
    // Each contribution fills a continuous interval from the substrate.
    // No gas can be trapped, so we only need to track the highest cell.
    fn blanket_growth(&mut self, mat: u8, r: usize, max: usize) -> Result<(), String> {
        let top = self.height() as u32;
        if top == 0 {
            return Ok(());
        }
        if top as usize + r > max {
            return Err("성장 높이가 도면 높이 한도를 넘습니다".into());
        }
        let out = self.spherical_surface(r, top, |h| h)?;
        self.resize_columns(mat, out, max)
    }

    fn spherical_surface(
        &self,
        r: usize,
        top: u32,
        transform: impl Fn(u32) -> u32,
    ) -> Result<Vec<u32>, String> {
        let w = self.w;
        let height = |i: usize| transform(self.stacks[self.ids[i] as usize].len() as u32);
        let mut out = Vec::with_capacity(self.ids.len());
        let mut edges = Vec::with_capacity(self.d);
        for y in 0..self.d {
            runtime::check()?;
            let mut row = Vec::new();
            for x in 0..w {
                let i = y * w + x;
                let h = height(i);
                out.push(if h == 0 { 0 } else { h + r as u32 });
                // For any other destination a step towards it is closer.
                // If no neighbour is lower, that neighbour covers the site.
                if h > 0
                    && neighbors(i, w, self.ids.len())
                        .into_iter()
                        .flatten()
                        .any(|j| height(j) < h)
                {
                    row.push((x as u32, h));
                }
            }
            edges.push(row);
        }
        let arcs: Vec<Vec<u32>> = (0..=r)
            .map(|dy| {
                let rr = r * r - dy * dy;
                let half = rr.isqrt();
                (0..=2 * half)
                    .map(|x| (rr - x.abs_diff(half).pow(2)).isqrt() as u32)
                    .collect()
            })
            .collect();
        // Rows are independent. Return to the requesting thread between
        // batches to honour cancellation when the preview is edited.
        for (batch, rows) in out.chunks_mut(32 * w).enumerate() {
            runtime::check()?;
            rows.par_chunks_mut(w).enumerate().for_each(|(j, dst)| {
                if dst.iter().all(|&h| h == top + r as u32) {
                    return;
                }
                let y = batch * 32 + j;
                let start = y.saturating_sub(r);
                let end = (y + r + 1).min(self.d);
                for (offset, row) in edges[start..end].iter().enumerate() {
                    let arc = &arcs[y.abs_diff(start + offset)];
                    let half = arc.len() / 2;
                    for &(x, h) in row {
                        let x = x as usize;
                        let left = x.saturating_sub(half);
                        let right = (x + half + 1).min(w);
                        let shift = half.saturating_sub(x);
                        for (cell, dz) in dst[left..right].iter_mut().zip(&arc[shift..]) {
                            *cell = (*cell).max(h + dz);
                        }
                    }
                }
            });
        }
        Ok(out)
    }

    // Bare silicon has two spherical fronts. Dilating the gas down into
    // the silicon gives the consumed interface, dilating silicon up into
    // the gas gives the outer film. Both require the full reaction depth
    // behind every exposed face, including along both sidewall normals.
    fn bare_oxide(
        &mut self,
        mat: u8,
        inward: usize,
        outward: usize,
        max: usize,
    ) -> Result<bool, String> {
        if self
            .stacks
            .iter()
            .any(|c| c.len() <= inward || !c.iter().copied().all(silicon))
        {
            return Ok(false);
        }
        let height = |i: usize| self.stacks[self.ids[i] as usize].len();
        for (i, &id) in self.ids.iter().enumerate() {
            if i.is_multiple_of(65536) {
                runtime::check()?;
            }
            let h = self.stacks[id as usize].len();
            for (stride, pos, len) in [(1, i % self.w, self.w), (self.w, i / self.w, self.d)] {
                if pos > 0
                    && height(i - stride) < h
                    && (pos + inward >= len || (1..=inward).any(|j| height(i + j * stride) < h))
                {
                    return Ok(false);
                }
                if pos + 1 < len
                    && height(i + stride) < h
                    && (pos < inward || (1..=inward).any(|j| height(i - j * stride) < h))
                {
                    return Ok(false);
                }
            }
        }
        let roof = self.height() as u32 + 1;
        let mut inner = self.spherical_surface(inward, roof, |h| roof - h)?;
        for z in &mut inner {
            *z = roof.saturating_sub(*z);
        }
        let outer = self.spherical_surface(outward, roof - 1, |h| h)?;
        self.resize_columns(mat, inner, max)?;
        self.resize_columns(mat, outer, max)?;
        Ok(true)
    }

    pub(super) fn rounded_growth(
        &mut self,
        s: &Step,
        mask: &[bool],
        max: usize,
    ) -> Result<(), String> {
        let oxide = s.op == "oxide";
        let ratio = s.param("lateralPct", 100.) * 0.01;
        let consume = s.param("consumePct", 44.) * 0.01;
        let u = self.unit;
        let nm = if s.physics() > 0 { s.nominal() } else { s.nm };
        if !nm.is_finite() {
            return Err("공정 시간과 반응 속도를 확인하세요".into());
        }
        if nm <= 0. || (!mask.is_empty() && !mask.contains(&true)) {
            return Ok(());
        }
        let seed = s.param("seedMat", 1.) as u8;
        let extra = s.param("extraSeed", 0.) as u8;
        let seeded = (nm - s.param("seedDelayNm", 0.)).max(0.);
        let unseeded = (nm - s.param("otherDelayNm", 0.)).max(0.) * s.param("leakPct", 0.) * 0.01;
        let mut blanket = s.op == "deposit";
        if matches!(s.op.as_str(), "selective" | "epi") {
            let surfaces = self.exposed_set()?;
            let seeds = (1u32 << seed) | (1u32 << extra);
            if (seeded == 0. || surfaces & seeds == 0) && (unseeded == 0. || surfaces & !seeds == 0)
            {
                self.physics_note = "성장 가능한 노출면 없음".into();
                return Ok(());
            }
            blanket = s.op == "selective" && seeded == nm && surfaces & !seeds == 0;
        }
        // Only equal face radii and solid columns admit the spherical
        // envelope. Bound the arc table and worst-case edge storage.
        let radius = (nm / u).round() as usize;
        let isotropic = mask.iter().all(|&active| active)
            && ratio == 1.
            && self.pitch == [u; 3]
            && radius <= 256;
        let inward = (nm * consume / u).round() as usize;
        if oxide
            && s.physics() == 0
            && isotropic
            && self.ids.len() <= distance::capacity(24)
            && self.bare_oxide(s.mat, inward, radius.saturating_sub(inward), max)?
        {
            self.physics_note = format!("노출면 성장 · 평면 {nm:.2} nm · 측방 100%");
            return Ok(());
        }
        if blanket
            && isotropic
            && self.stacks.iter().all(|c| !c.contains(&0))
            && self.ids.len() <= distance::capacity(20)
        {
            if self.ids.len() <= 120_000
                || radius < 4
                || !self.solve_reflections(|tile| tile.blanket_growth(s.mat, radius, max))?
            {
                self.blanket_growth(s.mat, radius, max)?;
            }
            self.physics_note = format!("노출면 성장 · 평면 {nm:.2} nm · 측방 100%");
            return Ok(());
        }
        let h = self.height();
        let reach = nm * ratio;
        let layers = ((nm / u).ceil() as usize).min(max + 1);
        let bottom = self
            .stacks
            .iter()
            .map(|c| {
                let mut z = c.iter().position(|&m| m == 0).unwrap_or(c.len());
                if oxide {
                    while z > 0 && c[z - 1] == s.mat {
                        z -= 1;
                    }
                }
                z
            })
            .min()
            .unwrap_or(0);
        // Surface oxide can lead to silicon below it. 'bottom' already
        // includes that interface, even through a pre-existing oxide film.
        if oxide
            && !self
                .stacks
                .iter()
                .any(|c| c[bottom.saturating_sub(1)..].iter().copied().any(silicon))
        {
            self.physics_note = "산화 가능한 실리콘 노출면 없음".into();
            return Ok(());
        }
        let low = bottom.saturating_sub(1 + if oxide { layers } else { 0 });
        let nz = (h + layers).min(max + 1) - low + 2;
        let stride = self.w + 2;
        let area = stride * (self.d + 2);
        let capacity = distance::capacity(52) / nz;
        if area > capacity || self.section_size(mask, true) != [self.w, self.d] {
            return self.split_field(mask, capacity, reach, true, |v, bits| {
                v.rounded_growth(s, bits, max)
            });
        }
        let size = area * nz;
        let mut front = Front {
            pitch: [self.pitch[0] / ratio, self.pitch[1] / ratio, u],
            facets: (s.op == "epi").then(|| {
                [
                    s.param("r110", 0.85) * 2f32.sqrt(),
                    s.param("r111", 0.72) * 3f32.sqrt(),
                ]
            }),
            stride,
            area,
            material: vec![0; size],
            remaining: vec![-1.; size],
            queue: BinaryHeap::new(),
        };
        // Outside marks only gas connected to the reservoir. A buried void
        // has material zero, like the padding, and never receives a source.
        let (outside, keys) = crate::compressed::outside(self)?;
        let first = |i: usize| area + (i / self.w + 1) * stride + i % self.w + 1;
        for (i, &id) in keys.iter().enumerate() {
            if i.is_multiple_of(4096) {
                runtime::check()?;
            }
            let c = &outside[id as usize];
            let k = first(i);
            for z in 0..nz - 2 {
                front.material[k + z * area] = c.get(low + z).copied().unwrap_or(AIR);
            }
        }
        drop((outside, keys));
        for (i, &id) in self.ids.iter().enumerate() {
            if i.is_multiple_of(4096) {
                runtime::check()?;
            }
            if !mask.is_empty() && !mask[i] {
                continue;
            }
            let k0 = first(i);
            for z in low..self.stacks[id as usize].len() {
                let k = k0 + (z - low) * area;
                let m = front.material[k];
                if m == 0 || m == AIR {
                    continue;
                }
                for (axis, step) in [1, stride, area].into_iter().enumerate() {
                    for q in [k - step, k + step] {
                        if front.material[q] != AIR {
                            continue;
                        }
                        let pitch = front.pitch[axis];
                        let outward = if oxide {
                            // Follow the face normal through an existing oxide
                            // to the Si interface. Other materials block oxidation.
                            let back = |j: usize| if q > k { j - step } else { j + step };
                            let mut si = k;
                            let mut film = 0.;
                            while front.material[si] == s.mat {
                                film += self.pitch[axis];
                                si = back(si);
                            }
                            if !silicon(front.material[si]) {
                                continue;
                            }
                            let growth = if s.physics() > 0 {
                                kinetics::oxide_delta(s, film)
                            } else {
                                nm
                            };
                            // Round the total and consumed thickness on the
                            // face's own grid, including its lateral rate.
                            let mut inward = (growth * consume / pitch).round() * pitch;
                            let mut outward = (growth / pitch).round() * pitch - inward;
                            // Limit expansion if the available silicon runs out.
                            let mut available = 0.;
                            let mut j = si;
                            while available < inward && silicon(front.material[j]) {
                                available += pitch;
                                j = back(j);
                            }
                            if available < inward {
                                outward *= available / inward;
                                inward = available;
                            }
                            let origin = if q > k { si + step } else { si - step };
                            front.offer(si, origin, inward, pitch);
                            outward
                        } else {
                            let thickness = if s.op == "deposit" || m == seed || m == extra {
                                seeded
                            } else {
                                unseeded
                            };
                            (thickness / pitch).round() * pitch
                        };
                        front.offer(q, k, outward, front.distance([pitch, 0., 0.]));
                    }
                }
            }
        }
        front.advance()?;
        // On a continuous blanket with no overhang each site has an
        // unobstructed path straight up until its own deposition time.
        if !oxide
            && (s.op != "deposit" || !mask.is_empty() || self.stacks.iter().any(|c| c.contains(&0)))
        {
            front.stop_at_closure()?;
        }
        let mut table = HashMap::new();
        let mut bytes = 0;
        for (i, id) in self.ids.iter_mut().enumerate() {
            if i.is_multiple_of(4096) {
                runtime::check()?;
            }
            let mut c = self.stacks[*id as usize].clone();
            let k = first(i);
            for z in 0..nz - 2 {
                if front.remaining[k + z * area] < 0. {
                    continue;
                }
                let level = low + z;
                if level >= max {
                    return Err("성장 높이가 도면 높이 한도를 넘습니다".into());
                }
                if level >= c.len() {
                    c.resize(level + 1, 0);
                }
                c[level] = s.mat;
            }
            *id = intern(&mut table, &c, &mut bytes)?;
        }
        self.stacks = unpack(table);
        self.physics_note = if s.op == "epi" {
            format!("결정면 3종 · 기준 성장 {nm:.2} nm")
        } else {
            format!("노출면 성장 · 평면 {nm:.2} nm · 측방 {:.0}%", ratio * 100.)
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_oxide_matches_all_sources_and_rejects_thin_walls() {
        let mut v = Volume::new(&Die {
            w: 43,
            d: 37,
            unit: 0.5,
            ..Default::default()
        });
        v.stacks = vec![vec![1; 32], vec![1; 12]];
        for (i, id) in v.ids.iter_mut().enumerate() {
            let (x, y) = (i % v.w, i / v.w);
            *id = u32::from(x.abs_diff(23).pow(2) + y.abs_diff(17).pow(2) < 64);
        }
        for nm in [2., 5., 9.] {
            let s = Step::new("oxide", 2, nm, -1);
            let mut fast = v.clone();
            fast.rounded_growth(&s, &[], 80).unwrap();
            // Check both interfaces against every source, including exact
            // radius ties where a single winning-front queue can lose a seed.
            let inward = (nm * 0.44 / v.unit).round() as usize;
            let outward = (nm / v.unit).round() as usize - inward;
            for i in 0..v.ids.len() {
                let (x, y) = (i % v.w, i / v.w);
                let (mut inner, mut outer) = (usize::MAX, 0);
                for (j, &id) in v.ids.iter().enumerate() {
                    let h = v.stacks[id as usize].len();
                    let d2 = x.abs_diff(j % v.w).pow(2) + y.abs_diff(j / v.w).pow(2);
                    if d2 <= inward * inward {
                        inner = inner.min(h - (inward * inward - d2).isqrt());
                    }
                    if d2 <= outward * outward {
                        outer = outer.max(h + (outward * outward - d2).isqrt());
                    }
                }
                let mut expected = vec![1; inner];
                expected.resize(outer, 2);
                assert_eq!(fast.col(x, y), expected, "{x} {y} {nm}");
            }
        }
        v.ids[17 * v.w + 23] = 0;
        assert!(!v.bare_oxide(2, 4, 6, 80).unwrap());
        v.stacks[0].push(2);
        assert!(!v.bare_oxide(2, 1, 1, 80).unwrap());
    }

    #[test]
    fn blanket_matches_all_sources_including_empty_columns_and_boundaries() {
        let mut v = Volume::new(&Die {
            w: 11,
            d: 35,
            unit: 0.5,
            ..Default::default()
        });
        v.stacks = vec![vec![], vec![1; 2], vec![6; 5], vec![7; 18]];
        for (i, id) in v.ids.iter_mut().enumerate() {
            *id = ((i * i + i / 7) % 3) as u32;
        }
        v.ids[0] = 3;
        v.ids[31 * v.w + 9] = 3;
        for r in [1, 5, 13] {
            let mut grown = v.clone();
            grown.blanket_growth(2, r, 40).unwrap();
            for (i, &id) in grown.ids.iter().enumerate() {
                let (x, y) = (i % v.w, i / v.w);
                let mut expected = v.col(x, y).to_vec();
                for (j, &source) in v.ids.iter().enumerate() {
                    let h = v.stacks[source as usize].len();
                    let d2 = x.abs_diff(j % v.w).pow(2) + y.abs_diff(j / v.w).pow(2);
                    if h > 0 && d2 <= r * r {
                        let end = h + (r * r - d2).isqrt();
                        expected.resize(expected.len().max(end), 2);
                    }
                }
                assert_eq!(grown.stacks[id as usize], expected, "{x},{y} r={r}");
            }
        }
        assert!(v.blanket_growth(2, 5, 22).is_err());
    }

    #[test]
    fn rounded_growth_example_survives_reload_and_lateral_rate_changes() {
        let mut p: Project =
            serde_json::from_str(include_str!("../examples/Rounded-Growth.json")).unwrap();
        let mut engine = Engine::default();
        let v = engine.run(&p, 4).unwrap();
        assert_eq!(v.at(34, 80, 68), 7);
        assert_eq!(v.at(34, 80, 78), 0);
        assert_eq!(v.at(204, 80, 58), 2);
        assert_eq!(v.at(238, 80, 51), 1);
        assert_eq!(v.at(238, 80, 52), 2);
        assert_eq!(v.col(238, 80).len(), 80);
        // The last open cell is x=295. A radius of 16 cells still covers
        // five layers at offset 15 and none at offset 16.
        assert_eq!(v.col(310, 80).len(), 41);
        assert_eq!(v.col(311, 80).len(), 36);
        p.steps[3].params.insert("lateralPct".into(), 50.);
        let less = engine.run(&p, 3).unwrap();
        assert_eq!(less.at(34, 80, 68), 0);
        assert_eq!(less.col(76, 80), v.col(76, 80));
        let saved: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(
            Engine::default().run(&saved, 3).unwrap().stats(),
            less.stats()
        );
    }

    #[test]
    fn sealed_air_and_non_seed_solids_survive_growth() {
        let mut v = Volume::new(&Die {
            w: 9,
            d: 9,
            unit: 1.,
            ..Default::default()
        });
        v.stacks = vec![vec![1; 6], vec![1, 1, 0, 0, 1, 1], vec![4; 6]];
        v.ids[40] = 1;
        v.ids[41] = 2;
        let mut step = Step::new("selective", 7, 4., -1);
        step.params.insert("lateralPct".into(), 100.);
        v.rounded_growth(&step, &[], 30).unwrap();
        assert_eq!(v.at(4, 4, 2), 0);
        assert_eq!(v.at(5, 4, 4), 4);
        assert_eq!(v.at(4, 4, 9), 7);
    }
}
