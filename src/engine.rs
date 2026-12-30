#[path = "continuous.rs"]
mod continuous;
#[path = "contour.rs"]
mod contour;
#[path = "growth.rs"]
mod growth;
#[path = "mechanics.rs"]
mod mechanics;
#[path = "precision.rs"]
mod precision;
#[path = "profile.rs"]
mod profile;
#[path = "thermal.rs"]
mod thermal;
#[path = "transport.rs"]
mod transport;
use crate::model::*;
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

const MAX_STACK_BYTES: usize = 384 * 1024 * 1024;
const MAX_SURFACE_CELLS: usize = 32_000_000;
const AIR: u8 = 255;
#[derive(Clone)]
pub struct Volume {
    pub materials: Materials,
    pub w: usize,
    pub d: usize,
    pub unit: f32,
    pub pitch: [f32; 3],
    pub origin: [i64; 2],
    pub peak: usize,
    pub seal_nm: Option<f32>,
    pub physics_note: String,
    pub carry: Option<Arc<transport::Carry>>,
    pub ids: Vec<u32>,
    pub stacks: Vec<Vec<u8>>,
}
impl Volume {
    pub fn position_nm(&self, p: [usize; 3]) -> [f32; 3] {
        std::array::from_fn(|i| self.coordinate(i, p[i]))
    }
    pub fn coordinate(&self, i: usize, cell: usize) -> f32 {
        (self.origin.get(i).copied().unwrap_or(0)
            + (cell * crate::grid::ticks(self.pitch[i])) as i64) as f32
            / 10.
    }
    pub fn height(&self) -> usize {
        self.stacks.iter().map(Vec::len).max().unwrap_or(0)
    }
    pub fn col(&self, x: usize, y: usize) -> &[u8] {
        &self.stacks[self.ids[y * self.w + x] as usize]
    }
    pub fn at(&self, x: usize, y: usize, z: usize) -> u8 {
        self.col(x, y).get(z).copied().unwrap_or(0)
    }
    pub fn bytes(&self) -> usize {
        self.ids.capacity() * 4
            + self.carry.as_ref().map_or(0, |c| c.bytes())
            + self.stacks.capacity() * 24
            + self.stacks.iter().map(Vec::capacity).sum::<usize>()
    }
    pub fn stats(&self) -> [u64; MATERIAL_CAP] {
        let mut n = vec![0u64; self.stacks.len()];
        for &i in &self.ids {
            n[i as usize] += 1
        }
        let mut a = [0; MATERIAL_CAP];
        for (col, k) in self.stacks.iter().zip(n) {
            for &m in col {
                a[m as usize] += k
            }
        }
        a
    }
    // For solid columns the top face and the drop to the lowest neighbour
    // cover all exposed materials. Aggregate that range once per stack.
    // A cavity requires the full connected-gas calculation instead.
    fn exposed_set(&self) -> Result<u32, String> {
        if self.stacks.iter().any(|c| c.contains(&0)) {
            return Ok(u32::MAX);
        }
        let mut low: Vec<_> = self
            .stacks
            .iter()
            .map(|c| c.len().saturating_sub(1))
            .collect();
        for (i, &id) in self.ids.iter().enumerate() {
            if i.is_multiple_of(65536) {
                crate::runtime::check()?;
            }
            let mut edge = |other: u32| {
                if id != other {
                    let (a, b) = (id as usize, other as usize);
                    low[a] = low[a].min(self.stacks[b].len());
                    low[b] = low[b].min(self.stacks[a].len());
                }
            };
            if !i.is_multiple_of(self.w) {
                edge(self.ids[i - 1]);
            }
            if i >= self.w {
                edge(self.ids[i - self.w]);
            }
        }
        let mut materials = 0;
        for (c, z) in self.stacks.iter().zip(low) {
            for &m in &c[z..] {
                materials |= 1u32 << m;
            }
        }
        Ok(materials)
    }
    // The last material transition at this coordinate, including replacements.
    pub(crate) fn last_change(
        p: &Project,
        end: usize,
        [x, y, z]: [usize; 3],
    ) -> Result<usize, String> {
        p.validate()?;
        if x >= p.die.w || y >= p.die.d || end >= p.steps.len() {
            return Err("좌표 범위 초과".into());
        }
        let mut engine = Engine::default();
        let mut change = None;
        let mut before = 0;
        for i in 0..=end {
            let after = engine.run(p, i)?.at(x, y, z);
            if before != after {
                change = Some(i);
                before = after;
            }
        }
        change.ok_or("이 위치에 재료 변화가 없습니다".into())
    }
    pub(crate) fn new(d: &Die) -> Self {
        Self {
            materials: Default::default(),
            w: d.w,
            d: d.d,
            unit: d.axes()[2],
            origin: d.origin,
            peak: 0,
            seal_nm: None,
            physics_note: String::new(),
            carry: None,
            pitch: d.axes(),
            ids: vec![0; d.w * d.d],
            stacks: vec![vec![]],
        }
    }
    pub(crate) fn apply(&mut self, p: &Project, s: &Step) -> Result<(), String> {
        self.seal_nm = None;
        self.physics_note.clear();
        if s.off {
            return Ok(());
        }
        let op = s.op.as_str();
        let n = s.depth_cells(self.unit);
        // Relative CMP uses one plane for the whole die, including density CMP.
        let n = if s.cmp_removal() {
            self.height().saturating_sub(n)
        } else {
            n
        };
        let mask = pattern_at(p, s, self);
        crate::runtime::check()?;
        let max = p.die.z_limit();
        if s.params.contains_key("lateralPct") {
            self.carry = None;
            return self.rounded_growth(s, &mask, max);
        }
        if s.physics() > 0 {
            return self.physical(&s.with_reaction(&p.materials), &mask, max);
        }
        self.carry = None;
        if op == "anneal" {
            return self.relax(s, &mask);
        }
        let side = match op {
            "ald" | "coat" | "metal" | "spacer" | "wet" | "release" | "strip" | "lateral" => n,
            "cvd" | "pvd" => (n as f32 * s.param("side", if op == "cvd" { 60. } else { 10. })
                / 100.)
                .round() as usize,
            _ => 0,
        };
        if s.param("euclidean", 0.) == 1. && op != "spacer" {
            return self.precise(s, n, &mask, max);
        }
        if s.param("profileCd", 0.) == 1. || s.param("prAngle", 90.) != 90. {
            return self.contour(s, n, &mask);
        }
        if (op == "wet" && !s.ratios.is_empty())
            || (op == "ald" && (s.param("deepPct", 100.) != 100. || s.param("blendNm", 0.) > 0.))
            || s.has_plating_conditions()
            || (op == "release" && s.param("undercut", 0.) == 1.)
            || (op == "oxide" && s.param("wallNm", 0.) > 0.)
        {
            return crate::compressed::apply(self, s, n, &mask, max);
        }
        if profile::enabled(s) {
            return self.profile(s, n, side, &mask, max);
        }
        if matches!(op, "hole" | "etch") && s.param("angle", 90.) < 90. {
            return self.tapered(s, n, &mask, None);
        }
        if side > 0 || op == "strip" {
            self.surface(s, side, &mask, max)?
        }
        if matches!(
            op,
            "ald" | "coat" | "metal" | "wet" | "release" | "strip" | "lateral"
        ) {
            return Ok(());
        }
        let h = self.height();
        if op == "flip" {
            for row in 0..self.d / 2 {
                for x in 0..self.w {
                    self.ids
                        .swap(row * self.w + x, (self.d - row - 1) * self.w + x)
                }
            }
        }
        if mask.is_empty() && self.stacks.len() == 1 {
            let c = &mut self.stacks[0];
            modify(c, s, n, side, h, self.unit);
            trim(c);
            if c.len() > max {
                return Err(format!(
                    "{} 높이 한도 {} nm 초과",
                    s.name,
                    max as f32 * self.unit
                ));
            }
            return Ok(());
        }
        let mut table = vec![[false; 2]; self.stacks.len()];
        for (i, &k) in self.ids.iter().enumerate() {
            if i % 65536 == 0 {
                crate::runtime::check()?;
            }
            table[k as usize][usize::from(mask.is_empty() || mask[i])] = true
        }
        let mut lookup = HashMap::<Vec<u8>, u32>::new();
        let mut keys = vec![[0; 2]; table.len()];
        let mut bytes = 0;
        for (k, used) in table.iter().enumerate() {
            for (j, &active) in used.iter().enumerate() {
                if active {
                    let mut c = self.stacks[k].clone();
                    if j == 1 {
                        modify(&mut c, s, n, side, h, self.unit)
                    }
                    trim(&mut c);
                    if c.len() > max {
                        return Err(format!(
                            "{} 높이 한도 {} nm 초과",
                            s.name,
                            max as f32 * self.unit
                        ));
                    }
                    keys[k][j] = intern(&mut lookup, &c, &mut bytes)?;
                }
            }
        }
        self.ids
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, id)| *id = keys[*id as usize][usize::from(mask.is_empty() || mask[i])]);
        self.stacks = unpack(lookup);
        Ok(())
    }
    // Distance from the mask or resist boundary limits depth at a sloped wall.
    fn tapered(
        &mut self,
        s: &Step,
        n: usize,
        mask: &[bool],
        width: Option<&[u32]>,
    ) -> Result<(), String> {
        let w = self.w;
        let [sx, sy, sz] = self.pitch.map(crate::grid::ticks).map(|n| n as u32);
        let mut dist: Vec<_> = self
            .ids
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let open =
                    (mask.is_empty() || mask[i]) && self.stacks[id as usize].last() == Some(&s.mat);
                if open {
                    u32::MAX
                } else {
                    0
                }
            })
            .collect();
        wall_distance(&mut dist, w, sx, sy)?;
        let slope = s.param("angle", 90.).to_radians().tan();
        let mut table = HashMap::new();
        let mut lookup = HashMap::new();
        let mut bytes = 0;
        for (i, id) in self.ids.iter_mut().enumerate() {
            if i % 65536 == 0 {
                crate::runtime::check()?;
            }
            let depth = if dist[i] == 0 {
                n
            } else {
                n.min((dist[i] as f32 / (2 * sz) as f32 * slope).round() as usize)
            };
            let depth = if let Some(cd) = width.map(|a| a[i]).filter(|&v| v > 0) {
                depth.min(
                    (n as f32 / (1. + s.param("arde", 0.) * n as f32 * sz as f32 / cd as f32))
                        .round() as usize,
                )
            } else {
                depth
            };
            let open = mask.is_empty() || mask[i];
            let key = (*id, depth, open);
            if let Some(k) = table.get(&key) {
                *id = *k;
                continue;
            }
            if table.len() > 4_000_000 {
                return Err("경사 식각 계산 한도 초과".into());
            }
            let mut c = self.stacks[*id as usize].clone();
            if open {
                modify(&mut c, s, depth, 0, 0, self.unit);
                trim(&mut c)
            }
            *id = intern(&mut lookup, &c, &mut bytes)?;
            table.insert(key, *id);
        }
        self.stacks = unpack(lookup);
        Ok(())
    }
    // An unchanged front cannot improve a neighbour on a later round.
    // Snapshot each wave so no wall can travel over n cells.
    fn advance_edges(
        &self,
        heights: &mut [u32],
        n: usize,
        update: impl Fn(u32, usize, u32, u32) -> u32,
    ) -> Result<(), String> {
        let len = heights.len();
        let mut wave = Vec::new();
        for (i, &h) in heights.iter().enumerate() {
            if i.is_multiple_of(65536) {
                crate::runtime::check()?;
            }
            if neighbors(i, self.w, len)
                .into_iter()
                .flatten()
                .any(|j| update(h, j, heights[j], 1) != heights[j])
            {
                wave.push((i as u32, h));
            }
        }
        let mut queued = vec![false; len];
        let mut next = Vec::new();
        for step in 1..=n as u32 {
            if wave.is_empty() {
                break;
            }
            crate::runtime::check()?;
            for (i, h) in wave.drain(..) {
                for j in neighbors(i as usize, self.w, len).into_iter().flatten() {
                    let candidate = update(h, j, heights[j], step);
                    if candidate != heights[j] {
                        heights[j] = candidate;
                        if !queued[j] {
                            queued[j] = true;
                            next.push((j as u32, 0));
                        }
                    }
                }
            }
            for (i, h) in &mut next {
                *h = heights[*i as usize];
                queued[*i as usize] = false;
            }
            std::mem::swap(&mut next, &mut wave);
        }
        Ok(())
    }
    // On a cubic grid a lateral step costs exactly one layer of vertical
    // growth. Start with the final vertical heights and propagate only
    // improvements.
    fn grow_edges(&mut self, mat: u8, n: usize, max: usize) -> Result<(), String> {
        let mut heights: Vec<u32> = self
            .ids
            .par_iter()
            .map(|&id| {
                let h = self.stacks[id as usize].len();
                if h == 0 {
                    0
                } else {
                    (h + n) as u32
                }
            })
            .collect();
        self.advance_edges(&mut heights, n, |h, _, old, _| old.max(h.saturating_sub(1)))?;
        self.resize_columns(mat, heights, max)
    }

    // A continuous top film stays continuous during unmasked erosion:
    // the next height is the lowest of the neighbours and the receding
    // roof, clipped at the first non-target material. Add t to wet heights
    // at round t so that vertical removal costs no full-field sweeps.
    fn etch_edges(&mut self, s: &Step, n: usize, max: usize) -> Result<bool, String> {
        let mut floors = Vec::with_capacity(self.stacks.len());
        for col in &self.stacks {
            let z = col.iter().rposition(|&m| m != s.mat).map_or(0, |i| i + 1);
            if col[..z].iter().any(|&m| m == 0 || m == s.mat) {
                return Ok(false);
            }
            floors.push(z as u32);
        }
        let vertical = u32::from(s.op != "lateral");
        let floor = |j: usize| floors[self.ids[j] as usize];
        let mut heights: Vec<_> = self
            .ids
            .iter()
            .map(|&id| self.stacks[id as usize].len() as u32)
            .collect();
        self.advance_edges(&mut heights, n, |h, j, old, step| {
            old.min((h + vertical).max(floor(j) + step * vertical))
        })?;
        for (i, h) in heights.iter_mut().enumerate() {
            *h = h.saturating_sub(n as u32 * vertical).max(floor(i));
        }
        self.resize_columns(s.mat, heights, max)?;
        Ok(true)
    }

    // Weighted six-neighbour growth on continuous columns. At distance t,
    // the best wall can arrive vertically or from a neighbour at t - pitch.
    // Store only the layers still needed. Heights are in tenths of a nm.
    fn grow(&mut self, m: u8, n: usize, mask: &[bool], max: usize) -> Result<(), String> {
        if self.pitch == [self.unit; 3]
            && mask.is_empty()
            && n >= 4
            && self.ids.len() <= crate::distance::capacity(37)
        {
            return self.grow_edges(m, n, max);
        }
        let [x, y, z] = self.pitch.map(crate::grid::ticks);
        let distance = n * z;
        let quantum = crate::grid::ticks(crate::grid::mask_pitch(self.pitch));
        let rounds = distance / quantum;
        let [dx, dy] = [x, y].map(|d| d / quantum);
        let span = [dx, dy]
            .into_iter()
            .filter(|&s| s <= rounds)
            .max()
            .unwrap_or(1);
        if (span + 1) * self.ids.len() * 4 > 4_000_000_000 {
            return Err("등각 성장의 작업 메모리 한도 초과 · XY 피치 차이나 ROI를 줄이세요".into());
        }
        let top: Vec<u32> = self
            .ids
            .par_iter()
            .map(|&id| (self.stacks[id as usize].len() * z) as u32)
            .collect();
        let mut history = std::collections::VecDeque::from([top]);
        let mut tmp = vec![0; self.ids.len()];
        for k in 1..=rounds {
            crate::runtime::check()?;
            let current = history.back().unwrap();
            let from_x = (k >= dx).then(|| &history[history.len() - dx]);
            let from_y = (k >= dy).then(|| &history[history.len() - dy]);
            tmp.par_iter_mut().enumerate().for_each(|(i, out)| {
                let here = current[i];
                if !mask.is_empty() && !mask[i] {
                    *out = here;
                    return;
                }
                let mut best = if here == 0 { 0 } else { here + quantum as u32 };
                if let Some(a) = from_y {
                    if i >= self.w {
                        best = best.max(a[i - self.w]);
                    }
                    if i + self.w < a.len() {
                        best = best.max(a[i + self.w]);
                    }
                }
                if let Some(a) = from_x {
                    if !i.is_multiple_of(self.w) {
                        best = best.max(a[i - 1]);
                    }
                    if i % self.w + 1 < self.w {
                        best = best.max(a[i + 1]);
                    }
                }
                *out = best;
            });
            history.push_back(tmp);
            tmp = if history.len() > span {
                history.pop_front().unwrap()
            } else {
                vec![0; self.ids.len()]
            };
        }
        drop(tmp);
        let mut heights = history.pop_back().unwrap();
        drop(history);
        for (i, h) in heights.iter_mut().enumerate() {
            let rem = if *h > 0 && (mask.is_empty() || mask[i]) {
                distance % quantum
            } else {
                0
            };
            *h = ((*h as usize + rem + z / 2) / z) as u32;
        }
        self.resize_columns(m, heights, max)
    }
    fn resize_columns(&mut self, m: u8, heights: Vec<u32>, max: usize) -> Result<(), String> {
        debug_assert_eq!(heights.len(), self.ids.len());
        let mut table = HashMap::new();
        let mut lookup = HashMap::new();
        let mut bytes = 0;
        let mut last = None;
        for (id, h) in self.ids.iter_mut().zip(heights) {
            let key = (*id, h);
            if let Some((prev, x)) = last {
                if key == prev {
                    *id = x;
                    continue;
                }
            }
            if let Some(k) = table.get(&key) {
                *id = *k
            } else {
                if h as usize > max {
                    return Err("증착 높이 한도 초과".into());
                }
                if table.len() > 4_000_000 {
                    return Err("적층 조합 한도 초과".into());
                }
                let mut col = self.stacks[*id as usize].clone();
                col.resize(h as usize, m);
                *id = intern(&mut lookup, &col, &mut bytes)?;
                table.insert(key, *id);
            }
            last = Some((key, *id))
        }
        self.stacks = unpack(lookup);
        Ok(())
    }
    fn surface(&mut self, s: &Step, n: usize, mask: &[bool], max: usize) -> Result<(), String> {
        if mask.is_empty()
            && n >= 4
            && self.ids.len() > 120_000
            && self.solve_reflections(|tile| tile.surface_full(s, n, &[], max))?
        {
            return Ok(());
        }
        self.surface_full(s, n, mask, max)
    }
    // Unpack only the occupied height and the growth margin. Closed air stays zero.
    fn surface_full(
        &mut self,
        s: &Step,
        n: usize,
        mask: &[bool],
        max: usize,
    ) -> Result<(), String> {
        let op = s.op.as_str();
        let grow = matches!(op, "ald" | "coat" | "metal" | "spacer" | "cvd" | "pvd");
        if grow && self.stacks.iter().all(|c| !c.contains(&0)) {
            return self.grow(s.mat, n, mask, max);
        }
        if matches!(op, "wet" | "release" | "lateral")
            && mask.is_empty()
            && self.pitch == [self.unit; 3]
            && n >= 4
            && self.ids.len() <= crate::distance::capacity(37)
            && self.etch_edges(s, n, max)?
        {
            return Ok(());
        }
        let h = self.height() + if grow { n } else { 0 } + 1;
        // A dense sweep visits the full depth once per removed layer.
        // For repeated sections keep only one copy and reuse the column
        // dictionary even if the dense buffer itself would fit.
        if self.section_size(mask, true) != [self.w, self.d] {
            return self.split_field(mask, (self.w + 2) * (self.d + 2), 0., true, |tile, bits| {
                crate::compressed::apply(tile, s, n, bits, max)
            });
        }
        if self.pitch != [self.unit; 3]
            || op == "strip"
            || h * self.ids.len() > MAX_SURFACE_CELLS
            || h * self.ids.len() * n > MAX_SURFACE_CELLS && self.stacks.len() <= 256
        {
            return crate::compressed::apply(self, s, n, mask, max);
        }
        let mut a = vec![0u8; h * self.ids.len()];
        let mut b = a.clone();
        a.par_chunks_mut(h).zip(&self.ids).for_each(|(c, &id)| {
            let col = &self.stacks[id as usize];
            c[..col.len()].copy_from_slice(col);
            c[col.len()..].fill(AIR);
        });
        // Flood overhangs from sky-connected air before the first layer.
        exterior(&mut a, h, self.w);
        let loops = n;
        for layer in 0..loops {
            crate::runtime::check()?;
            let changed = b
                .par_chunks_mut(h)
                .enumerate()
                .map(|(i, c)| {
                    let start = i * h;
                    let src = &a[start..start + h];
                    c.copy_from_slice(src);
                    if !mask.is_empty() && !mask[i] {
                        return false;
                    }
                    let mut changed = false;
                    let near = neighbors(i, self.w, self.ids.len());
                    let mut hi = h - 1;
                    while hi > 0 && src[hi - 1] == AIR {
                        hi -= 1
                    }
                    if grow {
                        for &j in near.iter().flatten() {
                            let mut z = h - 1;
                            while z > hi && a[j * h + z - 1] == AIR {
                                z -= 1
                            }
                            hi = hi.max(z)
                        }
                    }
                    for z in 0..(hi + 1).min(h - 1) {
                        if if grow { src[z] != AIR } else { src[z] != s.mat } {
                            continue;
                        }
                        let touch = |m: u8| if grow { m != 0 && m != AIR } else { m == AIR };
                        if (op != "lateral" && (touch(src[z + 1]) || z > 0 && touch(src[z - 1])))
                            || near.iter().flatten().any(|j| touch(a[j * h + z]))
                        {
                            c[z] = if grow { s.mat } else { AIR };
                            changed = true;
                        }
                    }
                    changed
                })
                .reduce(|| false, |u, v| u || v);
            std::mem::swap(&mut a, &mut b);
            if !changed {
                break;
            }
            if layer + 1 < loops {
                if grow {
                    a.par_chunks_mut(h).for_each(|c| {
                        let mut roof = false;
                        for m in c.iter_mut().rev() {
                            if *m == AIR {
                                if roof {
                                    *m = 0
                                }
                            } else if *m != 0 {
                                roof = true
                            }
                        }
                    })
                }
                exterior(&mut a, h, self.w)
            }
        }
        drop(b);
        let mut lookup = HashMap::new();
        let mut bytes = 0;
        for (col, id) in a.chunks_mut(h).zip(&mut self.ids) {
            for m in &mut *col {
                if *m == AIR {
                    *m = 0
                }
            }
            let end = col.iter().rposition(|&m| m != 0).map_or(0, |z| z + 1);
            if end > max {
                return Err("측벽 증착 높이 초과".into());
            }
            *id = intern(&mut lookup, &col[..end], &mut bytes)?;
        }
        self.stacks = unpack(lookup);
        Ok(())
    }
}
pub(crate) fn neighbors(i: usize, w: usize, total: usize) -> [Option<usize>; 4] {
    [
        (!i.is_multiple_of(w)).then(|| i - 1),
        (i % w + 1 < w).then_some(i + 1),
        i.checked_sub(w),
        (i + w < total).then_some(i + w),
    ]
}
fn exterior(a: &mut [u8], h: usize, w: usize) {
    // Only buried zeroes require a flood. Use a bounded u32 work list.
    let mut q = Vec::<u32>::new();
    for i in 0..a.len() / h {
        let near = neighbors(i, w, a.len() / h);
        for z in 0..h - 1 {
            let k = i * h + z;
            if a[k] == 0
                && (a[k + 1] == AIR
                    || z > 0 && a[k - 1] == AIR
                    || near.iter().flatten().any(|j| a[j * h + z] == AIR))
            {
                a[k] = AIR;
                if q.len() == q.capacity() {
                    q.reserve_exact(65536)
                }
                q.push(k as u32)
            }
        }
    }
    while let Some(k) = q.pop() {
        let k = k as usize;
        let z = k % h;
        for j in neighbors(k / h, w, a.len() / h)
            .into_iter()
            .flatten()
            .map(|j| j * h + z)
            .chain((z > 0).then(|| k - 1))
            .chain((z + 1 < h).then_some(k + 1))
        {
            if a[j] == 0 {
                a[j] = AIR;
                if q.len() == q.capacity() {
                    q.reserve_exact(65536)
                }
                q.push(j as u32)
            }
        }
    }
}
fn intern(map: &mut HashMap<Vec<u8>, u32>, c: &[u8], bytes: &mut usize) -> Result<u32, String> {
    if let Some(&id) = map.get(c) {
        return Ok(id);
    }
    *bytes += c.len() + 128;
    if *bytes > MAX_STACK_BYTES {
        return Err("고유 적층 데이터 한도 초과".into());
    }
    let id = map.len() as u32;
    map.insert(c.to_vec(), id);
    Ok(id)
}
fn unpack(map: HashMap<Vec<u8>, u32>) -> Vec<Vec<u8>> {
    let mut v = vec![Vec::new(); map.len()];
    for (c, i) in map {
        v[i as usize] = c
    }
    v
}
fn trim(c: &mut Vec<u8>) {
    while c.last() == Some(&0) {
        c.pop();
    }
}
// Dynamic masks are evaluated per unique stack. They are never persisted
// as flattened rectangles, so moving an upstream shape updates the mask.
pub(crate) fn pattern_at(p: &Project, s: &Step, prev: &Volume) -> Vec<bool> {
    if !s.follows() {
        return pattern(p, s);
    }
    let enabled: Vec<_> = prev
        .stacks
        .iter()
        .map(|col| linked(s, col, prev.pitch[2]))
        .collect();
    prev.ids
        .par_iter()
        .map(|&id| enabled[id as usize])
        .collect()
}
fn linked(s: &Step, col: &[u8], pitch: f32) -> bool {
    let mat = s.param("followMat", 0.) as u8;
    let plane = s
        .params
        .get("followZ")
        .map(|z| ((*z as f64 * 10. + 0.0001) / crate::grid::ticks(pitch) as f64).floor() as usize);
    let id = match plane {
        Some(z) => col.get(z),
        None => col.last(),
    };
    (id == Some(&mat)) != s.invert
}

