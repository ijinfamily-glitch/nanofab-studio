use super::*;
use std::sync::atomic::Ordering;

pub(super) fn affordable(p: &Project) -> bool {
    p.die.w * p.die.d <= 1_048_576 && p.estimate().mib < 1536.
}

pub(super) struct Effect {
    pub previous: Arc<Volume>,
    pub changed: bool,
    pub surface: Option<(f32, f32)>,
    polished: Option<(f32, f32)>,
}
impl Effect {
    pub fn measure(p: &Project, i: usize, previous: Arc<Volume>, now: &Volume) -> Self {
        let mut low = usize::MAX;
        let mut high = 0;
        let s = &p.steps[i];
        if matches!(s.op.as_str(), "fill" | "cmp") {
            let mask = crate::engine::pattern(p, s);
            for (k, &id) in previous.ids.iter().enumerate() {
                if mask.is_empty() || mask[k] {
                    let z = previous.stacks[id as usize].len();
                    low = low.min(z);
                    high = high.max(z);
                }
            }
        }
        let mut matched = vec![u32::MAX; previous.stacks.len()];
        let changed = previous.ids.iter().zip(&now.ids).any(|(&a, &b)| {
            let entry = &mut matched[a as usize];
            if *entry == b {
                return false;
            }
            *entry = b;
            previous.stacks[a as usize] != now.stacks[b as usize]
        });
        let surface = (low != usize::MAX)
            .then(|| (previous.coordinate(2, low), previous.coordinate(2, high)));
        let polished = (s.op == "cmp").then(|| {
            let low = now.stacks.iter().map(Vec::len).min().unwrap_or(0);
            (now.coordinate(2, low), now.coordinate(2, now.height()))
        });
        Self {
            previous,
            changed,
            surface,
            polished,
        }
    }
    pub fn label(&self) -> String {
        let hint = if self.changed { "" } else { "변화 없음" };
        let label = if self.polished.is_some() {
            "연마 후"
        } else {
            "직전 표면"
        };
        match self.polished.or(self.surface) {
            Some((lo, hi)) if lo == hi => format!("{label} {lo} nm  {hint}"),
            Some((lo, hi)) => format!("{label} {lo}–{hi} nm  {hint}"),
            None => hint.into(),
        }
    }
}

struct Simulation {
    image: ColorImage,
    label: String,
    previous: Arc<Volume>,
    volume: Arc<Volume>,
}

fn image(
    p: &Project,
    step: usize,
    engine: &mut Engine,
    camera: Option<Camera>,
    fast: bool,
) -> Result<Simulation, String> {
    let prev = engine.run(p, step.checked_sub(1).ok_or("기판 단계")?)?;
    let v = engine.run(p, step)?;
    let effect = Effect::measure(p, step, prev, &v);
    let mut label = effect.label();
    if label.is_empty() {
        label = format!("높이 {} nm", v.coordinate(2, v.height()));
    }
    let image = render_preview(&v, camera, fast)?;
    Ok(Simulation {
        image,
        label,
        previous: effect.previous,
        volume: v,
    })
}

fn render_volume(v: &Volume, camera: Option<Camera>) -> Result<ColorImage, String> {
    render_preview(v, camera, false)
}
fn render_preview(v: &Volume, camera: Option<Camera>, fast: bool) -> Result<ColorImage, String> {
    let editor = camera.is_some();
    crate::runtime::check()?;
    let mesh = Mesh::build(v, Slice::default())?;
    crate::runtime::check()?;
    let (im, _) = render::render(
        v,
        &mesh,
        camera.unwrap_or_default(),
        if fast {
            360
        } else if editor {
            720
        } else {
            500
        },
        if fast {
            240
        } else if editor {
            480
        } else {
            230
        },
        false,
    );
    Ok(im)
}

