// Work with XY maps of interned columns. Air above a column is implicit.
// During reachability, 255 is exterior air and 254 is removable strip material.
use crate::{engine::Volume, model::Step};
use rayon::prelude::*;
use std::collections::{HashMap, VecDeque};
// These transient markers never leave a surface operation.
const CAP: u8 = 253;
const PLATED: u8 = 252;
const INNER: u8 = 251;
const WALL: u8 = 250;
const OPEN: u8 = 255;
const STRIP: u8 = 254;
type Result<T> = std::result::Result<T, String>;
#[derive(Default)]
struct Pool {
    cols: Vec<Vec<u8>>,
    index: HashMap<Vec<u8>, u32>,
    bytes: usize,
}
impl Pool {
    fn add(&mut self, mut col: Vec<u8>) -> Result<u32> {
        while col.last() == Some(&OPEN) {
            col.pop();
        }
        if let Some(&id) = self.index.get(&col) {
            return Ok(id);
        }
        self.bytes += col.len() + 128;
        if self.bytes > 384 * 1024 * 1024 {
            return Err("측벽 적층 용량 초과 · 영역을 줄이세요".into());
        }
        let id = self.cols.len() as u32;
        self.index.insert(col.clone(), id);
        self.cols.push(col);
        Ok(id)
    }
}
fn air(m: u8) -> bool {
    matches!(m, 0 | STRIP | OPEN)
}
// Reach every contiguous vertical interval that overlaps exterior air next door.
fn spread(a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let mut next = None;
    let mut z = 0;
    while z < a.len() {
        if !air(a[z]) || a[z] == OPEN {
            z += 1;
            continue;
        }
        let start = z;
        while z < a.len() && air(a[z]) && a[z] != OPEN {
            z += 1
        }
        if z > b.len() || b[start..z].contains(&OPEN) {
            next.get_or_insert_with(|| a.to_vec())[start..z].fill(OPEN);
        }
    }
    next
}
fn flood(pool: &mut Pool, ids: &mut [u32], w: usize) -> Result<()> {
    let mut q = VecDeque::new();
    let mut queued = vec![false; ids.len()];
    let mut cache = HashMap::new();
    let mut visit = |i: usize,
                     pool: &mut Pool,
                     ids: &mut [u32],
                     q: &mut VecDeque<usize>,
                     queued: &mut [bool]|
     -> Result<()> {
        let from = ids[i];
        for j in crate::engine::neighbors(i, w, ids.len())
            .into_iter()
            .flatten()
        {
            let to = ids[j];
            if to == from {
                continue;
            }
            let key = (to, from);
            let val = if let Some(&v) = cache.get(&key) {
                v
            } else {
                let v =
                    if let Some(col) = spread(&pool.cols[to as usize], &pool.cols[from as usize]) {
                        pool.add(col)?
                    } else {
                        to
                    };
                if cache.len() > 1_000_000 {
                    cache.clear()
                }
                cache.insert(key, v);
                v
            };
            if val != to {
                ids[j] = val;
                if !queued[j] {
                    q.push_back(j);
                    queued[j] = true;
                }
            }
        }
        Ok(())
    };
    for i in 0..ids.len() {
        if i % 65536 == 0 {
            crate::runtime::check()?;
        }
        visit(i, pool, ids, &mut q, &mut queued)?;
    }
    while let Some(i) = q.pop_front() {
        crate::runtime::check()?;
        queued[i] = false;
        visit(i, pool, ids, &mut q, &mut queued)?;
    }
    Ok(())
}
fn exterior(
    v: &Volume,
    strip: Option<u8>,
    mask: &[bool],
    roofs: &[u32],
) -> Result<(Pool, Vec<u32>)> {
    let mut pool = Pool::default();
    let mut keys = vec![[0; 2]; v.stacks.len()];
    for (id, col) in v.stacks.iter().enumerate() {
        let a = pool.add(col.clone())?;
        let b = if let Some(m) = strip {
            let mut b = col.clone();
            for x in &mut b {
                if *x == m {
                    *x = STRIP
                }
            }
            while b.last().is_some_and(|&x| air(x)) {
                b.pop();
            }
            pool.add(b)?
        } else {
            a
        };
        keys[id] = [a, b];
    }
    let mut ids: Vec<_> = v
        .ids
        .par_iter()
        .enumerate()
        .map(|(i, &id)| keys[id as usize][usize::from(mask.is_empty() || mask[i])])
        .collect();
    // Hold the access mask at its original height as material recedes below it.
    if !roofs.is_empty() {
        // Cover step edges too. A single voxel cap would let etchant enter
        // through the side of a tall feature even with a fully closed mask.
        let ceiling = v.height() + 1;
        let mut caps = HashMap::new();
        for (id, &roof) in ids.iter_mut().zip(roofs) {
            if roof == u32::MAX {
                continue;
            }
            let key = (*id, roof);
            if let Some(&k) = caps.get(&key) {
                *id = k;
                continue;
            }
            let mut col = pool.cols[*id as usize].clone();
            col.resize(roof as usize, 0);
            col.resize(ceiling.max(roof as usize + 1), CAP);
            *id = pool.add(col)?;
            caps.insert(key, *id);
        }
    }
    if pool.cols.iter().any(|c| c.iter().any(|&m| air(m))) {
        flood(&mut pool, &mut ids, v.w)?;
    }
    Ok((pool, ids))
}
pub(crate) fn outside(v: &Volume) -> Result<(Vec<Vec<u8>>, Vec<u32>)> {
    let (pool, ids) = exterior(v, None, &[], &[])?;
    Ok((pool.cols, ids))
}
fn horizontal_profile(s: &Step) -> bool {
    matches!(s.op.as_str(), "cvd" | "pvd")
        && (s.params.contains_key("topPct")
            || s.params.contains_key("bottomPct")
            || s.param("tilt", 0.) > 0.
            || s.param("overhangPct", 0.) > 0.
            || s.param("spreadDeg", 0.) > 0.
            || s.param("scatterPct", 0.) > 0.
            || s.param("blendNm", 0.) > 0.)
}
fn enclosed(pool: &Pool, ids: &[u32]) -> u64 {
    let counts: Vec<_> = pool
        .cols
        .iter()
        .map(|c| c.iter().filter(|&&m| m == 0).count() as u64)
        .collect();
    if counts.iter().all(|&n| n == 0) {
        return 0;
    }
    ids.iter().map(|&id| counts[id as usize]).sum()
}
pub fn apply(v: &mut Volume, s: &Step, n: usize, mask: &[bool], max: usize) -> Result<()> {
    let strip = s.op == "strip";
    let oxide = s.op == "oxide";
    let plated = s.has_plating_conditions();
    let lip = s.param("overhangPct", 0.) / 100.;
    let scheduled = lip > 0. || plated || (s.op == "ald" && s.param("deepPct", 100.) != 100.);
    let seed = s.param("seedMat", 0.) as u8;
    let h = v.height();
    let roofs: Vec<u32> = if s.op == "release" && s.param("undercut", 0.) == 1. && !mask.is_empty()
    {
        v.ids
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                if mask[i] {
                    u32::MAX
                } else {
                    v.stacks[id as usize].len() as u32
                }
            })
            .collect()
    } else {
        vec![]
    };
    // XY, field, recess and recessed XY can advance at independent rates.
    let counts = |nm: f32| v.pitch.map(|u| (nm / u).round() as usize);
    let pitch = v.pitch.map(crate::grid::ticks);
    let [mut x, mut y, mut top] = pitch.map(|d| (n * pitch[2] + d / 2) / d);
    let (mut bottom, mut dx, mut dy) = (top, x, y);
    if plated {
        let nm = |key: &str| n as f32 * v.unit * s.param(key, 100.) / 100.;
        [x, y, _] = counts(nm("side"));
        [dx, dy] = [x, y];
        top = counts(nm("topPct"))[2];
        bottom = counts(nm("bottomPct"))[2];
    } else if scheduled && s.op == "ald" {
        [dx, dy, bottom] = counts(n as f32 * v.unit * s.param("deepPct", 100.) / 100.);
    } else if oxide {
        let wall = s.param("wallNm", 0.);
        [x, y, _] = counts(wall);
        [dx, dy, _] = counts(wall * s.param("consumePct", 44.) / 100.);
        x = x.saturating_sub(dx);
        y = y.saturating_sub(dy);
        top = 0;
        bottom = 0;
    }
    let rates = [x, y, top, bottom, dx, dy];
    let gradient = s.op == "ald" && s.param("blendNm", 0.) > 0.;
    let wet = s.op == "wet" && !s.ratios.is_empty();
    let mut wet_rates = [[0usize; 3]; crate::model::MATERIAL_CAP];
    if wet {
        wet_rates[s.mat as usize] = [x, y, top];
        for (&m, &pct) in &s.ratios {
            wet_rates[m as usize] = counts(n as f32 * v.unit * pct / 100.);
        }
    }
    let track = (s.op == "cvd" && horizontal_profile(s)) || plated;
    let mut initial_void = None;
    let rounds = if wet {
        wet_rates.iter().flatten().copied().max().unwrap_or(0)
    } else if strip {
        1
    } else {
        rates
            .into_iter()
            .max()
            .unwrap()
            .max(1)
            .max((x.max(y) as f32 * (1. + lip)).round() as usize)
    };
    let horizontal = horizontal_profile(s);
    let grow = matches!(
        s.op.as_str(),
        "ald" | "coat" | "metal" | "spacer" | "cvd" | "pvd"
    );
    let cubic = v.pitch == [v.unit; 3];
    for step in 1..=rounds {
        crate::runtime::check()?;
        let axes = rates.map(|r| step * r / rounds != (step - 1) * r / rounds);
        let (pool, ids) = exterior(v, strip.then_some(s.mat), mask, &roofs)?;
        if track && v.seal_nm.is_none() {
            let n = enclosed(&pool, &ids);
            if n > *initial_void.get_or_insert(n) {
                v.seal_nm = Some((step - 1) as f32 / rounds as f32 * s.nm);
            }
        }
        let advance = |rate: usize| step * rate / rounds != (step - 1) * rate / rounds;
        let wet_axes = wet_rates.map(|a| a.map(advance));
        let gradient_axes: Vec<_> = if lip > 0. {
            (0..h)
                .map(|z| {
                    let factor =
                        1. + lip * (1. - (h - z - 1) as f32 / (2. * n.max(1) as f32)).max(0.);
                    [
                        advance((x as f32 * factor).round() as usize),
                        advance((y as f32 * factor).round() as usize),
                        axes[3],
                    ]
                })
                .collect()
        } else if gradient {
            (0..h)
                .map(|z| {
                    let f = (((h - z) as f32 * v.unit) / s.param("blendNm", 0.)).min(1.);
                    counts(n as f32 * v.unit * (1. - f * (1. - s.param("deepPct", 100.) / 100.)))
                        .map(advance)
                })
                .collect()
        } else {
            vec![]
        };
        let width = v.w;
        let unit = v.unit;
        let process = |start: usize, output: &mut [u32], budget: usize| -> Result<(Pool, bool)> {
            let mut dest = Pool::default();
            let mut lookup = HashMap::new();
            let mut last = None;
            let mut changed = false;
            for (offset, out) in output.iter_mut().enumerate() {
                let i = start + offset;
                if i.is_multiple_of(65536) {
                    crate::runtime::check()?;
                }
                let center = ids[i];
                let active = !roofs.is_empty() || mask.is_empty() || mask[i];
                let mut key = [center; 5];
                if active && !strip {
                    for (k, j) in crate::engine::neighbors(i, width, ids.len())
                        .iter()
                        .enumerate()
                    {
                        if wet || gradient || lip > 0. || axes[k / 2] || axes[4 + k / 2] {
                            key[k + 1] = j.map_or(center, |j| ids[j]);
                        }
                    }
                    if !oxide && !scheduled && !wet && !gradient {
                        key[1..].sort_unstable();
                    }
                }
                let k = (key, active);
                if let Some((prev, x)) = last {
                    if k == prev {
                        *out = x;
                        continue;
                    }
                }
                if let Some(&x) = lookup.get(&k) {
                    *out = x;
                } else {
                    let src = &pool.cols[center as usize];
                    let mut c = src.clone();
                    if active && !strip {
                        let near = key[1..].iter().map(|&id| &pool.cols[id as usize]);
                        if grow || oxide {
                            c.resize(
                                (src.len() + 1).max(near.clone().map(Vec::len).max().unwrap_or(0)),
                                OPEN,
                            );
                        }
                        for (z, m) in c.iter_mut().enumerate() {
                            let at = |a: &[u8], i| a.get(i).copied().unwrap_or(OPEN);
                            if oxide {
                                let si = |a| matches!(a, 1 | 3 | 12 | 13);
                                let air_side = *m == OPEN;
                                if (air_side || si(*m))
                                    && near.clone().enumerate().any(|(k, col)| {
                                        let other = at(col, z);
                                        if air_side {
                                            axes[k / 2]
                                                && (si(other) || matches!(other, INNER | WALL))
                                        } else {
                                            axes[4 + k / 2] && matches!(other, OPEN | WALL | INNER)
                                        }
                                    })
                                {
                                    *m = if air_side { WALL } else { INNER };
                                }
                                continue;
                            }
                            if wet {
                                if (*m as usize) < wet_axes.len() {
                                    let enabled = wet_axes[*m as usize];
                                    if (enabled[2]
                                        && (at(src, z + 1) == OPEN
                                            || z > 0 && at(src, z - 1) == OPEN))
                                        || near
                                            .clone()
                                            .enumerate()
                                            .any(|(k, c)| enabled[k / 2] && at(c, z) == OPEN)
                                    {
                                        *m = OPEN;
                                        changed = true;
                                    }
                                }
                                continue;
                            }
                            if *m != if grow { OPEN } else { s.mat } {
                                continue;
                            }
                            let touches = |x: u8| {
                                if plated && seed != 0 {
                                    x == seed || x == PLATED
                                } else if grow {
                                    !air(x)
                                } else {
                                    x == OPEN
                                }
                            };
                            let deep = scheduled && z < h;
                            let dyn_axes = gradient_axes.get(z);
                            if (dyn_axes.map_or(axes[if deep { 3 } else { 2 }], |a| a[2])
                                && !horizontal
                                && s.op != "lateral"
                                && ((!plated && touches(at(src, z + 1)))
                                    || z > 0 && touches(at(src, z - 1))))
                                || (plated && axes[2] && touches(at(src, z + 1)))
                                || near.clone().enumerate().any(|(k, other)| {
                                    dyn_axes.map_or(
                                        !scheduled || axes[if deep { 4 + k / 2 } else { k / 2 }],
                                        |a| a[k / 2],
                                    ) && touches(at(other, z))
                                })
                            {
                                *m = if plated {
                                    PLATED
                                } else if grow {
                                    s.mat
                                } else {
                                    OPEN
                                };
                                changed = true;
                            }
                        }
                    }
                    for m in &mut c {
                        match *m {
                            OPEN | CAP => *m = 0,
                            STRIP => *m = s.mat,
                            _ => {}
                        }
                    }
                    while c.last() == Some(&0) {
                        c.pop();
                    }
                    if step == rounds && oxide && active {
                        // Superpose vertical oxidation on the original Si surface.
                        let mut original = c.clone();
                        for m in &mut original {
                            match *m {
                                WALL => *m = 0,
                                INNER => *m = 1,
                                _ => {}
                            }
                        }
                        while original.last() == Some(&0) {
                            original.pop();
                        }
                        crate::engine::modify(&mut original, s, n, 0, h, unit);
                        if original.len() > c.len() {
                            c.resize(original.len(), 0);
                        }
                        for (m, t) in c.iter_mut().zip(original) {
                            if t == s.mat {
                                *m = t;
                            }
                        }
                    }
                    if step == rounds && (oxide || plated) {
                        for m in &mut c {
                            if matches!(*m, WALL | INNER | PLATED) {
                                *m = s.mat;
                            }
                        }
                    }
                    if c.len() > max {
                        return Err("측벽 높이 한도 초과".into());
                    }
                    *out = dest.add(c)?;
                    if dest.bytes > budget {
                        return Err("shard".into());
                    }
                    if lookup.len() > 1_000_000 {
                        lookup.clear()
                    }
                    lookup.insert(k, *out);
                }
                last = Some((k, *out));
            }
            Ok((dest, changed))
        };
        // Each stripe reads the same immutable exterior, including its neighbors
        // in adjacent stripes. Re-intern in scan order for reproducible IDs.
        let lanes = rayon::current_num_threads()
            .min(16)
            .min(ids.len() / 8192)
            .max(1);
        let span = ids.len().div_ceil(lanes);
        let batches = if lanes == 1 {
            None
        } else {
            let work: Result<Vec<_>> = v
                .ids
                .par_chunks_mut(span)
                .enumerate()
                .map(|(i, part)| process(i * span, part, (384 << 20) / lanes))
                .collect();
            match work {
                Ok(parts) => Some(parts),
                Err(e) if e == "shard" => None,
                Err(e) => return Err(e),
            }
        };
        let (dest, changed) = if let Some(parts) = batches {
            let mut dest = Pool::default();
            let mut changed = false;
            let mut maps = Vec::new();
            for (part, any) in parts {
                changed |= any;
                maps.push(
                    part.cols
                        .into_iter()
                        .map(|c| dest.add(c))
                        .collect::<Result<Vec<_>>>()?,
                );
            }
            v.ids
                .par_chunks_mut(span)
                .zip(maps)
                .for_each(|(chunk, map)| {
                    for id in chunk {
                        *id = map[*id as usize];
                    }
                });
            (dest, changed)
        } else {
            process(0, &mut v.ids, usize::MAX)?
        };
        v.stacks = dest.cols;
        if !changed && cubic && !scheduled && !oxide && !wet {
            break;
        }
    }
    if track && v.seal_nm.is_none() && voids(v)?.0 > initial_void.unwrap_or(0) {
        v.seal_nm = Some(s.nm);
    }
    Ok(())
}

