use super::*;
use crate::{audit, compressed, runtime};
use std::sync::atomic::Ordering;
#[path = "links.rs"]
pub(super) mod links;
#[path = "modules.rs"]
mod modules;

#[derive(Clone, Copy)]
pub(super) struct Control {
    key: Option<&'static str>,
    pub(super) value: f32,
    pub(super) step: f32,
    pub(super) max: f32,
    pub(super) unit: &'static str,
}
impl Control {
    pub(super) fn get(s: &Step, z: f32) -> Self {
        let (key, value, step, max, unit) = match s.op.as_str() {
            "multi" => (Some("seconds"), s.time_s(), 0.01, 36000., "초"),
            "ald" if s.physics() > 0 || s.params.contains_key("cycles") => (
                Some("cycles"),
                s.param("cycles", (s.nm / s.param("gpcNm", 0.1)).round()),
                1.,
                100000.,
                "회",
            ),
            _ if s.physics() > 0 && s.op != "spacer" => {
                (Some("timeSec"), s.time_s(), 0.01, 36000., "초")
            }
            _ => (None, s.nm, z, 10000., "nm"),
        };
        Self {
            key,
            value,
            step,
            max,
            unit,
        }
    }
    pub(super) fn set(self, s: &mut Step, val: f32) {
        sweep::assign(
            s,
            self.key,
            if self.step == 0.01 {
                (val * 100.).round() / 100.
            } else {
                crate::grid::snap(val, self.step)
            },
        );
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Centers,
    Coverage,
    Film,
    Fill,
    Remain,
    Drop,
    Height,
}
impl Goal {
    fn options(s: &Step) -> Vec<Self> {
        use Goal::*;
        if s.off {
            return vec![];
        }
        match s.op.as_str() {
            "etch" | "multi" | "hole" if s.param("stopMat", 0.) > 0. => {
                vec![Centers, Coverage, Drop]
            }
            "etch" | "multi" | "hole" | "wet" | "release" | "clean" => vec![Drop],
            "cmp" | "recess" => vec![Remain, Drop],
            "metal" | "cvd" => vec![Film, Fill],
            "deposit" | "ald" | "pvd" | "coat" | "selective" | "epi" => vec![Film],
            "fill" | "base" | "stack" => vec![Height],
            _ => vec![],
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Centers => "모든 개구 중심이 정지층 도달",
            Self::Coverage => "각 개구의 최소 정지층 노출률",
            Self::Film => "지정 위치의 새 막 두께",
            Self::Fill => "새 막 두께 충족 + 밀폐 공극 없음",
            Self::Remain => "지정 재료의 잔막 두께",
            Self::Drop => "표면 제거 깊이",
            Self::Height => "표면 높이",
        }
    }
}
#[derive(Clone)]
struct Search {
    goal: Goal,
    target: f32,
    xy: [usize; 2],
    mat: u8,
    range: [f32; 2],
}
struct Row {
    index: usize,
    xyz: [usize; 3],
    text: String,
    value: Option<f32>,
    ok: bool,
}
impl Search {
    fn evaluate(
        &self,
        p: &Project,
        i: usize,
        old: &Volume,
        v: &Volume,
        mask: &[bool],
    ) -> Result<(f32, bool), String> {
        use Goal::*;
        let s = &p.steps[i];
        let [x, y] = self.xy;
        let a = old.col(x, y);
        let b = v.col(x, y);
        let score = match self.goal {
            Centers | Coverage => {
                let apertures = apertures::Apertures::measure(p, i, old, v, mask);
                if apertures.rows.is_empty() {
                    return Err("개구가 없습니다. 마스크와 정지층을 확인하세요.".into());
                }
                if self.goal == Centers {
                    let count = apertures.rows.iter().filter(|r| r.center_reached).count();
                    100. * count as f32 / apertures.rows.len() as f32
                } else {
                    apertures
                        .rows
                        .iter()
                        .map(|r| 100. * r.hit as f32 / r.area as f32)
                        .fold(100., f32::min)
                }
            }
            Film | Fill => {
                b.iter().skip(a.len()).take_while(|&&m| m == s.mat).count() as f32 * v.unit
            }
            Remain => {
                if !a.contains(&self.mat) {
                    return Err("선택한 위치에 잔막 재료가 없습니다.".into());
                }
                b.iter().filter(|&&m| m == self.mat).count() as f32 * v.unit
            }
            Drop => a.len().saturating_sub(b.len()) as f32 * v.unit,
            Height => b.len() as f32 * v.unit,
        };
        Ok((score, self.goal != Fill || compressed::voids(v)?.0 == 0))
    }
    fn run(&self, mut p: Project, i: usize, notify: impl Fn(String)) -> Result<Vec<Row>, String> {
        let ctrl = Control::get(&p.steps[i], p.die.axes()[2]);
        let mut e = Engine::default();
        let old = e.run(&p, i.saturating_sub(1))?;
        let mask = crate::engine::pattern_at(&p, &p.steps[i], &old);
        let s = &p.steps[i];
        let reversed =
            s.physics() == 0 && ((s.op == "cmp" && !s.cmp_removal()) || s.recess_target());

        let percentage = matches!(self.goal, Goal::Centers | Goal::Coverage);
        let target = if self.goal == Goal::Centers {
            100.
        } else {
            self.target
        };
        let unit = if percentage { "%" } else { "nm" };
        let mut lo = (self.range[0] / ctrl.step - 1e-5).ceil() as i32;
        let mut hi = (self.range[1] / ctrl.step + 1e-5).floor() as i32;
        if ctrl.key.is_none() {
            lo = lo.max((s.param("footNm", 0.) / ctrl.step).ceil() as i32);
        }
        if lo >= hi {
            return Err("상한을 하한보다 크게 설정하세요.".into());
        }
        let mut rows = Vec::new();

        // Bound the work even for nonmonotone recipes. Never extrapolate a passing result.
        for k in 0..14 {
            runtime::check()?;
            if lo > hi {
                break;
            }
            let n = if k == 0 {
                ((ctrl.value / ctrl.step).round() as i32).clamp(lo, hi)
            } else if k == 1 {
                if reversed {
                    lo
                } else {
                    hi
                }
            } else {
                (hi + lo) / 2
            };
            ctrl.set(&mut p.steps[i], n as f32 * ctrl.step);
            let val = Control::get(&p.steps[i], p.die.axes()[2]).value;
            notify(format!("{}번째 조건 · {val} {}", rows.len() + 1, ctrl.unit));
            let v = e.run(&p, i)?;
            let (score, clear) = self.evaluate(&p, i, &old, &v, &mask)?;
            let ok = clear
                && if self.goal == Goal::Remain {
                    score <= target + 1e-5
                } else {
                    score >= target - 1e-5
                };
            let [x, y] = self.xy;
            rows.push(Row {
                index: i,
                xyz: [x, y, v.col(x, y).len().saturating_sub(1)],
                text: format!(
                    "{val} {}   →   {score:.2} {unit}{}",
                    ctrl.unit,
                    if !clear { "  ·  공극 발생" } else { "" }
                ),
                value: Some(val),
                ok,
            });
            if (reversed == ok) && clear {
                lo = n + 1
            } else {
                hi = n - 1
            }
        }
        rows.sort_by(|a, b| {
            b.ok.cmp(&a.ok).then_with(|| {
                let order = a.value.partial_cmp(&b.value).unwrap();
                if reversed {
                    order.reverse()
                } else {
                    order
                }
            })
        });
        Ok(rows)
    }
}

struct Checks {
    nets: Vec<audit::Net>,
    film: Option<(u8, f32)>,
    electrodes: Option<[u8; 2]>,
}
impl Checks {
    fn run(&self, p: &Project, notify: impl Fn(String)) -> Result<Vec<Row>, String> {
        let mut e = Engine::default();
        let mut rows = Vec::new();
        let mut found = std::collections::HashSet::new();
        let mut active = vec![false; self.nets.len()];
        for (i, s) in p.steps.iter().enumerate() {
            runtime::check()?;
            if s.off {
                continue;
            }
            notify(format!(
                "검사 중   {} / {}    {}",
                i + 1,
                p.steps.len(),
                s.name
            ));
            let v = e.run(p, i)?;
            let check_void = !found.contains(&0);
            let mut record = |key: usize, xyz, text: String| {
                if found.insert(key) {
                    rows.push(Row {
                        index: i,
                        xyz,
                        text,
                        value: None,
                        ok: false,
                    });
                }
            };
            if check_void {
                let (count, _, site) = compressed::void_report(&v)?;
                if let Some(pos) = site {
                    record(0, pos, format!("밀폐 공극  ·  {count} 복셀"));
                }
            }
            if let Some((m, t)) = self.film {
                if let Some(f) = audit::thinnest(&v, m, t).filter(|f| f.bad) {
                    record(1, f.xyz, f.label)
                }
                if let Some(pair) = self.electrodes {
                    let stats = v.stats();
                    if pair.iter().all(|&a| stats[a as usize] > 0) {
                        let g = crate::metrology::isolation(&v, pair, m)?;
                        if g.distance == 0.
                            || g.missing
                            || g.distance < t
                            || g.film < t
                            || !g.film.is_finite()
                        {
                            record(
                                2,
                                if g.distance == 0. || !g.film.is_finite() {
                                    g.closest
                                } else {
                                    g.xyz
                                },
                                format!("전극 간격 또는 절연막 이상 · 간격 {:.2} nm", g.distance),
                            );
                        }
                    }
                }
            }
            for (j, n) in self.nets.iter().enumerate() {
                let has = [n.a, n.b].iter().all(|&[x, y, z]| {
                    x < v.w && y < v.d && crate::inspect::conductive(&v, v.at(x, y, z))
                });
                if !has {
                    if active[j] {
                        record(j + 10, n.a, format!("배선 {} · 단자 사라짐", j + 1))
                    }
                    continue;
                }
                active[j] = true;
                if crate::inspect::connected(&v, n.a, n.b)? != n.expected {
                    record(
                        j + 10,
                        n.a,
                        format!(
                            "배선 {} · {} 의심",
                            j + 1,
                            if n.expected { "Open" } else { "Short" }
                        ),
                    );
                }
            }
            if matches!(s.op.as_str(), "etch" | "multi" | "hole") {
                if s.param("stopMat", 0.) > 0. {
                    let old = e.run(p, i - 1)?;
                    let holes = apertures::Apertures::measure(
                        p,
                        i,
                        &old,
                        &v,
                        &crate::engine::pattern_at(p, s, &old),
                    );
                    if let Some(r) = holes.rows.iter().find(|r| r.hit == 0) {
                        record(3, r.site, format!("개구 #{} · 정지층 미도달", r.id));
                    }
                }
                if let Some(m) = p
                    .masks
                    .get(s.mask as usize)
                    .filter(|m| !s.invert && m.circles.len() + m.rects.len() > 1)
                {
                    let floor = m
                        .circles
                        .iter()
                        .map(|&[x, y, _]| {
                            let stride = p.die.strides();
                            (
                                (x as usize / stride[0]).min(v.w - 1),
                                (y as usize / stride[1]).min(v.d - 1),
                            )
                        })
                        .chain(m.rects.iter().map(|&[x, y, a, b]| {
                            let stride = p.die.strides();
                            ((x + a) / (2 * stride[0]), (y + b) / (2 * stride[1]))
                        }))
                        .map(|(x, y)| v.col(x, y).len())
                        .filter(|&z| z < v.height())
                        .max();
                    if let Some(z) = floor {
                        if let Ok(holes) = audit::holes(&v, m, z as f32 * v.unit) {
                            if let Some(f) = holes.iter().find(|f| f.label.starts_with("홀 합병"))
                            {
                                record(4, f.xyz, f.label.clone())
                            }
                        }
                    }
                }
            }
        }
        Ok(rows)
    }
}
enum Event {
    Status(String),
    Done(Result<Vec<Row>, String>),
}
#[derive(Default)]
struct Job {
    rx: Option<mpsc::Receiver<Event>>,
    ticket: runtime::Ticket,
    status: String,
    rows: Vec<Row>,
    error: String,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.ticket.fetch_add(1, Ordering::Relaxed);
    }
}
impl Job {
    fn start(&mut self, ctx: Context, p: Project, i: usize, mode: Result<Search, Checks>) {
        *self = Self::default();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.status = "준비 중…".into();
        let ticket = self.ticket.clone();
        std::thread::spawn(move || {
            runtime::begin(ticket, 0);
            let send = |s| {
                let _ = tx.send(Event::Status(s));
                ctx.request_repaint();
            };
            let r = match mode {
                Ok(s) => s.run(p, i, send),
                Err(c) => c.run(&p, send),
            };
            let _ = tx.send(Event::Done(r));
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok(Event::Status(s)) => self.status = s,
                    Ok(Event::Done(r)) => {
                        match r {
                            Ok(rows) => self.rows = rows,
                            Err(err) => self.error = err,
                        }
                        self.rx = None;
                        self.status = "완료".into();
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        self.error = "계산 작업이 중단됐습니다.".into();
                        self.rx = None;
                        break;
                    }
                }
            }
        }
    }
}
pub(super) struct Panel {
    tab: usize,
    search: Search,
    control: Control,
    job: Job,
    links: links::Editor,
    pack: usize,
}
impl Panel {
    pub(super) fn new(p: &Project, i: usize, probe: Option<[usize; 3]>) -> Self {
        let s = &p.steps[i];
        let goals = Goal::options(s);
        let goal = goals.first().copied().unwrap_or(Goal::Film);
        let z = p.die.axes()[2];
        let control = Control::get(s, z);
        let xy = probe
            .map(|[x, y, _]| [x.min(p.die.w - 1), y.min(p.die.d - 1)])
            .unwrap_or([p.die.w / 2, p.die.d / 2]);
        let range = [
            control.step,
            (control.value * 2.).max(control.step * 2.).min(control.max),
        ];
        Self {
            tab: if goals.is_empty() { 1 } else { 0 },
            search: Search {
                goal,
                xy,
                range,
                target: z * 3.,
                mat: s.mat,
            },
            control,
            job: Job::default(),
            links: links::Editor::new(p),
            pack: if p.name.contains("NAND") { 8 } else { 0 },
        }
    }
    fn controls(&mut self, ui: &mut Ui, p: &Project, i: usize) -> bool {
        let options = Goal::options(&p.steps[i]);
        if options.is_empty() {
            ui.label(
                "이 단계는 목표 탐색을 지원하지 않습니다. 활성 식각·증착·연마 단계를 선택하세요.",
            );
            return false;
        }
        let c = self.control;
        let a = &mut self.search;
        let mut change = false;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("goal")
                .width(260.)
                .selected_text(a.goal.label())
                .show_ui(ui, |ui| {
                    for g in options {
                        if ui.selectable_value(&mut a.goal, g, g.label()).changed() {
                            change = true;
                            a.target = if g == Goal::Coverage {
                                50.
                            } else {
                                p.die.axes()[2] * 3.
                            };
                        }
                    }
                });
            if a.goal == Goal::Remain {
                change |= metrics::choose(ui, &p.materials, "remnant", &mut a.mat, 80.);
            }
            if a.goal != Goal::Centers {
                let pct = a.goal == Goal::Coverage;
                change |= ui
                    .add(
                        DragValue::new(&mut a.target)
                            .range(if pct { 0.1..=100. } else { 0.0..=30000. })
                            .speed(0.1)
                            .suffix(if pct { " %" } else { " nm" }),
                    )
                    .changed();
                ui.label(if a.goal == Goal::Remain {
                    "이하"
                } else {
                    "이상"
                });
            }
        });
        if !matches!(a.goal, Goal::Centers | Goal::Coverage) {
            ui.horizontal(|ui| {
                ui.label("측정 열");
                for (axis, n) in [p.die.w, p.die.d].into_iter().enumerate() {
                    let pitch = p.die.axes()[axis];
                    let origin = p.die.offset(axis);
                    let mut x = a.xy[axis] as f32 * pitch + origin;
                    if ui
                        .add(
                            DragValue::new(&mut x)
                                .prefix(["X  ", "Y  "][axis])
                                .suffix(" nm")
                                .speed(pitch)
                                .range(origin..=origin + (n - 1) as f32 * pitch),
                        )
                        .changed()
                    {
                        a.xy[axis] = ((x - origin) / pitch).round() as usize;
                        change = true;
                    }
                }
                ui.label(sub("단면에서 찍은 위치 또는 도면 중심"));
            });
        }
        ui.horizontal(|ui| {
            ui.label("탐색 범위");
            for k in 0..2 {
                if k == 1 {
                    ui.label("~");
                }
                change |= ui
                    .add(
                        DragValue::new(&mut a.range[k])
                            .speed(c.step.max(0.1))
                            .range(c.step..=c.max)
                            .suffix(format!(" {}", c.unit)),
                    )
                    .changed();
            }
            ui.label(sub(format!("현재 {} {}  ·  최대 14회", c.value, c.unit)));
        });
        if change {
            self.job = Job::default()
        }
        ui.label(sub("단조로운 변화를 가정해 범위를 좁힙니다. 계산한 조건 중 목표를 충족한 값만 적용할 수 있습니다."));
        true
    }
}
impl Studio {
    pub(super) fn design_dialog(&mut self, ctx: &Context) {
        let Some(mut w) = self.design.take() else {
            return;
        };
        self.play = None;
        w.job.poll();
        let i = self.index;
        let mut close = false;
        let content = |ui: &mut Ui| {
            ui.set_width((ctx.screen_rect().width() - 100.).clamp(580., 740.));
            ui.spacing_mut().item_spacing = vec2(9., 10.);
            ui.horizontal(|ui| {
                ui.label(title(format!(
                    "설계 도구    ·    {:02}  {}",
                    i + 1,
                    self.p.steps[i].name
                )));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("닫기").clicked();
                });
            });
            let before = w.tab;
            segment(
                ui,
                &["목표 탐색", "변수 연동", "이상 추적", "공정 묶음"],
                &mut w.tab,
                (ui.available_width() - 6.) / 4.,
            );
            if before != w.tab {
                w.job = Job::default();
            }
            let trace = w.tab == 2;
            match w.tab {
                1 => {
                    if let Some(r) = w.links.show(ui, &self.p) {
                        match r {
                            Ok(p) => {
                                self.p = p;
                                self.sequence.moved = true;
                                close = true
                            }
                            Err(e) => w.job.error = e,
                        }
                    }
                }
                3 => {
                    ui.label(sub("선택 단계 다음에 삽입합니다. 마스크는 현재 도면에 비례해 배치하고 목표 높이는 현재 상면을 기준으로 조정합니다."));
                    ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                        for (idx, (name, _, start, end, _)) in modules::PACKS.iter().enumerate() {
                            ui.selectable_value(
                                &mut w.pack,
                                idx,
                                format!("{}   ·   {}단계", name, end - start + 1),
                            );
                        }
                    });
                    ui.label(sub("부분 묶음은 하부 구조와 정지층이 필요합니다. 삽입 후 마스크와 막 두께를 확인하세요."));
                    if self.pending || self.end() != i || self.view.is_none() {
                        ui.label("단계 보기에서 계산 완료 후 삽입할 수 있습니다.");
                    } else if button(ui, "선택 단계 뒤에 삽입", true).clicked() {
                        let v = &self.view.as_ref().unwrap().v;
                        match modules::insert(&self.p, i, w.pack, v.height() as f32 * v.unit) {
                            Ok((p, idx)) => {
                                self.p = p;
                                self.jump(idx);
                                close = true
                            }
                            Err(e) => w.job.error = e,
                        }
                    }
                }
                _ => {
                    let enabled = if trace {
                        ui.label("처음 발생한 밀폐 공극, 정지층 미도달과 홀 합병을 찾습니다.");
                        ui.label(sub(format!("등록 배선 {}쌍  ·  절연막 {}  ·  두 단자가 형성된 단계부터 배선을 검사합니다.",self.review.nets.len(),if self.review.integrated{"검사"}else{"미설정"})));
                        ui.label(sub("공정 도중 의도한 임시 구조도 표시됩니다. 결과를 누르면 해당 단계와 단면이 열립니다."));
                        true
                    } else {
                        w.controls(ui, &self.p, i)
                    };
                    ui.horizontal(|ui| {
                        if w.job.rx.is_some() {
                            ui.spinner();
                            ui.label(&w.job.status);
                            if ui.button("중단").clicked() {
                                w.job = Job::default()
                            }
                        } else if enabled
                            && button(
                                ui,
                                if trace {
                                    "전체 공정 검사"
                                } else {
                                    "조건 찾기"
                                },
                                true,
                            )
                            .clicked()
                        {
                            let mode = if trace {
                                Err(Checks {
                                    nets: self.review.nets.clone(),
                                    film: self.review.integrated.then_some((
                                        if self.review.material == 0 {
                                            2
                                        } else {
                                            self.review.material as u8
                                        },
                                        self.review.limit,
                                    )),
                                    electrodes: self.review.electrodes,
                                })
                            } else {
                                Ok(w.search.clone())
                            };
                            w.job.start(ctx.clone(), self.p.clone(), i, mode);
                        } else if !w.job.status.is_empty() && w.job.error.is_empty() {
                            ui.label(sub(if trace {
                                if w.job.rows.is_empty() {
                                    "검사한 항목에서 발견된 이상 없음"
                                } else {
                                    "첫 발생 위치"
                                }
                            } else if w.job.rows.first().is_some_and(|r| r.ok) {
                                "첫 번째가 추천 조건입니다."
                            } else {
                                "계산한 조건 중 목표 충족 없음 · 탐색 범위를 조정하세요."
                            }));
                        }
                    });
                    let results_height = (ctx.screen_rect().height() - 395.).clamp(140., 290.);
                    ScrollArea::vertical()
                        .id_salt(("result", trace))
                        .min_scrolled_height(if w.job.rows.is_empty() {
                            0.
                        } else {
                            results_height.min(36. * w.job.rows.len() as f32)
                        })
                        .max_height(results_height)
                        .show(ui, |ui| {
                            for r in &w.job.rows {
                                ui.horizontal(|ui| {
                                    if let Some(v) = r.value {
                                        if ui
                                            .add_enabled(
                                                r.ok,
                                                Button::new(if r.ok { "적용" } else { "미달" }),
                                            )
                                            .clicked()
                                        {
                                            w.control.set(&mut self.p.steps[i], v);
                                            self.sequence.moved = true;
                                            close = true;
                                        }
                                    } else if ui
                                        .button(format!(
                                            "{:02}  {}  ›",
                                            r.index + 1,
                                            self.p.steps[r.index].name
                                        ))
                                        .clicked()
                                    {
                                        self.jump(r.index);
                                        self.sequence.mode = 0;
                                        self.reference = None;
                                        self.through(1, r.xyz);
                                        self.reveal_layer = true;
                                        close = true;
                                    }
                                    ui.label(RichText::new(&r.text).color(if r.ok {
                                        BLUE
                                    } else {
                                        INK
                                    }));
                                });
                            }
                        });
                }
            }
            if !w.job.error.is_empty() {
                ui.colored_label(Color32::DARK_RED, &w.job.error);
            }
        };
        let dialog = Modal::new("design".into()).show(ctx, content);
        if !close && !dialog.should_close() {
            self.design = Some(w)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn etch() -> Project {
        serde_json::from_str(include_str!("../examples/Physics-Etch.json")).unwrap()
    }
    #[test]
    fn target_search_reports_only_real_passes() {
        let p = etch();
        let panel = Panel::new(&p, 3, None);
        let hits = panel.search.run(p.clone(), 3, |_| {}).unwrap();
        assert!(hits[0].ok);
        assert!(hits[0].value.unwrap() > 47.);
        assert!(hits.iter().any(|r| !r.ok));
        println!("goal result {}", hits[0].text);
        let mut q = p.clone();
        panel.control.set(&mut q.steps[3], hits[0].value.unwrap());
        let v = Engine::default().run(&q, 3).unwrap();
        for x in [22, 62, 106] {
            assert_eq!(v.col(x, 28).last(), Some(&6));
        }
        assert_eq!(p.steps[3].time_s(), 47.);
    }
    #[test]
    fn target_height_removal_and_cycles() {
        let mut p = etch();
        p.steps.truncate(3);
        p.steps.push(Step::new("cmp", 2, 60., -1));
        let mut a = Panel::new(&p, 3, None).search;
        a.target = 10.;
        assert_eq!(a.run(p.clone(), 3, |_| {}).unwrap()[0].value, Some(29.));
        p.steps[3].params.insert("cmpRemoval".into(), 1.);
        assert_eq!(a.run(p.clone(), 3, |_| {}).unwrap()[0].value, Some(60.));
        let mut s = Step::new("ald", 5, 5., -1);
        s.params.insert("physics".into(), 1.);
        p.steps[3] = s;
        let a = Panel::new(&p, 3, None).search;
        let results = a.run(p.clone(), 3, |_| {}).unwrap();
        assert!(results[0].ok && results[0].value.unwrap() <= 30.);
    }
    #[test]
    fn trace_skips_absent_terminals_then_finds_short() {
        let mut p = etch();
        p.steps.truncate(1);
        p.steps.push(Step::new("deposit", 7, 2., -1));
        p.steps.push(Step::new("deposit", 2, 2., -1));
        let c = Checks {
            nets: vec![audit::Net {
                a: [1, 1, 15],
                b: [6, 1, 15],
                expected: false,
            }],
            film: None,
            electrodes: None,
        };
        let rows = c.run(&p, |_| {}).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].index, 1);
        assert!(rows[0].text.contains("Short"));
    }
    #[test]
    fn every_pack_remaps_masks_and_materials() {
        for (id, &(_, src, start, end, _)) in modules::PACKS.iter().enumerate() {
            let mut p: Project = serde_json::from_str(src).unwrap();
            p.steps.truncate(1);
            p.masks.clear();
            p.materials.0.clear();
            p.materials.0.push(Material {
                name: "Custom".into(),
                ..Default::default()
            });
            let (q, last) = modules::insert(&p, 0, id, p.steps[0].nm).unwrap();
            assert_eq!(last, end - start + 1);
            assert_eq!(q.materials.name(20), "Custom");
            assert!(q
                .steps
                .iter()
                .all(|s| s.mat != 20 && !s.rates.contains_key("20")));
            if id == 0 || id == 8 {
                let v = Engine::default().run(&q, last).unwrap();
                assert!(v.stats()[if id == 0 { 5 } else { 10 }] > 0);
            }
        }
    }
}
