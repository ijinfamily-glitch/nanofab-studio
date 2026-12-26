// Work with XY maps of interned columns. Air above a column is implicit.
// During reachability, 255 is exterior air and 254 is removable strip material.
use crate::{engine::Volume, model::Step};
use rayon::prelude::*;
use std::collections::{HashMap, VecDeque};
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
fn exterior(v: &Volume, strip: Option<u8>, mask: &[bool]) -> Result<(Pool, Vec<u32>)> {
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
    if pool.cols.iter().any(|c| c.iter().any(|&m| air(m))) {
        flood(&mut pool, &mut ids, v.w)?;
    }
    Ok((pool, ids))
}
pub fn apply(v: &mut Volume, s: &Step, n: usize, mask: &[bool], max: usize) -> Result<()> {
    let strip = s.op == "strip";
    let horizontal = matches!(s.op.as_str(), "cvd" | "pvd")
        && (s.params.contains_key("topPct") || s.params.contains_key("bottomPct"));
    let grow = matches!(
        s.op.as_str(),
        "ald" | "coat" | "metal" | "spacer" | "cvd" | "pvd"
    );
    let steps = if strip {
        vec![[true; 3]]
    } else {
        v.layers(n).collect::<Vec<_>>()
    };
    let cubic = v.pitch == [v.unit; 3];
    for axes in steps {
        let (pool, ids) = exterior(v, strip.then_some(s.mat), mask)?;
        let mut dest = Pool::default();
        let mut lookup = HashMap::new();
        let mut last = None;
        let mut changed = false;
        for (i, out) in v.ids.iter_mut().enumerate() {
            if i % 65536 == 0 {
                crate::runtime::check()?;
            }
            let center = ids[i];
            let active = mask.is_empty() || mask[i];
            let mut key = [center; 5];
            if active && !strip {
                for (k, j) in crate::engine::neighbors(i, v.w, ids.len())
                    .iter()
                    .enumerate()
                {
                    if axes[k / 2] {
                        key[k + 1] = j.map_or(center, |j| ids[j]);
                    }
                }
                key[1..].sort_unstable();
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
                    if grow {
                        c.resize(
                            (src.len() + 1).max(near.clone().map(Vec::len).max().unwrap_or(0)),
                            OPEN,
                        );
                    }
                    for (z, m) in c.iter_mut().enumerate() {
                        if *m != if grow { OPEN } else { s.mat } {
                            continue;
                        }
                        let touches = |x: u8| if grow { !air(x) } else { x == OPEN };
                        let at = |a: &[u8], i| a.get(i).copied().unwrap_or(OPEN);
                        if (axes[2]
                            && !horizontal
                            && s.op != "lateral"
                            && (touches(at(src, z + 1)) || z > 0 && touches(at(src, z - 1))))
                            || near.clone().any(|other| touches(at(other, z)))
                        {
                            *m = if grow { s.mat } else { OPEN };
                            changed = true;
                        }
                    }
                }
                for m in &mut c {
                    match *m {
                        OPEN => *m = 0,
                        STRIP => *m = s.mat,
                        _ => {}
                    }
                }
                while c.last() == Some(&0) {
                    c.pop();
                }
                if c.len() > max {
                    return Err("측벽 높이 한도 초과".into());
                }
                *out = dest.add(c)?;
                if lookup.len() > 1_000_000 {
                    lookup.clear()
                }
                lookup.insert(k, *out);
            }
            last = Some((k, *out));
        }
        v.stacks = dest.cols;
        if !changed && cubic {
            break;
        }
    }
    Ok(())
}

// Surface-connected air is excluded. Report enclosed voxels and single-cell
// vertical gaps, without expanding repeated layer stacks.
pub fn voids(v: &Volume) -> Result<(u64, u64)> {
    if v.stacks.iter().all(|c| !c.contains(&0)) {
        return Ok((0, 0));
    }
    let (pool, ids) = exterior(v, None, &[])?;
    let mut counts = vec![0u64; pool.cols.len()];
    for id in ids {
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
    Ok((total, thin))
}