// Surface-connected air is excluded. Report enclosed voxels and single-cell
// vertical gaps, without expanding repeated layer stacks.
pub fn voids(v: &Volume) -> Result<(u64, u64)> {
    void_report(v).map(|(n, thin, _)| (n, thin))
}
type VoidReport = (u64, u64, Option<[usize; 3]>);
pub fn void_report(v: &Volume) -> Result<VoidReport> {
    if v.stacks.iter().all(|c| !c.contains(&0)) {
        return Ok((0, 0, None));
    }
    let (pool, ids) = exterior(v, None, &[], &[])?;
    let mut counts = vec![0u64; pool.cols.len()];
    let mut first = None;
    for (i, id) in ids.into_iter().enumerate() {
        if first.is_none() && counts[id as usize] == 0 {
            first = pool.cols[id as usize]
                .iter()
                .position(|&m| m == 0)
                .map(|z| [i % v.w, i / v.w, z]);
        }
        counts[id as usize] += 1
    }
    let mut total = 0;
    let mut thin = 0;
    for (c, n) in pool.cols.iter().zip(counts) {
        for (z, &m) in c.iter().enumerate() {
            if m == 0 {
                total += n;
                if z > 0 && c[z - 1] != 0 && c.get(z + 1).is_some_and(|&x| x != 0) {
                    thin += n
                }
            }
        }
    }
    Ok((total, thin, first))
}
