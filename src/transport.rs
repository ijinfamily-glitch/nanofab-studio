// Feature-scale interface evolution. Only the moving band and connected gas
// are visited between front updates. Length and time are in nm and seconds.
use super::*;
use crate::{distance, kinetics::law, runtime};
type Result<T> = std::result::Result<T, String>;
const EDGE: u8 = 255;
const MASK: u8 = 254;
const UNREACHED: f32 = -1.;
#[path = "tiles.rs"]
mod tiles;

#[derive(Clone, Default)]
pub struct Carry {
    grow: bool,
    uniform: bool,
    mat: u8,
    // Global column id, height index, signed progress towards next voxel.
    cells: Vec<(u32, u32, f32)>,
}
impl Volume {
    #[cfg(test)]
    pub fn front_nm(&self, x: usize, y: usize) -> f32 {
        let n = self.col(x, y).len();
        let mut z = n as f32;
        if let Some(c) = &self.carry {
            let j = (x + y * self.w) as u32;
            if let Some((_, _, f)) = c
                .cells
                .iter()
                .find(|&&(i, k, _)| (c.uniform || i == j) && k as usize + usize::from(!c.grow) == n)
            {
                z += if c.grow { *f } else { -*f };
            }
        }
        z.max(0.) * self.unit
    }
}
impl Carry {
    pub fn bytes(&self) -> usize {
        self.cells.capacity() * 12
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Dry,
    Wet,
    Ald,
    Cvd,
    Metal,
    Pvd,
}
impl Mode {
    fn uses_distance(self) -> bool {
        matches!(self, Self::Ald | Self::Wet | Self::Cvd | Self::Metal)
    }
}
struct Recipe {
    profile: [f32; 4],
    wall: f32,
    lip_gap: f32,
    loss: f32,
    loading: f32,
    radius: f32,
    interface: f32,
    shield: f32,
    rim_clear: f32,
    mode: Mode,
    high: bool,
    rates: [f32; MATERIAL_CAP],
    grow: bool,
    stick: f32,
    dose: f32,
    neutral: f32,
    pass: f32,
    stop: u8,
    notch: f32,
    lip: f32,
    chemical: f32,
    reflect: f32,
    enhancement: f32,
    seed: u8,
    sputter: f32,
    rays: Vec<[f32; 2]>,
}
impl Recipe {
    fn make(s: &Step, mode: Mode) -> Self {
        let high = s.physics() == 2;
        let grow = !matches!(mode, Mode::Dry | Mode::Wet);
        let mut rates = [0.; MATERIAL_CAP];
        let mut stick = s.param(
            "stick",
            match mode {
                Mode::Ald => 0.02,
                Mode::Cvd => 0.23,
                Mode::Metal => 0.025,
                Mode::Wet => 0.005,
                Mode::Pvd => 0.03,
                _ => law(s.mat).stick,
            },
        );
        let dose = s.param("dose", 12.) * (1. - (-s.param("purge", 6.)).exp());
        if mode == Mode::Ald {
            stick /= 1. + dose * 0.4;
        }
        if !grow {
            if s.op == "multi" {
                rates = material_rates(s);
            } else {
                rates[s.mat as usize] = 1.;
                for (&m, &r) in &s.ratios {
                    rates[m as usize] = if mode == Mode::Wet {
                        r / 100.
                    } else if r > 0. {
                        1. / r
                    } else {
                        0.
                    };
                }
                if mode == Mode::Dry {
                    let pr = s.param("prRatio", 0.);
                    if pr > 0. {
                        rates[9] = 1. / pr;
                        rates[14] = 1. / pr;
                    }
                }
            }
            rates[s.param("stopMat", 0.) as usize] = 0.;
        }
        let mut rays = Vec::new();
        if matches!(mode, Mode::Pvd | Mode::Dry) {
            let cone = s
                .param("coneDeg", if mode == Mode::Pvd { 28. } else { 4. })
                .to_radians();
            let tilt = s.param("tilt", 0.).to_radians().tan();
            let spin = s.param("rotation", 0.) == 1.;
            let count = if cone == 0. && (!spin || tilt == 0.) {
                1
            } else if high {
                48
            } else {
                12
            };
            for k in 0..count {
                // Stratified equal solid angle quadrature, symmetric pairs.
                let radius = if count == 1 {
                    0.
                } else {
                    ((k / 4) as f32 + 0.5) / (count / 4) as f32
                };
                let r = (1. - (1. - cone.cos()) * radius).acos().tan();
                let a = (k / 4) as f32 * 2.3999631 + (k % 4) as f32 * std::f32::consts::FRAC_PI_2;
                let (sin, cos) = a.sin_cos();
                let mut dir = [r * cos, r * sin];
                let axis = s.param("direction", 0.) as usize;
                if spin {
                    dir[0] += tilt * cos;
                    dir[1] += tilt * sin;
                } else {
                    dir[axis / 2] += if axis.is_multiple_of(2) { -tilt } else { tilt };
                }
                rays.push(dir);
            }
        }
        Self {
            profile: [
                s.param("sideBow", 0.),
                s.param("sideNeck", 0.),
                s.param("sideTaper", 0.),
                s.param("shapeDepth", s.nominal()).max(0.1),
            ],
            wall: s.param("wallRatio", 1.),
            lip_gap: s.param("gapLip", 0.),
            loss: s.param("depthLoss", 0.),
            loading: s.param("loadingPct", 0.) * 0.01,
            radius: s.param("loadingNm", 40.),
            interface: s.param("interfaceBoost", 0.),
            shield: s.param("footShield", 0.),
            rim_clear: s.param("rimClear", 0.),
            mode,
            high,
            grow,
            rates,
            stick,
            dose,
            neutral: s.param("neutralFlux", 1.),
            pass: s.param("passivation", 1.8),
            stop: s.param("stopMat", 0.) as u8,
            notch: s.param("stopLateral", 0.),
            lip: s.param("overhangPct", 0.) * 0.01,
            chemical: s.param("chemical", 0.08),
            reflect: s.param("reflect", 0.12),
            enhancement: s.param("enhance", 0.8),
            seed: s.param("seedMat", 0.) as u8,
            sputter: s.param("sputter", 0.),
            rays,
        }
    }
}

struct Grid {
    loading: Vec<f32>,
    uniform: bool,
    stride: usize,
    area: usize,
    nx: usize,
    ny: usize,
    base: usize,
    low: usize,
    top: usize,
    pitch: [f32; 3],
    cells: Vec<u8>,
    allowed: Vec<bool>, // legal change sites, distinct from gas access
    gas: Vec<f32>,
    open: Vec<usize>,
    band: Vec<usize>,
    seen: Vec<bool>,
    width: Vec<f32>,
    progress: Vec<f32>,
    head: Vec<usize>,
}
struct Layout {
    uniform: bool,
    a: [usize; 2],
    b: [usize; 2],
    top: usize,
    low: usize,
    nz: usize,
}
impl Layout {
    fn measure(v: &Volume, mask: &[bool], r: &Recipe, depth: f32, max: usize) -> Self {
        let mut lo = [v.w, v.d];
        let mut hi = [0, 0];
        let mut bottom = v.height();
        let mut ceiling = 0;
        // An unpatterned blanket is translation invariant. A single column
        // with zero lateral flux solves the identical boundary value problem.
        let uniform = mask.is_empty()
            && v.carry
                .as_ref()
                .is_none_or(|p| p.uniform || p.cells.is_empty())
            && v.ids.iter().all(|&i| i == v.ids[0])
            && !v.stacks[v.ids[0] as usize].contains(&0);
        let (a, b) = if uniform {
            ([0, 0], [1, 1])
        } else if mask.is_empty() || r.mode == Mode::Wet {
            ([0, 0], [v.w, v.d])
        } else {
            for (i, &on) in mask.iter().enumerate() {
                if on {
                    lo[0] = lo[0].min(i % v.w);
                    lo[1] = lo[1].min(i / v.w);
                    hi[0] = hi[0].max(i % v.w + 1);
                    hi[1] = hi[1].max(i / v.w + 1);
                }
            }
            // Leave room for undercut and for shadowing close to the mask.
            let extra = if r.grow {
                v.w.max(v.d)
            } else {
                (depth * 0.12 / v.pitch[0].min(v.pitch[1])).ceil() as usize + 2
            };
            (
                lo.map(|n| n.saturating_sub(extra)),
                [(hi[0] + extra).min(v.w), (hi[1] + extra).min(v.d)],
            )
        };
        let (nx, ny) = (b[0] - a[0], b[1] - a[1]);
        let base = a[1] * v.w + a[0];
        let floors: Vec<_> = v
            .stacks
            .iter()
            .map(|s| s.iter().position(|&m| m == 0).unwrap_or(s.len()))
            .collect();
        for y in 0..ny {
            for &id in &v.ids[base + y * v.w..base + y * v.w + nx] {
                bottom = bottom.min(floors[id as usize]);
                ceiling = ceiling.max(v.stacks[id as usize].len());
            }
        }
        let extent = (depth / v.unit).ceil() as usize;
        let low = bottom.saturating_sub(if r.grow { 2 } else { extent + 2 });
        let top = ceiling - low + 1; // first air layer
        let nz = top + 2 + if r.grow { extent.min(max) + 2 } else { 0 };
        Self {
            uniform,
            a,
            b,
            top,
            low,
            nz,
        }
    }
    fn area(&self) -> usize {
        (self.b[0] - self.a[0] + 2) * (self.b[1] - self.a[1] + 2)
    }
}
impl Grid {
    fn new(v: &Volume, mask: &[bool], r: &Recipe, plan: Layout) -> Result<Self> {
        let Layout {
            uniform,
            a,
            b,
            low,
            top,
            nz,
        } = plan;
        let (nx, ny) = (b[0] - a[0], b[1] - a[1]);
        let base = a[1] * v.w + a[0];
        let stride = nx + 2;
        let area = plan.area();
        let size = area * nz;
        distance::bound(size, 52)?;
        let mut g = Self {
            loading: Vec::new(),
            uniform,
            stride,
            area,
            nx,
            ny,
            base,
            low,
            top,
            pitch: v.pitch,
            cells: vec![EDGE; size],
            allowed: vec![false; area],
            gas: vec![UNREACHED; size],
            open: Vec::new(),
            band: Vec::new(),
            seen: vec![false; size],
            width: vec![0.; size],
            progress: vec![0.; size],
            head: vec![0; area],
        };
        for y in 0..ny {
            if y % 128 == 0 {
                runtime::check()?;
            }
            for x in 0..nx {
                let i = base + y * v.w + x;
                let j = (y + 1) * stride + x + 1;
                let c = &v.stacks[v.ids[i] as usize];
                let active = mask.is_empty() || mask[i];
                g.allowed[j] = active || !r.grow;
                g.head[j] = c.len().saturating_sub(low);
                for z in 1..nz - 1 {
                    let m = c.get(low + z - 1).copied().unwrap_or(if active || r.grow {
                        0
                    } else {
                        MASK
                    });
                    g.cells[j + z * area] = m;
                }
            }
        }
        if r.loading > 0. && !mask.is_empty() {
            // Box-filter the open fraction in physical units, including masked
            // cells outside the transport band. Only O(W) temporary storage.
            let rx = (r.radius / v.pitch[0]).ceil() as usize;
            let ry = (r.radius / v.pitch[1]).ceil() as usize;
            let mut cols = vec![0usize; v.w];
            let mut ranges = vec![0usize; v.w + 1];
            let (mut bottom, mut end) = (a[1].saturating_sub(ry), a[1].saturating_sub(ry));
            g.loading = vec![1.; area];
            for y in a[1]..b[1] {
                runtime::check()?;
                while end < (y + ry + 1).min(v.d) {
                    for (i, n) in cols.iter_mut().enumerate() {
                        *n += mask[end * v.w + i] as usize;
                    }
                    end += 1;
                }
                while bottom < y.saturating_sub(ry) {
                    for (i, n) in cols.iter_mut().enumerate() {
                        *n -= mask[bottom * v.w + i] as usize;
                    }
                    bottom += 1;
                }
                for (x, &n) in cols.iter().enumerate() {
                    ranges[x + 1] = ranges[x] + n;
                }
                for x in a[0]..b[0] {
                    let (l, u) = (x.saturating_sub(rx), (x + rx + 1).min(v.w));
                    let fraction =
                        (ranges[u] - ranges[l]) as f32 / ((u - l) * (end - bottom)) as f32;
                    g.loading[(y - a[1] + 1) * stride + x - a[0] + 1] = 1. - r.loading * fraction;
                }
            }
        }
        Ok(g)
    }
    fn at_local(&self, w: usize, i: usize, z: usize) -> Option<usize> {
        let row = (i / w).checked_sub(self.base / w)?;
        let col = (i % w).checked_sub(self.base % w)?;
        if row >= self.ny || col >= self.nx || z < self.low {
            return None;
        }
        let k = (z - self.low + 1) * self.area + (row + 1) * self.stride + col + 1;
        (k < self.cells.len()).then_some(k)
    }
    fn neighbors(&self, k: usize) -> [usize; 6] {
        [
            k - 1,
            k + 1,
            k - self.stride,
            k + self.stride,
            k - self.area,
            k + self.area,
        ]
    }
    fn feed(&mut self, r: &Recipe) -> Result<()> {
        for k in self.open.drain(..) {
            self.gas[k] = UNREACHED;
        }
        for k in self.band.drain(..) {
            self.seen[k] = false;
        }
        let a = self.area;
        let roof = self.top * a;
        for j in 0..a {
            let k = roof + j;
            if self.cells[k] == 0 {
                self.gas[k] = 1.;
                self.open.push(k);
            }
        }
        // Flood from the gas reservoir. Closed pores receive no new film.
        let mut cursor = 0;
        while cursor < self.open.len() {
            if cursor % 65536 == 0 {
                runtime::check()?;
            }
            let k = self.open[cursor];
            cursor += 1;
            let mut border = false;
            for q in self.neighbors(k) {
                let m = self.cells[q];
                if m == 0 {
                    if q < roof && self.gas[q] < 0. {
                        self.gas[q] = 0.;
                        self.open.push(q);
                    }
                } else if (m as usize) < MATERIAL_CAP {
                    if r.grow {
                        border |= r.seed == 0 || m == r.seed;
                    } else if !self.seen[q] && r.rates[m as usize] > 0. {
                        self.seen[q] = true;
                        self.band.push(q);
                    }
                } else if m == GROWN {
                    border = true;
                }
            }
            if border && self.allowed[k % a] {
                self.seen[k] = true;
                self.band.push(k);
            }
        }
        self.diffuse(r)
    }
    fn diffuse(&mut self, r: &Recipe) -> Result<()> {
        let roof = self.top * self.area;
        if r.stick == 0. && r.loss == 0. && r.lip_gap == 0. {
            for &k in &self.open {
                self.gas[k] = 1.;
            }
            return Ok(());
        }
        // Local pore spans in physical units. Use the shorter transverse
        // dimension for trenches, including access through lateral slots.
        let [x, y, z] = self.pitch;
        for &k in &self.open {
            if k >= roof {
                continue;
            }
            self.width[k] = f32::INFINITY;
        }
        for (stride, u) in [(1, x), (self.stride, y)] {
            for &k in &self.open {
                if k >= roof || self.cells[k - stride] == 0 {
                    continue;
                }
                let mut end = k;
                while self.cells[end] == 0 {
                    end += stride;
                }
                if self.cells[k - stride] == EDGE && self.cells[end] == EDGE {
                    continue;
                }
                let width = (end - k) as f32 * u / stride as f32;
                for j in (k..end).step_by(stride) {
                    self.width[j] = self.width[j].min(width);
                }
            }
        }
        // For a lateral pocket the vertical clearance also limits transport.
        for &k in &self.open {
            if k >= roof || self.cells[k - self.area] == 0 {
                continue;
            }
            let mut end = k;
            while end < roof && self.cells[end] == 0 {
                end += self.area;
            }
            if end == roof {
                continue;
            }
            let span = (end - k) as f32 * z / self.area as f32;
            for q in (k..end).step_by(self.area) {
                self.width[q] = self.width[q].min(span);
            }
        }
        let loss = (3. * r.stick).sqrt();
        for &k in &self.open {
            if k >= roof {
                continue;
            }
            let [l, rt, b, t, down, up] = self.neighbors(k);
            let rates = [
                self.gas[l].max(self.gas[rt]),
                self.gas[b].max(self.gas[t]),
                self.gas[down].max(self.gas[up]),
            ];
            let alpha = -loss / self.width[k];
            self.gas[k] = if x == y && y == z {
                rates[0].max(rates[1]).max(rates[2]).max(0.) * (alpha * z).exp()
            } else {
                (0..3)
                    .map(|i| rates[i] * (alpha * self.pitch[i]).exp())
                    .fold(0., f32::max)
            };
        }
        if !r.high {
            return Ok(());
        }
        // Finite-volume reaction-diffusion relaxation. No flux through the
        // simulation border. Reactive walls are Robin sinks.
        let weights = [x, y, z].map(|u| 1. / (u * u));
        for pass in 0..24 {
            runtime::check()?;
            let mut err = 0f32;
            for idx in 0..self.open.len() {
                let k = self.open[if pass % 2 == 0 {
                    idx
                } else {
                    self.open.len() - 1 - idx
                }];
                if k >= roof {
                    continue;
                }
                let mut sum = 0.;
                let mut w = 0.;
                for (dir, q) in self.neighbors(k).into_iter().enumerate() {
                    let ax = dir / 2;
                    if self.gas[q] >= 0. {
                        w += weights[ax];
                        sum += weights[ax] * self.gas[q];
                    } else if self.cells[q] != EDGE && self.cells[q] != MASK {
                        w += 0.75 * r.stick / (self.pitch[ax] * self.width[k]);
                    }
                }
                let c = sum / w.max(1e-20);
                err = err.max((c - self.gas[k]).abs());
                self.gas[k] = c;
            }
            if err < 0.0001 {
                break;
            }
        }
        Ok(())
    }
}
const GROWN: u8 = 252;
// Direct characteristic tracing with voxel-exact face crossings. Travel
// times are measured along Z. A grazing side impact can reflect once.
impl Grid {
    fn ray(
        &self,
        j: usize,
        dir: [f32; 2],
        shift: [f32; 2],
        r: &Recipe,
        hits: &mut Vec<(u32, f32)>,
    ) {
        let mut ray = [
            dir[0] * self.pitch[2] / self.pitch[0],
            dir[1] * self.pitch[2] / self.pitch[1],
        ];
        let step = ray.map(|q| 1. / q.abs());
        let mut next = [shift[0] * step[0], shift[1] * step[1]];
        let mut amp = 1. / r.rays.len() as f32;
        let mut k = j + self.top * self.area;
        let mut bounce = false;
        let mut t = 0.;
        let mut axis = 2;
        let mut guard = 0usize;
        loop {
            guard += 1;
            if guard > 8 * (self.top + self.nx + self.ny) {
                break;
            }
            let q = if axis == 2 {
                // Move through an entire clear vertical interval up to the
                // next side crossing or the highest solid in this column.
                let clear = (k / self.area).saturating_sub(self.head[k % self.area] + 1);
                let jump = clear.min((next[0].min(next[1]).ceil() - t) as usize);
                if jump > 0 {
                    k -= jump * self.area;
                    t += jump as f32;
                    axis = usize::from(next[1] < next[0]);
                    if next[axis] < t {
                        continue;
                    }
                    axis = 2;
                }
                k - self.area
            } else {
                let offset = if axis == 0 { 1 } else { self.stride };
                if ray[axis] < 0. {
                    k - offset
                } else {
                    k + offset
                }
            };
            let m = self.cells[q];
            if m != 0 {
                if m == MASK {
                    return;
                }
                if m == EDGE {
                    if axis == 2 {
                        return;
                    }
                    ray[axis] *= -1.;
                } else {
                    let reflected = if axis == 2 || bounce { 0. } else { r.reflect };
                    // Convert the projected area carried by one incoming ray
                    // to normal flux per exposed face.
                    let ratio = if axis == 2 {
                        1.
                    } else {
                        self.pitch[axis] / self.pitch[2]
                    };
                    hits.push((
                        if r.grow { k as u32 } else { q as u32 },
                        amp * ratio * (1. - reflected),
                    ));
                    if reflected == 0. {
                        return;
                    }
                    ray[axis] *= -1.;
                    amp *= reflected;
                    bounce = true;
                }
            } else {
                k = q;
            }
            if axis == 2 {
                t += 1.;
            } else {
                next[axis] += step[axis];
            }
            axis = usize::from(next[1] < next[0]);
            if next[axis] >= t {
                axis = 2;
            }
        }
    }
    fn flux(&self, r: &Recipe, f: &mut [f32], round: usize) -> Result<()> {
        if r.rays.is_empty() {
            return Ok(());
        }
        for &k in &self.band {
            f[k] = 0.;
        }
        // Cranley-Patterson shifts de-correlate successive time slices.
        // Four rotated copies keep a centred hole symmetric.
        let offsets: Vec<_> = (0..r.rays.len())
            .map(|i| {
                let n = (round + 1) as f32 + (i / 4) as f32 * 0.731;
                let a = 0.02 + 0.96 * (n * 0.7548777).fract();
                let b = 0.02 + 0.96 * (n * 0.5698403).fract();
                if i % 2 == 0 {
                    [a, b]
                } else {
                    [b, a]
                }
            })
            .collect();
        // Collect sparse hits in fixed order so thread count does not change
        // roundoff at the next interface crossing.
        if self.uniform {
            let j = self.stride + 1;
            f[j + (self.top - usize::from(!r.grow)) * self.area] = 1.;
            return Ok(());
        }
        let trace = |j: usize, hits: &mut Vec<(u32, f32)>| {
            if self.cells[j + self.top * self.area] != 0 {
                return;
            }
            if self.head[j] + 1 == self.top {
                let q = j + (self.top - usize::from(!r.grow)) * self.area;
                hits.push((q as u32, 1.));
            } else {
                for (&d, &offset) in r.rays.iter().zip(&offsets) {
                    self.ray(j, d, offset, r, hits);
                }
            }
        };
        for start in (0..self.area).step_by(32768) {
            runtime::check()?;
            let end = (start + 32768).min(self.area);
            let hit_rows: Vec<_> = (start..end)
                .into_par_iter()
                .chunks(256)
                .map(|rows| {
                    let mut hits = Vec::with_capacity(rows.len());
                    for j in rows {
                        trace(j, &mut hits);
                    }
                    hits
                })
                .collect();
            for row in hit_rows {
                for (k, amount) in row {
                    f[k as usize] += amount;
                }
            }
        }
        Ok(())
    }
    fn speed(&self, k: usize, r: &Recipe, flux: &[f32], ion: &[f32; MATERIAL_CAP]) -> f32 {
        let mut gradient = [0f32; 3];
        let mut c = if r.grow { self.gas[k] } else { 0. };
        let mut upward = false;
        let mut horizontal = false;
        for (side, q) in self.neighbors(k).into_iter().enumerate() {
            let m = self.cells[q];
            if r.grow {
                if m != GROWN
                    && (m == 0 || m as usize >= MATERIAL_CAP || r.seed != 0 && m != r.seed)
                {
                    continue;
                }
                upward |= side == 4;
            } else {
                if self.gas[q] < 0. {
                    continue;
                }
                upward |= side == 5;
                c = c.max(self.gas[q]);
            }
            horizontal |= side < 4;
            // Opposed CVD films advance into a narrowing opening from
            // both sides. Two faces on the same axis share the last cell.
            if r.mode == Mode::Cvd {
                gradient[side / 2] += 1. / self.pitch[side / 2];
            } else {
                gradient[side / 2] = 1. / self.pitch[side / 2];
            }
        }
        if r.loss > 0. && k / self.area < self.top {
            let depth = (self.top - k / self.area) as f32 * self.pitch[2];
            c *= (-r.loss * depth / self.width[k].max(self.pitch[2])).exp();
        }
        if r.grow && horizontal && (r.wall != 1. || r.lip_gap > 0.) {
            let depth = self.top.saturating_sub(k / self.area) as f32 * self.pitch[2];
            let width = self.width[k].max(self.pitch[2]);
            let lip = r.lip_gap * (-depth / width).exp() * (1. - width / 50.).max(0.);
            for g in &mut gradient[..2] {
                *g *= r.wall * (1. + lip);
            }
        }
        // ALD, metal and wet fronts already account for diagonal travel in the
        // distance increment between sites. Counting two exposed faces as
        // another sqrt(2) speed-up makes corners outrun the flat surface.
        let normal = if matches!(r.mode, Mode::Wet | Mode::Ald | Mode::Metal) {
            gradient.into_iter().fold(0., f32::max)
        } else {
            gradient.iter().map(|x| x * x).sum::<f32>().sqrt()
        };
        let axial = if upward {
            1. / self.pitch[2]
        } else if horizontal {
            gradient[0].max(gradient[1])
        } else {
            0.
        };
        match r.mode {
            Mode::Dry => {
                let m = self.cells[k] as usize;
                let ions = flux[k] * ion[m];
                let neutrals = c * r.neutral;
                // Steady protection coverage from deposition and ion removal.
                let protection = r.pass * neutrals / (0.03 + ions + r.pass * neutrals);
                let ref_free = (1.03 + r.pass) / 1.03;
                let physical = ions * (0.22 + 0.78 * neutrals);
                let boundary = if horizontal && r.stop > 0 && self.cells[k - self.area] == r.stop {
                    r.notch
                } else {
                    0.
                };
                let [bow, neck, taper, span] = r.profile;
                let lateral = if horizontal && bow + neck + taper > 0. {
                    let d = (self.top.saturating_sub(1 + k / self.area) as f32 * self.pitch[2]
                        / span)
                        .clamp(0., 1.);
                    let side = (r.chemical + bow * 4. * d * (1. - d))
                        * (1. - neck * (-10. * d).exp())
                        * (1. - taper * d);
                    if upward {
                        (r.chemical + side) * 0.5
                    } else {
                        side
                    }
                } else {
                    r.chemical
                };
                let chemical = (lateral + boundary) * neutrals;
                let mut speed = r.rates[m]
                    * ref_free
                    * (1. - protection)
                    * (physical * axial + chemical * normal)
                    / (1. + r.chemical);
                if !self.loading.is_empty() {
                    speed *= self.loading[k % self.area];
                }
                if r.rim_clear > 0. && horizontal && upward {
                    speed *= 1. + r.rim_clear;
                }
                if r.shield > 0. {
                    let under = self.cells[k - self.area];
                    if under > 0 && (under as usize) < MATERIAL_CAP && under != self.cells[k] {
                        speed *= 1. - r.shield;
                    }
                }
                speed
            }
            Mode::Wet => {
                let boundary = r.interface > 0.
                    && self.neighbors(k).iter().any(|&q| {
                        let m = self.cells[q];
                        m > 0 && (m as usize) < MATERIAL_CAP && m != self.cells[k]
                    });
                r.rates[self.cells[k] as usize]
                    * c
                    * normal
                    * if boundary { 1. + r.interface } else { 1. }
            }
            Mode::Ald => -(-r.dose * c).exp_m1() * normal,
            Mode::Cvd => {
                let depth = (self.top - k / self.area) as f32 * self.pitch[2];
                let rim = if horizontal && r.lip > 0. {
                    r.lip * (-depth / self.width[k].max(self.pitch[2])).exp()
                } else {
                    0.
                };
                (1. + rim) * c * normal
            }
            Mode::Pvd => {
                (flux[k] * (1. - r.stick) * axial + r.stick * c * normal) * (1. - r.sputter)
            }
            Mode::Metal => {
                let depth = (self.top - k / self.area) as f32 * self.pitch[2];
                let boost = if upward {
                    r.enhancement * depth / (depth + self.width[k].max(self.pitch[2]))
                } else {
                    0.
                };
                (1. + boost) * c * normal
            }
        }
    }
    fn initial_distance(&self, r: &Recipe) -> Result<Vec<f32>> {
        if self.uniform || !r.mode.uses_distance() {
            return Ok(vec![]);
        }
        let mut field: Vec<f32> = self
            .cells
            .iter()
            .enumerate()
            .map(|(k, &m)| {
                // Closed voids and non-seed surfaces are not sources.
                if (r.grow && (1..MATERIAL_CAP as u8).contains(&m) && (r.seed == 0 || r.seed == m))
                    || (!r.grow && self.gas[k] >= 0.)
                {
                    0.
                } else {
                    f32::INFINITY
                }
            })
            .collect();
        let [x, y, z] = self.pitch;
        let nz = field.len() / self.area;
        // edt takes (row count, plane count, contiguous length).
        distance::edt(&mut field, [self.ny + 2, nz, self.stride], [y, z, x], false)?;
        for v in &mut field {
            *v = v.sqrt();
        }
        Ok(field)
    }
    // A partially removed overlayer still shields the next film. Its
    // remaining time cannot be transferred as a distance in another material.
    fn next_rate_ratio(&self, k: usize, r: &Recipe) -> f32 {
        let below = self.cells[k - self.area] as usize;
        if below < MATERIAL_CAP && r.rates[below] > 0. {
            r.rates[below] / r.rates[self.cells[k] as usize]
        } else {
            1.
        }
    }

