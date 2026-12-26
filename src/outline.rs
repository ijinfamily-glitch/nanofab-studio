// One closed polygon (zero width) or round-ended wire, in grid coordinates.
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub points: Vec<[f32; 2]>,
    #[serde(default)]
    pub width: f32,
}

impl Outline {
    pub fn bounds(&self) -> [f32; 4] {
        let mut b = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        let r = self.width / 2.;
        for &[x, y] in &self.points {
            b = [
                b[0].min(x - r),
                b[1].min(y - r),
                b[2].max(x + r),
                b[3].max(y + r),
            ];
        }
        b
    }
    pub fn valid(&self) -> bool {
        let n = self.points.len();
        let [l, b, r, t] = self.bounds();
        (0.0..=100000.).contains(&self.width)
            && n <= 512
            && n >= if self.width > 0. { 2 } else { 3 }
            && l < r
            && b < t
            && self.points.iter().flatten().all(|v| v.abs() <= 100000.)
            && (self.width > 0.
                || self.points[1..].windows(2).any(|pair| {
                    let [x, y] = self.points[0];
                    let [a, b] = pair[0];
                    let [c, d] = pair[1];
                    (a - x) * (d - y) != (b - y) * (c - x)
                }))
    }
    // Even-odd polygon interior. Crossings at the upper end of an edge
    // belong to the next edge so vertices are never counted twice.
    pub fn spans(&self, y: f32, bias: f32, out: &mut Vec<(f32, f32)>) {
        out.clear();
        let wire = self.width > 0.;
        let r = if wire {
            self.width * 0.5 + bias
        } else {
            bias.abs()
        };
        if wire && r <= 0. {
            return;
        }
        let mut cuts = Vec::new();
        let mut borders = Vec::new();
        let len = self.points.len();
        for i in 0..len {
            let [x0, y0] = self.points[i];
            if r > 0. && (y - y0).abs() < r {
                let hw = (r * r - (y - y0).powi(2)).max(0.).sqrt();
                borders.push((x0 - hw, x0 + hw));
            }
            if wire && i + 1 == len {
                continue;
            }
            let [x1, y1] = self.points[(i + 1) % len];
            let (dx, dy) = (x1 - x0, y1 - y0);
            if !wire && (y0 > y) != (y1 > y) {
                cuts.push(x0 + (y - y0) * dx / dy);
            }
            if r <= 0. || y < y0.min(y1) - r || y > y0.max(y1) + r {
                continue;
            }
            // Intersect a horizontal scan line with the rectangular portion
            // of a capsule. End circles are handled separately above.
            let n = dx.hypot(dy);
            if n == 0. {
                continue;
            }
            let (a, b) = (dy * r / n, -dx * r / n);
            let q = [
                [x0 + a, y0 + b],
                [x1 + a, y1 + b],
                [x1 - a, y1 - b],
                [x0 - a, y0 - b],
            ];
            let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for j in 0..4 {
                let [x, u] = q[j];
                let [z, v] = q[(j + 1) % 4];
                if (u > y) != (v > y) {
                    let p = x + (y - u) * (z - x) / (v - u);
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
            if lo < hi {
                borders.push((lo, hi))
            }
        }
        cuts.sort_unstable_by(f32::total_cmp);
        if bias < 0. && !wire {
            borders.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            for pair in cuts.chunks_exact(2) {
                let (mut a, b) = (pair[0], pair[1]);
                for &(l, h) in &borders {
                    if l >= b {
                        break;
                    }
                    if a < l {
                        out.push((a, l))
                    }
                    a = a.max(h);
                }
                if a < b {
                    out.push((a, b))
                }
            }
        } else {
            out.extend(cuts.chunks_exact(2).map(|p| (p[0], p[1])));
            out.extend(borders);
        }
    }
}
