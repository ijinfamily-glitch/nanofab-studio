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
            let mask = crate::engine::pattern_at(p, s, &previous);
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

// Keep both comparisons on the original physical grid. A moving selection
// advances the preview in tiles so a one-cell drag does not evict the cache.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Window {
    base: [usize; 4],
    edit: [usize; 4],
}
fn window(d: &Die, center: Option<Pos2>, span: usize) -> [usize; 4] {
    let mut roi = [0; 4];
    for (k, n) in [d.w, d.d].into_iter().enumerate() {
        let width = n.min(span);
        let c = center
            .map_or(n / 2, |q| {
                ((q[k] - d.offset(k)) / d.axes()[k]).floor() as usize
            })
            .min(n - 1);
        let tile = span / 4;
        roi[k] = (c / tile * tile + tile / 2)
            .saturating_sub(width / 2)
            .min(n - width);
        roi[k + 2] = width;
    }
    roi
}
fn crop(p: &Project, r: [usize; 4]) -> Result<Project, String> {
    let mut q = p.region_xyz(r, p.die.axes())?;
    for (k, &start) in r.iter().take(2).enumerate() {
        q.die.origin[k] = p.die.origin[k] + (start * crate::grid::ticks(p.die.axes()[k])) as i64;
    }
    q.version = q.die.format_version();
    if !affordable(&q) {
        return Err("부분 미리보기 한도 초과 · 관심 영역을 줄이세요".into());
    }
    Ok(q)
}
fn preview_window(
    p: &Project,
    source: &Project,
    center: Option<Pos2>,
    local: bool,
    step: usize,
) -> Option<Window> {
    let d = &p.die;
    if !local && affordable(p) && affordable(source) {
        return None;
    }
    let span = if p.estimate().mib >= 1536. { 128 } else { 256 };
    let center = center.or_else(|| {
        let m = p.steps[..=step]
            .iter()
            .rev()
            .find_map(|s| p.masks.get(s.mask as usize))?;
        let (x, y) = if let Some(&[x, y, _]) = m.circles.first() {
            (x, y)
        } else if let Some(&[l, b, r, t]) = m.rects.first() {
            ((l + r) as f32 / 2., (b + t) as f32 / 2.)
        } else {
            let [l, b, r, t] = m.paths.first()?.bounds();
            ((l + r) * 0.5, (b + t) * 0.5)
        };
        Some(pos2(d.offset(0) + x * d.unit, d.offset(1) + y * d.unit))
    });
    let mut edit = window(d, center, span);
    // Always align the old window to the new window's centre after XY growth.
    let point = pos2(
        d.offset(0) + (edit[0] + edit[2] / 2) as f32 * d.axes()[0],
        d.offset(1) + (edit[1] + edit[3] / 2) as f32 * d.axes()[1],
    );
    let mut base = window(&source.die, Some(point), span);
    for k in 0..2 {
        let delta = (d.origin[k] - source.die.origin[k]) / crate::grid::ticks(d.axes()[k]) as i64;
        base[k] = (edit[k] as i64 + delta)
            .clamp(0, ([source.die.w, source.die.d][k] - base[k + 2]) as i64)
            as usize;
    }
    // Add context on both sides of the selected tile. In the high-memory
    // case limit the extra extent to keep tall stacks affordable.
    let pad = if span == 128 { 8 } else { 24 };
    for (rect, die) in [(&mut edit, d), (&mut base, &source.die)] {
        for (k, limit) in [die.w, die.d].into_iter().enumerate() {
            let high = (rect[k] + rect[k + 2] + pad).min(limit);
            rect[k] = rect[k].saturating_sub(pad);
            rect[k + 2] = high - rect[k];
        }
    }
    Some(Window { edit, base })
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
    early: impl FnOnce(&Arc<Volume>, &Arc<Volume>),
) -> Result<Simulation, String> {
    let prev = engine.run(p, step.checked_sub(1).ok_or("기판 단계")?)?;
    let v = engine.run(p, step)?;
    let effect = Effect::measure(p, step, prev, &v);
    let mut label = effect.label();
    if label.is_empty() {
        label = format!("높이 {} nm", v.coordinate(2, v.height()));
    }
    early(&effect.previous, &v);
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
    let (mut im, frame) = render::render(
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
    frame.clear_background(&mut im);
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
    section_only: bool,
    note: String,
    exposed: Vec<u8>,
    camera: Camera,
    draft: Snapshot,
    original: Option<Snapshot>,
    previous: Arc<Volume>,
    label: String,
}
enum Job {
    Simulate(Arc<Project>, usize, bool, Option<Window>),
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
    fn new(ctx: Context, source: &Project, end: usize, follow: Option<usize>) -> Self {
        let source = source.clone();
        let mut original_window = None;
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
                    let (p, i, fast, roi) = match job {
                        Job::Simulate(p, i, fast, roi) => (p, i, fast, roi),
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
                    let cropped;
                    let p = if let Some(w) = roi {
                        cropped = crop(&p, w.edit)?;
                        &cropped
                    } else {
                        p.as_ref()
                    };
                    // A disposable drag uses the lower sampling mode. The
                    // release job always receives the unchanged recipe.
                    let mut reduced;
                    let p = if fast && p.steps[..=i].iter().any(|s| s.physics() == 2) {
                        reduced = p.clone();
                        for s in &mut reduced.steps[..=i] {
                            if s.physics() == 2 {
                                s.params.insert("physics".into(), 1.);
                            }
                        }
                        &reduced
                    } else {
                        p
                    };
                    let base_rect = roi.map(|w| w.base);
                    if original.is_none() || base_rect != original_window {
                        let base_roi;
                        let base = if let Some(rect) = base_rect {
                            base_roi = crop(&source, rect)?;
                            &base_roi
                        } else {
                            &source
                        };
                        let v = engine.run(base, end)?;
                        let im = render_volume(&v, Some(camera))?;
                        original = Some(Snapshot::new(&ctx, v, im));
                        original_camera = camera;
                        original_window = base_rect;
                    } else if original_camera != camera {
                        if let Some(snap) = original.as_mut() {
                            let im = render_volume(&snap.volume, Some(camera))?;
                            *snap = Snapshot::new(&ctx, snap.volume.clone(), im);
                            original_camera = camera;
                        }
                    }
                    let early = |previous: &Arc<Volume>, v: &Arc<Volume>| {
                        if !fast && (roi.is_some() || v.ids.len() > 120_000 || v.height() > 1024) {
                            let partial = PreviewResult {
                                section_only: true,
                                previous: previous.clone(),
                                camera,
                                exposed: vec![],
                                note: String::new(),
                                label: "준비 중".into(),
                                draft: Snapshot::new(
                                    &ctx,
                                    v.clone(),
                                    ColorImage::new([1, 1], Color32::TRANSPARENT),
                                ),
                                original: original.clone(),
                            };
                            if out.try_send((n, Ok(partial))).is_ok() {
                                ctx.request_repaint();
                            }
                        }
                    };
                    let sim = if let Some(edit) = follow {
                        // The underlay is the state before the edited operation. The last
                        // operation's incremental effect says nothing about this edit.
                        let previous = engine.run(p, edit.saturating_sub(1))?;
                        let volume = engine.run(p, i)?;
                        early(&previous, &volume);
                        let image = render_preview(&volume, Some(camera), fast)?;
                        Simulation {
                            previous,
                            volume,
                            image,
                            label: "최종 구조".into(),
                        }
                    } else {
                        image(p, i, &mut engine, Some(camera), fast, early)?
                    };
                    let mut exposed = vec![];
                    let mut note = String::new();
                    if !fast {
                        if follow.is_some() {
                            if let Some(old) = &original {
                                let prior = &old.volume;
                                if prior.origin == sim.volume.origin
                                    && prior.w == sim.volume.w
                                    && prior.d == sim.volume.d
                                {
                                    let mut same = vec![None; prior.stacks.len()];
                                    let n = prior
                                        .ids
                                        .iter()
                                        .zip(&sim.volume.ids)
                                        .filter(|&(&a, &b)| {
                                            let slot = &mut same[a as usize];
                                            if slot.is_none_or(|(id, _)| id != b) {
                                                *slot = Some((
                                                    b,
                                                    prior.stacks[a as usize]
                                                        != sim.volume.stacks[b as usize],
                                                ));
                                            }
                                            slot.unwrap().1
                                        })
                                        .count();
                                    note = format!("편집 전 대비  ·  XY {n}칸 변경");
                                }
                            }
                        } else {
                            let s = &p.steps[i];
                            if matches!(
                                s.op.as_str(),
                                "etch" | "wet" | "strip" | "lateral" | "recess"
                            ) {
                                let mut count = [0usize; MATERIAL_CAP];
                                for &id in &sim.previous.ids {
                                    if let Some(&m) = sim.previous.stacks[id as usize].last() {
                                        count[m as usize] += 1;
                                    }
                                }
                                exposed = (1..p.materials.len() as u8)
                                    .filter(|&m| m != 14 && count[m as usize] > 0)
                                    .collect();
                                exposed.sort_by_key(|&m| std::cmp::Reverse(count[m as usize]));
                            }
                            if s.follows() {
                                let active = crate::engine::pattern_at(p, s, &sim.previous);
                                if s.invert && !active.contains(&false) {
                                    note = "주의 · 기준 재료 없음 · 반전으로 전 영역 선택".into();
                                } else if !active.contains(&true) {
                                    note = "연동 영역 없음 · 재료와 높이를 확인하세요".into();
                                }
                            }
                        }
                    }
                    Ok(PreviewResult {
                        section_only: false,
                        note,
                        exposed,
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
    pub local: bool,
    window: Option<Window>,
    worker: Option<Worker>,
    last: Option<(Arc<Project>, usize)>,
    due: Option<Instant>,
    output: Option<PreviewResult>,
    updating: bool,
    fast: bool,
    rotating: bool,
    camera: Camera,
    section: SectionView,
    pub follow: Option<usize>,
    pub before: Option<Arc<Volume>>,
    error: String,
}
impl Preview {
    fn update(
        &mut self,
        ctx: &Context,
        step: usize,
        draft: Result<Project, String>,
        source: &Project,
        end: usize,
        center: Option<Pos2>,
    ) {
        let drag = ctx.input(|i| i.pointer.primary_down());
        if self.fast && !drag {
            self.last = None;
            self.fast = false;
        }
        let roi = draft
            .as_ref()
            .ok()
            .and_then(|p| preview_window(p, source, center, self.local, step));
        if roi != self.window {
            self.window = roi;
            self.updating = false;
            self.last = None;
            self.section.manual = None;
            self.section.cache = None;
            self.before = None;
            self.output = None;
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
            Ok(p) => Some(p),
            Err(error) => {
                *self = Self {
                    follow: self.follow,
                    local: self.local,
                    before: self.before.take(),
                    error,
                    ..Default::default()
                };
                return;
            }
        };
        let w = self
            .worker
            .get_or_insert_with(|| Worker::new(ctx.clone(), source, end, self.follow));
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
                            24
                        } else {
                            64
                        },
                    ),
            );
            if drag {
                self.due = Some(Instant::now());
            }
            self.rotating = false;
            w.ticket.fetch_add(1, Ordering::Relaxed);
            self.updating = true;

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
                        self.updating = output.section_only;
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
                    .try_send((
                        id,
                        Job::Simulate(p.clone(), *i, self.fast, self.window),
                        self.camera,
                    ))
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
                0 if new == 0 => Color32::TRANSPARENT,
                1 if prior == 0 => Color32::TRANSPARENT,
                0 => now.materials.color(new),
                1 => old.materials.color(prior),
                _ => difference(prior, new),
            };
        }
    }
    image
}

