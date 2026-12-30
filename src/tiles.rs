// Split a single operation, never the recipe. Every patch sees the same
// immutable input. Only its interior is committed, including subcell offsets.
use super::*;

#[derive(Clone, Copy)]
struct Patch {
    lo: [usize; 2],
    hi: [usize; 2],
}

impl Patch {
    fn read(self, v: &Volume, mask: &[bool]) -> (Volume, Vec<bool>) {
        let [x, y] = self.lo;
        let (w, d) = (self.hi[0] - x, self.hi[1] - y);
        let mut ids = Vec::with_capacity(w * d);
        let mut bits = Vec::new();
        let mut stacks = vec![];
        let mut keys = HashMap::new();
        for row in y..y + d {
            let i = row * v.w + x;
            if !mask.is_empty() {
                bits.extend_from_slice(&mask[i..i + w]);
            }
            for &id in &v.ids[i..i + w] {
                ids.push(*keys.entry(id).or_insert_with(|| {
                    stacks.push(v.stacks[id as usize].clone());
                    (stacks.len() - 1) as u32
                }));
            }
        }
        let carry = v.carry.as_ref().map(|c| {
            if c.uniform || c.cells.is_empty() {
                return c.clone();
            }
            let cells = c
                .cells
                .iter()
                .filter_map(|&(i, z, f)| {
                    let a = (i as usize % v.w).checked_sub(x)?;
                    let b = (i as usize / v.w).checked_sub(y)?;
                    (a < w && b < d).then_some(((b * w + a) as u32, z, f))
                })
                .collect();
            Arc::new(Carry {
                cells,
                grow: c.grow,
                mat: c.mat,
                uniform: false,
            })
        });
        let tile = Volume {
            w,
            d,
            ids,
            stacks,
            carry,
            origin: std::array::from_fn(|k| {
                v.origin[k] + (self.lo[k] * crate::grid::ticks(v.pitch[k])) as i64
            }),
            unit: v.unit,
            pitch: v.pitch,
            materials: v.materials.clone(),
            peak: v.peak,
            physics_note: String::new(),
            seal_nm: None,
        };
        (tile, bits)
    }
}