pub(crate) fn pattern(p: &Project, s: &Step) -> Vec<bool> {
    if s.mask < 0 {
        return vec![];
    }
    let d = &p.die;
    let mask = &p.masks[s.mask as usize];
    raster(d, mask, s, [d.w, d.d])
}

// The inspector uses the same scan conversion at a bounded thumbnail resolution.
pub(crate) fn raster(d: &Die, mask: &Mask, s: &Step, [w, h]: [usize; 2]) -> Vec<bool> {
    let mut a = vec![s.invert; w * h];
    let (dx, dy, r) = (
        s.param("dx", 0.) / d.unit,
        s.param("dy", 0.) / d.unit,
        s.param("bias", 0.) / d.unit / 2.,
    );
    let [sx, sy] = d.strides();
    let sx = (d.w * sx) as f32 / w as f32;
    let sy = (d.d * sy) as f32 / h as f32;
    let mark = |v: f32, n: usize| (v - 0.5).ceil().clamp(0., n as f32) as usize;
    let mut row = |y: usize, l: f32, b: f32| {
        let start = mark((l + dx) / sx, w);
        let end = mark((b + dx) / sx, w);
        if end > start {
            a[y * w + start..y * w + end].fill(!s.invert)
        }
    };
    for &[l, t, b, e] in &mask.rects {
        if crate::runtime::check().is_err() {
            break;
        }
        for y in mark((t as f32 + dy - r) / sy, h)..mark((e as f32 + dy + r) / sy, h) {
            let radius = (s.param("corner", 0.) / d.unit)
                .min((b - l).min(e - t) as f32 / 2. + r)
                .max(0.);
            let local = (y as f32 + 0.5) * sy - dy;
            let q = (t as f32 - r + radius - local)
                .max(local - (e as f32 + r - radius))
                .max(0.);
            let inset = radius - (radius * radius - q * q).max(0.).sqrt();
            row(y, l as f32 - r + inset, b as f32 + r - inset)
        }
    }
    for &[x, y, rad] in &mask.circles {
        if crate::runtime::check().is_err() {
            break;
        }
        let rad = rad + r;
        for j in mark((y + dy - rad) / sy, h)..mark((y + dy + rad) / sy, h) {
            let hw = (rad * rad - ((j as f32 + 0.5) * sy - y - dy).powi(2))
                .max(0.)
                .sqrt();
            row(j, x - hw, x + hw)
        }
    }
    let mut spans = Vec::new();
    for path in &mask.paths {
        if crate::runtime::check().is_err() {
            break;
        }
        let [_, b, _, t] = path.bounds();
        for j in mark((b + dy - r.max(0.)) / sy, h)..mark((t + dy + r.max(0.)) / sy, h) {
            path.spans((j as f32 + 0.5) * sy - dy, r, &mut spans);
            for &(x0, x1) in &spans {
                row(j, x0, x1);
            }
        }
    }
    if s.op == "expose" {
        thermal::exposure(&mut a, [w, h], [sx * d.unit, sy * d.unit], s);
    }
    a
}
fn polish(c: &mut Vec<u8>, s: &Step, target: usize, dish: usize) {
    // Never cross the first stop film encountered from the top, even during dishing.
    let stop = s.param("stopMat", 0.) as u8;
    let floor = if stop == 0 {
        0
    } else {
        c.iter().rposition(|&m| m == stop).map_or(0, |z| z + 1)
    };
    if s.ratios.is_empty() {
        c.truncate(target.max(floor));
    } else {
        // The nominal plane defines a budget at 100% removal rate.
        let mut budget = c.len().saturating_sub(target) as f64;
        while c.len() > floor && budget > 0. {
            let rate = s.ratios.get(c.last().unwrap()).copied().unwrap_or(100.);
            let cost = 100. / rate as f64;
            if rate <= 0. || cost > budget + 1e-8 {
                break;
            }
            budget -= cost;
            c.pop();
        }
    }
    trim(c);
    for _ in 0..dish {
        if c.len() <= floor || c.last() != Some(&s.mat) || s.ratios.get(&s.mat) == Some(&0.) {
            break;
        }
        c.pop();
    }
}

