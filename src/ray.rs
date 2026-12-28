// Orthographic front-to-back voxel traversal for fragmented or transparent stacks.
use super::*;
pub(super) fn trace(
    v: &Volume,
    mesh: &Mesh,
    p: Projection,
    w: usize,
    h: usize,
    high: bool,
    clips: [[f32; 4]; 2],
) -> (ColorImage, Frame) {
    let mut img = ColorImage::new([w, h], Color32::from_rgb(246, 248, 252));
    let mut pixels = vec![Pixel::default(); w * h];
    let dir: V = std::array::from_fn(|i| {
        if p.eye[i].abs() < 1e-6 {
            0.
        } else {
            -p.eye[i] / p.stretch[i]
        }
    });
    let inc = dir.map(|d| if d > 0. { 1isize } else { -1 });
    let step = dir.map(|d| 1. / d.abs());
    let shade = [0.84, 0.78, 0.96, 0.88, 0.65, 1.12];
    // Jump through uniform 16x16 blocks of equal stack IDs when possible.
    let bw = v.w.div_ceil(16);
    let tiles: Vec<_> = (0..bw * v.d.div_ceil(16))
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % bw * 16, i / bw * 16);
            let id = v.ids[y * v.w + x];
            (y..(y + 16).min(v.d)).all(|j| {
                v.ids[j * v.w + x..j * v.w + (x + 16).min(v.w)]
                    .iter()
                    .all(|&k| k == id)
            })
        })
        .collect();
    let lo = mesh.lo;
    let hi = mesh.hi;
    pixels
        .par_chunks_mut(w)
        .zip(img.pixels.par_chunks_mut(w))
        .enumerate()
        .for_each(|(y, (row, line))| {
            for (x, pix) in row.iter_mut().enumerate() {
                let o = p.inverse(x as f32 + 0.5, y as f32 + 0.5, 0.01);
                let (mut t, mut far, mut axis) = (f32::NEG_INFINITY, f32::INFINITY, 0);
                for k in 0..3 {
                    if dir[k] == 0. {
                        if o[k] < lo[k] || o[k] >= hi[k] {
                            far = f32::NEG_INFINITY;
                        }
                        continue;
                    }
                    let a = (lo[k] - o[k]) / dir[k];
                    let b = (hi[k] - o[k]) / dir[k];
                    if a.min(b) > t {
                        t = a.min(b);
                        axis = k
                    }
                    far = far.min(a.max(b));
                }
                // The retained half-space is to the left of directed A -> B.
                if let Some([a, b, c, d]) = mesh.line {
                    let nx = b as f32 - d as f32;
                    let ny = c as f32 - a as f32;
                    let offset = nx * (o[0] - a as f32) + ny * (o[1] - b as f32);
                    let slope = nx * dir[0] + ny * dir[1];
                    if slope.abs() < 1e-6 {
                        if offset < 0. {
                            continue;
                        }
                    } else if slope > 0. {
                        let start = -offset / slope;
                        if start > t {
                            t = start;
                            axis = usize::from(ny.abs() > nx.abs());
                        }
                    } else {
                        far = far.min(-offset / slope);
                    }
                }
                for [a, b, c, d] in clips {
                    if [a, b, c] == [0.; 3] {
                        continue;
                    }
                    let n = [a, b, c];
                    let off = dot(o, n) + d;
                    let slope = dot(dir, n);
                    if slope.abs() < 1e-7 {
                        if off < 0. {
                            far = f32::NEG_INFINITY;
                        }
                    } else if slope > 0. {
                        let start = -off / slope;
                        if start > t {
                            t = start;
                            axis = if c.abs() > a.abs().max(b.abs()) {
                                2
                            } else {
                                usize::from(b.abs() > a.abs())
                            };
                        }
                    } else {
                        far = far.min(-off / slope);
                    }
                }
                if t >= far {
                    continue;
                }
                let mut pos = add(o, dir, t);
                let mut cell: [usize; 3] =
                    std::array::from_fn(|k| pos[k].floor().clamp(lo[k], hi[k] - 1.) as usize);
                let mut transmission = 1.;
                let mut rgb = [0.; 3];
                let mut prev = 0;
                let mut next: V = std::array::from_fn(|k| {
                    if dir[k] == 0. {
                        f32::INFINITY
                    } else {
                        t + (cell[k] as f32 + f32::from(dir[k] > 0.) - pos[k]) / dir[k]
                    }
                });
                while t < far {
                    let [i, j, z] = cell;
                    let m = mesh.slice.visible(v.at(i, j, z));
                    if m != 0 && m != prev {
                        let normal = axis * 2 + usize::from(dir[axis] < 0.);
                        if pix.m == 0 {
                            *pix = Pixel {
                                m,
                                z: -t * p.scale,
                                normal: normal as u8,
                            }
                        }
                        let alpha = mesh.opacity[m as usize] as f32 / 100.;
                        let col = v.materials.color(m).to_array();
                        for k in 0..3 {
                            rgb[k] += transmission * alpha * col[k] as f32 * shade[normal];
                        }
                        transmission *= 1. - alpha;
                        if transmission < 0.01 {
                            break;
                        }
                    }
                    prev = m;
                    if tiles[j / 16 * bw + i / 16] && (m == 0 || transmission < 1.) {
                        // No horizontal transition inside this tile. Stop at its edge or the next material.
                        let stack = v.col(i, j);
                        let mut jump = far;
                        for k in 0..2 {
                            if dir[k] != 0. {
                                let edge = (cell[k] / 16 + usize::from(dir[k] > 0.)) * 16;
                                jump = jump.min((edge as f32 - o[k]) / dir[k]);
                            }
                        }
                        if dir[2] != 0. {
                            let mut zz = z;
                            if zz >= stack.len() && dir[2] < 0. {
                                zz = stack.len();
                            }
                            if zz < stack.len() || dir[2] < 0. {
                                while zz > 0
                                    && dir[2] < 0.
                                    && mesh.slice.visible(stack[zz - 1]) == m
                                {
                                    zz -= 1;
                                }
                                while zz < stack.len()
                                    && dir[2] > 0.
                                    && mesh.slice.visible(stack[zz]) == m
                                {
                                    zz += 1;
                                }
                                jump = jump.min((zz as f32 - o[2]) / dir[2]);
                            }
                        }
                        if jump >= far {
                            break;
                        }
                        if jump > t + 2. {
                            t = jump - 0.01;
                            pos = add(o, dir, t);
                            for k in 0..3 {
                                cell[k] = pos[k].floor().clamp(lo[k], hi[k] - 1.) as usize;
                                if dir[k] != 0. {
                                    next[k] =
                                        (cell[k] as f32 + f32::from(dir[k] > 0.) - o[k]) / dir[k];
                                }
                            }
                        }
                    }
                    axis = if next[0] < next[1] { 0 } else { 1 };
                    if next[2] < next[axis] {
                        axis = 2
                    }
                    t = next[axis];
                    next[axis] += step[axis];
                    let q = cell[axis].wrapping_add_signed(inc[axis]);
                    if q < lo[axis] as usize || q >= hi[axis] as usize {
                        break;
                    }
                    cell[axis] = q;
                }
                if pix.m != 0 {
                    let c = rgb.map(|a| (a + transmission * 248.) as u8);
                    line[x] = Color32::from_rgb(c[0], c[1], c[2]);
                }
            }
        });
    if high {
        img.pixels
            .par_chunks_mut(w)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, col) in row.iter_mut().enumerate().skip(1) {
                    let i = y * w + x;
                    if pixels[i].m != 0 && pixels[i].normal != pixels[i - 1].normal {
                        *col = col.gamma_multiply(0.94).to_opaque();
                    }
                }
            });
    }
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