impl Volume {
    // In an even, mirror-symmetric period, the two columns across each
    // reflection plane are identical. For max-height dilation, six-face
    // growth and etching, that is exactly the closed edge of half a period.
    // Do not use this for directional flux, fractional history or masks.
    pub(in crate::engine) fn solve_reflections(
        &mut self,
        solve: impl FnOnce(&mut Volume) -> Result<()>,
    ) -> Result<bool> {
        if self.carry.is_some() || self.stacks.len() == 1 {
            return Ok(false);
        }
        let (w, d) = (self.w, self.d);
        let row = |y: usize| &self.ids[y * w..(y + 1) * w];
        let py = period(d, |a, b| row(a) == row(b));
        let h = if py.is_multiple_of(2) && (0..py / 2).all(|y| row(y) == row(py - 1 - y)) {
            py / 2
        } else {
            d
        };
        runtime::check()?;
        // A single non-flat row suggests a period. Verify every row,
        // including the reflection, before discarding any columns.
        let rows = self.ids.chunks_exact(w).take(h);
        let px = rows
            .clone()
            .find(|r| r.iter().any(|&id| id != r[0]))
            .map_or(w, |r| period(w, |a, b| r[a] == r[b]));
        let l = if px.is_multiple_of(2)
            && rows.into_iter().all(|r| {
                r[px..] == r[..w - px] && r[..px / 2].iter().eq(r[px / 2..px].iter().rev())
            }) {
            px / 2
        } else {
            w
        };
        if (l, h) == (w, d) {
            return Ok(false);
        }
        runtime::check()?;
        let (mut tile, _) = Patch {
            lo: [0; 2],
            hi: [l, h],
        }
        .read(self, &[]);
        solve(&mut tile)?;
        runtime::check()?;
        self.ids.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let y = y % (2 * h);
            let start = y.min(2 * h - 1 - y) * l;
            let src = &tile.ids[start..start + l];
            for (i, part) in row.chunks_exact_mut(l).enumerate() {
                part.copy_from_slice(src);
                if i % 2 == 1 {
                    part.reverse();
                }
            }
        });
        self.stacks = tile.stacks;
        Ok(true)
    }

    // A direction with identical cross sections has no transverse gradient.
    // Collapse it only for solvers without oblique rays or spatial history.
    pub(in crate::engine) fn section_size(&self, mask: &[bool], fold: bool) -> [usize; 2] {
        if !fold
            || self
                .carry
                .as_ref()
                .is_some_and(|c| !c.uniform && !c.cells.is_empty())
        {
            return [self.w, self.d];
        }
        let same = |i: usize, j: usize| {
            self.ids[i] == self.ids[j] && (mask.is_empty() || mask[i] == mask[j])
        };
        let x = (0..self.ids.len()).all(|i| same(i, i / self.w * self.w));
        let y = (self.w..self.ids.len()).all(|i| same(i, i % self.w));
        [if x { 1 } else { self.w }, if y { 1 } else { self.d }]
    }

    pub(in crate::engine) fn split_field(
        &mut self,
        mask: &[bool],
        capacity: usize,
        reach: f32,
        fold: bool,
        solve: impl Fn(&mut Volume, &[bool]) -> Result<()>,
    ) -> Result<()> {
        runtime::check()?;
        let dims = self.section_size(mask, fold);
        // Capacity counts padded columns. Keep enough space on the short axis
        // for the complete cross section of a long narrow layout.
        let minor = (dims[0] + 2).min(dims[1] + 2).min(capacity.isqrt());
        if minor < 3 {
            return Err("계산에 필요한 최소 작업 메모리를 확보할 수 없습니다".into());
        }
        let span = [0, 1].map(|k| {
            if dims[k] <= dims[1 - k] {
                minor - 2
            } else {
                capacity / minor - 2
            }
        });
        let pad = [0, 1].map(|k| {
            if dims[k] <= span[k] {
                0
            } else {
                ((reach / self.pitch[k]).ceil() as usize)
                    .clamp(4, 64)
                    .min(span[k] / 4)
            }
        });
        let core = [0, 1].map(|k| span[k] - 2 * pad[k]);
        if dims == [self.w, self.d] && core[0] >= self.w && core[1] >= self.d {
            return Err("계산 중 작업 메모리가 부족합니다".into());
        }
        let mut table = HashMap::new();
        let mut bytes = 0;
        let mut ids = vec![0; self.ids.len()];
        let mut carry: Option<Carry> = None;
        let mut seal: Option<f32> = None;
        let mut count = 0;
        let mut note = String::new();
        for y in (0..dims[1]).step_by(core[1]) {
            for x in (0..dims[0]).step_by(core[0]) {
                runtime::check()?;
                let start = [x, y];
                let end = [0, 1].map(|k| (start[k] + core[k]).min(dims[k]));
                let lo = [0, 1].map(|k| start[k].saturating_sub(pad[k]));
                let hi = [0, 1].map(|k| (end[k] + pad[k]).min(dims[k]));
                let patch = Patch { lo, hi };
                let (mut tile, bits) = patch.read(self, mask);
                solve(&mut tile, &bits)?;
                if count == 0 {
                    note = std::mem::take(&mut tile.physics_note);
                }
                count += 1;
                if let Some(t) = tile.seal_nm {
                    seal = Some(seal.map_or(t, |old| old.min(t)));
                }
                let mut keys = vec![None; tile.stacks.len()];
                // Repeat the solved section along invariant directions.
                let last = [0, 1].map(|k| {
                    if dims[k] == 1 {
                        [self.w, self.d][k]
                    } else {
                        end[k]
                    }
                });
                for row in y..last[1] {
                    let local = (row % dims[1] - lo[1]) * tile.w;
                    for col in x..last[0] {
                        let id = tile.ids[local + col % dims[0] - lo[0]] as usize;
                        let key = match keys[id] {
                            Some(k) => k,
                            None => {
                                let k = intern(&mut table, &tile.stacks[id], &mut bytes)?;
                                keys[id] = Some(k);
                                k
                            }
                        };
                        ids[row * self.w + col] = key;
                    }
                }
                if let Some(c) = &tile.carry {
                    let next = carry.get_or_insert_with(|| Carry {
                        grow: c.grow,
                        mat: c.mat,
                        ..Default::default()
                    });
                    for &(i, z, f) in &c.cells {
                        let a = i as usize % tile.w + lo[0];
                        let b = i as usize / tile.w + lo[1];
                        if !c.uniform && (!(x..end[0]).contains(&a) || !(y..end[1]).contains(&b)) {
                            continue;
                        }
                        let rows = if c.uniform || dims[1] == 1 {
                            y..last[1]
                        } else {
                            b..b + 1
                        };
                        let cols = if c.uniform || dims[0] == 1 {
                            x..last[0]
                        } else {
                            a..a + 1
                        };
                        for row in rows {
                            for col in cols.clone() {
                                next.cells.push(((row * self.w + col) as u32, z, f));
                            }
                        }
                    }
                }
            }
        }
        runtime::check()?;
        self.ids = ids;
        self.stacks = unpack(table);
        self.seal_nm = seal;
        self.carry = carry.map(Arc::new);
        self.physics_note = if count == 1 {
            note
        } else {
            format!("자동 분할 {count}구역 · 경계 근사")
        };
        Ok(())
    }
}