// Multi-source distance transform. Equal distances choose the lower source ID.
pub(crate) fn nearest_xy(v: &Volume, sites: &mut [(u32, u32)]) -> Result<(), String> {
    for (lines, len, stride, base, pitch) in [
        (v.d, v.w, 1, v.w, v.pitch[0]),
        (v.w, v.d, v.w, 1, v.pitch[1]),
    ] {
        let cost = crate::grid::ticks(pitch) as u32;
        for line in 0..lines {
            if line % 64 == 0 {
                crate::runtime::check()?;
            }
            for rev in [false, true] {
                let mut prev = (u32::MAX, u32::MAX);
                for k in 0..len {
                    let i = line * base + stride * if rev { len - 1 - k } else { k };
                    sites[i] = sites[i].min((prev.0.saturating_add(cost), prev.1));
                    prev = sites[i];
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn reference_planes(v: &Volume, s: &Step) -> Result<Vec<(u32, u32)>, String> {
    let reference = s.param("referenceMat", 0.) as u8;
    let radius = s.param("reachNm", 0.);
    let mut sites: Vec<_> = v
        .ids
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            if v.stacks[id as usize].last() == Some(&reference) {
                (0, i as u32)
            } else {
                (u32::MAX, u32::MAX)
            }
        })
        .collect();
    nearest_xy(v, &mut sites)?;
    for (dist, source) in &mut sites {
        if *source == u32::MAX || (radius > 0. && *dist as f32 / 10. > radius) {
            *source = u32::MAX;
        } else {
            *source = v.stacks[v.ids[*source as usize] as usize].len() as u32;
        }
    }
    Ok(sites)
}

// Twice the XY distance to the opening edge, in tenths of a nanometre.
fn wall_distance(dist: &mut [u32], w: usize, sx: u32, sy: u32) -> Result<(), String> {
    let advance = |a: u32, step: u32| {
        if a == 0 {
            step
        } else {
            a.saturating_add(2 * step)
        }
    };
    for i in 0..dist.len() {
        if i % 65536 == 0 {
            crate::runtime::check()?;
        }
        if i >= w {
            dist[i] = dist[i].min(advance(dist[i - w], sy))
        }
        if i % w > 0 {
            dist[i] = dist[i].min(advance(dist[i - 1], sx))
        }
    }
    for i in (0..dist.len()).rev() {
        if i % 65536 == 0 {
            crate::runtime::check()?;
        }
        if i + w < dist.len() {
            dist[i] = dist[i].min(advance(dist[i + w], sy))
        }
        if i % w + 1 < w {
            dist[i] = dist[i].min(advance(dist[i + 1], sx))
        }
    }

    Ok(())
}

fn material_rates(s: &Step) -> [f32; MATERIAL_CAP] {
    let mut rates = [0.; MATERIAL_CAP];
    for (k, v) in &s.rates {
        rates[k.parse::<usize>().unwrap()] = *v;
    }
    rates
}

fn timed_etch(
    c: &mut Vec<u8>,
    s: &Step,
    u: f32,
    rates: &[f32; MATERIAL_CAP],
    max_depth: usize,
    drag: f64,
) {
    let mut budget = s.param("seconds", 60.) as f64;
    let tolerance = (budget * f32::EPSILON as f64 * 0.5).min(0.001);
    let stop = s.param("stopMat", 0.) as u8;
    let start = c.len();
    loop {
        trim(c);
        let Some(&m) = c.last() else { break };
        let depth = start - c.len();
        if depth >= max_depth || m == stop || rates[m as usize] <= 0. {
            break;
        }
        // Charge each removed cell at its material rate and current depth/CD.
        let time = 60. * u as f64 / rates[m as usize] as f64 * (1. + drag * depth as f64);
        if time > budget + tolerance {
            break;
        }
        budget -= time;
        c.pop();
    }
}
pub(crate) fn modify(c: &mut Vec<u8>, s: &Step, n: usize, side: usize, h: usize, u: f32) {
    let op = s.op.as_str();
    let m = s.mat;
    let top = c.last().copied().unwrap_or(0);
    let silicon = |a| matches!(a, 1 | 3 | 12 | 13);
    match op {
        "stack" => {
            let b = s.param("secondMat", 7.) as u8;
            let thick = (s.param("secondNm", 10.) / u).round() as usize;
            for _ in 0..s.param("cycles", 2.) as usize {
                c.resize(c.len() + n, m);
                c.resize(c.len() + thick, b);
                for f in &s.films {
                    c.resize(c.len() + (f.nm / u).round() as usize, f.mat);
                }
            }
            if let Some(f) = &s.cap {
                c.resize(c.len() + (f.nm / u).round() as usize, f.mat);
            }
        }
        "base" => *c = vec![m; n],
        "resist" => {
            let extra = (h.saturating_sub(c.len()) as f32 * s.param("planarPct", 0.) / 100.).round()
                as usize;
            c.resize(c.len() + n + extra, m)
        }
        "deposit" | "cvd" | "pvd" => c.resize(c.len() + n - side, m),
        "fill" => {
            if c.len() < n {
                c.resize(n, m)
            }
        }
        "cmp" => {
            polish(c, s, n, (s.param("dish", 0.) / u).round() as usize);
        }
        "selective" | "epi" => {
            if top == s.param("seedMat", 1.) as u8
                || (top != 0 && top == s.param("extraSeed", 0.) as u8)
            {
                let delay = (s.param("seedDelayNm", 0.) / u).round() as usize;
                c.resize(c.len() + n.saturating_sub(delay), m)
            } else if top != 0 && op == "selective" {
                c.resize(
                    c.len()
                        + ((n as f32 - s.param("otherDelayNm", 0.) / u).max(0.)
                            * s.param("leakPct", 0.)
                            / 100.)
                            .round() as usize,
                    m,
                )
            }
        }
        "oxide" | "silicide" => {
            if silicon(top) {
                let take = if op == "oxide" {
                    (s.param("consumePct", 44.) / 100. * n as f32).round() as usize
                } else {
                    n
                };
                let k = c
                    .iter()
                    .rev()
                    .take(take)
                    .take_while(|&&a| silicon(a))
                    .count();
                c.truncate(c.len() - k);
                let grown = if op != "oxide" {
                    k
                } else if k < take
                    && (s.params.contains_key("consumePct") || s.params.contains_key("wallNm"))
                {
                    n * k / take
                } else {
                    n
                };
                c.resize(c.len() + grown, m)
            }
        }
        "expose" => {
            let depth = s
                .params
                .get("exposeNm")
                .map_or(usize::MAX, |v| (v / u).round() as usize);
            for a in c
                .iter_mut()
                .rev()
                .take(depth)
                .take_while(|a| matches!(**a, 9 | 14))
            {
                *a = 14
            }
        }
        "ash" | "develop" => {
            let before = c.len();
            let depth = s
                .params
                .get("ashNm")
                .map_or(usize::MAX, |v| (v / u).round() as usize);
            while before - c.len() < depth
                && c.last().is_some_and(|&a| {
                    matches!(a, 9 | 14) && (op == "ash" || (a == 14) != s.negative)
                })
            {
                c.pop();
            }
            if op == "develop" {
                let remain = (s.param("residueNm", 0.) / u).round() as usize;
                c.resize(before.min(c.len() + remain), 9);
                for a in c.iter_mut().rev().take_while(|a| **a == 14) {
                    *a = 9
                }
            }
        }
        "multi" => timed_etch(c, s, u, &material_rates(s), usize::MAX, 0.),
        "etch" | "hole" | "clean" | "spacer" | "recess" => {
            let mut t = if s.recess_target() {
                c.len().saturating_sub(n) as f64
            } else {
                n as f64
            };
            let tolerance = (t * f32::EPSILON as f64 * 0.5).min(0.001);
            let limit = if s.recess_target() {
                n
            } else if op == "recess" {
                h.saturating_sub(n)
            } else {
                0
            };
            let stop = s.param("stopMat", 0.) as u8;
            let mut hit = false;
            while c.len() > limit {
                trim(c);
                if c.len() <= limit {
                    break;
                }
                let a = *c.last().unwrap();
                if a == stop {
                    break;
                }
                let cost = if a == m {
                    hit = true;
                    1.
                } else if matches!(op, "hole" | "etch") && matches!(a, 9 | 14) {
                    s.param("prRatio", 0.) as f64
                } else if hit {
                    s.ratios
                        .get(&a)
                        .copied()
                        .unwrap_or_else(|| s.param("selectivity", 0.)) as f64
                } else {
                    0.
                };
                if cost <= 0. || cost > t + tolerance {
                    break;
                }
                t -= cost;
                c.pop();
            }
        }
        "flip" => {
            c.resize(h, 0);
            c.reverse()
        }
        _ => unreachable!(),
    }
}
// The active workspace needs O(1) indexed reads. Intermediate checkpoints can
// instead use a constant, runs, or narrow dictionary keys depending on entropy.
enum Keys {
    Direct,
    Solid(u32),
    Runs(Vec<(u32, u32)>),
    Byte(Vec<u8>),
    Short(Vec<u16>),
}
struct Checkpoint {
    v: Arc<Volume>,
    keys: Keys,
}
impl Checkpoint {
    fn live(v: Arc<Volume>) -> Self {
        Self {
            v,
            keys: Keys::Direct,
        }
    }
    fn save(v: &Volume) -> Self {
        if v.ids.len() < 65536 {
            return Self::live(Arc::new(v.clone()));
        }
        let keys = if v.stacks.len() == 1 {
            Keys::Solid(0)
        } else {
            let mut runs = Vec::new();
            // Stop early on irregular patterns; prefer a predictable byte map.
            let max_runs = (v.ids.len() / 16).min(500_000);
            let mut id = v.ids[0];
            let mut len = 0;
            for &x in &v.ids {
                if id != x {
                    runs.push((id, len));
                    if runs.len() >= max_runs {
                        break;
                    }
                    id = x;
                    len = 0;
                }
                len += 1;
            }
            if runs.len() < max_runs {
                runs.push((id, len));
                Keys::Runs(runs)
            } else if v.stacks.len() <= 256 {
                Keys::Byte(v.ids.iter().map(|&x| x as u8).collect())
            } else if v.stacks.len() <= 65536 {
                Keys::Short(v.ids.iter().map(|&x| x as u16).collect())
            } else {
                return Self::live(Arc::new(v.clone()));
            }
        };
        Self {
            v: Arc::new(Volume {
                ids: Vec::new(),
                stacks: v.stacks.clone(),
                materials: v.materials.clone(),
                w: v.w,
                d: v.d,
                unit: v.unit,
                origin: v.origin,
                peak: v.peak,
                seal_nm: v.seal_nm,
                physics_note: v.physics_note.clone(),
                carry: v.carry.clone(),
                pitch: v.pitch,
            }),
            keys,
        }
    }
    fn bytes(&self) -> usize {
        self.v.bytes()
            + match &self.keys {
                Keys::Direct | Keys::Solid(_) => 0,
                Keys::Runs(a) => 8 * a.capacity(),
                Keys::Byte(a) => a.capacity(),
                Keys::Short(a) => 2 * a.capacity(),
            }
    }
    fn restore(&self) -> Arc<Volume> {
        let n = self.v.w * self.v.d;
        let ids = match &self.keys {
            Keys::Direct => return self.v.clone(),
            Keys::Solid(id) => vec![*id; n],
            Keys::Runs(runs) => {
                let mut ids = Vec::with_capacity(n);
                for &(id, count) in runs {
                    ids.resize(ids.len() + count as usize, id);
                }
                ids
            }
            Keys::Byte(a) => a.iter().map(|&x| u32::from(x)).collect(),
            Keys::Short(a) => a.iter().map(|&x| u32::from(x)).collect(),
        };
        debug_assert_eq!(ids.len(), n);
        Arc::new(Volume {
            ids,
            ..(*self.v).clone()
        })
    }
}
#[derive(Default, Clone, Copy)]
pub struct StageCost {
    pub ms: f32,
    #[cfg(test)]
    pub partial: bool,
}
#[derive(Default)]
pub struct Engine {
    prev: Option<Project>,
    cache: Vec<(usize, Checkpoint)>,
    pub costs: Vec<Option<StageCost>>,
    budget: usize,
}
impl Engine {
    pub fn cached_bytes(&self) -> usize {
        self.cache.iter().map(|(_, v)| v.bytes()).sum()
    }
    // Prefer costly stages and their immediate inputs over cheap blanket films.
    fn evict(&mut self) {
        let last = self.cache.len().saturating_sub(2);
        let victim = self
            .cache
            .iter()
            .enumerate()
            .take(last)
            .min_by(|(_, (a, x)), (_, (b, y))| {
                let score = |k: usize, v: &Checkpoint| {
                    let ms = |i: usize| {
                        self.costs
                            .get(i)
                            .and_then(Option::as_ref)
                            .map_or(0., |c| c.ms)
                    };
                    (0.1 + ms(k) + 0.35 * ms(k + 1)) / (v.bytes().max(65536) as f32).sqrt()
                };
                score(*a, x).total_cmp(&score(*b, y))
            })
            .map_or(0, |(i, _)| i);
        self.cache.remove(victim);
    }
    fn cache(&mut self, i: usize, entry: Checkpoint) {
        let cost = entry.bytes();
        if cost > self.budget {
            return;
        }
        while !self.cache.is_empty()
            && (self.cache.len() >= 64 || self.cached_bytes() + cost > self.budget)
        {
            self.evict();
        }
        if cost <= self.budget {
            self.cache.push((i, entry));
        }
    }

    pub fn run(&mut self, p: &Project, end: usize) -> Result<Arc<Volume>, String> {
        crate::runtime::check()?;
        p.validate()?;
        if end >= p.steps.len() {
            return Err("공정 범위 초과".into());
        }
        let same = self
            .prev
            .as_ref()
            .filter(|q| p.die.same_grid(&q.die) && p.materials == q.materials)
            .map_or(0, |q| {
                p.steps
                    .iter()
                    .zip(&q.steps)
                    .take_while(|(a, b)| {
                        (a == b || {
                            // Display-only metadata does not affect the volume.
                            let mut lhs = (*a).clone();
                            lhs.name.clone_from(&b.name);
                            for key in ["nativeGroup", "nativeTargets", "nativeTracks"] {
                                if let Some(val) = b.extra.get(key) {
                                    lhs.extra.insert(key.into(), val.clone());
                                } else {
                                    lhs.extra.remove(key);
                                }
                            }
                            &lhs == *b
                        }) && (a.mask < 0
                            || p.masks.get(a.mask as usize) == q.masks.get(a.mask as usize))
                    })
                    .count()
            });
        // 12 GB soft working budget shared with UI, preview and analysis.
        // Keep at most 1.5 GiB per engine, shedding old checkpoints under pressure.
        let estimate = (p.estimate().mib * 1048576.) as usize;
        let headroom = 12_000_000_000usize.saturating_sub(crate::runtime::resident().max(estimate));
        self.budget = (headroom / 4).min(1536 << 20);
        while !self.cache.is_empty() && self.cached_bytes() > self.budget {
            self.evict();
        }
        self.costs.truncate(same);
        self.costs.resize(p.steps.len(), None);
        let patch_start = std::time::Instant::now();
        // Patch the longest cached prefix with independent columns. Later
        // neighborhood-dependent operations must still see the entire result.
        let mut last = end;
        let patched = if same > 0 && same <= end {
            self.prev.as_ref().and_then(|old| {
                let stop = p.steps[same..=end]
                    .iter()
                    .zip(&old.steps[same..])
                    .take(129)
                    .take_while(|(a, b)| columnwise(a) && columnwise(b))
                    .count()
                    + same;
                let (index, prior) = self
                    .cache
                    .iter()
                    .filter(|(i, _)| (same..stop).contains(i))
                    .max_by_key(|(i, _)| *i)?;
                let (_, base) = self.cache.iter().find(|(i, _)| *i == same - 1)?;
                last = *index;
                patch_columns(old, p, same, last, &base.restore(), &prior.restore())
            })
        } else if same == 0 && p.die.auto {
            self.prev.as_ref().and_then(|old| {
                let (_, prior) = self.cache.iter().find(|(i, _)| *i == end)?;
                grow_columns(old, p, end, &prior.restore())
            })
        } else {
            None
        };
        crate::runtime::check()?;
        self.cache.retain(|(i, _)| *i < same);
        self.prev = Some(p.clone());
        if let Some(v) = patched {
            self.costs[last] = Some(StageCost {
                ms: patch_start.elapsed().as_secs_f32() * 1000.,
                #[cfg(test)]
                partial: true,
            });
            let v = Arc::new(v);
            self.cache(last, Checkpoint::live(v.clone()));
            if last == end {
                return Ok(v);
            }
        }
        let inside = continuous::boundaries(&p.steps[..=end]);
        let (start, mut v) = match self
            .cache
            .iter()
            // A cached intermediate surface has already been rounded onto
            // the grid. Reuse it only at the end of a continuous exposure.
            .filter(|(i, _)| *i <= end && !inside[*i])
            .max_by_key(|(i, _)| i)
        {
            Some((i, a)) if *i == end => return Ok(a.restore()),
            Some((i, a)) => (*i + 1, Arc::unwrap_or_clone(a.restore())),
            None => (0, Volume::new(&p.die)),
        };
        v.materials = p.materials.clone();
        let mut first = start;
        for (i, continuing) in inside.into_iter().enumerate().skip(start) {
            crate::runtime::check()?;
            if continuing {
                continue;
            }
            let t = std::time::Instant::now();
            let step = continuous::exposure(&p.steps[first..=i]);
            v.apply(p, &step)
                .map_err(|err| format!("{}단계 · {}", i + 1, err))?;
            if i > first && !v.physics_note.is_empty() {
                v.physics_note.insert_str(0, "연속 공정 합계 · ");
            }
            first = i + 1;
            v.peak = v.peak.max(v.height());
            self.costs[i] = Some(StageCost {
                ms: t.elapsed().as_secs_f32() * 1000.,
                #[cfg(test)]
                partial: false,
            });
            if i == end
                || (i + 1 == end && v.bytes() <= 64 * 1024 * 1024)
                || v.bytes() <= 4_000_000 && end - i < 48
                || (v.bytes() <= 64 << 20 && (i % 8 == 0 || !local(&p.steps[i])))
            {
                if i == end {
                    let v = Arc::new(v);
                    self.cache(i, Checkpoint::live(v.clone()));
                    return Ok(v);
                }
                self.cache(i, Checkpoint::save(&v));
            }
        }
        unreachable!()
    }
}

fn local(s: &Step) -> bool {
    !s.follows() && columnwise(s)
}
fn columnwise(s: &Step) -> bool {
    matches!(
        s.op.as_str(),
        "base"
            | "deposit"
            | "stack"
            | "resist"
            | "expose"
            | "develop"
            | "ash"
            | "hole"
            | "etch"
            | "multi"
            | "cmp"
            | "fill"
            | "selective"
            | "epi"
            | "oxide"
            | "silicide"
            | "clean"
            | "recess"
    ) && s.physics() == 0
        && !s.params.contains_key("lateralPct")
        && !s.params.contains_key("profileCd")
        && !s.params.contains_key("blurNm")
        && !s.params.contains_key("prAngle")
        && !s.params.contains_key("euclidean")
        && (s.op != "recess" || s.recess_target())
        && !s.cmp_removal()
        && s.param("planarPct", 0.) == 0.
        && s.param("wallNm", 0.) == 0.
        && !profile::enabled(s)
        && s.param("angle", 90.) == 90.
}

// Bit 31 marks new or changed sites. The low bits encode which masks apply.
// Only those sites need a new stack, shared across equal mask combinations.
fn grow_columns(old: &Project, p: &Project, end: usize, prior: &Volume) -> Option<Volume> {
    let d = &p.die;
    if !d.auto
        || d.axes() != old.die.axes()
        || (d.w <= prior.w && d.d <= prior.d)
        || prior.peak > d.z_limit()
        || old.steps.get(..=end)? != &p.steps[..=end]
    {
        return None;
    }
    let steps = &p.steps[..=end];
    let active = || steps.iter().filter(|s| !s.off);
    if !active().all(local) || active().filter(|s| s.mask >= 0).count() > 31 {
        return None;
    }
    let padding = |i: usize| {
        let diff = usize::try_from(old.die.origin[i] - d.origin[i]).ok()?;
        let stride = crate::grid::ticks(d.axes()[i]);
        diff.is_multiple_of(stride).then_some(diff / stride)
    };
    let (left, bottom) = (padding(0)?, padding(1)?);
    if left + prior.w > d.w || bottom + prior.d > d.d {
        return None;
    }
    const DIRTY: u32 = 1 << 31;
    let mut v = Volume::new(d);
    v.materials = p.materials.clone();
    v.peak = prior.peak;
    for (y, row) in v.ids.chunks_mut(d.w).enumerate() {
        if (bottom..bottom + prior.d).contains(&y) {
            row[..left].fill(DIRTY);
            row[left + prior.w..].fill(DIRTY);
        } else {
            row.fill(DIRTY);
        }
    }
    for (bit, s) in active().filter(|s| s.mask >= 0).enumerate() {
        let (before, after) = (pattern(old, s), pattern(p, s));
        crate::runtime::check().ok()?;
        v.ids.par_chunks_mut(d.w).enumerate().for_each(|(y, row)| {
            for (x, key) in row.iter_mut().enumerate() {
                let on = after[y * d.w + x];
                if *key & DIRTY == 0 && before[(y - bottom) * prior.w + x - left] != on {
                    *key |= DIRTY;
                }
                *key |= (on as u32) << bit;
            }
        });
    }
    let mut memo = HashMap::new();
    let mut remap = vec![u32::MAX; prior.stacks.len()];
    let mut lookup = HashMap::new();
    let mut bytes = 0;
    for (y, row) in v.ids.chunks_mut(d.w).enumerate() {
        crate::runtime::check().ok()?;
        for (x, id) in row.iter_mut().enumerate() {
            if *id & DIRTY == 0 {
                let k = prior.ids[(y - bottom) * prior.w + x - left] as usize;
                if remap[k] == u32::MAX {
                    remap[k] = intern(&mut lookup, &prior.stacks[k], &mut bytes).ok()?;
                }
                *id = remap[k];
            } else if let Some(&cached) = memo.get(id) {
                *id = cached;
            } else {
                if memo.len() >= 250000 {
                    return None;
                }
                let mut col = Vec::new();
                let mut bits = *id;
                for s in active() {
                    if s.mask >= 0 {
                        let on = bits & 1 != 0;
                        bits >>= 1;
                        if !on {
                            continue;
                        }
                    }
                    modify(&mut col, s, s.depth_cells(v.unit), 0, 0, v.unit);
                    trim(&mut col);
                    if col.len() > d.z_limit() {
                        return None;
                    }
                    v.peak = v.peak.max(col.len());
                }
                let key = intern(&mut lookup, &col, &mut bytes).ok()?;
                memo.insert(*id, key);
                *id = key;
            }
        }
    }
    v.stacks = unpack(lookup);
    Some(v)
}

// Re-evaluate only modified XY columns after editing a mask or a local step.
// The untouched result is reusable only if all following steps are column-local.
fn patch_columns(
    old: &Project,
    p: &Project,
    start: usize,
    end: usize,
    input: &Volume,
    prior: &Volume,
) -> Option<Volume> {
    if start > end || old.steps.len() <= end || end - start > 128 {
        return None;
    }
    let mut dirty = vec![false; input.ids.len()];
    for i in start..=end {
        let (a, b) = (&old.steps[i], &p.steps[i]);
        if !columnwise(a) || !columnwise(b) {
            return None;
        }
        if a == b && (a.mask < 0 || p.masks[a.mask as usize] == old.masks[a.mask as usize]) {
            continue;
        }
        // Changing the link itself can affect every site. An unchanged link
        // only needs replay on columns already dirtied upstream.
        if a.follows() || b.follows() {
            return None;
        }
        let (ma, mb) = (pattern(old, a), pattern(p, b));
        crate::runtime::check().ok()?;
        let same = a.op == b.op
            && a.mat == b.mat
            && a.nm == b.nm
            && a.negative == b.negative
            && a.rates == b.rates
            && a.params
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "dx" | "dy" | "corner" | "bias"))
                .eq(b
                    .params
                    .iter()
                    .filter(|(k, _)| !matches!(k.as_str(), "dx" | "dy" | "corner" | "bias")))
            && a.films == b.films
            && a.cap == b.cap
            && a.ratios == b.ratios;
        dirty.par_iter_mut().enumerate().for_each(|(i, d)| {
            let x = !a.off && (ma.is_empty() || ma[i]);
            let y = !b.off && (mb.is_empty() || mb[i]);
            *d |= if same { x != y } else { x || y }
        });
    }
    let n = dirty.iter().filter(|&&x| x).count();
    if n > dirty.len() / 3 || n > 2_000_000 {
        return None;
    }
    if n == 0 {
        return Some(prior.clone());
    }
    let indices: Vec<_> = dirty
        .into_iter()
        .enumerate()
        .filter_map(|(i, d)| d.then_some(i))
        .collect();
    let mut cells: Vec<_> = indices.par_iter().map(|&i| input.ids[i] as usize).collect();
    let mut cols = input.stacks.clone();
    let mut peak = input.peak;
    for s in &p.steps[start..=end] {
        if s.off {
            continue;
        }
        let mask = pattern(p, s);
        crate::runtime::check().ok()?;
        let mut lookup = HashMap::new();
        let mut bytes = 0;
        let mut table = HashMap::new();
        for (&i, id) in indices.iter().zip(&mut cells) {
            let key = (
                *id,
                if s.follows() {
                    linked(s, &cols[*id], input.pitch[2])
                } else {
                    mask.is_empty() || mask[i]
                },
            );
            if let Some(&next) = table.get(&key) {
                *id = next;
                continue;
            }
            let mut col = cols[*id].clone();
            if key.1 {
                modify(&mut col, s, s.depth_cells(input.unit), 0, 0, input.unit);
                trim(&mut col)
            }
            if col.len() > p.die.z_limit() {
                return None;
            }
            peak = peak.max(col.len());
            *id = intern(&mut lookup, &col, &mut bytes).ok()? as usize;
            table.insert(key, *id);
        }
        cols = unpack(lookup);
    }
    let mut v = prior.clone();
    let base = v.stacks.len();
    for (&i, &id) in indices.iter().zip(&cells) {
        v.ids[i] = (id + base) as u32
    }
    v.stacks.extend(cols);
    // Remove stacks that no longer occur, otherwise their heights skew the viewport.
    let mut remap = vec![u32::MAX; v.stacks.len()];
    let mut lookup = HashMap::new();
    let mut bytes = 0;
    for id in &mut v.ids {
        let k = *id as usize;
        if remap[k] == u32::MAX {
            remap[k] = intern(&mut lookup, &v.stacks[k], &mut bytes).ok()?
        }
        *id = remap[k];
    }
    v.stacks = unpack(lookup);
    v.peak = v.peak.max(peak);
    Some(v)
}

#[test]
fn checkpoint_formats_restore_exactly() {
    let mut v = Volume::new(&Die {
        w: 400,
        d: 200,
        ..Default::default()
    });
    for (n, period) in [(1, 1), (2, 200), (64, 1), (300, 1)] {
        v.stacks = (0..n).map(|i| vec![1; i + 1]).collect();
        for (i, id) in v.ids.iter_mut().enumerate() {
            *id = ((i / period) % n) as u32;
        }
        let saved = Checkpoint::save(&v);
        assert!(saved.bytes() < v.bytes());
        let restored = saved.restore();
        assert_eq!(restored.ids, v.ids);
        assert_eq!(restored.stacks, v.stacks);
    }
}

#[test]
fn expanded_cache_matches_full_replay_including_changed_interior() {
    let mut p: Project = serde_json::from_str(include_str!("../examples/Cu-Array.json")).unwrap();
    p.set_auto(true);
    let mut engine = Engine::default();
    p.steps.push(Step::new("deposit", 3, 10., 0));
    p.steps[3].invert = true;
    let prior = engine.run(&p, 3).unwrap();
    let mut q = p.clone();
    q.die = p.die.expanded([9, 4, 16, 2]).unwrap();
    q.masks[0].shift([9, 4]);
    q.masks[0].rects.push([0, 1, 15, 50]);
    q.masks[0].circles.pop();
    let incremental = grow_columns(&p, &q, 3, &prior).unwrap();
    let from_cache = engine.run(&q, 3).unwrap();
    let full = Engine::default().run(&q, 3).unwrap();
    for v in [&incremental, from_cache.as_ref()] {
        assert_eq!(v.stats(), full.stats());
        assert_eq!(v.origin, full.origin);
        for y in 0..v.d {
            for x in 0..v.w {
                assert_eq!(v.col(x, y), full.col(x, y));
            }
        }
    }
    for r in [&mut p, &mut q] {
        r.steps[3] = Step::new("ald", 3, 5., 0);
    }
    let prior = engine.run(&p, 3).unwrap();
    assert!(grow_columns(&p, &q, 3, &prior).is_none());
    assert_eq!(
        engine.run(&q, 3).unwrap().stats(),
        Engine::default().run(&q, 3).unwrap().stats()
    );
}

#[test]
fn surface_link_tracks_earlier_mask_and_plane_after_reload() {
    let mut p = example(0);
    p.steps.truncate(1);
    p.masks[0].rects = vec![[2, 2, 10, 10]];
    p.steps.push(Step::new("deposit", 2, 10., 0));
    let mut link = Step::new("deposit", 7, 5., -1);
    link.params.insert("followMat".into(), 2.);
    p.steps.push(link);
    let mut p: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    p.validate().unwrap();
    let mut e = Engine::default();
    assert_eq!(e.run(&p, 2).unwrap().col(5, 5).last(), Some(&7));
    p.masks[0].rects = vec![[20, 20, 30, 30]];
    let moved = e.run(&p, 2).unwrap();
    assert!(e.costs[2].as_ref().unwrap().partial);
    assert_eq!(moved.col(5, 5).last(), Some(&1));
    assert_eq!(moved.col(22, 22).last(), Some(&7));
    assert_eq!(moved.stats(), Engine::default().run(&p, 2).unwrap().stats());
    p.steps[2].params.insert("followZ".into(), 0.);
    assert_eq!(e.run(&p, 2).unwrap().col(22, 22).last(), Some(&2));
    p.steps[2].invert = true;
    assert_eq!(e.run(&p, 2).unwrap().col(22, 22).last(), Some(&7));
    p.steps[2].mask = 0;
    assert!(p.validate().is_err());
}

#[test]
fn linked_and_extracted_w_examples_agree_on_every_column() {
    let live: Project =
        serde_json::from_str(include_str!("../examples/Linked-Array.json")).unwrap();
    let frozen: Project = serde_json::from_str(include_str!("../examples/Hex-Array.json")).unwrap();
    live.validate().unwrap();
    let mut engine = Engine::default();
    let prev = engine.run(&live, 4).unwrap();
    let selection = pattern_at(&live, &live.steps[5], &prev);
    assert_eq!(selection, pattern(&frozen, &frozen.steps[5]));
    assert_eq!(selection.iter().filter(|&&v| v).count(), 1896);
    let a = engine.run(&live, 5).unwrap();
    let b = engine.run(&frozen, 5).unwrap();
    for y in 0..a.d {
        for x in 0..a.w {
            assert_eq!(a.col(x, y), b.col(x, y));
        }
    }
}

#[test]
fn sparse_waves_match_full_sweeps_on_irregular_films() {
    for (w, d) in [(1, 29), (27, 1), (23, 19)] {
        let mut v = Volume::new(&Die {
            w,
            d,
            unit: 0.5,
            ..Default::default()
        });
        v.stacks = (0..41)
            .map(|i| {
                let mut col = vec![1; i % 7];
                col.resize(col.len() + i % 13, 2);
                col
            })
            .collect();
        for (i, id) in v.ids.iter_mut().enumerate() {
            *id = ((i * i + i / 7 + 9 * (i / w)) % v.stacks.len()) as u32;
        }
        let all = vec![true; w * d];
        for n in [4, 7, 15] {
            for op in ["ald", "lateral", "wet", "release"] {
                let mut sparse = v.clone();
                let mut full = v.clone();
                let step = Step::new(op, 2, n as f32 * 0.5, -1);
                sparse.surface(&step, n, &[], 100).unwrap();
                if op == "ald" {
                    full.grow(2, n, &all, 100).unwrap();
                } else {
                    crate::compressed::apply(&mut full, &step, n, &all, 100).unwrap();
                }
                for i in 0..w * d {
                    assert_eq!(
                        sparse.col(i % w, i / w),
                        full.col(i % w, i / w),
                        "{op} {w}x{d} {n} at {i}"
                    );
                }
            }
        }
    }
}

#[test]
fn exposed_materials_include_walls_and_conservatively_handle_voids() {
    let mut v = Volume::new(&Die {
        w: 2,
        d: 1,
        unit: 0.5,
        ..Default::default()
    });
    v.stacks = vec![vec![1, 3, 2], vec![1, 2]];
    v.ids[1] = 1;
    assert_eq!(v.exposed_set().unwrap(), 1 << 2);
    v.stacks[1].pop();
    assert_eq!(v.exposed_set().unwrap(), (1 << 1) | (1 << 2) | (1 << 3));
    let wet = Step::new("wet", 3, 5., -1);
    assert!(!v.etch_edges(&wet, 10, 100).unwrap());
    v.stacks[0][1] = 0;
    assert_eq!(v.exposed_set().unwrap(), u32::MAX);
    assert!(!v.etch_edges(&wet, 10, 100).unwrap());
}
