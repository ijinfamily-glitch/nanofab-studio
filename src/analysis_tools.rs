use super::*;
use crate::runtime;
type Site = [usize; 3];
type LocalReading = (u64, Site, Option<(f32, V)>, f32);
type Result<T> = std::result::Result<T, String>;
type V = [f32; 3];

struct Job<T> {
    ticket: runtime::Ticket,
    rx: mpsc::Receiver<Result<T>>,
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.ticket.store(1, std::sync::atomic::Ordering::Relaxed);
    }
}
impl<T: Send + 'static> Job<T> {
    fn launch(ctx: &Context, run: impl FnOnce() -> Result<T> + Send + 'static) -> Self {
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let ticket = runtime::Ticket::default();
        let id = ticket.clone();
        std::thread::spawn(move || {
            runtime::begin(id, 0);
            let result = run();
            if tx.send(result).is_ok() {
                ctx.request_repaint();
            }
        });
        Self { ticket, rx }
    }
}
struct Picture {
    image: Option<ColorImage>,
    texture: Option<TextureHandle>,
    label: String,
}
impl Picture {
    fn new(v: &Volume, y: usize, label: String) -> Self {
        let image = views::section_image(
            v,
            Slice {
                axis: 1,
                pos: y,
                ..Default::default()
            },
            [176, 76],
            v.height().max(1),
        );
        Self {
            image: Some(image),
            texture: None,
            label,
        }
    }
    fn show(&mut self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(176., 76.), Sense::hover());
        if !ui.is_rect_visible(r) {
            return;
        }
        if let Some(img) = self.image.take() {
            self.texture = Some(ui.ctx().load_texture("stage", img, TextureOptions::NEAREST));
        }
        if let Some(t) = &self.texture {
            ui.painter().image(
                t.id(),
                r,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                WHITE,
            );
        }
    }
}
#[derive(Default)]
struct Report {
    pictures: Vec<Picture>,
    owners: Vec<(usize, usize, usize, u8)>,
    pockets: Vec<(Site, u64)>,
    pores: Vec<(usize, Site, u64, u64)>,
    vector: Option<([Site; 2], f32)>,
    roi: Option<focus::Target>,
    note: String,
}
// Six-connected sealed pockets. Expand only enclosed gas, never the full die.
fn pockets(v: &Volume) -> Result<Vec<(Site, u64)>> {
    let (pool, ids) = crate::compressed::outside(v)?;
    let air: Vec<Vec<_>> = pool
        .iter()
        .map(|col| {
            col.iter()
                .enumerate()
                .filter_map(|(z, &m)| (m == 0).then_some(z))
                .collect()
        })
        .collect();
    let mut cells = std::collections::HashSet::new();
    let mut out = vec![];
    for (i, &id) in ids.iter().enumerate() {
        if i.is_multiple_of(65536) {
            runtime::check()?;
        }
        for &z in &air[id as usize] {
            cells.insert((i, z));
        }
    }
    let mut queue = vec![];
    for (i, &id) in ids.iter().enumerate() {
        if i.is_multiple_of(65536) {
            runtime::check()?;
        }
        for &z in &air[id as usize] {
            if !cells.remove(&(i, z)) {
                continue;
            }
            queue.push((i, z));
            let mut count = 0u64;
            while let Some((j, k)) = queue.pop() {
                count += 1;
                for q in crate::engine::neighbors(j, v.w, ids.len())
                    .into_iter()
                    .flatten()
                    .map(|l| (l, k))
                    .chain([(j, k.wrapping_sub(1)), (j, k + 1)])
                {
                    if cells.remove(&q) {
                        queue.push(q);
                    }
                }
            }
            out.push(([i % v.w, i / v.w, z], count));
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.1));
    Ok(out)
}
fn history(p: &Project, end: usize, [x, mut y, _]: Site) -> Result<Report> {
    p.validate()?;
    let mut out = Report::default();
    let mut v = Volume::new(&p.die);
    v.materials = p.materials.clone();
    let mut owners = vec![];
    let flip = |s: &Step| !s.off && s.op == "flip";
    if p.steps[..=end].iter().filter(|s| flip(s)).count() % 2 == 1 {
        y = v.d - 1 - y;
    }
    for (i, s) in p.steps[..=end].iter().enumerate() {
        runtime::check()?;
        let mut old = v.col(x, y).to_vec();
        if flip(s) {
            old.resize(v.height(), 0);
            owners.resize(old.len(), 0);
            old.reverse();
            owners.reverse();
            y = v.d - 1 - y;
        }
        v.apply(p, s)?;
        v.peak = v.peak.max(v.height());
        let now = v.col(x, y);
        owners.resize(now.len(), i);
        for (z, &m) in now.iter().enumerate() {
            if old.get(z) != Some(&m) {
                owners[z] = i;
            }
        }
        let (count, seams, site) = crate::compressed::void_report(&v)?;
        if let Some(site) = site {
            out.pores.push((i, site, count, seams));
            if i == end {
                if count <= 1_000_000 {
                    out.pockets = pockets(&v)?;
                } else {
                    out.note = "밀폐 공극 100만 셀 초과 · 단계별 합계만 표시합니다.".into();
                }
            }
        }
        out.pictures.push(Picture::new(
            &v,
            y,
            format!(
                "{:02}  {}    ·    {:.2} nm{}",
                i + 1,
                s.name,
                v.front_nm(x, y),
                if count > 0 { "  ·  공극" } else { "" }
            ),
        ));
    }
    let now = v.col(x, y);
    let mut z = 0;
    while z < now.len() {
        let low = z;
        z += 1;
        while z < now.len() && owners[z] == owners[low] && now[z] == now[low] {
            z += 1;
        }
        if now[low] != 0 {
            out.owners.push((low, z, owners[low], now[low]));
        }
    }
    Ok(out)
}
// Estimate the local normal at the closest interface, then traverse the
// anisotropic cells in both directions from the probe center.
fn thickness(v: &Volume, q: Site) -> Option<(f32, V)> {
    let m = v.at(q[0], q[1], q[2]);
    if m == 0 {
        return None;
    }
    let dims = [v.w, v.d, v.height()];
    let inside = |a: Site| (0..3).all(|i| a[i] < dims[i]) && v.at(a[0], a[1], a[2]) == m;
    let mut nearest = f32::INFINITY;
    let mut edge = q;
    let mut axis = 2;
    for i in [2, 0, 1] {
        for dir in [-1, 1] {
            let mut a = q;
            loop {
                let prev = a;
                a[i] = a[i].wrapping_add_signed(dir);
                if !inside(a) {
                    let dist = (prev[i].abs_diff(q[i]) as f32 + 0.5) * v.pitch[i];
                    if dist < nearest {
                        nearest = dist;
                        edge = prev;
                        axis = i;
                    }
                    break;
                }
            }
        }
    }
    let mut n = [0.; 3];
    for x in -2..=2 {
        for y in -2..=2 {
            for z in -2..=2 {
                let delta = [x, y, z];
                let a = std::array::from_fn(|i| edge[i].wrapping_add_signed(delta[i]));
                if inside(a) {
                    for i in 0..3 {
                        n[i] += delta[i] as f32 / v.pitch[i];
                    }
                }
            }
        }
    }
    let d = n.iter().map(|a| a * a).sum::<f32>().sqrt();
    if d < 1e-5 {
        n = [0.; 3];
        n[axis] = 1.;
    } else {
        n = n.map(|a| a / d);
    }
    let chord = |sign: f32| {
        let step: V = std::array::from_fn(|i| v.pitch[i] / n[i].abs());
        let mut t = step.map(|a| a * 0.5);
        let mut a = q;
        loop {
            let next = t[0].min(t[1]).min(t[2]);
            for i in 0..3 {
                if t[i] <= next + 1e-5 {
                    a[i] = a[i].wrapping_add_signed(if sign * n[i] > 0. { 1 } else { -1 });
                    t[i] += step[i];
                }
            }
            if !inside(a) {
                return next;
            }
        }
    };
    Some((chord(1.) + chord(-1.), n))
}
fn distance(v: &Volume, pair: [u8; 2]) -> Result<Report> {
    let film = (1..=3).find(|a| !pair.contains(a)).unwrap();
    let gap = crate::metrology::isolation(v, pair, film)?;
    let b = gap.closest;
    let z: Vec<_> = v
        .stacks
        .iter()
        .map(|c| {
            c.iter()
                .enumerate()
                .filter_map(|(k, &m)| (m == pair[0]).then_some(k))
                .min_by_key(|k| k.abs_diff(b[2]))
        })
        .collect();
    let mut a = b;
    let mut best = f32::INFINITY;
    for (j, &id) in v.ids.iter().enumerate() {
        if let Some(k) = z[id as usize] {
            let q = [j % v.w, j / v.w, k];
            let d = (0..3)
                .map(|i| (q[i].abs_diff(b[i]).saturating_sub(1) as f32 * v.pitch[i]).powi(2))
                .sum::<f32>();
            if d < best {
                a = q;
                best = d;
            }
        }
    }
    Ok(Report {
        vector: Some(([a, b], best.sqrt())),
        ..Default::default()
    })
}
fn convergence(
    p: &Project,
    v: &Volume,
    end: usize,
    mut q: Site,
    mode: usize,
    m: u8,
) -> Result<Report> {
    if mode == 1 {
        q = targets::thin(v, m)?.1;
    }
    if mode == 2 {
        q = targets::extrema(v, false, false)?.1;
    }
    let mut out = Report::default();
    let mut pitch = v.pitch;
    let mut levels = vec![pitch];
    for _ in 0..2 {
        pitch = pitch.map(|a| {
            crate::grid::UNITS
                .into_iter()
                .rev()
                .find(|&b| b < a && crate::grid::ticks(a).is_multiple_of(crate::grid::ticks(b)))
                .unwrap_or(a)
        });
        if levels.last() == Some(&pitch) {
            break;
        }
        levels.push(pitch);
    }
    let mut roi = [0; 4];
    for i in 0..2 {
        let size = [v.w, v.d][i];
        let width = ((180. * pitch[i] / v.pitch[i]) as usize)
            .clamp(4, 80)
            .min(size);
        roi[i] = q[i].saturating_sub(width / 2).min(size - width);
        roi[i + 2] = width;
        // Keep both walls around the measured opening, including when the
        // probe is near an edge. A crop through the hole would erase its CD.
        let floor = v.col(q[0], q[1]).len();
        let wall = |j| {
            if i == 0 {
                v.at(j, q[1], floor) != 0
            } else {
                v.at(q[0], j, floor) != 0
            }
        };
        if let (Some(left), Some(right)) = (
            (0..q[i]).rev().find(|&j| wall(j)),
            (q[i] + 1..size).find(|&j| wall(j)),
        ) {
            let lo = roi[i].min(left.saturating_sub(4));
            let hi = (roi[i] + width).max((right + 5).min(size));
            if hi - lo <= 512 {
                roi[i] = lo;
                roi[i + 2] = hi - lo;
            } else {
                out.note
                    .push_str("개구 폭이 국소 계산 한도를 넘어 CD가 누락될 수 있습니다. ");
            }
        }
    }
    let [x, y, _] = v.position_nm(q);
    out.note.push_str(&format!("중심 X {x:.1}  Y {y:.1} nm  ·  동일한 국소 영역  ·  전체 구조와 경계 조건이 다를 수 있습니다."));
    let mut last = None::<f32>;
    for axes in levels {
        runtime::check()?;
        let run = || -> Result<Arc<Volume>> {
            let sub = p.region_xyz(roi, axes)?;
            if sub.estimate().mib > 2048. {
                return Err("국소 계산 예상 메모리 2 GiB 초과".into());
            }
            Engine::default().run(&sub, end)
        };
        let a = match run() {
            Ok(a) => a,
            Err(e) => {
                out.note.push_str(&format!("\n{axes:?} · {e}"));
                continue;
            }
        };
        let at =
            |i: usize| (((q[i] - roi[i]) as f32 + 0.5) * v.pitch[i] / axes[i]).floor() as usize;
        let (x, y) = (at(0).min(a.w - 1), at(1).min(a.d - 1));
        let h = a.front_nm(x, y);
        let t = a.col(x, y).iter().filter(|&&id| id == m).count() as f32 * axes[2];
        let cd = crate::inspect::opening_axis(&a, x, y, false)
            .map_or("—".into(), |o| format!("{:.2}", o.cd[2]));
        let delta = last.map_or(String::new(), |n| format!("   ΔZ {:+.2}", h - n));
        out.pictures.push(Picture::new(
            &a,
            y,
            format!("XYZ {axes:?} nm\n높이 {h:.2}{delta}  ·  바닥 CD {cd}  ·  막 합 {t:.2} nm"),
        ));
        last = Some(h);
        out.roi = Some((roi, axes));
    }
    if out.pictures.len() < 2 {
        out.note.push_str("\n비교 가능한 추가 격자가 없습니다.");
    }
    Ok(out)
}
fn cd_curve(v: &Volume, [x, y, _]: Site, yz: bool) -> Vec<f32> {
    let (a, b, n) = if yz { (y, x, v.d) } else { (x, y, v.w) };
    let Some(h) = crate::inspect::opening_axis(v, a, b, yz) else {
        return vec![];
    };
    let z0 = v.col(x, y).len();
    let steps = (h.depth / v.unit).round() as usize;
    (0..steps)
        .rev()
        .map(|k| {
            let at = |i| {
                if yz {
                    v.at(b, i, z0 + k)
                } else {
                    v.at(i, b, z0 + k)
                }
            };
            let l = (0..a).rev().find(|&i| at(i) != 0);
            let r = (a + 1..n).find(|&i| at(i) != 0);
            l.zip(r).map_or(f32::NAN, |(l, r)| {
                (r - l - 1) as f32 * v.pitch[usize::from(yz)]
            })
        })
        .collect()
}
fn graph(ui: &mut Ui, data: &[f32], dz: f32) {
    if data.is_empty() {
        ui.label(sub(
            "이 방향으로 양쪽이 닫힌 홀이 없습니다. 개구 안을 선택하세요.",
        ));
        return;
    }
    let max = data.iter().copied().fold(0., f32::max).max(0.1);
    let (r, resp) = ui.allocate_exact_size(vec2(612., 132.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 8., SOFT);
    let a = r.shrink2(vec2(48., 22.));
    let pt = |k: usize| {
        pos2(
            a.left() + k as f32 / (data.len() - 1).max(1) as f32 * a.width(),
            a.bottom() - data[k] / max * a.height(),
        )
    };
    txt(
        p,
        r.left_top() + vec2(9., 5.),
        Align2::LEFT_TOP,
        format!("CD  {max:.2} nm"),
        12.,
        true,
        INK,
    );
    txt(
        p,
        r.right_bottom() - vec2(9., 4.),
        Align2::RIGHT_BOTTOM,
        format!("입구 → 깊이 {:.2} nm", data.len() as f32 * dz),
        12.,
        false,
        MUTED,
    );
    p.hline(a.x_range(), a.bottom(), Stroke::new(1., LINE));
    for k in 0..data.len() {
        if data[k].is_finite() {
            p.circle_filled(pt(k), 1.8, BLUE);
            if k > 0 && data[k - 1].is_finite() {
                p.line_segment([pt(k - 1), pt(k)], Stroke::new(2., BLUE));
            }
        }
    }
    if let Some(pos) = resp.hover_pos() {
        let k = (((pos.x - a.left()) / a.width()).clamp(0., 1.) * (data.len() - 1) as f32).round()
            as usize;
        if data[k].is_finite() {
            p.circle_filled(pt(k), 4., WARN);
            txt(
                p,
                r.right_top() - vec2(10., -4.),
                Align2::RIGHT_TOP,
                format!("깊이 {:.2}  ·  CD {:.2} nm", (k as f32 + 0.5) * dz, data[k]),
                13.,
                true,
                BLUE,
            );
        }
    }
}
fn explode(v: &Volume, m: u8, gap: usize) -> Result<Volume> {
    let dz = v.height() + gap;
    if dz.saturating_mul(v.stacks.len()) > 128 << 20 || v.bytes() > 512 << 20 {
        return Err("분해도 용량 초과 · 영역을 줄이세요".into());
    }
    let mut out = v.clone();
    out.carry = None;
    let mut found = false;
    for c in &mut out.stacks {
        if !c.contains(&m) {
            continue;
        }
        found = true;
        let len = c.len();
        c.resize(len + dz, 0);
        for i in 0..len {
            if c[i] == m {
                c[i] = 0;
                c[i + dz] = m;
            }
        }
        while c.last() == Some(&0) {
            c.pop();
        }
    }
    if !found {
        return Err("선택한 재료가 없습니다".into());
    }
    Ok(out)
}
#[derive(Default)]
pub(super) struct Tools {
    key: Option<(u64, usize, Site, [u8; 2], usize)>,
    work: Option<Job<Report>>,
    report: Report,
    source: usize,
    mat: [u8; 2],
    map: usize,
    axis: usize,
    curve: Vec<f32>,
    cds: Vec<Option<f32>>,
    pub speed: usize,
    gap: usize,
    explode: bool,
    local: Option<LocalReading>,
    vector: Option<(u64, [Site; 2], f32)>,
    drag: Option<(u64, usize, usize, Job<Picture>)>,
    hover: Option<Picture>,
}
impl Tools {
    pub(super) fn invalidate(&mut self) {
        self.work = None;
        self.key = None;
        self.report = Report::default();
        self.drag = None;
        self.hover = None;
        self.vector = None;
    }
    pub(super) fn overlay(&self, gen: u64, p: &Painter, project: impl Fn(Site) -> Pos2) {
        if let Some((_, [a, b], dist)) = self.vector.filter(|s| s.0 == gen) {
            let (a, b) = (project(a), project(b));
            p.line_segment([a, b], Stroke::new(4., WHITE));
            p.line_segment([a, b], Stroke::new(2., WARN));
            for q in [a, b] {
                p.circle(q, 4., WARN, Stroke::new(1., WHITE));
            }
            txt(
                p,
                a.lerp(b, 0.5) - vec2(0., 8.),
                Align2::CENTER_BOTTOM,
                format!("{dist:.2} nm"),
                14.,
                true,
                WARN,
            );
        }
    }
    pub(super) fn drag_preview(
        &mut self,
        ui: &Ui,
        p: &Project,
        selected: &std::collections::BTreeSet<usize>,
        id: u64,
        source: usize,
        gap: usize,
    ) {
        if self
            .drag
            .as_ref()
            .is_none_or(|a| (a.0, a.1, a.2) != (id, source, gap))
        {
            let mut q = p.clone();
            self.hover = None;
            self.drag = None;
            let Some(end) =
                sequence::reorder(&mut q.steps, &mut selected.clone(), source, gap, true)
            else {
                return;
            };
            self.drag = Some((
                id,
                source,
                gap,
                Job::launch(ui.ctx(), move || {
                    std::thread::sleep(Duration::from_millis(155));
                    runtime::check()?;
                    let v = Engine::default().run(&q, end)?;
                    Ok(Picture::new(
                        &v,
                        v.d / 2,
                        format!("{}단계 배치 후 · 중앙 XZ", end + 1),
                    ))
                }),
            ));
        }
        if let Some((_, _, _, job)) = &self.drag {
            if let Ok(data) = job.rx.try_recv() {
                self.hover = data.ok();
            }
            if let Some(pic) = &mut self.hover {
                let pos = ui.input(|i| i.pointer.hover_pos().unwrap_or_default()) + vec2(28., 5.);
                Area::new("insert-preview".into())
                    .interactable(false)
                    .order(Order::Tooltip)
                    .fixed_pos(pos)
                    .show(ui.ctx(), |ui| {
                        Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(sub(&pic.label));
                            pic.show(ui);
                        });
                    });
            }
        }
    }
}
impl Studio {
    pub(super) fn tools_panel(&mut self, ui: &mut Ui, tab: usize) -> Option<usize> {
        let ws = self.view.as_ref()?;
        let v = ws.v.clone();
        let end = self.end();
        let mut q = self.probe.filter(|q| q[0] < v.w && q[1] < v.d).unwrap_or([
            v.w / 2,
            v.d / 2,
            usize::MAX,
        ]);
        if q[2] >= v.height() {
            q[2] = v.col(q[0], q[1]).len().saturating_sub(1);
        }
        let [x, y, z] = q;
        let a = &mut self.tools;
        if a.mat[0] == 0 {
            a.mat = [2, 1];
        }
        let [xx, yy, zz] = v.position_nm(q);
        ui.label(sub(format!(
            "{}단계   ·   {}  X {xx:.1}   Y {yy:.1}   Z {zz:.1} nm",
            end + 1,
            if self.probe.is_some() {
                "선택 위치"
            } else {
                "중앙 열"
            }
        )));
        let mut shading = false;
        let mut launch = false;
        let mut focus = None;
        let mut go = None;
        let mut locate = None;
        let mut export = None;
        match tab {
            4 => {
                if a.local.is_none_or(|s| (s.0, s.1) != (self.gen, q)) {
                    a.local = Some((self.gen, q, thickness(&v, q), v.front_nm(x, y)));
                }
                if let Some((_, _, Some((t, n)), front)) = a.local {
                    ui.label(title(format!(
                        "{}   ·   국소 법선 두께 ≈ {t:.2} nm    ·    표면 {:.2} nm",
                        v.materials.name(v.at(x, y, z) as usize),
                        front
                    )))
                    .on_hover_text(format!(
                        "인접 계면 기울기 추정 {n:.2?} · 선택 복셀 중심을 지나는 길이"
                    ));
                }
                segment(ui, &["홀 CD · X", "홀 CD · Y"], &mut a.axis, 110.);
                ui.horizontal(|ui| {
                    metrics::choose(ui, &v.materials, "gap-a", &mut a.mat[0], 110.);
                    metrics::choose(ui, &v.materials, "gap-b", &mut a.mat[1], 110.);
                    launch = button(ui, "3D 최단 거리", true).clicked();
                    if ui.button("거리선 지우기").clicked() {
                        a.vector = None;
                    }
                });
            }
            5 => {
                segment(
                    ui,
                    &["선택 위치", "가장 얇은 막", "최소 개구 X"],
                    &mut a.source,
                    142.,
                );
                ui.horizontal(|ui| {
                    metrics::choose(ui, &v.materials, "thin-a", &mut a.mat[0], 120.);
                    launch = button(ui, "자동 국소 정밀 계산", true).clicked();
                });
                ui.label(sub("원본과 더 작은 격자에서 같은 위치를 비교합니다. ΔZ는 앞 격자와의 높이 차이입니다."));
            }
            6 => {
                launch = button(ui, "이 열의 형상과 공극 추적", true).clicked();
                ui.label(sub("재료가 바뀐 마지막 단계로 구분합니다. 같은 재료가 연속 증착된 층도 위치별로 구분합니다."));
            }
            _ => {
                ui.label(title("3D 절단면 · 남기는 쪽을 각도로 지정"));
                for (i, plane) in self.cam.planes.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            let mut on = plane[3] > 0.;
                            if ui.checkbox(&mut on, format!("면 {}", i + 1)).changed() {
                                plane[3] = f32::from(on);
                                if on && i == 1 && plane[0] == 0. {
                                    plane[0] = 90.;
                                }
                            }
                            for (j, name) in ["방위 °", "경사 °", "중심 이동 nm"].iter().enumerate()
                            {
                                let max = [180., 90., 100000.][j];
                                ui.label(*name);
                                ui.add(DragValue::new(&mut plane[j]).speed(0.5).range(-max..=max));
                            }
                        });
                    });
                }
                if ui
                    .checkbox(&mut self.smooth, "곡면 음영 · 재료별 반사")
                    .changed()
                {
                    shading = true;
                }
                if let Some(i) = ui
                    .horizontal(|ui| {
                        ui.label("공정 재생");
                        segment(ui, &["기본", "느리게", "빠르게"], &mut a.speed, 85.);
                        if ui.button("처음부터 재생").clicked() {
                            self.play = Some(Instant::now());
                            return Some(0);
                        }
                        None
                    })
                    .inner
                {
                    go = Some(i);
                }
                ui.separator();
                ui.label(title("3D 이미지 · 현재 시점"));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut a.explode, "선택 재료 위로 분리");
                    metrics::choose(ui, &v.materials, "explode", &mut a.mat[0], 100.);
                    ui.add(
                        DragValue::new(&mut a.gap)
                            .range(0..=300)
                            .suffix(" 격자 간격"),
                    );
                });
                ui.horizontal(|ui| {
                    launch = button(ui, "미리 보기", true).clicked();
                    if ui.button("4K PNG 저장").clicked() {
                        export = dialog(Some("NanoFab-4K.png"), "png");
                        launch = export.is_some();
                    }
                });
                ui.label(sub("이미지는 버튼을 누른 시점의 상태입니다. 분해도는 원본 구조와 측정에 영향을 주지 않습니다."));
            }
        }
        let key = (
            self.gen,
            tab,
            q,
            a.mat,
            if tab == 4 { a.axis } else { a.source },
        );
        if a.key != Some(key) {
            a.work = None;
            a.report = Report::default();
            a.key = Some(key);
            a.curve.clear();
            a.cds.clear();
            if tab == 4 {
                a.vector = None;
                a.curve = cd_curve(&v, q, a.axis == 1);
            }
        }
        if tab == 4 {
            graph(ui, &a.curve, v.unit);
            let rows = &ws.outcome.apertures.rows;
            if !rows.is_empty() {
                segment(ui, &["바닥 CD", "최대 깊이", "도달률"], &mut a.map, 108.);
                if a.map == 0 && a.cds.is_empty() {
                    a.cds = rows
                        .iter()
                        .take(4096)
                        .map(|r| {
                            let [x, y] = r.probe;
                            if a.axis == 1 {
                                crate::inspect::opening_axis(&v, y, x, true)
                            } else {
                                crate::inspect::opening(&v, x, y)
                            }
                            .map(|o| o.cd[2])
                        })
                        .collect();
                }
                let val = |i: usize| {
                    let r = &rows[i];
                    match a.map {
                        0 => a.cds[i],
                        1 => Some(r.depth[1] as f32 * v.unit),
                        _ => Some(100. * r.hit as f32 / r.area as f32),
                    }
                };
                let n = rows.len().min(4096);
                let max = (0..n).filter_map(val).fold(0., f32::max).max(0.1);
                let (rect, resp) = ui.allocate_exact_size(vec2(612., 185.), Sense::click());
                ui.painter().rect_filled(rect, 8., SOFT);
                let r = rect.shrink(12.);
                let mut closest = 12.;
                for (i, row) in rows.iter().take(n).enumerate() {
                    let [cx, cy] = row.probe;
                    let pt = r.min
                        + vec2(
                            (cx as f32 + 0.5) / v.w as f32,
                            (cy as f32 + 0.5) / v.d as f32,
                        ) * r.size();
                    let color = val(i).map_or(MUTED, |x| {
                        Color32::from_rgb(
                            (230. - 200. * x / max) as u8,
                            105,
                            (40. + 200. * x / max) as u8,
                        )
                    });
                    ui.painter()
                        .circle_filled(pt, if n < 100 { 7. } else { 3. }, color);
                    if let Some(pos) = resp.hover_pos() {
                        let d = pt.distance(pos);
                        if d < closest {
                            closest = d;
                            if resp.clicked() {
                                locate = Some([cx, cy, v.col(cx, cy).len().saturating_sub(1)]);
                            }
                            txt(
                                ui.painter(),
                                rect.left_top() + vec2(8., 3.),
                                Align2::LEFT_TOP,
                                format!(
                                    "#{}  {}",
                                    row.id,
                                    val(i).map_or("측정 불가".into(), |t| format!(
                                        "{t:.2} {}",
                                        if a.map == 2 { "%" } else { "nm" }
                                    ))
                                ),
                                13.,
                                true,
                                INK,
                            );
                        }
                    }
                }
                ui.label(sub(format!("개구 {n}/{}개  ·  주황 0 → 파랑 {max:.2} {}  ·  회색 측정 불가  ·  클릭해 이동",rows.len(),if a.map==2{"%"}else{"nm"})));
            }
        }
        if launch {
            let p = self.p.clone();
            let v = v.clone();
            let source = a.source;
            let pair = a.mat;
            let cam = self.cam;
            let smooth = self.smooth;
            let opacity = self.opacity;
            let slice = self.slice;
            let gap = a.gap;
            let split = a.explode;
            let ab = self.ab.filter(|_| slice.cut);
            let region = self.review.box_xy;
            a.report = Report::default();
            a.work = Some(Job::launch(ui.ctx(), move || match tab {
                4 => distance(&v, pair),
                5 => convergence(&p, &v, end, q, source, pair[0]),
                6 => history(&p, end, q),
                _ => {
                    let expanded;
                    let mut cut = slice;
                    cut.pos = cut.pos.min(cut.dims(&v)[cut.axis] - 1);
                    let scene = if split {
                        expanded = explode(&v, pair[0], gap)?;
                        cut.cut = false;
                        &expanded
                    } else {
                        &*v
                    };
                    if ab.is_some() {
                        cut.cut = false;
                    }
                    let mesh = Mesh::update(
                        scene,
                        cut,
                        opacity,
                        if split { None } else { ab },
                        region,
                        None,
                    )?;
                    let (w, h) = if export.is_some() {
                        (3840, 2160)
                    } else {
                        (960, 540)
                    };
                    runtime::check()?;
                    let (img, _) = render::render_surface(scene, &mesh, cam, w, h, true, smooth);
                    let mut report = Report::default();
                    if let Some(path) = export {
                        let colors: Vec<_> = img
                            .pixels
                            .iter()
                            .map(|p| u32::from_be_bytes([0, p.r(), p.g(), p.b()]))
                            .collect();
                        runtime::check()?;
                        crate::platform::save_png(&path, w, h, &colors)?;
                        report.note = format!("저장 완료 · {}", path.display());
                    } else {
                        report.pictures.push(Picture {
                            image: Some(img),
                            texture: None,
                            label: String::new(),
                        });
                    }
                    Ok(report)
                }
            }));
        }
        if let Some(job) = &a.work {
            match job.rx.try_recv() {
                Ok(result) => {
                    a.work = None;
                    match result {
                        Ok(r) => {
                            a.report = r;
                            if let Some((pair, d)) = a.report.vector {
                                a.vector = Some((self.gen, pair, d));
                            }
                        }
                        Err(e) => a.report.note = e,
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    a.work = None;
                    a.report.note = "계산이 종료되었습니다".into();
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if ui.button("계산 중단").clicked() {
                            a.work = None;
                        }
                    });
                }
            }
        }
        let report = &mut a.report;
        if !report.note.is_empty() {
            ui.label(&report.note);
        }
        if let Some(([a, b], d)) = report.vector {
            ui.label(title(format!("최단 표면 거리 {d:.3} nm  ·  3D에 표시")));
            ui.label(sub(format!(
                "{:?} → {:?} nm",
                v.position_nm(a),
                v.position_nm(b)
            )));
        }
        if let Some(target) = report.roi {
            if ui.button("마지막 격자로 단면 · 3D 열기").clicked() {
                focus = Some(target);
            }
        }
        if tab == 6 && !report.pictures.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for &(lo, hi, i, m) in report.owners.iter().rev() {
                    let text = format!(
                        "{}  {:.1}–{:.1} nm  ·  {}단계",
                        v.materials.name(m as usize),
                        lo as f32 * v.unit,
                        hi as f32 * v.unit,
                        i + 1
                    );
                    if ui.selectable_label((lo..hi).contains(&z), text).clicked() {
                        go = Some(i);
                    }
                }
            });
            if report.pores.is_empty() {
                ui.label(sub("밀폐 공극 없음"));
            } else {
                ui.collapsing(format!("첫 밀폐 공극 {}단계 · 단계별 전체 부피 보기",report.pores[0].0+1),|ui|{
                    for &(i,site,n,seam)in &report.pores{
                        if ui.button(format!("{}단계  ·  {:.2} nm³   ·   한 층 공극 {seam}셀   ·   첫 위치 {:?} nm",i+1,n as f32*v.pitch.iter().product::<f32>(),v.position_nm(site))).clicked(){go=Some(i);self.lab.locate=Some((site,1));}
                    }
                });
            }
            if !report.pockets.is_empty() {
                ui.collapsing(
                    format!(
                        "현재 밀폐 공극 {}개 · 큰 순서로 최대 100개",
                        report.pockets.len()
                    ),
                    |ui| {
                        for (i, &(site, n)) in report.pockets.iter().take(100).enumerate() {
                            if ui
                                .button(format!(
                                    "#{}   {:.2} nm³  ·  {:?} nm",
                                    i + 1,
                                    n as f32 * v.pitch.iter().product::<f32>(),
                                    v.position_nm(site)
                                ))
                                .clicked()
                            {
                                locate = Some(site);
                            }
                        }
                    },
                );
            }
            ui.label(sub(
                "공정 전 → 후   ·   같은 열을 지나는 XZ 단면   ·   단계마다 높이 맞춤",
            ));
        }
        for i in 0..report.pictures.len() {
            let (before, after) = report.pictures.split_at_mut(i);
            let pic = &mut after[0];
            if tab == 7 {
                if let Some(img) = pic.image.take() {
                    pic.texture =
                        Some(ui.ctx().load_texture("export", img, TextureOptions::LINEAR));
                }
                if let Some(t) = &pic.texture {
                    ui.image((t.id(), vec2(608., 342.)));
                }
                continue;
            }
            ui.horizontal(|ui| {
                if tab == 6 {
                    if let Some(old) = before.last_mut() {
                        old.show(ui);
                    } else {
                        ui.allocate_space(vec2(176., 76.));
                    }
                }
                pic.show(ui);
                ui.vertical(|ui| {
                    ui.label(&pic.label);
                    if tab == 6 && ui.button("공정 편집").clicked() {
                        go = Some(i);
                    }
                });
            });
        }
        if shading {
            if let Some(ws) = &mut self.view {
                ws.frame = None;
            }
        }
        if let Some((roi, axes)) = focus {
            self.focus.start(&self.p, roi, axes);
            self.run();
        }
        if let Some(site) = locate {
            self.focus_location(site, &v);
            self.through(1, site);
        }
        if go.is_some() {
            self.tab = 0;
        }
        go
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn demo() -> Project {
        serde_json::from_str(include_str!("../examples/Target-DOE.json")).unwrap()
    }
    #[test]
    fn contact_analysis_and_local_replay() {
        let p = demo();
        let v = Engine::default().run(&p, 3).unwrap();
        let q = [65, 55, v.col(65, 55).len() - 1];
        assert_eq!(cd_curve(&v, q, false).len(), 55);
        assert_eq!(cd_curve(&v, q, true)[0], 20.);
        let (t, _) = thickness(&v, q).unwrap();
        assert_eq!(t, 3.);
        let r = convergence(&p, &v, 3, q, 0, 2).unwrap();
        assert!(r.pictures.len() >= 2, "{}", r.note);
        assert!(r
            .pictures
            .iter()
            .all(|pic| pic.label.contains("바닥 CD 20.00")));
        let off_center = convergence(&p, &v, 3, [56, 55, q[2]], 0, 2).unwrap();
        assert!(
            off_center.pictures.len() >= 2
                && off_center
                    .pictures
                    .iter()
                    .all(|pic| pic.label.contains("바닥 CD 20.00"))
        );
        let gap = distance(&v, [2, 1]).unwrap().vector.unwrap();
        assert_eq!(
            gap.1,
            crate::metrology::isolation(&v, [2, 1], 3).unwrap().distance
        );
        assert!(gap
            .0
            .iter()
            .zip([2, 1])
            .all(|([x, y, z], m)| v.at(*x, *y, *z) == m));
        let out = explode(&v, 2, 2).unwrap();
        // Exploding creates an air gap while preserving all solid counts.
        assert_eq!(&out.stats()[1..], &v.stats()[1..]);
        assert!(out.stats()[0] > v.stats()[0]);
        assert!(out.height() > v.height());
    }
    #[test]
    fn deposition_owners_and_landing() {
        let mut p = demo();
        p.steps.truncate(3);
        p.steps.push(Step::new("deposit", 2, 4., -1));
        let r = history(&p, 3, [65, 55, 0]).unwrap();
        assert_eq!(r.owners.last().unwrap().2, 3);
        assert_eq!(r.owners[r.owners.len() - 2].2, 2);
        let mut p = demo();
        targets::write(
            &mut p.steps[3],
            vec![targets::Goal {
                metric: targets::Metric::Landing,
                limit: 80.,
                min: true,
                ..Default::default()
            }],
        );
        let mut engine = Engine::default();
        assert!(!targets::evaluate(&mut engine, &p, 3).last().unwrap().pass());
        p.steps[3].nm = 58.;
        assert!(targets::evaluate(&mut engine, &p, 3).last().unwrap().pass());
    }
    #[test]
    fn ru_example_is_self_contained() {
        let p: Project = serde_json::from_str(include_str!("../examples/Ru-Contact.json")).unwrap();
        let v = Engine::default().run(&p, 4).unwrap();
        assert_eq!(v.materials.name(20), "Ru");
        assert_eq!(v.at(65, 55, 40), 20);
        assert_eq!(v.at(65, 55, 26), 2);
        assert_eq!(v.materials.reaction(20).rate, 75.);
    }
    #[test]
    fn separate_void_counts() {
        let p = demo();
        let mut v = Volume::new(&p.die);
        v.stacks = vec![vec![1; 4], vec![1, 0, 1, 1], vec![1, 0, 0, 1]];
        v.ids[v.w + 2] = 1;
        v.ids[v.w + 3] = 2;
        v.ids[2 * v.w + 4] = 1;
        assert_eq!(pockets(&v).unwrap(), vec![([2, 1, 1], 3), ([4, 2, 1], 1)]);
    }
    #[test]
    fn camera_discards_both_halfspaces() {
        let p = demo();
        let v = Engine::default().run(&p, 3).unwrap();
        let mesh = Mesh::build(&v, Slice::default()).unwrap();
        let cam = Camera {
            planes: [[0., 0., 0., 1.], [90., 0., 0., 1.]],
            ..Default::default()
        };
        let (_, f) = render::render_surface(&v, &mesh, cam, 128, 128, true, true);
        let mut hits = 0;
        for x in 0..128 {
            for y in 0..128 {
                if let Some((pt, _)) = f.pick(x as f32 / 128., y as f32 / 128.) {
                    assert!(pt[0] >= 79.9 && pt[1] >= 54.9, "{pt:?}");
                    hits += 1;
                }
            }
        }
        assert!(hits > 50);
    }
}
