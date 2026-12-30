#[path = "ray.rs"]
mod ray;
use crate::{
    engine::Volume,
    model::{Materials, MATERIAL_CAP},
};
use egui::{Color32, ColorImage};
use rayon::prelude::*;

#[derive(Clone, Copy, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Slice {
    pub axis: usize,
    pub pos: usize,
    pub cut: bool,
    pub hidden: u32,
}
impl Slice {
    pub fn visible(&self, m: u8) -> u8 {
        if self.hidden & (1 << m) == 0 {
            m
        } else {
            0
        }
    }
    pub fn dims(&self, v: &Volume) -> [usize; 3] {
        [v.w, v.d, v.height().max(1)]
    }
    pub fn size(&self, v: &Volume) -> (usize, usize) {
        let d = self.dims(v);
        (
            d[usize::from(self.axis == 0)],
            d[if self.axis == 2 { 1 } else { 2 }],
        )
    }
    pub fn xyz(&self, x: usize, y: usize) -> [usize; 3] {
        match self.axis {
            0 => [self.pos, x, y],
            1 => [x, self.pos, y],
            _ => [x, y, self.pos],
        }
    }
    #[cfg(test)]
    pub fn sample(&self, v: &Volume, x: usize, y: usize) -> u8 {
        self.visible(self.raw(v, x, y))
    }
    pub fn raw(&self, v: &Volume, x: usize, y: usize) -> u8 {
        let [i, j, k] = self.xyz(x, y);
        v.at(i, j, k)
    }
}
#[derive(Clone, Copy)]
pub struct Face {
    p: [f32; 3],
    u: usize,
    v: usize,
    a: f32,
    b: f32,
    sign: f32,
    m: u8,
    stack: u32,
}
pub struct Mesh {
    pub ray: bool,
    pub line: Option<[usize; 4]>,
    pub region: Option<[usize; 4]>,
    slice: Slice,
    opacity: [u8; MATERIAL_CAP],
    faces: Vec<Face>,
    stretch: V,
    lo: [f32; 3],
    hi: [f32; 3],
}
impl Mesh {
    pub fn hidden(&self) -> u32 {
        self.slice.hidden
    }
    pub fn len(&self) -> usize {
        self.faces.len()
    }
    pub fn build(vol: &Volume, s: Slice) -> Result<Self, String> {
        Self::with_opacity(vol, s, [100; MATERIAL_CAP])
    }
    pub fn with_opacity(
        vol: &Volume,
        s: Slice,
        opacity: [u8; MATERIAL_CAP],
    ) -> Result<Self, String> {
        Self::update(vol, s, opacity, None, None, None)
    }
    pub fn update(
        vol: &Volume,
        s: Slice,
        opacity: [u8; MATERIAL_CAP],
        line: Option<[usize; 4]>,
        region: Option<[usize; 4]>,
        previous: Option<(&Volume, &Mesh)>,
    ) -> Result<Self, String> {
        let mut l = [0; 3];
        let mut h = s.dims(vol);
        if s.cut {
            match s.axis {
                0 | 2 => h[s.axis] = s.pos + 1,
                _ => l[1] = s.pos,
            }
        }
        if let Some([x, y, x1, y1]) = region {
            l[0] = l[0].max(x);
            l[1] = l[1].max(y);
            h[0] = h[0].min(x1);
            h[1] = h[1].min(y1);
            if l[0] >= h[0] || l[1] >= h[1] {
                return Err("절단면과 선택 영역이 겹치지 않습니다".into());
            }
        }
        let mut out = Self {
            line,
            region,
            ray: false,
            slice: s,
            opacity,
            faces: vec![],
            stretch: vol.pitch.map(|a| a / vol.unit),
            lo: l.map(|x| x as f32),
            hi: h.map(|x| x as f32),
        };
        if line.is_some()
            || region.is_some()
            || opacity.iter().any(|&x| x < 100)
            || vol.ids.len() > 500_000
                && (s.hidden != 0 || vol.stacks.iter().any(|c| c.contains(&0)))
        {
            out.ray = true;
            return Ok(out);
        }
        let mut horizontal = Vec::new();
        let mut count = 0;
        for d in &vol.stacks {
            let mut prev = 0;
            let mut spans = vec![];
            for z in 0..=h[2].min(d.len()) {
                let now = if z == h[2] {
                    0
                } else {
                    s.visible(d.get(z).copied().unwrap_or(0))
                };
                if (prev == 0) != (now == 0) {
                    spans.push((z, if now == 0 { 1. } else { -1. }, prev.max(now)))
                }
                prev = now;
            }
            count += spans.len();
            if count > 1_500_000 {
                out.ray = true;
                return Ok(out);
            }
            horizontal.push(spans);
        }
        let solid = horizontal
            .iter()
            .all(|spans| spans.is_empty() || spans.len() == 2 && spans[0].0 == 0);
        let top = |id: Option<u32>| {
            id.and_then(|i| horizontal[i as usize].last())
                .map_or(0, |p| p.0)
        };
        // Keep the previous faces on unaffected scan lines. Stack IDs can
        // change after interning, so remap by column contents before reuse.
        let dirty = previous.and_then(|(old, m)| {
            if m.ray
                || m.slice != s
                || m.opacity != opacity
                || m.lo != out.lo
                || m.hi != out.hi
                || old.w != vol.w
                || old.d != vol.d
            {
                return None;
            }
            let ids: std::collections::HashMap<&[u8], u32> = vol
                .stacks
                .iter()
                .enumerate()
                .map(|(i, a)| (a.as_slice(), i as u32))
                .collect();
            let remap: Vec<_> = old
                .stacks
                .iter()
                .map(|a| ids.get(a.as_slice()).copied())
                .collect();
            let mut flags = [vec![false; vol.w + 1], vec![false; vol.d + 1]];
            let mut n = 0;
            for (j, (&a, &b)) in old.ids.iter().zip(&vol.ids).enumerate() {
                if remap[a as usize] != Some(b) {
                    for (k, t) in [j % vol.w, j / vol.w].into_iter().enumerate() {
                        flags[k][t] = true;
                        flags[k][t + 1] = true;
                    }
                    n += 1;
                    if n > vol.ids.len() / 3 {
                        return None;
                    }
                }
            }
            for f in &m.faces {
                let axis = if f.v == 1 { 1 } else { 1 - f.u };
                if !flags[axis][f.p[axis] as usize] {
                    let mut face = *f;
                    face.stack =
                        remap[face.stack as usize].expect("unchanged scanline has a stack");
                    out.faces.push(face);
                }
            }
            Some(flags)
        });
        // In row-major memory a full scan of each X boundary is cache-hostile.
        // A contiguous prepass flags only X boundaries where a stack changes.
        let parallel = vol.ids.len() >= 250_000 && dirty.is_none();
        let edges = if parallel {
            vol.ids[l[1] * vol.w..h[1] * vol.w]
                .par_chunks(vol.w * 64)
                .map(|group| {
                    let mut found = vec![0u8; vol.w + 1];
                    for row in group.chunks_exact(vol.w) {
                        // Adjacent, contiguous lanes let LLVM vectorize the comparison.
                        for (flag, p) in found[1..vol.w].iter_mut().zip(row.windows(2)) {
                            *flag |= u8::from(p[0] != p[1]);
                        }
                    }
                    found
                })
                .reduce(
                    || vec![0u8; vol.w + 1],
                    |mut a, b| {
                        for (i, j) in a.iter_mut().zip(b) {
                            *i |= j;
                        }
                        a
                    },
                )
        } else {
            vec![]
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        let used = AtomicUsize::new(out.faces.len());
        for axis in 0..2 {
            let u = 1 - axis;
            let chunk = if parallel { 64 } else { h[axis] - l[axis] + 1 };
            let work = |start: usize| -> Option<Vec<Face>> {
                let mut faces = Vec::new();
                let mut emit = |f: Face| {
                    if faces.len() % 1024 == 0
                        && used.fetch_add(1024, Ordering::Relaxed) >= 1_500_000
                    {
                        return None;
                    }
                    faces.push(f);
                    Some(())
                };
                for y in start..(start + chunk).min(h[axis] + 1) {
                    if parallel && axis == 0 && y != l[0] && y != h[0] && edges[y] == 0 {
                        continue;
                    }
                    if dirty.as_ref().is_some_and(|f| !f[axis][y]) {
                        continue;
                    }
                    let pair = |x: usize| {
                        let id = |b: usize| {
                            if axis == 1 {
                                vol.ids[b * vol.w + x]
                            } else {
                                vol.ids[x * vol.w + b]
                            }
                        };
                        (
                            if y > l[axis] { Some(id(y - 1)) } else { None },
                            if y < h[axis] { Some(id(y)) } else { None },
                        )
                    };
                    let mut x = l[u];
                    while x < h[u] {
                        let (a, b) = pair(x);
                        let mut end = x + 1;
                        while end < h[u] && pair(end) == (a, b) {
                            end += 1
                        }
                        let col =
                            |id: Option<u32>| id.map_or(&[][..], |k| &vol.stacks[k as usize][..]);
                        let (c, d) = (col(a), col(b));
                        let mat = |c: &[u8], z: usize| s.visible(c.get(z).copied().unwrap_or(0));
                        if a != b && solid {
                            let (ha, hb) = (top(a), top(b));
                            if ha != hb {
                                let mut p = [0., 0., ha.min(hb) as f32];
                                p[u] = x as f32;
                                p[axis] = y as f32;
                                emit(Face {
                                    p,
                                    u,
                                    v: 2,
                                    a: (end - x) as f32,
                                    b: ha.abs_diff(hb) as f32,
                                    sign: if ha > hb { 1. } else { -1. },
                                    m: 0,
                                    stack: if ha > hb { a.unwrap() } else { b.unwrap() },
                                })?;
                            }
                        } else if a != b {
                            let mut z = 0;
                            let limit = h[2].min(c.len().max(d.len()));
                            let side = |z| {
                                let (m, n) = (mat(c, z), mat(d, z));
                                if n == 0 && m != 0 {
                                    (m, 1.)
                                } else if m == 0 && n != 0 {
                                    (n, -1.)
                                } else {
                                    (0, 0.)
                                }
                            };
                            while z < limit {
                                let (m, sign) = side(z);
                                let mut k = z + 1;
                                while k < limit && side(k).1 == sign {
                                    k += 1
                                }
                                if m != 0 {
                                    let mut p = [0., 0., z as f32];
                                    p[u] = x as f32;
                                    p[axis] = y as f32;
                                    emit(Face {
                                        p,
                                        u,
                                        v: 2,
                                        a: (end - x) as f32,
                                        b: (k - z) as f32,
                                        sign,
                                        m,
                                        stack: if sign > 0. { a.unwrap() } else { b.unwrap() },
                                    })?;
                                }
                                z = k;
                            }
                        }
                        if axis == 1 {
                            if let Some(k) = b {
                                for &(z, sign, m) in &horizontal[k as usize] {
                                    emit(Face {
                                        p: [x as f32, y as f32, z as f32],
                                        u: 0,
                                        v: 1,
                                        a: (end - x) as f32,
                                        b: 1.,
                                        sign,
                                        m,
                                        stack: k,
                                    })?;
                                }
                            }
                        }
                        x = end;
                    }
                }
                Some(faces)
            };
            let runs: Option<Vec<_>> = if parallel {
                (l[axis]..h[axis] + 1)
                    .into_par_iter()
                    .step_by(chunk)
                    .map(work)
                    .collect()
            } else {
                work(l[axis]).map(|r| vec![r])
            };
            let Some(runs) = runs else {
                out.faces = vec![];
                out.ray = true;
                return Ok(out);
            };
            for run in runs {
                out.faces.extend(run);
            }
        }
        Ok(out)
    }
    // Clip an immutable full mesh for XZ/YZ navigation. Only the new wall
    // exposes interior material. It uses the same stack sampler as a full build.
    pub fn clipped(&self, v: &Volume, s: Slice, opacity: [u8; MATERIAL_CAP]) -> Option<Self> {
        if self.ray
            || self.slice.cut
            || self.line.is_some()
            || self.region.is_some()
            || self.opacity != opacity
            || self.slice.hidden != s.hidden
            || !s.cut
            || s.axis > 1
        {
            return None;
        }
        let axis = s.axis;
        let plane = if axis == 0 { s.pos + 1 } else { s.pos };
        let mut out = Self {
            ray: false,
            line: None,
            region: None,
            slice: s,
            opacity,
            faces: Vec::with_capacity(self.faces.len()),
            stretch: self.stretch,
            lo: self.lo,
            hi: self.hi,
        };
        if axis == 0 {
            out.hi[0] = plane as f32;
        } else {
            out.lo[1] = plane as f32;
        }
        let z = plane as f32;
        for mut f in self.faces.iter().copied() {
            let origin = f.p[axis];
            if f.u != axis && f.v != axis {
                if (axis == 0 && origin >= z) || (axis == 1 && origin <= z) {
                    continue;
                }
            } else {
                let length = if f.u == axis { &mut f.a } else { &mut f.b };
                if axis == 0 {
                    *length = length.min(z - origin);
                } else if origin < z {
                    *length -= z - origin;
                    f.p[axis] = z;
                }
                if *length <= 0. {
                    continue;
                }
            }
            out.faces.push(f);
        }
        let u = 1 - axis;
        let n = if axis == 0 { v.d } else { v.w };
        let id = |i: usize| {
            if axis == 0 {
                v.ids[i * v.w + s.pos]
            } else {
                v.ids[s.pos * v.w + i]
            }
        };
        let mut i = 0;
        while i < n {
            let k = id(i);
            let mut end = i + 1;
            while end < n && id(end) == k {
                end += 1;
            }
            let col = &v.stacks[k as usize];
            let mut start = None;
            for j in 0..=col.len() {
                let m = s.visible(col.get(j).copied().unwrap_or(0));
                if m != 0 {
                    start.get_or_insert((j, m));
                } else if let Some((first, m)) = start.take() {
                    if out.faces.len() >= 1_500_000 {
                        return None;
                    }
                    let mut p = [0., 0., first as f32];
                    p[axis] = z;
                    p[u] = i as f32;
                    out.faces.push(Face {
                        p,
                        u,
                        v: 2,
                        a: (end - i) as f32,
                        b: (j - first) as f32,
                        sign: if axis == 0 { 1. } else { -1. },
                        m,
                        stack: k,
                    });
                }
            }
            i = end;
        }
        Some(out)
    }
}
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Camera {
    #[serde(default)]
    pub planes: [[f32; 4]; 2],
    #[serde(default)]
    pub pivot: Option<[f32; 3]>,
    pub az: f32,
    pub el: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            planes: [[0.; 4]; 2],
            pivot: None,
            az: 0.57,
            el: 0.54,
            zoom: 1.,
            pan: [0.; 2],
        }
    }
}
type V = [f32; 3];
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn add(a: V, b: V, t: f32) -> V {
    std::array::from_fn(|i| a[i] + b[i] * t)
}
#[derive(Clone, Copy)]
pub struct Projection {
    stretch: V,
    right: V,
    down: V,
    eye: V,
    center: V,
    offset: [f32; 2],
    pub scale: f32,
}
impl Projection {
    pub fn new(mesh: &Mesh, c: Camera, w: usize, h: usize) -> Self {
        let (sa, ca) = c.az.sin_cos();
        let (se, ce) = c.el.sin_cos();
        let right = [ca, sa, 0.];
        let down = [sa * se, -ca * se, -ce];
        let eye = [sa * ce, -ca * ce, se];
        let extent = add(mesh.hi, mesh.lo, -1.);
        let center = c.pivot.unwrap_or_else(|| add(mesh.lo, extent, 0.5));
        let stretch = mesh.stretch;
        let size = |v: V| {
            dot(
                v.map(f32::abs),
                std::array::from_fn(|i| extent[i] * stretch[i]),
            )
        };
        let scale = (w as f32 * 0.89 / size(right)).min(h as f32 * 0.88 / size(down)) * c.zoom;
        Self {
            stretch,
            right,
            down,
            eye,
            center,
            scale,
            offset: [w as f32 * (0.5 + c.pan[0]), h as f32 * (0.485 + c.pan[1])],
        }
    }
    pub fn direction(&self, i: usize) -> V {
        [self.right[i], self.down[i], self.eye[i]]
    }
    pub fn project(&self, p: V) -> V {
        let a = std::array::from_fn(|i| (p[i] - self.center[i]) * self.stretch[i]);
        [
            self.offset[0] + dot(a, self.right) * self.scale,
            self.offset[1] + dot(a, self.down) * self.scale,
            dot(a, self.eye) * self.scale,
        ]
    }
    fn inverse(&self, x: f32, y: f32, z: f32) -> V {
        let a = add([0.; 3], self.right, (x - self.offset[0]) / self.scale);
        let delta = add(
            add(a, self.down, (y - self.offset[1]) / self.scale),
            self.eye,
            (z - 0.01) / self.scale,
        );
        std::array::from_fn(|i| self.center[i] + delta[i] / self.stretch[i])
    }
}
#[derive(Clone, Copy, Default)]
struct Pixel {
    z: f32,
    m: u8,
    normal: u8,
}
struct Quad {
    zlo: f32,
    zhi: f32,
    points: [V; 4],
    min: usize,
    max: usize,
    m: u8,
    normal: u8,
    stack: u32,
}
pub struct Frame {
    pixels: Vec<Pixel>,
    pub proj: Projection,
    pub w: usize,
    pub h: usize,
}
impl Frame {
    // Preview textures are composited on top of the panel. Only the
    // renderer knows which pixels are empty, including inside openings.
    pub fn clear_background(&self, image: &mut ColorImage) {
        for (p, px) in image.pixels.iter_mut().zip(&self.pixels) {
            if px.m == 0 {
                *p = Color32::from_black_alpha(246u8.saturating_sub(p.g()));
            }
        }
    }
    pub fn dim_background(&self, image: &mut ColorImage) {
        for (p, px) in image.pixels.iter_mut().zip(&self.pixels) {
            if px.m == 0 {
                let c = p.g().saturating_sub(205) / 2;
                *p = Color32::from_rgb(c + 14, c + 19, c + 28);
            }
        }
    }
    pub fn pick(&self, x: f32, y: f32) -> Option<(V, u8)> {
        let (i, j) = ((x * self.w as f32) as usize, (y * self.h as f32) as usize);
        if i >= self.w || j >= self.h {
            return None;
        }
        let p = self.pixels[j * self.w + i];
        (p.m != 0).then(|| (self.proj.inverse(i as f32 + 0.5, j as f32 + 0.5, p.z), p.m))
    }
}
impl Materials {
    pub fn color(&self, m: u8) -> Color32 {
        let [r, g, b] = self.rgb(m);
        Color32::from_rgb(r, g, b)
    }
}
#[cfg(test)]
pub fn color(m: u8) -> Color32 {
    Materials::default().color(m)
}
pub fn render(
    vol: &Volume,
    mesh: &Mesh,
    cam: Camera,
    w: usize,
    h: usize,
    high: bool,
) -> (ColorImage, Frame) {
    render_surface(vol, mesh, cam, w, h, high, false)
}
// Interpolate the same-material occupancy between voxel centres. Estimate the
// half-density surface normal while keeping the authoritative picking buffer.
fn surface_shade(v: &Volume, mesh: &Mesh, point: V, px: Pixel, shade: [f32; 6]) -> f32 {
    let normal = px.normal as usize;
    let axis = normal / 2;
    if point[axis] <= mesh.lo[axis] + 0.001 || point[axis] >= mesh.hi[axis] - 0.001 {
        return shade[normal];
    }
    let base = point.map(|x| (x - 0.5).floor());
    let t: V = std::array::from_fn(|i| point[i] - 0.5 - base[i]);
    let mut grad = [0.; 3];
    let mut fill = 0.;
    for k in 0..8 {
        let q: V = std::array::from_fn(|i| base[i] + ((k >> i) & 1) as f32);
        if (0..3).any(|i| q[i] < mesh.lo[i] || q[i] >= mesh.hi[i])
            || v.at(q[0] as usize, q[1] as usize, q[2] as usize) != px.m
        {
            continue;
        }
        let dir: V = std::array::from_fn(|i| if k & (1 << i) == 0 { 1. } else { -1. });
        let weight: V = std::array::from_fn(|i| if dir[i] > 0. { 1. - t[i] } else { t[i] });
        fill += weight[0] * weight[1] * weight[2];
        for i in 0..3 {
            grad[i] += dir[i] * weight[(i + 1) % 3] * weight[(i + 2) % 3] / mesh.stretch[i];
        }
    }
    let norm = dot(grad, grad);
    if norm < 1e-6 {
        return shade[normal];
    }
    let diffuse = (0..3)
        .map(|i| grad[i] * grad[i] * shade[2 * i + usize::from(grad[i] > 0.)])
        .sum::<f32>()
        / norm;
    let confidence = (1. - (fill - 0.5).abs() * 1.5).max(0.);
    shade[normal] + confidence * (diffuse - shade[normal])
}
pub fn render_surface(
    vol: &Volume,
    mesh: &Mesh,
    cam: Camera,
    w: usize,
    h: usize,
    high: bool,
    smooth: bool,
) -> (ColorImage, Frame) {
    let p = Projection::new(mesh, cam, w, h);
    if mesh.ray || cam.planes.iter().any(|a| a[3] > 0.) {
        let clips = cam.planes.map(|[az, el, offset, on]| {
            if on <= 0. {
                return [0.; 4];
            }
            let (s, c) = az.to_radians().sin_cos();
            let (u, t) = el.to_radians().sin_cos();
            let n = [t * c * vol.pitch[0], t * s * vol.pitch[1], u * vol.pitch[2]];
            [
                n[0],
                n[1],
                n[2],
                -offset
                    - dot(
                        n,
                        [
                            vol.w as f32 * 0.5,
                            vol.d as f32 * 0.5,
                            vol.height() as f32 * 0.5,
                        ],
                    ),
            ]
        });
        return ray::trace(vol, mesh, p, w, h, high, clips);
    }
    let mut pixels = vec![
        Pixel {
            z: f32::NEG_INFINITY,
            ..Default::default()
        };
        w * h
    ];
    let mut quads = Vec::with_capacity(mesh.faces.len() / 2);
    const STRIP: usize = 32;
    let mut bins = vec![Vec::<u32>::new(); h.div_ceil(STRIP)];
    let mut entries = 0;
    for f in &mesh.faces {
        let n = 3 - f.u - f.v;
        if p.eye[n] * f.sign < 0.00001 {
            continue;
        }
        let a = p.project(f.p);
        let b = add(a, p.direction(f.u), p.scale * f.a * p.stretch[f.u]);
        let c = add(b, p.direction(f.v), p.scale * f.b * p.stretch[f.v]);
        let d = add(a, p.direction(f.v), p.scale * f.b * p.stretch[f.v]);
        let points = [a, b, c, d];
        let min = (a[1].min(b[1]).min(c[1]).min(d[1]) - 0.5).ceil() as usize;
        let max = ((a[1].max(b[1]).max(c[1]).max(d[1]) - 0.5).ceil() as usize).min(h);
        if min >= max {
            continue;
        }
        let id = quads.len() as u32;
        if entries < 16_000_000 {
            for bin in &mut bins[min / STRIP..=(max - 1) / STRIP] {
                bin.push(id);
                entries += 1
            }
        }
        quads.push(Quad {
            zlo: f.p[2],
            zhi: f.p[2] + f.b - 1.,
            points,
            min,
            max,
            m: f.m,
            stack: f.stack,
            normal: (n * 2 + usize::from(f.sign > 0.)) as u8,
        })
    }
    pixels
        .par_chunks_mut(w * STRIP)
        .enumerate()
        .for_each(|(k, chunk)| {
            let start = k * STRIP;
            let mut draw = |q: &Quad| {
                for y in q.min.max(start)..q.max.min(start + STRIP) {
                    let py = y as f32 + 0.5;
                    let mut left = (f32::INFINITY, 0.);
                    let mut right = (f32::NEG_INFINITY, 0.);
                    for i in 0..4 {
                        let a = q.points[i];
                        let b = q.points[(i + 1) % 4];
                        if (a[1] > py) == (b[1] > py) {
                            continue;
                        }
                        let t = (py - a[1]) / (b[1] - a[1]);
                        let x = a[0] + (b[0] - a[0]) * t;
                        let z = a[2] + (b[2] - a[2]) * t;
                        if x < left.0 {
                            left = (x, z)
                        }
                        if x > right.0 {
                            right = (x, z)
                        }
                    }
                    let lo = (left.0 - 0.5).ceil() as usize;
                    let hi = ((right.0 - 0.5).ceil() as usize).min(w);
                    if hi <= lo {
                        continue;
                    }
                    let dz = (right.1 - left.1) / (right.0 - left.0);
                    let mut z = left.1 + (lo as f32 + 0.5 - left.0) * dz;
                    let row = (y - start) * w;
                    let stack = &vol.stacks[q.stack as usize];
                    let z0 = p.center[2] + (py - p.offset[1]) * p.down[2] / p.scale;
                    let zscale = p.eye[2] / p.scale;
                    for pix in &mut chunk[row + lo..row + hi] {
                        if z > pix.z {
                            let m = if q.normal < 4 {
                                let k = (z0 + z * zscale).floor().clamp(q.zlo, q.zhi) as usize;
                                stack[k]
                            } else {
                                q.m
                            };
                            *pix = Pixel {
                                z,
                                m,
                                normal: q.normal,
                            }
                        }
                        z += dz;
                    }
                }
            };
            if entries >= 16_000_000 {
                for q in &quads {
                    draw(q)
                }
            } else {
                for &i in &bins[k] {
                    draw(&quads[i as usize])
                }
            }
        });
    let mut img = ColorImage::new([w, h], Color32::WHITE);
    let shade = [0.84, 0.78, 0.96, 0.88, 0.65, 1.12];
    let offsets = [
        (-1, 0),
        (1, 0),
        (0, 1),
        (0, -1),
        (-5, 0),
        (5, 0),
        (0, 5),
        (0, -5),
        (-11, -9),
        (11, -9),
        (-11, 9),
        (11, 9),
    ];
    let footprint: V = std::array::from_fn(|i| (mesh.hi[i] - mesh.lo[i]) * mesh.stretch[i]);
    let bottom = p.project([p.center[0], p.center[1], mesh.lo[2]])[1];
    img.pixels
        .par_chunks_mut(w)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, dst) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let px = pixels[i];
                if px.m == 0 {
                    let dx =
                        (x as f32 - p.offset[0]) / (p.scale * (footprint[0] + footprint[1]) * 0.41);
                    let dy = (y as f32 - bottom) / (p.scale * (footprint[0] + footprint[1]) * 0.18);
                    let shadow = (1. - dx * dx - dy * dy).max(0.).powi(2) * 28.;
                    let g = (250. - 4. * y as f32 / h as f32 - shadow) as u8;
                    *dst = Color32::from_rgb(g - 2, g, g + 4);
                    continue;
                }
                let curved = high && smooth;
                let light = if curved {
                    surface_shade(
                        vol,
                        mesh,
                        p.inverse(x as f32 + 0.5, y as f32 + 0.5, px.z + 0.01),
                        px,
                        shade,
                    )
                } else {
                    shade[px.normal as usize]
                };
                let gloss = if curved
                    && vol.materials.kind(px.m as usize) == crate::model::Kind::Conductor
                {
                    let spec = (light - 0.80).max(0.) * 2.8;
                    0.17 * spec.powi(4).min(1.)
                } else {
                    0.
                };
                let mut factor = gloss + light + 0.04 * (0.5 - x as f32 / w as f32);
                if high {
                    let mut rim = false;
                    for (j, &(dx, dy)) in offsets.iter().enumerate() {
                        let xx = x.wrapping_add_signed(dx);
                        let yy = y.wrapping_add_signed(dy);
                        if xx >= w || yy >= h {
                            continue;
                        }
                        let b = pixels[yy * w + xx];
                        if j < 4
                            && (b.m == 0
                                || px.z - b.z > 3.
                                || !curved && b.normal != px.normal && px.z > b.z)
                        {
                            rim = true
                        }
                        if b.m != 0
                            && b.z > px.z + if j < 4 { 1.8 } else { 3. }
                            && b.z - px.z < 90.
                            && b.normal != px.normal
                        {
                            factor -= if curved && b.m != px.m { 0.055 } else { 0.041 }
                        }
                    }
                    if rim {
                        factor += 0.11
                    }
                }
                let [r, g, b, _] = vol.materials.color(px.m).to_array();
                let tune = |v: u8| ((v as f32 * factor) + (factor - 1.).max(0.) * 32.) as u8;
                *dst = Color32::from_rgb(tune(r), tune(g), tune(b))
            }
        });
    (
        img,
        Frame {
            pixels,
            proj: p,
            w,
            h,
        },
    )
}