    fn evolve(
        &mut self,
        v: &Volume,
        s: &Step,
        r: &Recipe,
        total: f32,
        carry: Option<&Carry>,
    ) -> Result<(Carry, usize, Option<f32>)> {
        let mut ion = [0.; MATERIAL_CAP];
        for (m, i) in ion.iter_mut().enumerate() {
            let threshold = s
                .param("thresholdEv", v.materials.reaction(m as u8).threshold)
                .sqrt();
            *i = s.param("ionFlux", 1.) * (s.param("ionEv", 150.).sqrt() - threshold).max(0.)
                / (150f32.sqrt() - law(m as u8).threshold.sqrt());
        }
        let mut initial_offset = 0f32;
        if let Some(prev) = carry.filter(|p| p.mat == s.mat && p.grow == r.grow) {
            for &(i, z, f) in &prev.cells {
                initial_offset = initial_offset.max(f);
                if prev.uniform && !self.uniform {
                    for y in 0..self.ny {
                        for x in 0..self.nx {
                            if let Some(k) = self.at_local(v.w, self.base + y * v.w + x, z as usize)
                            {
                                self.progress[k] = f;
                            }
                        }
                    }
                } else if let Some(k) = self.at_local(v.w, i as usize, z as usize) {
                    self.progress[k] = f;
                }
            }
        }
        // The signed offset evolves only in the exposed band.
        let mut distance = Vec::new();
        let cvd = r.mode == Mode::Cvd;
        let pitch = self.pitch.into_iter().fold(0., f32::max);
        let max_speed = (r.wall * (1. + r.lip_gap)).max(1.) * (1. + r.lip);
        let multiple_rates = r.rates.iter().filter(|&&v| v > 0.).count() > 1;
        let mut flux = vec![
            0.;
            if r.rays.is_empty() {
                0
            } else {
                self.cells.len()
            }
        ];
        let mut speed = vec![];
        let mut elapsed = 0f64;
        let total = f64::from(total);
        let mut rounds = 0;
        let mut changed = vec![];
        let mut sealed = None;
        let mut prev_open = 0;
        let mut removed = 0;
        let mut prev_top = self.top;
        let mut first = true;
        loop {
            if self.uniform && !r.grow {
                self.top = self.head[self.stride + 1] + 1;
            }
            self.feed(r)?;
            if first {
                distance = self.initial_distance(r)?;
            }
            if r.grow && !first && sealed.is_none() {
                let added = (self.top - prev_top) * self.nx * self.ny;
                if self.open.len() + removed < prev_open + added {
                    sealed = Some(elapsed as f32);
                }
            }
            prev_top = self.top;
            prev_open = self.open.len();
            first = false;
            if elapsed >= total - 1e-6 || self.band.is_empty() {
                break;
            }
            self.flux(r, &mut flux, rounds)?;
            speed.resize(self.band.len(), 0.);
            let rate = |k: usize| self.speed(k, r, &flux, &ion);
            if speed.len() > 8192 {
                speed
                    .par_iter_mut()
                    .zip(&self.band)
                    .for_each(|(v, &k)| *v = rate(k));
            } else {
                for (x, &k) in speed.iter_mut().zip(&self.band) {
                    *x = rate(k);
                }
            }
            let peak = speed.iter().copied().fold(0., f32::max);
            if peak <= 1e-10 {
                break;
            }
            // Long exposures can exceed 20,000 updates. Accumulate time in
            // double precision and retain the same local CFL step throughout.
            let curved = !distance.is_empty();
            let mut dt = ((total - elapsed) as f32).min(if r.high || (curved && !cvd) {
                0.5 / peak
            } else {
                1. / peak
            });
            if multiple_rates {
                for (&k, &rate) in self.band.iter().zip(&speed) {
                    // Let different columns cross their interfaces in the
                    // same update. Limit excess time to less than half a
                    // cell in the next film, so no interface can be skipped.
                    let ratio = self.next_rate_ratio(k, r);
                    if rate > 0. && ratio != 1. {
                        dt = dt.min((1. - self.progress[k] + 0.49 / ratio) / rate);
                    }
                }
            }
            if elapsed + f64::from(dt) == elapsed {
                return Err("반응 속도에 비해 시간 간격이 너무 작습니다".into());
            }
            elapsed += f64::from(dt);
            rounds += 1;
            changed.clear();
            for (&k, &rate) in self.band.iter().zip(&speed) {
                if rate <= 0. {
                    continue;
                }
                let mut f = self.progress[k] + rate * dt;
                // CVD can receive flux from several walls during closure.
                // The leading edge cannot outrun free-space growth at full
                // supply, even where different faces meet on a staircase.
                if curved && cvd {
                    let reach = elapsed as f32 * max_speed + initial_offset * pitch;
                    f = f.min((1. + (reach - distance[k]) / pitch).max(-0.5));
                }
                let ratio = if multiple_rates {
                    self.next_rate_ratio(k, r)
                } else {
                    1.
                };
                let threshold = if ratio != 1. { 1. } else { 0.5 };
                if f >= threshold - 1e-6 {
                    // Initialize all newly exposed sites before any face
                    // transfers its residual. Existing fronts keep their dose.
                    if curved {
                        for q in self.neighbors(k) {
                            let m = self.cells[q] as usize;
                            if !self.seen[q]
                                && (if r.grow {
                                    m == 0
                                } else {
                                    m < MATERIAL_CAP && r.rates[m] > 0.
                                })
                            {
                                self.progress[q] = -0.5;
                            }
                        }
                    }
                    changed.push((k, f - 1., ratio));
                    self.progress[k] = 0.;
                    self.cells[k] = if r.grow { GROWN } else { 0 };
                } else {
                    self.progress[k] = f;
                }
            }
            removed = changed.len();
            for &(k, remainder, ratio) in &changed {
                let j = k % self.area;
                let z = k / self.area;
                if r.grow {
                    self.head[j] = self.head[j].max(z);
                    self.top = self.top.max(z + 1);
                    if (self.top + 2) * self.area > self.cells.len() {
                        return Err("물리 증착 높이 한도 초과 · 격자 높이를 늘리세요".into());
                    }
                } else if z == self.head[j] {
                    while self.head[j] > 0 && self.cells[j + self.head[j] * self.area] == 0 {
                        self.head[j] -= 1;
                    }
                }
                // Transfer signed subcell offsets to the next material front.
                let vertical = if r.grow { k + self.area } else { k - self.area };
                for q in self.neighbors(k) {
                    if self.seen[q] || (!curved && self.progress[q] != 0.) {
                        continue;
                    }
                    let m = self.cells[q];
                    if (r.grow && m == 0)
                        || (!r.grow
                            && m != 0
                            && (m as usize) < MATERIAL_CAP
                            && r.rates[m as usize] > 0.)
                    {
                        if q != vertical && matches!(r.mode, Mode::Dry | Mode::Pvd) {
                            continue;
                        }
                        let delta = if !curved {
                            0.
                        } else {
                            let axis = if k.abs_diff(q) == self.area {
                                2
                            } else {
                                usize::from(k.abs_diff(q) != 1)
                            };
                            let d = distance[q] - distance[k];
                            // A shorter step occurs at curved corners. A non-
                            // increasing distance signals a second, blocked
                            // front. In that case keep the local face pitch.
                            if d > 0. {
                                (1. - d / self.pitch[axis]).clamp(0., if cvd { 0.5 } else { 1. })
                            } else {
                                0.
                            }
                        };
                        // Only the unused time crosses a vertical material
                        // boundary. Convert it to progress at the new rate.
                        let offset = if q == vertical && ratio != 1. {
                            remainder.max(0.) * ratio
                        } else {
                            remainder + delta
                        }
                        .clamp(-0.5, 0.49999);
                        // When several faces arrive together, the earliest
                        // arrival wins, independent of traversal order.
                        self.progress[q] = if curved {
                            self.progress[q].max(offset)
                        } else {
                            offset
                        };
                    }
                }
            }
        }
        let mut next = Carry {
            uniform: self.uniform,
            grow: r.grow,
            mat: s.mat,
            cells: vec![],
        };
        for &k in &self.band {
            let f = self.progress[k];
            if f.abs() < 1e-6 {
                continue;
            }
            let j = k % self.area;
            let i = self.base + (j / self.stride - 1) * v.w + j % self.stride - 1;
            next.cells
                .push((i as u32, (self.low + k / self.area - 1) as u32, f));
        }
        Ok((next, rounds, sealed))
    }
    fn save(&self, v: &mut Volume, mat: u8, max: usize, mask: &[bool]) -> Result<()> {
        let mut table = HashMap::new();
        let mut bytes = 0;
        let mut copy = HashMap::new();
        let original = v.ids[0] as usize;
        for (i, id) in v.ids.iter_mut().enumerate() {
            if i % 8192 == 0 {
                runtime::check()?;
            }
            let src = &v.stacks[*id as usize];
            if let Some(k) = self.at_local(v.w, i, self.low) {
                let mut col = src[..self.low.min(src.len())].to_vec();
                for z in 0..self.top - 1 {
                    let m = self.cells[k + z * self.area];
                    col.push(match m {
                        MASK => 0,
                        GROWN => mat,
                        _ => m,
                    });
                }
                trim(&mut col);
                if col.len() > max {
                    return Err("물리 공정 높이 한도 초과".into());
                }
                *id = intern(&mut table, &col, &mut bytes)?;
                if self.uniform {
                    break;
                }
            } else if let Some(&key) = copy.get(id) {
                *id = key;
            } else {
                let key = intern(&mut table, src, &mut bytes)?;
                copy.insert(*id, key);
                *id = key;
            }
        }
        if self.uniform && !mask.is_empty() {
            let old = intern(&mut table, &v.stacks[original], &mut bytes)?;
            for (id, &active) in v.ids.iter_mut().zip(mask) {
                *id = if active { 0 } else { old };
            }
        } else if self.uniform {
            v.ids.fill(0);
        }
        v.stacks = unpack(table);
        Ok(())
    }
}
// Shortest exact repeating block of at least three cells, or the full span.
fn period(n: usize, equal: impl Fn(usize, usize) -> bool) -> usize {
    let mut prefix = vec![0; n];
    for i in 1..n {
        let mut a = prefix[i - 1];
        while a > 0 && !equal(i, a) {
            a = prefix[a - 1];
        }
        if equal(i, a) {
            a += 1
        }
        prefix[i] = a;
    }
    let k = n - prefix[n - 1];
    if k >= 3 && n.is_multiple_of(k) {
        k
    } else {
        n
    }
}
impl Volume {
    // Only fold exact repeats in a flat, solid input. A masked rim that stays
    // solid separates every pair of tiles throughout a removal-only process.
    fn repeat_etch(&mut self, s: &Step, mask: &[bool], max: usize) -> Result<bool> {
        let (w, d) = (self.w, self.d);
        if mask.is_empty()
            || s.param("loadingPct", 0.) > 0.
            || self.carry.as_ref().is_some_and(|c| !c.cells.is_empty())
            || self
                .stacks
                .iter()
                .any(|s| s.len() != self.stacks[0].len() || s.contains(&0))
            || w * d < 256
        {
            return Ok(false);
        }
        let h = period(d, |a, b| {
            mask[a * w..(a + 1) * w] == mask[b * w..(b + 1) * w]
                && self.ids[a * w..(a + 1) * w] == self.ids[b * w..(b + 1) * w]
        });
        let l = period(w, |a, b| {
            (0..h).all(|y| {
                mask[y * w + a] == mask[y * w + b] && self.ids[y * w + a] == self.ids[y * w + b]
            })
        });
        if l == w && h == d {
            return Ok(false);
        }
        let rim = |x: usize, y: usize| {
            (l < w && (x == 0 || x + 1 == l)) || (h < d && (y == 0 || y + 1 == h))
        };
        let mut pattern = Vec::with_capacity(l * h);
        for y in 0..h {
            for x in 0..l {
                if rim(x, y) && mask[y * w + x] {
                    return Ok(false);
                }
                pattern.push(mask[y * w + x]);
            }
        }
        let mut tile = Volume {
            w: l,
            d: h,
            ids: self
                .ids
                .chunks_exact(w)
                .take(h)
                .flat_map(|r| r[..l].iter().copied())
                .collect(),
            stacks: self.stacks.clone(),
            materials: self.materials.clone(),
            unit: self.unit,
            pitch: self.pitch,
            origin: self.origin,
            peak: self.peak,
            seal_nm: None,
            carry: None,
            physics_note: String::new(),
        };
        tile.solve_surface(s, &pattern, max)?;
        for y in 0..h {
            for x in 0..l {
                if rim(x, y) && tile.col(x, y) != self.col(x, y) {
                    return Ok(false);
                }
            }
        }
        let count = w / l * (d / h);
        let mut next = Carry {
            mat: s.mat,
            ..Default::default()
        };
        if let Some(c) = &tile.carry {
            let n = c.cells.len() * count;
            if n > 20_000_000 {
                return Ok(false);
            }
            next.cells.reserve(n);
            if n > 0 {
                for y in (0..d).step_by(h) {
                    runtime::check()?;
                    for x in (0..w).step_by(l) {
                        for &(j, z, f) in &c.cells {
                            let k = j as usize;
                            next.cells
                                .push((((y + k / l) * w + x + k % l) as u32, z, f));
                        }
                    }
                }
            }
        }
        runtime::check()?;
        self.ids.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let start = (y % h) * l;
            for part in row.chunks_exact_mut(l) {
                part.copy_from_slice(&tile.ids[start..start + l]);
            }
        });
        self.stacks = tile.stacks;
        self.carry = Some(Arc::new(next));
        self.physics_note = format!("{} · 동일 셀 {count}개", tile.physics_note);
        Ok(true)
    }
}

