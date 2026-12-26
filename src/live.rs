use super::*;
use std::sync::atomic::Ordering;

pub(super) fn affordable(p: &Project) -> bool {
    p.die.w * p.die.d <= 1_048_576 && p.estimate().mib < 1536.
}

pub(super) struct Effect {
    pub previous: Arc<Volume>,
    pub changed: bool,
    pub surface: Option<(f32, f32)>,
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
        Self {
            previous,
            changed,
            surface,
        }
    }
    pub fn label(&self) -> String {
        let hint = if self.changed { "" } else { "변화 없음" };
        match self.surface {
            Some((lo, hi)) if lo == hi => format!("직전 표면 {lo} nm  {hint}"),
            Some((lo, hi)) => format!("직전 표면 {lo}–{hi} nm  {hint}"),
            None => hint.into(),
        }
    }
}

fn image(
    p: &Project,
    step: usize,
    engine: &mut Engine,
) -> Result<(ColorImage, String, Arc<Volume>), String> {
    let prev = engine.run(p, step.checked_sub(1).ok_or("기판 단계")?)?;
    let v = engine.run(p, step)?;
    let effect = Effect::measure(p, step, prev, &v);
    let mut label = effect.label();
    if label.is_empty() {
        label = format!("높이 {} nm", v.coordinate(2, v.height()));
    }
    crate::runtime::check()?;
    let mesh = Mesh::build(&v, Slice::default())?;
    crate::runtime::check()?;
    let (im, _) = render::render(
        &v,
        &mesh,
        Camera {
            zoom: 1.2,
            ..Default::default()
        },
        500,
        230,
        false,
    );
    Ok((im, label, effect.previous))
}

type Input = (u64, Arc<Project>, usize);
type Output = (u64, Result<(ColorImage, String, Arc<Volume>), String>);
struct Worker {
    tx: mpsc::SyncSender<Input>,
    rx: mpsc::Receiver<Output>,
    ticket: crate::runtime::Ticket,
}
impl Worker {
    fn new(ctx: Context) -> Self {
        let (tx, inbox) = mpsc::sync_channel::<Input>(1);
        let (out, rx) = mpsc::sync_channel(1);
        let ticket: crate::runtime::Ticket = Default::default();
        let signal = ticket.clone();
        std::thread::spawn(move || {
            let mut engine = Engine::default();
            while let Ok((n, p, i)) = inbox.recv() {
                crate::runtime::begin(signal.clone(), n);
                let result = image(&p, i, &mut engine);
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
    output: Option<(TextureHandle, String)>,
    pub before: Option<Arc<Volume>>,
    error: String,
}
impl Preview {
    fn update(&mut self, ctx: &Context, step: usize, draft: Result<Project, String>) {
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
        let w = self.worker.get_or_insert_with(|| Worker::new(ctx.clone()));
        if let Some(p) = p {
            self.last = Some((Arc::new(p), step));
            self.due = Some(Instant::now() + Duration::from_millis(155));
            w.ticket.fetch_add(1, Ordering::Relaxed);
            self.output = None;
            // Keep the previous surface available to snap against during a drag.
            self.error.clear();
        }
        let id = w.ticket.load(Ordering::Relaxed);
        while let Ok((n, result)) = w.rx.try_recv() {
            if n == id {
                match result {
                    Ok((im, text, previous)) => {
                        self.before = Some(previous);
                        self.output = Some((
                            ctx.load_texture("preview", im, TextureOptions::LINEAR),
                            text,
                        ))
                    }
                    Err(e) => self.error = e,
                }
            }
        }
        if let Some(due) = self.due {
            if due > Instant::now() {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            } else if let Some((p, i)) = &self.last {
                if w.tx.try_send((id, p.clone(), *i)).is_ok() {
                    self.due = None;
                } else {
                    ctx.request_repaint_after(Duration::from_millis(60));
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
        self.update(ui.ctx(), step, draft());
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
        if let Some((t, status)) = &self.output {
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
        w: now.w,
        d: now.d,
        unit: now.unit,
        pitch: now.pitch,
        origin: now.origin,
        peak: now.peak,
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
    fn preview_uses_real_process_and_limits_background_work() {
        let p = example(0);
        let mut engine = Engine::default();
        let (img, _, before) = image(&p, p.steps.len() - 1, &mut engine).unwrap();
        assert_eq!(
            before.height(),
            engine.run(&p, p.steps.len() - 2).unwrap().height()
        );
        assert!(img.pixels.iter().any(|&c| c != img.pixels[0]));
        assert!(!affordable(&example(5)));
    }
}