#[test]
fn overlapping_tiles_retain_fractional_history_without_duplicate_edges() {
    let mut p = example(4);
    p.die = Die {
        w: 32,
        d: 32,
        unit: 0.5,
        ..Default::default()
    };
    let mut v = (*Engine::default().run(&p, 0).unwrap()).clone();
    let mask: Vec<_> = (0..1024).map(|i| (i / 32 + i % 32) % 5 != 0).collect();
    let mut s = Step::new("cvd", 2, 1., -1);
    s.params.insert("physics".into(), 1.);
    s.params.insert("timeSec".into(), 0.125);
    v.physical(&s, &mask, 1800).unwrap();
    let mut whole = v.clone();
    whole.physical(&s, &mask, 1800).unwrap();
    v.split_field(&mask, 18 * 18, 2., true, |tile, bits| {
        tile.physical(&s, bits, 1800)
    })
    .unwrap();
    let sorted = |v: &Volume| {
        let mut cells = v.carry.as_ref().unwrap().cells.clone();
        cells.sort_by_key(|&(i, z, _)| (i, z));
        cells
    };
    assert!(!sorted(&whole).is_empty());
    assert_eq!(sorted(&v), sorted(&whole));
    for i in 0..mask.len() {
        assert_eq!(v.col(i % 32, i / 32), whole.col(i % 32, i / 32));
    }
}

#[test]
fn mirrored_repeats_require_every_row_and_preserve_the_closed_boundary() {
    let mut v = Volume::new(&Die {
        w: 18,
        d: 10,
        unit: 0.5,
        ..Default::default()
    });
    v.stacks = vec![vec![1; 12], vec![], vec![1; 5]];
    for (i, id) in v.ids.iter_mut().enumerate() {
        let (x, y) = (i % 6, i / 18);
        *id = ((x.min(5 - x) + y.min(9 - y)) % 3) as u32;
    }
    let mut full = v.clone();
    let s = Step::new("ald", 2, 4., -1);
    full.surface(&s, 8, &[], 50).unwrap();
    let mut folded = v.clone();
    assert!(folded
        .solve_reflections(|tile| {
            assert_eq!((tile.w, tile.d), (3, 5));
            tile.surface(&s, 8, &[], 50)
        })
        .unwrap());
    for i in 0..v.ids.len() {
        assert_eq!(full.col(i % 18, i / 18), folded.col(i % 18, i / 18));
    }
    v.ids[25] = (v.ids[25] + 1) % 3;
    assert!(!v.solve_reflections(|_| panic!("asymmetric input")).unwrap());
}