impl Volume {
    pub(super) fn physical(&mut self, s: &Step, mask: &[bool], max: usize) -> Result<()> {
        if !mask.is_empty() && !mask.iter().any(|&v| v) {
            return Ok(());
        }
        if !s.nominal().is_finite() {
            return Err("공정 시간과 반응 속도를 확인하세요".into());
        }
        if matches!(s.op.as_str(), "etch" | "multi" | "hole") && self.repeat_etch(s, mask, max)? {
            return Ok(());
        }
        self.solve_surface(s, mask, max)
    }
    fn solve_surface(&mut self, s: &Step, mask: &[bool], max: usize) -> Result<()> {
        let mode = match s.op.as_str() {
            "etch" | "hole" | "multi" => Mode::Dry,
            "wet" | "release" => Mode::Wet,
            "ald" | "coat" | "spacer" => Mode::Ald,
            "cvd" => Mode::Cvd,
            "pvd" => Mode::Pvd,
            "metal" => Mode::Metal,
            _ => {
                self.carry = None;
                return self.mechanical(s, mask, max);
            }
        };
        let r = Recipe::make(s, mode);
        if (!r.grow || r.seed != 0) && self.carry.as_ref().is_none_or(|c| c.cells.is_empty()) {
            let exposed = self.exposed_set()?;
            let reacts = if r.grow {
                exposed & (1 << r.seed) != 0
            } else {
                r.rates
                    .iter()
                    .enumerate()
                    .any(|(m, &rate)| rate > 0. && exposed & (1 << m) != 0)
            };
            if !reacts {
                self.carry = None;
                self.physics_note = "반응 가능한 노출면 없음".into();
                return Ok(());
            }
        }
        let total = if s.op == "multi" {
            s.time_s() / 60.
        } else {
            s.nominal()
        };
        let depth = if r.grow {
            total * (1. + r.enhancement).max(2.)
        } else {
            total
                * r.rates.iter().copied().fold(0., f32::max)
                * if r.mode == Mode::Dry {
                    (s.param("ionFlux", 1.) * s.param("neutralFlux", 1.).max(1.) * 4.).max(2.)
                } else {
                    1. + r.interface
                }
        };
        if !depth.is_finite() {
            return Err("공정 깊이를 표현할 수 없습니다".into());
        }
        if total == 0. {
            return Ok(());
        }
        // For very large rates, the reachable part of the grid is still
        // bounded by the die, including any lateral mask padding.
        let depth = depth.min(
            (max as f32 * self.unit)
                .max(10. * self.w.max(self.d) as f32 * self.pitch[0].max(self.pitch[1])),
        );
        self.transport(s, mask, &r, depth, total, max)?;
        if s.op == "spacer" {
            let mut etch = s.clone();
            etch.op = "etch".into();
            etch.params.insert(
                "timeSec".into(),
                s.nm * s.param("clearPct", 110.) * 0.01 * 60. / self.materials.reaction(s.mat).rate,
            );
            let first = self.physics_note.clone();
            self.physical(&etch.with_reaction(&self.materials), mask, max)?;
            self.physics_note = format!("증착 {first} · 식각 {}", self.physics_note);
        }
        Ok(())
    }
    fn transport(
        &mut self,
        s: &Step,
        mask: &[bool],
        r: &Recipe,
        depth: f32,
        total: f32,
        max: usize,
    ) -> Result<()> {
        if !mask.is_empty() && !mask.iter().any(|&bit| bit) {
            self.carry = None;
            return Ok(());
        }
        let mask = if r.loading == 0. && mask.iter().all(|&bit| bit) {
            &[]
        } else {
            mask
        };
        // On a solid plane every active growth site sees the reservoir
        // directly. PVD is excluded because neighbouring rays can reflect.
        let planar = r.grow
            && r.rays.is_empty()
            && !mask.is_empty()
            && self
                .carry
                .as_ref()
                .is_none_or(|c| c.uniform || c.cells.is_empty())
            && self.ids.iter().all(|&id| id == self.ids[0])
            && !self.stacks[self.ids[0] as usize].contains(&0);
        let input = if planar { &[] } else { mask };
        let plan = Layout::measure(self, input, r, depth, max);
        let capacity = distance::capacity(52) / plan.nz;
        // Extruded trenches need just one cross section, even when the
        // whole volume would fit. Keep the full stencil for iterative
        // relaxation and all ray tracing, including reflected rays.
        let extruded = !plan.uniform
            && !r.high
            && r.rays.is_empty()
            && self.section_size(mask, true) != [self.w, self.d];
        if plan.area() > capacity || extruded {
            let reach = depth.max(if r.loading > 0. { r.radius } else { 0. });
            return self.split_field(mask, capacity, reach, r.rays.is_empty(), |v, bits| {
                v.transport(s, bits, r, depth, total, max)
            });
        }
        let mut g = Grid::new(self, input, r, plan)?;
        let (mut carry, n, sealed) = g.evolve(self, s, r, total, self.carry.as_deref())?;
        g.save(self, s.mat, max, mask)?;
        if planar {
            carry.uniform = false;
            if let Some(&(_, z, f)) = carry.cells.first() {
                carry.cells = mask
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &bit)| bit.then_some((i as u32, z, f)))
                    .collect();
            }
        }
        self.carry = Some(Arc::new(carry));
        self.seal_nm = sealed;
        self.physics_note = if s.op == "multi" {
            format!("표면 갱신 {n}회 · {}초", s.time_s())
        } else {
            format!(
                "표면 갱신 {n}회 · {} nm 기준",
                (total * 100.).round() / 100.
            )
        };
        Ok(())
    }
}