impl Preview {
    pub fn exposed(&self) -> &[u8] {
        self.output.as_ref().map_or(&[], |v| v.exposed.as_slice())
    }
    pub fn ready(&self) -> bool {
        !self.updating && self.error.is_empty() && self.output.is_some()
    }
    pub fn local_only(&self) -> bool {
        self.window.is_some()
    }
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
        inserting: bool,
    ) {
        // A library insertion may add multiple rows to the table. Compare
        // each project's own final stage, not the new index in the old recipe.
        let previous = inserting
            || (self.follow.is_none()
                && source
                    .steps
                    .get(step)
                    .is_some_and(|s| s.mask < 0 && !s.follows()));
        let end = step
            .saturating_sub(usize::from(previous))
            .min(source.steps.len().saturating_sub(1));
        let inactive = draft
            .as_ref()
            .ok()
            .and_then(|p| p.steps.get(step))
            .is_some_and(|s| s.off);
        self.update(ui.ctx(), step, draft, source, end, center);
        let width = ui.available_width();
        ui.spacing_mut().item_spacing = vec2(5., 5.);
        ui.horizontal(|ui| {
            let header = if let Some(w) = self.window {
                format!("부분 {}×{}칸  ·  {}단계", w.edit[2], w.edit[3], step+1)
            } else {
                format!("구조 미리보기  ·  {}단계",step+1)
            };
            ui.label(title(header)).on_hover_text("부분 미리보기는 선택 주변에 8~24칸의 여유를 더해 원본 격자로 계산합니다. 경계와 패턴 밀도의 영향은 전체 적용 후 확인하세요.");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let state = if !inserting && inactive {
                    "비활성"
                } else if self.fast{
                    "빠른 보기"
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
        let before = if previous {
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
        if panel.mode != 1 && !out.draft.volume.physics_note.is_empty() {
            ui.add(Label::new(sub(&out.draft.volume.physics_note)).wrap());
        }
        if !out.note.is_empty() && panel.mode != 1 {
            ui.add(Label::new(sub(&out.note).color(BLUE)).wrap())
                .on_hover_text(&out.note);
        }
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
        painter.rect_filled(r, 12, chrome::CANVAS);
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
            } else if out.label.starts_with("높이") {
                "3D  ·  편집 결과".to_owned()
            } else {
                format!("3D  ·  {}", out.label)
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
            vec2(width, (ui.available_height() - 34.).max(32.)),
            Sense::hover(),
        );
        let inner = box_rect.shrink(8.);
        let span = vec2(
            cut.size(v).0 as f32 * v.pitch[1 - axis],
            v.height().max(old.height()).max(1) as f32 * v.unit,
        );
        let actual = span * (inner.width() / span.x).min(inner.height() / span.y);
        ui.painter().rect_filled(box_rect, 12, chrome::CANVAS);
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
    delta(prev, now, false)
}
pub(super) fn delta(prev: &Volume, now: &Volume, impact: bool) -> Option<Arc<Volume>> {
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
            bytes += after.len().max(before.len());
            if bytes > 64 * 1024 * 1024 || pairs.len() >= 200_000 {
                return None;
            }
            let id = if impact {
                let mut col: Vec<u8> = (0..before.len().max(after.len()))
                    .map(|z| {
                        let a = before.get(z).copied().unwrap_or(0);
                        let b = after.get(z).copied().unwrap_or(0);
                        match (a, b) {
                            (0, 0) => 0,
                            (0, _) => 20,
                            (_, 0) => 21,
                            _ if a != b => 22,
                            _ => 23,
                        }
                    })
                    .collect();
                while col.last() == Some(&0) {
                    col.pop();
                }
                stacks.push(col);
                (stacks.len() - 1) as u32
            } else if before == after {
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
        materials: if impact {
            Materials(
                [
                    [0, 190, 138],
                    [242, 60, 99],
                    [255, 166, 30],
                    [173, 184, 199],
                ]
                .into_iter()
                .map(|rgb| Material {
                    rgb,
                    ..Default::default()
                })
                .collect(),
            )
        } else {
            now.materials.clone()
        },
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
    fn preview_background_is_transparent_and_solid_has_opaque_pixels() {
        let v = Engine::default().run(&example(4), 0).unwrap();
        for fast in [false, true] {
            let image = render_preview(&v, Some(Camera::default()), fast).unwrap();
            assert_eq!(image[(0, 0)].a(), 0);
            assert!(image.pixels.iter().any(|c| c.a() == 255));
        }
    }

    #[test]
    fn local_nand_keeps_channel_and_physical_grid() {
        let p = example(5);
        let w = preview_window(&p, &p, Some(pos2(384., 384.)), false, 2).unwrap();
        assert_eq!(w.edit, w.base);
        let q = crop(&p, w.edit).unwrap();
        assert!(affordable(&q));
        assert_eq!(q.die.axes(), p.die.axes());
        assert_eq!(q.die.offset(0), w.edit[0] as f32);
        let v = Engine::default().run(&q, 2).unwrap();
        assert!(v.col(384 - w.edit[0], 384 - w.edit[1]).len() < v.height());
    }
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
        assert_eq!(
            section_image(&now, &old, xz, 1)[(9, 0)],
            Color32::TRANSPARENT
        );
        assert_eq!(section_image(&now, &old, xz, 0)[(9, 0)], render::color(8));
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
    fn final_preview_preserves_the_edited_steps_underlay_even_if_the_last_step_is_idle() {
        let mut source = example(0);
        source.steps.truncate(3);
        source.steps[2].off = true;
        let mut draft = source.clone();
        draft.steps[1].nm = 30.;
        let worker = Worker::new(Context::default(), &source, 2, Some(1));
        worker
            .tx
            .send((
                0,
                Job::Simulate(Arc::new(draft), 2, true, None),
                Camera::default(),
            ))
            .unwrap();
        let out = worker
            .rx
            .recv_timeout(Duration::from_secs(15))
            .unwrap()
            .1
            .unwrap();
        assert_eq!(out.label, "최종 구조");
        let height = |v: &Volume| v.coordinate(2, v.height());
        assert_eq!(height(&out.previous), 65.);
        assert_eq!(height(&out.draft.volume), 95.);
        assert_eq!(height(&out.original.unwrap().volume), 82.5);
    }
    #[test]
    fn longer_table_previews_both_original_and_appended_steps() {
        let mut source: Project =
            serde_json::from_str(include_str!("../examples/Target-DOE.json")).unwrap();
        source.steps.truncate(3);
        let mut draft = source.clone();
        draft.steps.extend([
            Step::new("deposit", 7, 3., -1),
            Step::new("deposit", 7, 4., -1),
        ]);
        let mut live = Preview {
            follow: Some(1),
            ..Default::default()
        };
        let ctx = Context::default();
        crate::ui::style(&ctx);
        let start = Instant::now();
        loop {
            let _ = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    live.mask_panel(ui, &source, 4, Ok(draft.clone()), None, false);
                });
            });
            assert!(live.error.is_empty(), "{}", live.error);
            if let Some(out) = &live.output {
                assert_eq!(out.original.as_ref().unwrap().volume.height(), 82);
                assert_eq!(out.draft.volume.height(), 89);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    #[test]
    fn preview_uses_real_process_and_limits_background_work() {
        let p = example(0);
        let mut engine = Engine::default();
        let Simulation {
            image: img,
            previous: before,
            ..
        } = image(&p, p.steps.len() - 1, &mut engine, None, false, |_, _| {}).unwrap();
        assert_eq!(
            before.height(),
            engine.run(&p, p.steps.len() - 2).unwrap().height()
        );
        assert!(img.pixels.iter().any(|&c| c != img.pixels[0]));
        assert!(!affordable(&example(5)));
    }
}

#[test]
fn padded_preview_sends_section_before_mesh() {
    let p = example(5);
    let roi = preview_window(&p, &p, Some(pos2(384., 384.)), true, 2).unwrap();
    assert!(roi.edit[2] == 144 || roi.edit[2] == 304);
    let w = Worker::new(Context::default(), &p, 2, None);
    w.tx.send((
        0,
        Job::Simulate(Arc::new(p), 2, false, Some(roi)),
        Camera::default(),
    ))
    .unwrap();
    let receive = || {
        w.rx.recv_timeout(Duration::from_secs(15))
            .unwrap()
            .1
            .unwrap()
    };
    let section = receive();
    assert!(section.section_only);
    let completed = receive();
    assert!(!completed.section_only);
    assert!(Arc::ptr_eq(&section.draft.volume, &completed.draft.volume));
}
#[test]
fn impact_palette_separates_add_remove_replace_and_unchanged() {
    let mut v = (*Engine::default().run(&example(0), 0).unwrap()).clone();
    v.ids.fill(0);
    v.stacks = vec![vec![1, 2, 0, 3]];
    let mut q = v.clone();
    q.stacks[0] = vec![1, 0, 7, 6];
    let impact = delta(&v, &q, true).unwrap();
    assert_eq!(impact.col(0, 0), [23, 21, 20, 22]);
    assert_eq!(q.col(0, 0), [1, 0, 7, 6]);
}

#[test]
fn large_field_cvd_add_preview_matches_applied_step() {
    let mut p = example(4);
    p.die = Die {
        w: 640,
        d: 512,
        unit: 0.5,
        ..Default::default()
    };
    p.masks = vec![Mask {
        name: "개구".into(),
        rects: vec![[314, 251, 326, 261]],
        ..Default::default()
    }];
    let mut deposit = Step::new("deposit", 4, 16., 0);
    deposit.invert = true;
    let mut cvd = Step::new("cvd", 2, 16., -1);
    cvd.params.insert("physics".into(), 1.);
    cvd.params.insert("timeSec".into(), 16.);
    p.steps.extend([deposit, cvd]);
    let mut engine = Engine::default();
    let preview = image(&p, 2, &mut engine, None, false, |_, _| {}).unwrap();
    assert!(preview
        .image
        .pixels
        .iter()
        .any(|&c| c != preview.image.pixels[0]));
    assert_eq!(preview.volume.height(), preview.previous.height() + 32);
    // The cap can close above the old rim. Check its entire cross-section
    // against a direct solve with the same opening and pitch.
    let mut local = p.clone();
    local.die.w = 64;
    local.die.d = 64;
    local.masks[0].rects = vec![[26, 27, 38, 37]];
    let reference = Engine::default().run(&local, 2).unwrap();
    for x in 0..64 {
        assert_eq!(preview.volume.col(288 + x, 256), reference.col(x, 32));
    }
    let rim = preview.previous.height();
    let center = preview.volume.col(320, 256);
    assert_eq!(center[rim - 16], 0);
    assert!(center.len() >= rim + 26);
    assert!(center[rim + 6..].iter().all(|&m| m == 2));
    let applied = Engine::default().run(&p, 2).unwrap();
    assert_eq!(preview.volume.stats(), applied.stats());
    for x in 0..640 {
        assert_eq!(preview.volume.col(x, 256), applied.col(x, 256));
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod input_tests;

#[cfg(test)]
#[path = "process_checks.rs"]
mod process_checks;