#[derive(Clone)]
struct Snapshot {
    volume: Arc<Volume>,
    texture: TextureHandle,
}
impl Snapshot {
    fn new(ctx: &Context, volume: Arc<Volume>, image: ColorImage) -> Self {
        Self {
            volume,
            texture: ctx.load_texture("preview", image, TextureOptions::LINEAR),
        }
    }
}
#[derive(Clone)]
struct PreviewResult {
    camera: Camera,
    draft: Snapshot,
    original: Option<Snapshot>,
    previous: Arc<Volume>,
    label: String,
}
enum Job {
    Simulate(Arc<Project>, usize, bool),
    Rotate(PreviewResult),
}
type Input = (u64, Job, Camera);
type Output = (u64, Result<PreviewResult, String>);
struct Worker {
    tx: mpsc::SyncSender<Input>,
    rx: mpsc::Receiver<Output>,
    ticket: crate::runtime::Ticket,
}
impl Worker {
    fn new(ctx: Context, source: Option<&Project>) -> Self {
        let mut source = source.cloned();
        let (tx, inbox) = mpsc::sync_channel::<Input>(1);
        let (out, rx) = mpsc::sync_channel(1);
        let ticket: crate::runtime::Ticket = Default::default();
        let signal = ticket.clone();
        std::thread::spawn(move || {
            let mut engine = Engine::default();
            let mut original = None;
            let mut original_camera = Camera::default();
            while let Ok((n, job, camera)) = inbox.recv() {
                crate::runtime::begin(signal.clone(), n);
                let result = (|| {
                    let (p, i, fast) = match job {
                        Job::Simulate(p, i, fast) => (p, i, fast),
                        Job::Rotate(mut result) => {
                            // Reuse both simulated volumes when only the camera moved.
                            let render = |snap: &Snapshot| -> Result<Snapshot, String> {
                                let im = render_volume(&snap.volume, Some(camera))?;
                                Ok(Snapshot::new(&ctx, snap.volume.clone(), im))
                            };
                            result.draft = render(&result.draft)?;
                            original = result.original.as_ref().map(render).transpose()?;
                            result.original = original.clone();
                            original_camera = camera;
                            result.camera = camera;
                            return Ok(result);
                        }
                    };
                    // The project behind an open mask dialog is immutable. Render
                    // its baseline only once, even if several earlier steps share the mask.
                    if let Some(base) = &source {
                        let end = if base.steps[i].mask < 0 {
                            i.saturating_sub(1)
                        } else {
                            i
                        };
                        let v = engine.run(base, end)?;
                        let im = render_volume(&v, Some(camera))?;
                        original = Some(Snapshot::new(&ctx, v, im));
                        original_camera = camera;
                        source = None;
                    } else if original_camera != camera {
                        if let Some(snap) = original.as_mut() {
                            let im = render_volume(&snap.volume, Some(camera))?;
                            *snap = Snapshot::new(&ctx, snap.volume.clone(), im);
                            original_camera = camera;
                        }
                    }
                    let sim = image(
                        &p,
                        i,
                        &mut engine,
                        original.is_some().then_some(camera),
                        fast,
                    )?;
                    Ok(PreviewResult {
                        camera,
                        draft: Snapshot::new(&ctx, sim.volume, sim.image),
                        original: original.clone(),
                        previous: sim.previous,
                        label: sim.label,
                    })
                })();
                if crate::runtime::check().is_ok() {
                    if out.send((n, result)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            }
        });
        Self { tx, rx, ticket }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.ticket.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Preview {
    worker: Option<Worker>,
    last: Option<(Arc<Project>, usize)>,
    due: Option<Instant>,
    output: Option<PreviewResult>,
    updating: bool,
    fast: bool,
    rotating: bool,
    camera: Camera,
    section: SectionView,
    pub before: Option<Arc<Volume>>,
    error: String,
}
impl Preview {
    fn update(
        &mut self,
        ctx: &Context,
        step: usize,
        draft: Result<Project, String>,
        source: Option<&Project>,
    ) {
        let drag = source.is_some() && ctx.input(|i| i.pointer.primary_down());
        if self.fast && !drag {
            self.last = None;
            self.fast = false;
        }
        let p = match draft {
            Ok(p)
                if self
                    .last
                    .as_ref()
                    .is_some_and(|(q, j)| **q == p && step == *j) =>
            {
                None
            }
            Ok(p) if affordable(&p) => Some(p),
            result => {
                *self = Self {
                    error: result
                        .err()
                        .unwrap_or_else(|| "대형 구조 · 적용 후 3D 확인".into()),
                    ..Default::default()
                };
                return;
            }
        };
        let w = self
            .worker
            .get_or_insert_with(|| Worker::new(ctx.clone(), source));
        // Finish the in-flight draft during continuous mouse motion. On
        // release invalidate it and request a full-size render immediately.
        let defer = drag && self.updating && self.due.is_none() && p.is_some();
        if defer {
            ctx.request_repaint_after(Duration::from_millis(24));
        }
        if let Some(p) = p.filter(|_| !defer) {
            self.fast = drag;
            self.last = Some((Arc::new(p), step));
            self.due = Some(
                Instant::now()
                    + Duration::from_millis(
                        if self
                            .last
                            .as_ref()
                            .is_some_and(|(p, _)| p.die.w * p.die.d <= 120_000)
                        {
                            if source.is_some() {
                                24
                            } else {
                                40
                            }
                        } else if source.is_some() {
                            64
                        } else {
                            100
                        },
                    ),
            );
            if drag {
                self.due = Some(Instant::now());
            }
            self.rotating = false;
            w.ticket.fetch_add(1, Ordering::Relaxed);
            self.updating = true;
            if source.is_none() {
                self.output = None;
            }
            // Keep the previous surface available to snap against during a drag.
            self.error.clear();
        }
        let id = w.ticket.load(Ordering::Relaxed);
        while let Ok((n, result)) = w.rx.try_recv() {
            if n == id {
                self.updating = false;
                if !self.rotating {
                    self.section.cache = None;
                }
                self.rotating = false;
                match result {
                    Ok(output) => {
                        self.before = Some(output.previous.clone());
                        self.output = Some(output);
                    }
                    Err(e) => {
                        self.error = e;
                        self.output = None;
                    }
                }
            }
        }
        if let Some(due) = self.due {
            if due > Instant::now() {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            } else if let Some((p, i)) = &self.last {
                if w.tx
                    .try_send((id, Job::Simulate(p.clone(), *i, self.fast), self.camera))
                    .is_ok()
                {
                    self.due = None;
                } else {
                    ctx.request_repaint_after(Duration::from_millis(60));
                }
            }
        } else if !self.updating && !self.rotating {
            if let Some(out) = self.output.as_ref().filter(|r| r.camera != self.camera) {
                if w.tx
                    .try_send((id, Job::Rotate(out.clone()), self.camera))
                    .is_ok()
                {
                    self.rotating = true;
                } else {
                    ctx.request_repaint_after(Duration::from_millis(16));
                }
            }
        }
    }
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        step: usize,
        draft: impl FnOnce() -> Result<Project, String>,
    ) {
        self.update(ui.ctx(), step, draft(), None);
        ui.separator();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 130.), Sense::hover());
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        p.rect_filled(r, 9, SOFT);
        txt(
            &p,
            r.left_top() + vec2(9., 7.),
            Align2::LEFT_TOP,
            format!("3D  ·  {}단계", step + 1),
            11.,
            true,
            INK,
        );
        if let Some(out) = &self.output {
            let (t, status) = (&out.draft.texture, &out.label);
            let size = vec2(500., 230.) * ((r.width() - 8.) / 500.).min(102. / 230.);
            p.image(
                t.id(),
                Rect::from_center_size(r.center() + vec2(0., 10.), size),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                WHITE,
            );
            txt(
                &p,
                r.right_top() + vec2(-7., 7.),
                Align2::RIGHT_TOP,
                status,
                11.,
                false,
                if status.contains("변화 없음") {
                    Color32::DARK_RED
                } else {
                    MUTED
                },
            );
        } else {
            let msg = if self.error.is_empty() {
                "미리보기 계산 중…"
            } else {
                &self.error
            };
            ui.put(r.shrink2(vec2(10., 26.)), Label::new(sub(msg)).wrap());
        }
    }
}

pub(super) fn difference(old: u8, new: u8) -> Color32 {
    match (old, new) {
        (0, 0) => Color32::TRANSPARENT,
        (0, _) => Color32::from_rgb(0, 177, 123),
        (_, 0) => Color32::from_rgb(231, 70, 97),
        (a, b) if a != b => Color32::from_rgb(243, 157, 38),
        _ => Color32::from_gray(215),
    }
}

#[derive(Default)]
struct SectionView {
    mode: usize,
    yz: bool,
    manual: Option<f32>,
    guide: Option<(usize, f32)>,
    cache: Option<(Slice, usize, TextureHandle)>,
}

// XY expansion changes the array origin. Compare both volumes at the same
// physical coordinates and leave the old die empty outside its footprint.
fn section_image(now: &Volume, old: &Volume, cut: Slice, mode: usize) -> ColorImage {
    let (width, _) = cut.size(now);
    let height = now.height().max(old.height()).max(1);
    let w = width.min(960);
    let h = height.min(640);
    let offsets: [i64; 2] = std::array::from_fn(|a| {
        (now.origin[a] - old.origin[a]) / crate::grid::ticks(now.pitch[a]) as i64
    });
    let mut image = ColorImage::new([w, h], Color32::TRANSPARENT);
    for (y, row) in image.pixels.chunks_mut(w).enumerate() {
        let z = height - 1 - (2 * y + 1) * height / (2 * h);
        for (x, pixel) in row.iter_mut().enumerate() {
            let [i, j, _] = cut.xyz((2 * x + 1) * width / (2 * w), z);
            let new = now.at(i, j, z);
            let (a, b) = (
                (i as i64 + offsets[0]) as usize,
                (j as i64 + offsets[1]) as usize,
            );
            let prior = if a < old.w && b < old.d {
                old.at(a, b, z)
            } else {
                0
            };
            *pixel = match mode {
                0 => now.materials.color(new),
                1 => old.materials.color(prior),
                _ => difference(prior, new),
            };
        }
    }
    image
}

impl Preview {
    pub fn guide(&self) -> Option<(usize, f32)> {
        self.section.guide
    }
    pub fn mask_panel(
        &mut self,
        ui: &mut Ui,
        source: &Project,
        step: usize,
        draft: Result<Project, String>,
        center: Option<Pos2>,
    ) {
        self.update(ui.ctx(), step, draft, Some(source));
        let width = ui.available_width();
        ui.spacing_mut().item_spacing = vec2(5., 5.);
        ui.horizontal(|ui| {
            ui.label(title(format!("구조 미리보기  ·  {}단계", step + 1)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let state = if source.steps[step].off {
                    "비활성"
                } else if self.updating {
                    "계산 중…"
                } else if !self.error.is_empty() {
                    "중단"
                } else {
                    "실시간"
                };
                ui.label(sub(state).color(if state == "실시간" { BLUE } else { MUTED }));
            });
        });
        let Some(out) = &self.output else {
            ui.label(sub(if self.error.is_empty() {
                "3D와 단면 계산 중…"
            } else {
                &self.error
            }));
            return;
        };
        let original = out.original.as_ref().unwrap();
        let before = if source.steps[step].mask < 0 {
            "직전 공정"
        } else {
            "편집 전"
        };
        let panel = &mut self.section;
        segment(
            ui,
            &["편집 결과", before, "단면 변화"],
            &mut panel.mode,
            (width - 6.) / 3.,
        );
        let shown = if panel.mode == 1 {
            original
        } else {
            &out.draft
        };
        let v = &out.draft.volume;
        let old = &original.volume;
        let h = (ui.available_height() - 92.).max(100.);
        let (r, resp) = ui.allocate_exact_size(
            vec2(width, (h * 0.58).min(width * 0.86)),
            Sense::click_and_drag(),
        );
        let old_camera = self.camera;
        if resp.dragged() {
            let delta = resp.drag_delta();
            self.camera.az -= delta.x * 0.012;
            self.camera.el = (self.camera.el + delta.y * 0.012).clamp(-1.57, 1.57);
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            self.camera.zoom = (self.camera.zoom * (scroll * 0.004).exp()).clamp(0.4, 5.);
        }
        if resp.double_clicked() {
            self.camera = Camera::default();
        }
        if self.camera != old_camera {
            ui.ctx().request_repaint();
        }
        resp.on_hover_cursor(CursorIcon::Grab)
            .on_hover_text("드래그 회전 · 휠 확대 · 더블클릭 초기화");
        let painter = ui.painter();
        painter.rect_filled(r, 10, color(0));
        let size = vec2(3., 2.) * ((width - 4.) / 3.).min((r.height() - 18.) / 2.);
        painter.image(
            shown.texture.id(),
            Rect::from_center_size(r.center() + vec2(0., 7.), size),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            WHITE,
        );
        txt(
            painter,
            r.left_top() + vec2(10., 8.),
            Align2::LEFT_TOP,
            if panel.mode == 1 {
                format!("3D  ·  {before}")
            } else {
                "3D  ·  편집 결과".into()
            },
            12.,
            true,
            INK,
        );
        txt(
            painter,
            r.right_top() + vec2(-10., 8.),
            Align2::RIGHT_TOP,
            format!(
                "높이 {} nm",
                shown.volume.coordinate(2, shown.volume.height())
            ),
            12.,
            false,
            MUTED,
        );
        ui.horizontal(|ui| {
            for (yz, name) in [(false, "XZ"), (true, "YZ")] {
                if ui.selectable_value(&mut panel.yz, yz, name).changed() {
                    panel.manual = None;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .selectable_label(panel.manual.is_none(), "선택 따라가기")
                    .on_hover_text("선택한 도형의 중심으로 단면을 이동합니다")
                    .clicked()
                {
                    panel.manual = None;
                }
            });
        });
        let axis = usize::from(!panel.yz);
        let limit = [v.w, v.d][axis] - 1;
        let start = v.coordinate(axis, 0);
        let pitch = v.pitch[axis];
        let target = panel
            .manual
            .or_else(|| center.map(|point| point[axis]))
            .unwrap_or(start + (limit / 2) as f32 * pitch);
        let mut pos = (((target - start) / pitch + 0.0001).floor() as usize).min(limit);
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = width - 104.;
            if ui
                .add(Slider::new(&mut pos, 0..=limit).show_value(false))
                .changed()
            {
                panel.manual = Some(v.coordinate(axis, pos));
            }
            ui.label(sub(format!(
                "{}  {} nm",
                ["X", "Y"][axis],
                v.coordinate(axis, pos)
            )));
        });
        let cut = Slice {
            axis,
            pos,
            ..Default::default()
        };
        let guide = (axis, v.coordinate(axis, pos) + pitch * 0.5);
        if panel.guide != Some(guide) {
            panel.guide = Some(guide);
            ui.ctx().request_repaint();
        }
        if !panel
            .cache
            .as_ref()
            .is_some_and(|(s, m, _)| *s == cut && *m == panel.mode)
        {
            let tex = section_image(v, old, cut, panel.mode);
            panel.cache = Some((
                cut,
                panel.mode,
                ui.ctx()
                    .load_texture("mask-section", tex, TextureOptions::NEAREST),
            ));
        }
        let (box_rect, _) = ui.allocate_exact_size(
            vec2(width, (ui.available_height() - 25.).max(32.)),
            Sense::hover(),
        );
        let inner = box_rect.shrink(8.);
        let span = vec2(
            cut.size(v).0 as f32 * v.pitch[1 - axis],
            v.height().max(old.height()).max(1) as f32 * v.unit,
        );
        let actual = span * (inner.width() / span.x).min(inner.height() / span.y);
        ui.painter().rect_filled(box_rect, 10, color(0));
        ui.painter().image(
            panel.cache.as_ref().unwrap().2.id(),
            Rect::from_center_size(inner.center(), actual),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            WHITE,
        );
        if panel.mode == 2 {
            ui.horizontal(|ui| {
                for (label, c) in [
                    ("추가", difference(0, 1)),
                    ("제거", difference(1, 0)),
                    ("변경", difference(1, 2)),
                ] {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(9.), Sense::hover());
                    ui.painter().rect_filled(r, 3, c);
                    ui.label(sub(label));
                }
                ui.label(sub(format!("· {before} 대비")));
            });
        } else {
            ui.label(sub(format!(
                "폭 {} nm  ·  높이 {} nm",
                crate::grid::snap(span.x, v.pitch[1 - axis]),
                shown.volume.coordinate(2, shown.volume.height())
            )));
        }
    }
}