#[test]
fn distance_axes_match_padded_storage() {
    let p: Project = serde_json::from_str(include_str!("../examples/Physics-Etch.json")).unwrap();
    let mut engine = Engine::default();
    let v = engine.run(&p, 0).unwrap();
    let mut recipe = Recipe::make(&Step::new("ald", 2, 2., -1), Mode::Ald);
    recipe.high = true;
    let mask = vec![true; v.w * v.d];
    let plan = Layout::measure(&v, &mask, &recipe, 3., 50);
    let mut g = Grid::new(&v, &mask, &recipe, plan).unwrap();
    g.pitch = [0.5, 1., 2.];
    g.cells.fill(0);
    let origin = g.area + g.stride + 1;
    g.cells[origin] = 1;
    let d = g.initial_distance(&recipe).unwrap();
    assert_eq!(d[origin + 1], 0.5);
    assert_eq!(d[origin + g.stride], 1.);
    assert_eq!(d[origin + g.area], 2.);
    assert_eq!(d[origin + 2 + 2 * g.stride + g.area], 3.);
}
#[test]
fn repeating_etch_matches_whole_field() {
    let p: Project = serde_json::from_str(include_str!("../examples/Physics-Etch.json")).unwrap();
    let mut e = Engine::default();
    let v = e.run(&p, 2).unwrap();
    let mut mask = vec![false; v.w * v.d];
    for (i, a) in mask.iter_mut().enumerate() {
        *a = (6..16).contains(&(i % 22)) && (9..19).contains(&(i / v.w % 28));
    }
    let s = &p.steps[3];
    let mut tile = (*v).clone();
    let mut full = tile.clone();
    let t = std::time::Instant::now();
    tile.physical(s, &mask, 800).unwrap();
    let t1 = t.elapsed();
    assert!(tile.physics_note.contains("동일 셀 12개"));
    full.solve_surface(s, &mask, 800).unwrap();
    println!("tile {t1:?} full {:?}", t.elapsed() - t1);
    for i in 0..mask.len() {
        assert_eq!(tile.col(i % v.w, i / v.w), full.col(i % v.w, i / v.w));
    }
    let progress = |v: &Volume| {
        let mut c = v.carry.as_ref().unwrap().cells.clone();
        c.sort_by_key(|&(i, z, _)| (i, z));
        c
    };
    assert_eq!(progress(&tile), progress(&full));
    mask[0] = true;
    assert!(!(*v).clone().repeat_etch(s, &mask, 800).unwrap());
}

