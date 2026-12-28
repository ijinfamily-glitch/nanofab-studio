// Minimal CPU compositor for egui. All coordinates below are physical pixels.
use crate::ui::Studio;
use egui::{epaint::Primitive, Color32, ColorImage, ImageData, TextureId};
use std::{
    collections::HashMap,
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle},
    window::{Window, WindowId},
};

#[cfg(windows)]
pub fn dialog(save: Option<&str>, ext: &str) -> Option<PathBuf> {
    let fd = rfd::FileDialog::new().add_filter(ext, &[ext]);
    if let Some(name) = save {
        fd.set_file_name(name).save_file()
    } else {
        fd.pick_file()
    }
}
#[cfg(not(windows))]
pub fn dialog(save: Option<&str>, ext: &str) -> Option<PathBuf> {
    let mut cmd = std::process::Command::new("zenity");
    cmd.arg("--file-selection")
        .arg(format!("--file-filter=*.{ext}"));
    if let Some(name) = save {
        cmd.args(["--save", "--confirm-overwrite"])
            .arg(format!("--filename={name}"));
    }
    let output = cmd.output().ok()?;
    output
        .status
        .success()
        .then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim_end()))
}
pub fn save_png(path: &Path, w: usize, h: usize, pixels: &[u32]) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    let rgb: Vec<u8> = pixels
        .iter()
        .flat_map(|x| [(x >> 16) as u8, (x >> 8) as u8, *x as u8])
        .collect();
    writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())
}
fn rgb(c: Color32) -> u32 {
    u32::from_be_bytes([0, c.r(), c.g(), c.b()])
}
fn blend(dst: &mut u32, src: Color32) {
    if src.a() == 255 {
        *dst = rgb(src);
        return;
    }
    let a = 255 - src.a() as u32;
    let layer = |v: u8, s: u32| ((v as u32 + (((*dst >> s) & 255) * a + 127) / 255).min(255)) << s;
    *dst = layer(src.r(), 16) | layer(src.g(), 8) | layer(src.b(), 0)
}
#[derive(Default)]
struct Paint {
    previous: Vec<egui::ClippedPrimitive>,
    size: (usize, usize, f32),
    frame: Vec<u32>,
    images: HashMap<TextureId, ColorImage>,
}
impl Paint {
    fn draw(
        &mut self,
        dst: &mut [u32],
        w: usize,
        h: usize,
        scale: f32,
        shapes: Vec<egui::ClippedPrimitive>,
        textures: egui::TexturesDelta,
    ) {
        // Keep complete scanlines so the rasterizer starts UV interpolation
        // at the same X as a full repaint, including translucent triangles.
        let mut dirty = vec![self.size != (w, h, scale); h];
        if self.size == (w, h, scale) {
            for i in 0..shapes.len().max(self.previous.len()) {
                let old = self.previous.get(i);
                let new = shapes.get(i);
                if let (Some(a), Some(b)) = (old, new) {
                    if let (Primitive::Mesh(x), Primitive::Mesh(y)) = (&a.primitive, &b.primitive) {
                        if a.clip_rect == b.clip_rect
                            && x == y
                            && !textures.set.iter().any(|(id, _)| *id == x.texture_id)
                        {
                            continue;
                        }
                    }
                }
                for item in old.into_iter().chain(new) {
                    if let Primitive::Mesh(mesh) = &item.primitive {
                        let r = mesh.calc_bounds().intersect(item.clip_rect);
                        let top = ((r.top() * scale).floor() as usize).saturating_sub(1);
                        let end = ((r.bottom() * scale).ceil() as usize)
                            .saturating_add(1)
                            .min(h);
                        if top < end {
                            dirty[top..end].fill(true);
                        }
                    }
                }
            }
        }
        self.size = (w, h, scale);
        self.frame.resize(w * h, 0);
        for (y, changed) in dirty.iter().enumerate() {
            if *changed {
                self.frame[y * w..(y + 1) * w].fill(0);
            }
        }
        for (id, delta) in textures.set {
            let size = delta.image.size();
            let src = match delta.image {
                ImageData::Color(a) => Arc::unwrap_or_clone(a),
                ImageData::Font(f) => ColorImage {
                    size,
                    pixels: f.srgba_pixels(None).collect(),
                },
            };
            if let Some([x, y]) = delta.pos {
                let img = self.images.get_mut(&id).unwrap();
                for (j, row) in src.pixels.chunks(size[0]).enumerate() {
                    let k = (j + y) * img.width() + x;
                    img.pixels[k..k + size[0]].copy_from_slice(row)
                }
            } else {
                self.images.insert(id, src);
            }
        }
        for shape in &shapes {
            let Primitive::Mesh(mesh) = &shape.primitive else {
                continue;
            };
            let Some(tex) = self.images.get(&mesh.texture_id) else {
                continue;
            };
            let r = shape.clip_rect;
            let (x0, y0, x1, y1) = (
                (r.min.x * scale).round() as usize,
                (r.min.y * scale).round() as usize,
                w.min((r.max.x * scale).round() as usize),
                h.min((r.max.y * scale).round() as usize),
            );
            let [tw, th] = tex.size;
            for tri in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize]);
                let flat = a.color == b.color && a.color == c.color;
                let plain = a.uv == egui::Pos2::ZERO && b.uv == a.uv && c.uv == a.uv;
                let pos = [a, b, c].map(|v| v.pos * scale);
                let lo = y0.max((pos[0].y.min(pos[1].y).min(pos[2].y) - 0.5).ceil() as usize);
                let hi = y1.min((pos[0].y.max(pos[1].y).max(pos[2].y) - 0.5).ceil() as usize);
                let axis = pos[1] - pos[0];
                let side = pos[2] - pos[0];
                let det = axis.x * side.y - axis.y * side.x;
                if det.abs() < 0.00001 {
                    continue;
                }
                let u = b.uv - a.uv;
                let v = c.uv - a.uv;
                let uv_delta = (u * side.y - v * axis.y) / det;
                for (y, changed) in dirty.iter().enumerate().take(hi).skip(lo) {
                    if !changed {
                        continue;
                    }
                    let py = y as f32 + 0.5;
                    let (mut l, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
                    for k in 0..3 {
                        let p = pos[k];
                        let q = pos[(k + 1) % 3];
                        if (p.y > py) == (q.y > py) {
                            continue;
                        }
                        let x = p.x + (q.x - p.x) * (py - p.y) / (q.y - p.y);
                        l = l.min(x);
                        right = right.max(x)
                    }
                    let left = x0.max((l - 0.5).ceil() as usize);
                    let end = x1.min((right - 0.5).ceil() as usize);
                    if left >= end {
                        continue;
                    }
                    let line = &mut self.frame[y * w + left..y * w + end];
                    if plain && flat {
                        if a.color.a() == 255 {
                            line.fill(rgb(a.color))
                        } else {
                            for d in line {
                                blend(d, a.color)
                            }
                        }
                        continue;
                    }
                    let offset = egui::pos2(left as f32 + 0.5, py) - pos[0];
                    let mut s = (offset.x * side.y - offset.y * side.x) / det;
                    let mut t = (axis.x * offset.y - axis.y * offset.x) / det;
                    let mut uv = a.uv + u * s + v * t;
                    for d in line {
                        let mut color = a.color;
                        if !flat {
                            let ch = |i| {
                                ((1. - s - t) * a.color[i] as f32
                                    + s * b.color[i] as f32
                                    + t * c.color[i] as f32)
                                    .round() as u8
                            };
                            color = Color32::from_rgba_premultiplied(ch(0), ch(1), ch(2), ch(3));
                            s += side.y / det;
                            t -= axis.y / det;
                        }
                        if !plain {
                            let tx = ((uv.x * tw as f32) as usize).min(tw - 1);
                            let ty = ((uv.y * th as f32) as usize).min(th - 1);
                            uv += uv_delta;
                            let q = tex.pixels[ty * tw + tx];
                            if color == Color32::WHITE {
                                color = q
                            } else {
                                let ch = |i| ((color[i] as u16 * q[i] as u16 + 127) / 255) as u8;
                                color = Color32::from_rgba_premultiplied(ch(0), ch(1), ch(2), ch(3))
                            }
                        }
                        blend(d, color)
                    }
                }
            }
        }
        dst.copy_from_slice(&self.frame);
        self.previous = shapes;
        for id in textures.free {
            self.images.remove(&id);
        }
    }
}
struct Host {
    ctx: egui::Context,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<OwnedDisplayHandle, Arc<Window>>>,
    input: Option<egui_winit::State>,
    paint: Paint,
    studio: Studio,
    next: Option<Instant>,
}
impl ApplicationHandler<Instant> for Host {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let (width, height) = el
            .primary_monitor()
            .map(|m| {
                let size = m.size().to_logical::<f64>(m.scale_factor());
                (
                    (size.width - 32.).clamp(1024., 1440.),
                    (size.height - 80.).clamp(650., 920.),
                )
            })
            .unwrap_or((1280., 720.));
        let attrs = Window::default_attributes()
            .with_title("NanoFab Studio")
            .with_inner_size(winit::dpi::LogicalSize::new(width, height))
            .with_min_inner_size(winit::dpi::LogicalSize::new(1024, 650));
        let win = Arc::new(el.create_window(attrs).unwrap());
        self.input = Some(egui_winit::State::new(
            self.ctx.clone(),
            egui::ViewportId::ROOT,
            &*win,
            Some(win.scale_factor() as f32),
            None,
            Some(8192),
        ));
        let context = softbuffer::Context::new(el.owned_display_handle()).unwrap();
        self.surface = Some(softbuffer::Surface::new(&context, win.clone()).unwrap());
        self.window = Some(win);
    }
    fn user_event(&mut self, _: &ActiveEventLoop, when: Instant) {
        self.next = Some(self.next.map_or(when, |t| t.min(when)))
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.next.is_some_and(|t| t <= Instant::now()) {
            self.next = None;
            if let Some(w) = &self.window {
                w.request_redraw()
            }
        }
        el.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let win = self.window.as_ref().unwrap();
        let input = self.input.as_mut().unwrap();
        if !matches!(event, WindowEvent::RedrawRequested)
            && input.on_window_event(win, &event).repaint
        {
            win.request_redraw()
        }
        match event {
            WindowEvent::CloseRequested => {
                self.studio.close();
                win.request_redraw()
            }
            WindowEvent::DroppedFile(path) => self.studio.open(path),
            WindowEvent::RedrawRequested => {
                let size = win.inner_size();
                let (Some(w), Some(h)) =
                    (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                else {
                    return;
                };
                let output = self
                    .ctx
                    .run(input.take_egui_input(win), |ctx| self.studio.show(ctx));
                if self.studio.exit {
                    el.exit();
                    return;
                }
                input.handle_platform_output(win, output.platform_output);
                let surface = self.surface.as_mut().unwrap();
                if surface.resize(w, h).is_err() {
                    return;
                }
                let Ok(mut buf) = surface.buffer_mut() else {
                    return;
                };
                let scale = output.pixels_per_point;
                let mut shapes = self.ctx.tessellate(output.shapes, scale);
                self.studio.shade(&mut shapes);
                self.paint.draw(
                    &mut buf,
                    w.get() as usize,
                    h.get() as usize,
                    scale,
                    shapes,
                    output.textures_delta,
                );
                if let Some(path) = self.studio.capture.take() {
                    self.studio.message(
                        save_png(&path, w.get() as usize, h.get() as usize, &buf)
                            .map(|_| "PNG 저장 완료".into()),
                    );
                    win.request_redraw()
                }
                let _ = buf.present();
            }
            _ => {}
        }
    }
}
pub fn run(file: Option<PathBuf>, limited: bool) {
    let el = EventLoop::<Instant>::with_user_event().build().unwrap();
    let ctx = egui::Context::default();
    let proxy = el.create_proxy();
    ctx.set_request_repaint_callback(move |info| {
        if let Some(t) = Instant::now().checked_add(info.delay) {
            let _ = proxy.send_event(t);
        }
    });
    let mut studio = Studio::new(&ctx);
    studio.limited = limited;
    if let Some(path) = file {
        studio.open(path)
    }
    let mut host = Host {
        ctx,
        window: None,
        surface: None,
        input: None,
        paint: Paint::default(),
        studio,
        next: None,
    };
    el.run_app(&mut host).unwrap()
}

