// Optional geometry models, in grid cells. Disabled defaults preserve v1 recipes.
use super::*;
pub(super) fn enabled(s: &Step) -> bool {
    if s.param("tilt", 0.) > 0.
        || s.param("angle", 90.) < 90. && s.op == "multi"
        || s.params.contains_key("referenceMat")
        || s.param("blendNm", 0.) > 0.
    {
        return true;
    }
    [
        "densityPct",
        "widthDish",
        "facetY",
        "spreadDeg",
        "scatterPct",
        "overhangPct",
        "euclidean",
        "epiX",
        "epiY",
        "roundRim",
        "footNm",
        "cornerNm",
        "bow",
        "notch",
        "arde",
        "lateralNm",
        "erosion",
        "densityDish",
        "wallLoss",
        "clearPct",
        "topPct",
        "bottomPct",
    ]
    .iter()
    .any(|k| s.params.contains_key(*k))
}
impl Volume {
    fn aperture_width(&self, width: &mut [u32]) -> Result<(), String> {
        let w = self.w;
        let [sx, sy, _] = self.pitch.map(crate::grid::ticks);
        for (lines, len, stride, base, step) in [(self.d, w, 1, w, sx), (w, self.d, w, 1, sy)] {
            for j in 0..lines {
                if j % 64 == 0 {
                    crate::runtime::check()?;
                }
                let idx = |k| j * base + k * stride;
                let mut k = 0;
                while k < len {
                    if width[idx(k)] == 0 {
                        k += 1;
                        continue;
                    }
                    let start = k;
                    while k < len && width[idx(k)] != 0 {
                        k += 1;
                    }
                    for l in start..k {
                        width[idx(l)] = width[idx(l)].min(((k - start) * step) as u32);
                    }
                }
            }
        }
        Ok(())
    }