// Retain only non-air material that differs at the same XYZ. Pairing stack IDs
// avoids allocating a dense volume even for very tall repeated structures.
pub(super) fn additions(prev: &Volume, now: &Volume) -> Option<Arc<Volume>> {
    let mut pairs = std::collections::HashMap::new();
    let mut ids = Vec::with_capacity(now.ids.len());
    let mut stacks = vec![Vec::new()];
    let mut bytes = 0usize;
    for (&a, &b) in prev.ids.iter().zip(&now.ids) {
        let id = if let Some(&id) = pairs.get(&(a, b)) {
            id
        } else {
            let before = &prev.stacks[a as usize];
            let after = &now.stacks[b as usize];
            bytes += after.len();
            if bytes > 64 * 1024 * 1024 || pairs.len() >= 200_000 {
                return None;
            }
            let id = if before == after {
                0
            } else {
                let mut col: Vec<_> = after
                    .iter()
                    .enumerate()
                    .map(|(k, &m)| if before.get(k) == Some(&m) { 0 } else { m })
                    .collect();
                while col.last() == Some(&0) {
                    col.pop();
                }
                if col.is_empty() {
                    0
                } else {
                    stacks.push(col);
                    (stacks.len() - 1) as u32
                }
            };
            pairs.insert((a, b), id);
            id
        };
        ids.push(id);
    }
    if stacks.len() == 1 {
        return None;
    }
    Some(Arc::new(Volume {
        ids,
        stacks,
        materials: now.materials.clone(),
        w: now.w,
        d: now.d,
        unit: now.unit,
        pitch: now.pitch,
        origin: now.origin,
        peak: now.peak,
        seal_nm: None,
        physics_note: String::new(),
        carry: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_mask_agrees_with_simulation_and_inverse() {
        let p = example(0);
        let mut s = p.steps[3].clone();
        for k in ["bias", "dx", "dy", "corner"] {
            s.params.insert(k.into(), 5.);
        }
        let original = crate::engine::pattern(&p, &s);
        s.invert = !s.invert;
        let reverse = crate::engine::raster(&p.die, &p.masks[0], &s, [p.die.w, p.die.d]);
        assert!(original.iter().zip(reverse).all(|(a, b)| *a != b));
        assert!(original.iter().any(|&v| v) && original.iter().any(|&v| !v));
    }
    #[test]
    fn additions_match_material_trace_and_fill_with_no_effect() {
        let mut p = example(4);
        let mut e = Engine::default();
        p.steps.push(Step::new("fill", 2, 20., -1));
        let before = e.run(&p, 0).unwrap();
        let low = e.run(&p, 1).unwrap();
        let effect = Effect::measure(&p, 1, before.clone(), &low);
        assert!(!effect.changed);
        assert_eq!(effect.surface, Some((65., 65.)));
        assert!(additions(&before, &low).is_none());
        p.steps[1].nm = 80.;
        let v = e.run(&p, 1).unwrap();
        let extra = additions(&before, &v).unwrap();
        let z = before.height();
        assert_eq!(extra.at(4, 3, z - 1), 0);
        assert_eq!(extra.at(4, 3, z), 2);
        assert_eq!(Volume::last_change(&p, 1, [4, 3, z]).unwrap(), 1);
        assert_eq!(Volume::last_change(&p, 1, [4, 3, z - 1]).unwrap(), 0);
        p.steps.push(Step::new("etch", 2, 15., -1));
        let etched = e.run(&p, 2).unwrap();
        assert!(additions(&v, &etched).is_none());
        assert_eq!(Volume::last_change(&p, 2, [4, 3, z]).unwrap(), 2);
    }

    #[test]
    fn mask_comparison_aligns_expansion_and_both_planes() {
        let mut p = example(4);
        p.die = Die {
            w: 12,
            d: 10,
            unit: 1.,
            ..Default::default()
        };
        p.set_auto(true);
        p.steps[0].nm = 4.;
        p.masks = vec![Mask {
            name: "M".into(),
            rects: vec![[2, 2, 5, 5]],
            ..Default::default()
        }];
        p.steps.push(Step::new("deposit", 8, 2., 0));
        let mut e = Engine::default();
        let old = e.run(&p, 1).unwrap();
        let mut q = p.clone();
        q.die = p.die.expanded([3, 4, 0, 0]).unwrap();
        q.masks[0].shift([3, 4]);
        q.masks[0].rects.push([9, 6, 11, 8]);
        let now = e.run(&q, 1).unwrap();
        let xz = Slice {
            axis: 1,
            pos: 6,
            ..Default::default()
        };
        let diff = section_image(&now, &old, xz, 2);
        assert_eq!(diff[(5, 0)], difference(8, 8));
        assert_eq!(diff[(9, 0)], difference(0, 8));
        assert_eq!(diff[(0, 5)], difference(0, 1));
        assert_eq!(section_image(&now, &old, xz, 1)[(9, 0)], color(0));
        assert_eq!(section_image(&now, &old, xz, 0)[(9, 0)], color(8));
        let yz = Slice {
            axis: 0,
            pos: 5,
            ..Default::default()
        };
        assert_eq!(section_image(&now, &old, yz, 2)[(6, 1)], difference(8, 8));
        q.masks[0].rects.remove(0);
        let now = e.run(&q, 1).unwrap();
        assert_eq!(section_image(&now, &old, yz, 2)[(6, 1)], difference(8, 0));
    }

    #[test]
    fn cmp_preview_distinguishes_requested_and_stopped_height() {
        let mut p = example(4);
        p.steps.push(Step::new("deposit", 8, 20., -1));
        p.steps.push(Step::new("cmp", 8, 30., -1));
        p.steps[2].params.insert("cmpRemoval".into(), 1.);
        p.steps[2].params.insert("stopMat".into(), 1.);
        let mut e = Engine::default();
        let prev = e.run(&p, 1).unwrap();
        let v = e.run(&p, 2).unwrap();
        let effect = Effect::measure(&p, 2, prev, &v);
        assert_eq!(effect.surface, Some((85., 85.)));
        assert_eq!(effect.polished, Some((65., 65.)));
        assert!(effect.label().contains("연마 후 65 nm"));
    }

    #[test]
    fn preview_uses_real_process_and_limits_background_work() {
        let p = example(0);
        let mut engine = Engine::default();
        let Simulation {
            image: img,
            previous: before,
            ..
        } = image(&p, p.steps.len() - 1, &mut engine, None, false).unwrap();
        assert_eq!(
            before.height(),
            engine.run(&p, p.steps.len() - 2).unwrap().height()
        );
        assert!(img.pixels.iter().any(|&c| c != img.pixels[0]));
        assert!(!affordable(&example(5)));
    }
}