#[cfg(test)]
#[test]
fn cached_scanlines_match_full_paint_after_move_texture_and_removal() {
    use egui::{
        epaint::{ImageDelta, Mesh},
        pos2, Rect, TexturesDelta,
    };
    let make = |y: f32| {
        let mut m = Mesh::default();
        m.add_colored_rect(
            Rect::from_min_max(pos2(1., y), pos2(17., y + 5.)),
            Color32::from_white_alpha(155),
        );
        egui::ClippedPrimitive {
            clip_rect: Rect::EVERYTHING,
            primitive: Primitive::Mesh(m),
        }
    };
    let mut paint = Paint::default();
    let mut dst = vec![0; 400];
    for (y, color, update) in [
        (1., Color32::WHITE, true),
        (6., Color32::WHITE, false),
        (6., Color32::RED, true),
        (0., Color32::RED, false),
    ] {
        let mut shapes = vec![make(10.)];
        if y > 0. {
            shapes.push(make(y));
        }
        let mut delta = TexturesDelta::default();
        delta.set.push((
            TextureId::default(),
            ImageDelta::full(
                ColorImage::new([1, 1], color),
                egui::TextureOptions::NEAREST,
            ),
        ));
        for shape in &mut shapes {
            if let Primitive::Mesh(m) = &mut shape.primitive {
                for v in &mut m.vertices {
                    v.uv = pos2(0.5, 0.5);
                }
            }
        }
        let mut expected = vec![0; 400];
        Paint::default().draw(&mut expected, 20, 20, 1., shapes.clone(), delta.clone());
        if !update {
            delta.set.clear();
        }
        dst.fill(42);
        paint.draw(&mut dst, 20, 20, 1., shapes, delta);
        assert_eq!(dst, expected);
    }
}