    fn rewrite(
        &mut self,
        max: usize,
        keys: impl Fn(usize, &[u8]) -> (usize, usize),
        apply: impl Fn(&mut Vec<u8>, usize, usize),
    ) -> Result<(), String> {
        let mut table = HashMap::new();
        let mut lookup = HashMap::new();
        let mut bytes = 0;
        for (i, id) in self.ids.iter_mut().enumerate() {
            if i % 65536 == 0 {
                crate::runtime::check()?;
            }
            let src = &self.stacks[*id as usize];
            let (a, b) = keys(i, src);
            let key = (*id, a, b);
            if let Some(&k) = table.get(&key) {
                *id = k;
                continue;
            }
            let mut col = src.clone();
            apply(&mut col, a, b);
            trim(&mut col);
            if col.len() > max {
                return Err("공정 높이 한도 초과".into());
            }
            *id = intern(&mut lookup, &col, &mut bytes)?;
            if table.len() > 1_000_000 {
                table.clear();
            }
            table.insert(key, *id);
        }
        self.stacks = unpack(lookup);
        Ok(())
    }
    pub(super) fn profile(
        &mut self,
        s: &Step,
        n: usize,
        side: usize,
        mask: &[bool],
        max: usize,
    ) -> Result<(), String> {
        let (w, h, u) = (self.w, self.height(), self.unit);
        let count = self.ids.len();
        let [sx, sy, sz] = self.pitch.map(crate::grid::ticks);
        let active = |i: usize| mask.is_empty() || mask[i];
        let nm = |k: &str| (s.param(k, 0.) / u).round() as usize;
        let pct = |k: &str| (n as f32 * s.param(k, 100.) / 100.).round() as usize;
        match s.op.as_str() {
            "recess" => {
                let plane = reference_planes(self, s)?;
                self.rewrite(
                    max,
                    |i, _| {
                        (
                            if active(i) && plane[i].1 != u32::MAX {
                                plane[i].1 as usize
                            } else {
                                usize::MAX
                            },
                            0,
                        )
                    },
                    |c, z, _| {
                        if z == usize::MAX {
                            return;
                        }
                        let target = z.saturating_sub(n);
                        while c.len() > target && c.last() == Some(&s.mat) {
                            c.pop();
                            trim(c);
                        }
                    },
                )
            }
            "multi" => {
                let rates = material_rates(s);
                let angle = s.param("angle", 90.);
                let arde = s.param("arde", 0.);
                let slope = angle.to_radians().tan();
                let stop = s.param("stopMat", 0.) as u8;
                let mut width: Vec<_> = self
                    .ids
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| {
                        let m = self.stacks[id as usize].last().copied().unwrap_or(0);
                        if active(i) && m != stop && rates[m as usize] > 0. {
                            u32::MAX
                        } else {
                            0
                        }
                    })
                    .collect();
                let mut dist = vec![];
                if angle < 90. {
                    dist = width.clone();
                    wall_distance(&mut dist, w, sx as u32, sy as u32)?;
                }
                if arde > 0. {
                    self.aperture_width(&mut width)?;
                }
                self.rewrite(
                    max,
                    |i, _| {
                        if width[i] == 0 {
                            return (0, 0);
                        }
                        let cap = if angle < 90. {
                            (dist[i] as f32 * slope / (2 * sz) as f32).round() as usize
                        } else {
                            usize::MAX
                        };
                        (cap, width[i] as usize)
                    },
                    |c, cap, cd| {
                        if cd > 0 {
                            timed_etch(c, s, u, &rates, cap, arde as f64 * sz as f64 / cd as f64);
                        }
                    },
                )
            }
            "cvd" | "pvd" => {
                // Sweep from the source, retaining the highest projected obstacle.
                let tilt = s.param("tilt", 0.);
                let mut visible = vec![];
                let spread = s.param("spreadDeg", 0.);
                let scatter = s.param("scatterPct", 0.) / 100.;
                let mut flux = vec![];
                if tilt > 0. || spread > 0. {
                    flux.resize(count, 0.);
                    let rays = if spread == 0. { 1 } else { 5 };
                    for j in 0..rays {
                        let angle = tilt + spread * (j as f32 / 2. - 1.);
                        let dir = s.param("direction", 0.) as usize ^ usize::from(angle < 0.);
                        let tilt = angle.abs().min(89.);
                        let (lines, len, stride, base, pitch) = if dir < 2 {
                            (self.d, w, 1, w, sx)
                        } else {
                            (w, self.d, w, 1, sy)
                        };
                        let fall = pitch as f64 / sz as f64 / (tilt as f64).to_radians().tan();
                        for j in 0..lines {
                            crate::runtime::check()?;
                            let mut horizon = 0f64;
                            for k in 0..len {
                                let i = j * base
                                    + stride
                                        * if dir.is_multiple_of(2) {
                                            k
                                        } else {
                                            len - 1 - k
                                        };
                                let z = self.stacks[self.ids[i] as usize].len() as f64;
                                if active(i) && z + 1e-8 >= horizon {
                                    flux[i] += 1. / rays as f32;
                                }
                                horizon = horizon.max(z) - fall;
                            }
                        }
                    }
                    for (i, k) in flux.iter_mut().enumerate() {
                        if active(i) {
                            *k = scatter + (1. - scatter) * *k;
                        }
                    }
                    visible = flux.iter().map(|&k| k > 0.).collect();
                }
                let mask = if visible.is_empty() { mask } else { &visible };
                let active = |i: usize| mask.is_empty() || mask[i];
                let (top, bottom) = (pct("topPct"), pct("bottomPct"));
                let targets: Vec<_> = self
                    .ids
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| {
                        let z = self.stacks[id as usize].len();
                        let direct = flux.get(i).copied().unwrap_or(1.);
                        let top = (top as f32 * direct).round() as usize;
                        let bottom = (bottom as f32 * direct).round() as usize;
                        if !active(i) {
                            z
                        } else if z == h {
                            z + top
                        } else if s.param("blendNm", 0.) > 0. {
                            let t = ((h - z) as f32 * u / s.param("blendNm", 0.)).min(1.);
                            z + (top as f32 * (1. - t) + bottom as f32 * t).round() as usize
                        } else {
                            z + bottom
                        }
                    })
                    .collect();
                if side > 0 {
                    crate::compressed::apply(self, s, side, mask, max)?;
                }
                self.rewrite(
                    max,
                    |i, _| (targets[i], 0),
                    |c, z, _| c.resize(z.max(c.len()), s.mat),
                )
            }
            "spacer" => {
                let foot = nm("footNm").min(n);
                let recessed: Vec<_> = if foot == 0 {
                    vec![]
                } else {
                    self.ids
                        .iter()
                        .map(|&id| self.stacks[id as usize].len() < h)
                        .collect()
                };
                if s.param("euclidean", 0.) == 1. {
                    self.precise(s, n, mask, max)?;
                } else {
                    self.surface(s, n, mask, max)?;
                }
                let clear = pct("clearPct");
                self.rewrite(
                    max,
                    |i, _| {
                        (
                            usize::from(active(i)),
                            if foot > 0 && recessed[i] {
                                clear.min(n - foot)
                            } else {
                                clear
                            },
                        )
                    },
                    |c, on, depth| {
                        if on > 0 {
                            modify(c, s, depth, 0, h, u)
                        }
                    },
                )?;
                let mut lateral = s.clone();
                lateral.op = "lateral".into();
                let loss = nm("wallLoss");
                if loss > 0 {
                    self.surface(&lateral, loss, mask, max)?;
                }
                // Bevel only exposed spacer edges. Propagate the bevel in physical XY increments.
                let corner = nm("cornerNm");
                if corner > 0 {
                    let heights: Vec<_> = self
                        .ids
                        .iter()
                        .map(|&id| self.stacks[id as usize].len())
                        .collect();
                    let mut rim = vec![0usize; count];
                    let rounded = s.param("roundRim", 0.) == 1.;
                    for (lines, len, stride, base, pitch) in
                        [(self.d, w, 1, w, sx), (w, self.d, w, 1, sy)]
                    {
                        for j in 0..lines {
                            crate::runtime::check()?;
                            for rev in [false, true] {
                                let mut distance = usize::MAX;
                                let mut on_wall = false;
                                let mut last = usize::MAX;
                                for k in 0..len {
                                    let i = j * base + stride * if rev { len - 1 - k } else { k };
                                    // A sloped spacer rises by one voxel at each tread.
                                    // Measure the arc from the outside edge, once per wall.
                                    if rounded {
                                        let wall = active(i)
                                            && self.stacks[self.ids[i] as usize].last()
                                                == Some(&s.mat);
                                        if !wall {
                                            distance = usize::MAX;
                                        } else if !on_wall && heights[i] > last {
                                            distance = 0;
                                        }
                                        on_wall = wall;
                                    } else if heights[i] > last {
                                        distance = 0;
                                    }
                                    let cut = if rounded {
                                        let r = corner as f32;
                                        let d = (r - distance as f32 / sz as f32).max(0.);
                                        (r - (r * r - d * d).max(0.).sqrt()).round() as usize
                                    } else {
                                        corner.saturating_sub(distance / sz)
                                    };
                                    rim[i] = rim[i].max(cut);
                                    distance = distance.saturating_add(pitch);
                                    last = heights[i];
                                }
                            }
                        }
                    }
                    self.rewrite(
                        max,
                        |i, _| (if active(i) { rim[i] } else { 0 }, 0),
                        |c, depth, _| modify(c, s, depth, 0, h, u),
                    )?;
                }
                Ok(())
            }
            "cmp" => {
                let target = |i: usize| {
                    self.stacks[self.ids[i] as usize]
                        .get(n.saturating_sub(1))
                        .copied()
                        == Some(s.mat)
                };
                let radius = crate::grid::ticks(s.param("windowNm", 0.));
                let r = ((radius + sx / 2) / sx).max(1);
                let ry = ((radius + sy / 2) / sy).max(1);
                let mut totals = vec![0usize; w];
                let mut density = vec![0u8; count];
                for y in 0..self.d {
                    crate::runtime::check()?;
                    let (start, end) = (y.saturating_sub(ry), (y + ry + 1).min(self.d));
                    if y == 0 {
                        for j in 0..end {
                            for (x, t) in totals.iter_mut().enumerate() {
                                *t += usize::from(target(j * w + x));
                            }
                        }
                    } else {
                        for (x, t) in totals.iter_mut().enumerate() {
                            if y + ry < self.d {
                                *t += usize::from(target((y + ry) * w + x));
                            }
                            if y > ry {
                                *t -= usize::from(target((start - 1) * w + x));
                            }
                        }
                    }
                    let mut sum: usize = totals[..(r + 1).min(w)].iter().sum();
                    for x in 0..w {
                        if x > 0 && x + r < w {
                            sum += totals[x + r];
                        }
                        if x > r {
                            sum -= totals[x - r - 1];
                        }
                        let area = ((x + r + 1).min(w) - x.saturating_sub(r)) * (end - start);
                        density[y * w + x] = ((100 * sum + area / 2) / area) as u8;
                    }
                }
                let response = s.param("densityPct", 0.) / 100.;
                let width_dish = nm("widthDish");
                let mut widths = vec![];
                if width_dish > 0 {
                    widths = (0..count)
                        .map(|i| if target(i) { u32::MAX } else { 0 })
                        .collect();
                    self.aperture_width(&mut widths)?;
                }
                self.rewrite(
                    max,
                    |i, c| {
                        let f = density[i] as f32 / 100.;
                        let removal = c.len().saturating_sub(n);
                        let adjusted = if response == 0. || removal == 0 {
                            n
                        } else {
                            c.len().saturating_sub(
                                (removal as f32 * (1. + response * f)).round() as usize
                            )
                        };
                        (
                            adjusted.saturating_sub((nm("erosion") as f32 * f).round() as usize),
                            nm("dish")
                                + if width_dish == 0 {
                                    0
                                } else {
                                    (width_dish as f32 * widths[i] as f32
                                        / (widths[i] as f32 + radius.max(1) as f32))
                                        .round() as usize
                                }
                                + (nm("densityDish") as f32 * (1. - f)).round() as usize,
                        )
                    },
                    |c, target, dish| polish(c, s, target, dish),
                )
            }
            "epi" => {
                let seed = s.param("seedMat", 1.) as u8;
                let slope = [
                    s.param("facet", 54.7),
                    s.param("facetY", s.param("facet", 54.7)),
                ]
                .map(|a| a.to_radians().tan());
                let mut heights: Vec<_> = self
                    .ids
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| {
                        let c = &self.stacks[id as usize];
                        if active(i) && c.last() == Some(&seed) {
                            (c.len() + n) as f32
                        } else {
                            0.
                        }
                    })
                    .collect();
                let mut next = heights.clone();
                let reach = nm("lateralNm");
                let rates = ["epiX", "epiY"].map(|k| s.param(k, 100.) / 100.);
                let counts = [0, 1].map(|axis| {
                    (reach as f32 * u * rates[axis] / self.pitch[axis]).round() as usize
                });
                let rounds = counts[0].max(counts[1]).max(reach);
                for pass in 1..=rounds {
                    let axes = counts.map(|n| n * pass / rounds != n * (pass - 1) / rounds);
                    crate::runtime::check()?;
                    let mut changed = false;
                    for (i, a) in next.iter_mut().enumerate() {
                        *a = heights[i];
                        if !active(i) {
                            continue;
                        }
                        let z = self.stacks[self.ids[i] as usize].len() as f32;
                        for j in neighbors(i, w, count).into_iter().flatten() {
                            let axis = usize::from(i.abs_diff(j) == w);
                            if !axes[axis] {
                                continue;
                            }
                            let v = heights[j] - slope[axis] * self.pitch[axis] / (u * rates[axis]);
                            if v > z && v > *a {
                                *a = v;
                                changed = true;
                            }
                        }
                    }
                    if !changed && axes == [true, true] {
                        break;
                    }
                    std::mem::swap(&mut next, &mut heights);
                }
                self.rewrite(
                    max,
                    |i, _| (heights[i].round() as usize, 0),
                    |c, z, _| c.resize(z.max(c.len()), s.mat),
                )
            }
            "etch" | "hole" => {
                // Use the narrower X/Y aperture at the exposed surface for ARDE.
                let mut width: Vec<u32> = self
                    .ids
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| {
                        if active(i) && self.stacks[id as usize].last() == Some(&s.mat) {
                            u32::MAX
                        } else {
                            0
                        }
                    })
                    .collect();
                self.aperture_width(&mut width)?;
                let arde = s.param("arde", 0.);
                let original: Vec<_> = self
                    .ids
                    .iter()
                    .map(|&id| self.stacks[id as usize].len() as u32)
                    .collect();
                if s.param("angle", 90.) < 90. {
                    self.tapered(s, n, mask, Some(&width))?
                } else {
                    self.rewrite(
                        max,
                        |i, _| {
                            let cd = width[i] as f32 / sz as f32;
                            let depth = if cd > 0. {
                                (n as f32 / (1. + arde * n as f32 / cd)).round() as usize
                            } else {
                                n
                            };
                            (depth, usize::from(active(i)))
                        },
                        |c, k, on| {
                            if on > 0 {
                                modify(c, s, k, 0, h, u)
                            }
                        },
                    )?;
                }
                let [bow, notch] = ["bow", "notch"].map(|k| crate::grid::ticks(s.param(k, 0.)));
                if bow.max(notch) == 0 {
                    return Ok(());
                }
                // Propagate the nearest exposed column to buried sidewalls.
                let mut dist = vec![u32::MAX; count];
                let mut src = vec![0u32; count];
                for i in 0..count {
                    if width[i] > 0 {
                        dist[i] = 0;
                        src[i] = i as u32;
                    }
                }
                for reverse in [false, true] {
                    for k in 0..count {
                        if k % 65536 == 0 {
                            crate::runtime::check()?;
                        }
                        let i = if reverse { count - 1 - k } else { k };
                        for j in neighbors(i, w, count).into_iter().flatten() {
                            let step = if i.abs_diff(j) == w { sy } else { sx } as u32;
                            if dist[j].saturating_add(step) < dist[i] {
                                dist[i] = dist[j] + step;
                                src[i] = src[j];
                            }
                        }
                    }
                }
                let floors: Vec<_> = self
                    .ids
                    .iter()
                    .map(|&id| self.stacks[id as usize].len() as u32)
                    .collect();
                self.rewrite(
                    max,
                    |i, _| {
                        let j = src[i] as usize;
                        let r = dist[i] as usize;
                        if r == 0 || r > bow.max(notch) {
                            (0, 0)
                        } else {
                            (original[j] as usize, (floors[j] as usize) * 65536 + r)
                        }
                    },
                    |c, top, code| {
                        let (floor, r) = (code / 65536, code % 65536);
                        if floor >= top {
                            return;
                        }
                        for (z, m) in c.iter_mut().enumerate().take(top).skip(floor) {
                            let t = (z - floor) as f32 / (top - floor) as f32;
                            let reach = (4. * t * (1. - t) * bow as f32)
                                .max((1. - t * 6.).max(0.) * notch as f32);
                            if *m == s.mat && r as f32 <= reach + 0.49 * sx.min(sy) as f32 {
                                *m = 0;
                            }
                        }
                    },
                )
            }
            _ => unreachable!(),
        }
    }
}
