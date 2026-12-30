// Squared Euclidean transform in physical units. Each 1-D pass builds the
// lower envelope of parabolas. A cell interval has one pitch more reach than
// its centre for cell-to-cell separation, handled by the adjacent minima.
use rayon::prelude::*;

#[derive(Default)]
struct Line {
    sites: Vec<(usize, f64)>,
    values: Vec<f32>,
}
impl Line {
    fn transform(
        &mut self,
        slab: &mut [f32],
        offset: usize,
        stride: usize,
        n: usize,
        pitch: f32,
        gap: bool,
    ) {
        self.sites.clear();
        self.values.clear();
        let a = f64::from(pitch).powi(2);
        for i in 0..n {
            let j = offset + i * stride;
            let mut cost = slab[j];
            if gap {
                if i > 0 {
                    cost = cost.min(slab[j - stride]);
                }
                if i + 1 < n {
                    cost = cost.min(slab[j + stride]);
                }
            }
            self.values.push(cost);
            if !cost.is_finite() {
                continue;
            }
            let mut start = f64::NEG_INFINITY;
            while let Some(&(q, left)) = self.sites.last() {
                start = 0.5
                    * ((i + q) as f64
                        + (cost as f64 - self.values[q] as f64) / (a * (i - q) as f64));
                if start > left {
                    break;
                }
                self.sites.pop();
            }
            self.sites.push((i, start));
        }
        if self.sites.is_empty() {
            return;
        }
        let mut k = 0;
        for i in 0..n {
            while k + 1 < self.sites.len() && self.sites[k + 1].1 <= i as f64 {
                k += 1;
            }
            let q = self.sites[k].0;
            slab[offset + i * stride] = self.values[q] + (i.abs_diff(q) as f32 * pitch).powi(2);
        }
    }
}
pub fn edt(field: &mut [f32], dims: [usize; 3], pitch: [f32; 3], gap: bool) -> Result<(), String> {
    let [w, d, h] = dims;
    debug_assert_eq!(field.len(), w * d * h);
    if h > 1 {
        field
            .par_chunks_mut(h)
            .for_each_init(Line::default, |line, s| {
                line.transform(s, 0, 1, h, pitch[2], gap)
            });
    }
    crate::runtime::check()?;
    field
        .par_chunks_mut(w * h)
        .for_each_init(Line::default, |line, s| {
            for z in 0..h {
                line.transform(s, z, h, w, pitch[0], gap);
            }
        });
    crate::runtime::check()?;
    // Transpose blocks of Y-lines for contiguous, independent parallel passes.
    let row = w * h;
    let mut tmp = vec![0.; field.len()];
    tmp.par_chunks_mut(d)
        .enumerate()
        .for_each_init(Line::default, |line, (i, s)| {
            for (y, v) in s.iter_mut().enumerate() {
                *v = field[y * row + i];
            }
            line.transform(s, 0, 1, d, pitch[1], gap);
        });
    field.par_chunks_mut(row).enumerate().for_each(|(y, s)| {
        for (i, v) in s.iter_mut().enumerate() {
            *v = tmp[i * d + y];
        }
    });
    crate::runtime::check()
}
pub fn capacity(bytes: usize) -> usize {
    12_000_000_000usize
        .saturating_sub(crate::runtime::resident())
        .min(1_250_000_000)
        / bytes
}
pub fn bound(n: usize, bytes: usize) -> Result<(), String> {
    if n > capacity(bytes) {
        return Err("정밀 계산 범위 초과 · ROI를 줄이거나 격자 간격을 키우세요".into());
    }
    Ok(())
}
pub fn signed(open: &[bool], w: usize, pitch: [f32; 3]) -> Result<Vec<f32>, String> {
    // Sample transition segments at their ends and midpoint. On a half-pitch
    // lattice these include the exact closest point to every cell centre.
    let d = open.len() / w;
    let (nx, ny) = (2 * w + 1, 2 * d + 1);
    bound(nx * ny, 12)?;
    let mut field = vec![f32::INFINITY; nx * ny];
    for (i, &bit) in open.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        let j = (2 * y + 1) * nx + 2 * x + 1;
        if x > 0 && open[i - 1] != bit {
            for k in [j - 1 - nx, j - 1, j - 1 + nx] {
                field[k] = 0.;
            }
        }
        if y > 0 && open[i - w] != bit {
            field[j - nx - 1..=j - nx + 1].fill(0.);
        }
    }
    edt(
        &mut field,
        [nx, ny, 1],
        [pitch[0] * 0.5, pitch[1] * 0.5, 1.],
        false,
    )?;
    Ok(open
        .iter()
        .enumerate()
        .map(|(i, &bit)| {
            let f = field[(2 * (i / w) + 1) * nx + 2 * (i % w) + 1].sqrt();
            if bit {
                f
            } else {
                -f
            }
        })
        .collect())
}

#[test]
fn signed_edges_use_each_physical_half_pitch() {
    let mask = [false, false, false, false, true, false, false, false, false];
    let f = signed(&mask, 3, [1., 4., 1.]).unwrap();
    assert_eq!(f[4], 0.5);
    assert_eq!(f[1], -2.);
    assert_eq!(f[0], -0.5f32.hypot(2.));
}
#[cfg(test)]
#[test]
fn anisotropic_distance_matches_brute_force() {
    let dims = [8, 7, 5];
    let pitch = [0.5, 2.5, 1.];
    let pos = |i: usize| [i / 5 % 8, i / 40, i % 5];
    for gap in [false, true] {
        let sites = [1, 59, 128, 237];
        let mut f = vec![f32::INFINITY; 280];
        for j in sites {
            f[j] = 0.;
        }
        edt(&mut f, dims, pitch, gap).unwrap();
        for (i, x) in f.into_iter().enumerate() {
            let expect = sites
                .into_iter()
                .map(|j| {
                    (0..3)
                        .map(|k| {
                            (pos(i)[k].abs_diff(pos(j)[k]).saturating_sub(gap as usize) as f32
                                * pitch[k])
                                .powi(2)
                        })
                        .sum()
                })
                .fold(f32::INFINITY, f32::min);
            assert_eq!(x, expect);
        }
    }
}
