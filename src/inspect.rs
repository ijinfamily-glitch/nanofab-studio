use crate::{engine::Volume, render::Slice};
#[cfg(test)]
use std::collections::HashSet;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub s: Slice,
    pub ab: Option<[usize; 4]>,
}
impl Plane {
    pub fn size(&self, v: &Volume) -> (usize, usize) {
        if self.ab.is_some() {
            (self.length().ceil().max(1.) as usize, v.height().max(1))
        } else {
            self.s.size(v)
        }
    }
    fn length(&self) -> f32 {
        let [a, b, x, y] = self.ab.unwrap();
        (a.abs_diff(x) as f32).hypot(b.abs_diff(y) as f32)
    }
    pub fn spacing(&self, v: &Volume) -> [f32; 2] {
        let [x, y, z] = v.pitch;
        if let Some([a, b, c, d]) = self.ab {
            let length = (a.abs_diff(c) as f32 * x).hypot(b.abs_diff(d) as f32 * y);
            [length.max(x.min(y)) / self.length().ceil().max(1.), z]
        } else {
            match self.s.axis {
                0 => [y, z],
                1 => [x, z],
                _ => [x, y],
            }
        }
    }
    pub fn xyz(&self, x: usize, z: usize) -> [usize; 3] {
        if let Some([a, b, c, d]) = self.ab {
            let t = (x as f32 + 0.5) / self.length().ceil().max(1.);
            let coord =
                |u: usize, v: usize| (u as f32 + (v as f32 - u as f32) * t).floor() as usize;
            [coord(a, c), coord(b, d), z]
        } else {
            self.s.xyz(x, z)
        }
    }
    pub fn raw(&self, v: &Volume, x: usize, y: usize) -> u8 {
        if self.ab.is_none() {
            return self.s.raw(v, x, y);
        }
        let [a, b, z] = self.xyz(x, y);
        v.at(a, b, z)
    }
    pub fn span(&self, v: &Volume, x: usize, y: usize) -> (u8, f32, f32) {
        let (nx, ny) = self.size(v);
        let m = self.raw(v, x, y);
        let (mut l, mut r, mut b, mut t) = (x, x + 1, y, y + 1);
        while l > 0 && self.raw(v, l - 1, y) == m {
            l -= 1
        }
        while r < nx && self.raw(v, r, y) == m {
            r += 1
        }
        while b > 0 && self.raw(v, x, b - 1) == m {
            b -= 1
        }
        while t < ny && self.raw(v, x, t) == m {
            t += 1
        }
        (
            m,
            (r - l) as f32 * self.spacing(v)[0],
            (t - b) as f32 * self.spacing(v)[1],
        )
    }
}

#[derive(Debug)]
pub struct Opening {
    pub cd: [f32; 3],
    pub depth: f32,
    #[cfg(test)]
    pub angle: f32,
    pub floor: f32,
}
#[cfg(test)]
pub fn opening(v: &Volume, x: usize, y: usize) -> Option<Opening> {
    opening_axis(v, x, y, false)
}
pub fn opening_axis(v: &Volume, x: usize, y: usize, yz: bool) -> Option<Opening> {
    let (w, d, pitch) = if yz {
        (v.d, v.w, v.pitch[1])
    } else {
        (v.w, v.d, v.pitch[0])
    };
    let col = |a| if yz { v.col(y, a) } else { v.col(a, y) };
    let at = |a, z: usize| col(a).get(z).copied().unwrap_or(0);
    if x >= w || y >= d {
        return None;
    }
    let bottom = col(x).len();
    // A bounded opening needs material on both sides at the same Z.
    let left = (0..x).map(|i| col(i).len()).max()?;
    let right = (x + 1..w).map(|i| col(i).len()).max()?;
    let height = left.min(right);
    if height <= bottom {
        return None;
    }
    let width = |z: usize| -> Option<f32> {
        let mut l = x;
        let mut r = x + 1;
        while l > 0 && at(l - 1, z) == 0 {
            l -= 1
        }
        while r < w && at(r, z) == 0 {
            r += 1
        }
        if l == 0 || r == w {
            None
        } else {
            Some((r - l) as f32 * pitch)
        }
    };
    let top = (bottom..height).rev().find(|&z| width(z).is_some())?;
    let cd = [width(top)?, width((top + bottom) / 2)?, width(bottom)?];
    let depth = (top + 1 - bottom) as f32 * v.unit;
    #[cfg(test)]
    let angle = ((top - bottom).max(1) as f32 * v.unit)
        .atan2((cd[0] - cd[2]) / 2.)
        .to_degrees();
    Some(Opening {
        cd,
        depth,
        #[cfg(test)]
        angle,
        floor: bottom as f32 * v.unit,
    })
}
#[cfg(test)]
pub fn conductive(v: &Volume, m: u8) -> bool {
    v.materials.kind(m as usize) == crate::model::Kind::Conductor
}
// Six-connected metal path, visiting whole vertical intervals at once.
#[cfg(test)]
pub fn connected(v: &Volume, a: [usize; 3], b: [usize; 3]) -> Result<bool, String> {
    for [x, y, z] in [a, b] {
        if x >= v.w || y >= v.d || !conductive(v, v.at(x, y, z)) {
            return Err("두 점을 도체 내부에 찍어 주세요".into());
        }
    }
    let mut todo = vec![(a[1] * v.w + a[0], a[2])];
    let mut seen = HashSet::new();
    while let Some((i, z)) = todo.pop() {
        let col = &v.stacks[v.ids[i] as usize];
        let mut lo = z;
        while lo > 0 && conductive(v, col[lo - 1]) {
            lo -= 1
        }
        if !seen.insert((i, lo)) {
            continue;
        }
        let mut hi = z + 1;
        while hi < col.len() && conductive(v, col[hi]) {
            hi += 1
        }
        if i == b[1] * v.w + b[0] && (lo..hi).contains(&b[2]) {
            return Ok(true);
        }
        if seen.len() + todo.len() > 3_000_000 {
            return Err("연결 검사 한도 초과 · ROI를 줄이세요".into());
        }
        for j in crate::engine::neighbors(i, v.w, v.ids.len())
            .into_iter()
            .flatten()
        {
            let near = &v.stacks[v.ids[j] as usize];
            for k in lo..hi.min(near.len()) {
                if conductive(v, near[k]) && (k == lo || !conductive(v, near[k - 1])) {
                    todo.push((j, k))
                }
            }
        }
    }
    Ok(false)
}