#[test]
fn repeating_mixed_stack_matches_full() {
    let p: Project = serde_json::from_str(include_str!("../examples/Physics-Etch.json")).unwrap();
    let mut tile = (*Engine::default().run(&p, 2).unwrap()).clone();
    let mut other = tile.stacks[0].clone();
    other[0] = 3;
    tile.stacks.push(other);
    let mut mask = vec![false; tile.ids.len()];
    for (i, id) in tile.ids.iter_mut().enumerate() {
        *id = u32::from(i % 22 < 8);
        mask[i] = (6..16).contains(&(i % 22)) && (9..19).contains(&(i / tile.w % 28));
    }
    let mut full = tile.clone();
    let s = &p.steps[3];
    assert!(tile.repeat_etch(s, &mask, 800).unwrap());
    full.solve_surface(s, &mask, 800).unwrap();
    for j in 0..mask.len() {
        assert_eq!(
            tile.col(j % tile.w, j / tile.w),
            full.col(j % tile.w, j / tile.w)
        );
    }
}

#[test]
fn extruded_trench_matches_full_transport_including_fractional_progress() {
    let mut input = Volume::new(&Die {
        w: 31,
        d: 9,
        unit: 0.5,
        ..Default::default()
    });
    input.stacks = vec![vec![1; 30], vec![1; 11]];
    for row in input.ids.chunks_mut(input.w) {
        row[8..21].fill(1);
    }
    for (op, mat, mode) in [
        ("ald", 2, Mode::Ald),
        ("cvd", 2, Mode::Cvd),
        ("wet", 1, Mode::Wet),
    ] {
        let mut s = Step::new(op, mat, 2.5, -1);
        s.params.insert("physics".into(), 1.);
        let r = Recipe::make(&s, mode);
        let mut section = input.clone();
        section.transport(&s, &[], &r, 5., 2.5, 100).unwrap();
        let mut full = input.clone();
        let plan = Layout::measure(&full, &[], &r, 5., 100);
        let mut g = Grid::new(&full, &[], &r, plan).unwrap();
        let (mut carry, _, seal) = g.evolve(&full, &s, &r, 2.5, None).unwrap();
        g.save(&mut full, mat, 100, &[]).unwrap();
        assert_eq!(section.seal_nm, seal);
        for i in 0..input.ids.len() {
            assert_eq!(
                section.col(i % input.w, i / input.w),
                full.col(i % input.w, i / input.w),
                "{op} {i}"
            );
        }
        let mut actual = section.carry.unwrap().cells.clone();
        carry.cells.sort_by_key(|&(i, z, _)| (i, z));
        actual.sort_by_key(|&(i, z, _)| (i, z));
        assert!(actual == carry.cells, "{op} carry mismatch");
    }
}
