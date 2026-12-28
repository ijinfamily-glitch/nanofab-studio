use super::*;
use design::links;
use std::sync::atomic::Ordering;
type Variables = Vec<(String, f32)>;
#[derive(Default)]
pub(super) struct Experiment {
    axes: Vec<(String, f32)>,
    generation: u64,
    run: Option<Run>,
    note: String,
}
#[derive(Clone, Copy)]
struct Rank {
    passes: usize,
    count: usize,
    worst: f32,
}
impl Rank {
    fn from(rows: &[targets::Row]) -> Option<Self> {
        if rows.is_empty() {
            return None;
        }
        let mut worst = f32::INFINITY;
        for row in rows {
            let (v, _) = row.hit.as_ref().ok()?;
            let g = &row.goal;
            if g.metric == targets::Metric::Void {
                if !row.pass() {
                    worst = worst.min(-1.);
                }
                continue;
            }
            let margin = if g.min { v - g.limit } else { g.limit - v };
            worst = worst.min(margin / g.limit.abs().max(1.));
        }
        Some(Self {
            passes: rows.iter().filter(|r| r.pass()).count(),
            count: rows.len(),
            worst,
        })
    }
}
struct Case {
    input: Variables,
    result: Result<(String, ColorImage, Option<Rank>), String>,
}
struct Run {
    ticket: crate::runtime::Ticket,
    rx: mpsc::Receiver<Case>,
    total: usize,
    done: Vec<(Case, Option<TextureHandle>)>,
}
impl Drop for Run {
    fn drop(&mut self) {
        self.ticket.store(1, Ordering::Relaxed);
    }
}
fn combinations(p: &Project, axes: &Variables) -> Vec<Variables> {
    let vars = links::variables(p);
    let mut cases = vec![vec![]];
    for (name, span) in axes {
        let Some((_, value)) = vars.iter().find(|(k, _)| k == name) else {
            return vec![];
        };
        let mut next = vec![];
        for case in cases {
            for val in [value - span, *value, value + span] {
                let mut row = case.clone();
                row.push((name.clone(), val));
                next.push(row)
            }
        }
        cases = next;
    }
    cases
}
fn compute(
    engine: &mut Engine,
    p: &Project,
    end: usize,
    cut: Slice,
    vars: &Variables,
) -> Result<(String, ColorImage, Option<Rank>), String> {
    let q = links::apply(p, vars)?;
    let goals = targets::evaluate(engine, &q, end);
    let v = engine.run(&q, end)?;
    let mut s = cut;
    s.pos = s.pos.min(s.dims(&v)[s.axis] - 1);
    s.hidden = 0;
    let (_, h) = s.size(&v);
    let status = if goals.is_empty() {
        "목표 미설정".into()
    } else {
        format!(
            "통과 {}/{}  {}",
            goals.iter().filter(|g| g.pass()).count(),
            goals.len(),
            goals
                .iter()
                .map(|g| {
                    let val = g
                        .hit
                        .as_ref()
                        .map_or_else(|e| e.clone(), |(v, _)| format!("{v:.2}"));
                    format!("{}단계 {} {val}", g.stage + 1, g.goal.metric.label())
                })
                .collect::<Vec<_>>()
                .join(" · ")
        )
    };
    Ok((
        format!("높이 {:.1} nm  ·  {status}", v.height() as f32 * v.unit),
        views::section_image(&v, s, [240, 108], h),
        Rank::from(&goals),
    ))
}
impl Experiment {
    pub(super) fn cancel(&mut self) {
        self.run = None;
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        p: &Project,
        end: usize,
        s: Slice,
        gen: u64,
    ) -> Option<Project> {
        let vars = links::variables(p);
        if self.generation != gen {
            self.generation = gen;
            self.run = None;
            self.axes.retain(|(k, _)| vars.iter().any(|(v, _)| v == k));
        }
        ui.label(sub("설계 도구 → 변수 연동에서 등록한 변수 중 최대 3개를 선택하세요. 기준값과 ± 변화량의 모든 조합을 계산합니다."));
        if vars.is_empty() {
            return None;
        }
        let before = self.axes.clone();
        ui.horizontal_wrapped(|ui| {
            for (name, v) in vars {
                let mut on = self.axes.iter().any(|(n, _)| n == &name);
                if ui
                    .add_enabled(
                        on || self.axes.len() < 3,
                        Checkbox::new(&mut on, format!("{name}  {v:.2}")),
                    )
                    .changed()
                {
                    if on {
                        self.axes.push((name.clone(), (v.abs() * 0.1).max(1.)));
                    } else {
                        self.axes.retain(|(n, _)| n != &name);
                    }
                }
                if let Some((_, span)) = self.axes.iter_mut().find(|(n, _)| n == &name) {
                    ui.add(
                        DragValue::new(span)
                            .range(0.001..=100000.)
                            .speed(0.1)
                            .prefix("± "),
                    );
                }
            }
        });
        if before != self.axes {
            self.run = None;
            self.note.clear();
        }
        if self.axes.is_empty() {
            return None;
        }
        let running = self.run.as_ref().is_some_and(|r| r.done.len() < r.total);
        ui.horizontal(|ui| {
            if running {
                if ui.button("중지").clicked() {
                    self.run = None;
                }
            } else if button(ui, "조합 계산", true).clicked() {
                let inputs = combinations(p, &self.axes);
                let total = inputs.len();
                let source = p.clone();
                let (tx, rx) = mpsc::channel();
                let ticket = crate::runtime::Ticket::default();
                self.run = Some(Run {
                    rx,
                    total,
                    done: vec![],
                    ticket: ticket.clone(),
                });
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    crate::runtime::begin(ticket, 0);
                    let mut engine = Engine::default();
                    for input in inputs {
                        if crate::runtime::check().is_err() {
                            break;
                        }
                        let result = compute(&mut engine, &source, end, s, &input);
                        if tx.send(Case { input, result }).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                });
            }
            if let Some(r) = &self.run {
                ui.label(format!("{} / {}개", r.done.len(), r.total));
            }
            ui.label(sub(format!(
                "{}단계까지 · 실행 시 단면 기준 · 각 그림은 높이에 맞춰 표시",
                end + 1
            )));
        });
        if !self.note.is_empty() {
            ui.colored_label(WARN, &self.note);
        }
        let r = self.run.as_mut()?;
        while let Ok(case) = r.rx.try_recv() {
            let tex = case.result.as_ref().ok().map(|(_, image, _)| {
                ui.ctx()
                    .load_texture("DOE", image.clone(), TextureOptions::NEAREST)
            });
            r.done.push((case, tex));
        }
        if r.done.len() < r.total {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
        let mut apply = None;
        if r.done.len() == r.total {
            let scored: Vec<_> = r
                .done
                .iter()
                .filter_map(|(c, _)| Some((c, c.result.as_ref().ok()?.2?)))
                .collect();
            if let Some(&(best, rank)) = scored.iter().max_by(|(_, a), (_, b)| {
                a.passes
                    .cmp(&b.passes)
                    .then_with(|| a.worst.total_cmp(&b.worst))
            }) {
                let passed: Vec<_> = scored.iter().filter(|(_, x)| x.passes == x.count).collect();
                ui.label(title(format!(
                    "전체 목표 통과 {} / {}개  ·  평가 제외 {}개",
                    passed.len(),
                    r.total,
                    r.total - scored.len()
                )));
                ui.horizontal_wrapped(|ui| {
                    let desc = best
                        .input
                        .iter()
                        .map(|(n, v)| format!("{n} {v:.2}"))
                        .collect::<Vec<_>>()
                        .join("   ");
                    if rank.passes == rank.count {
                        if button(ui, "추천 조합 적용", true).clicked() {
                            match links::apply(p, &best.input) {
                                Ok(q) => apply = Some(q),
                                Err(e) => self.note = e,
                            }
                        }
                    } else {
                        ui.colored_label(
                            WARN,
                            format!(
                                "모두 통과한 조합 없음 · 최다 통과 {}/{}",
                                rank.passes, rank.count
                            ),
                        );
                    }
                    ui.label(desc);
                });
                ui.label(sub(
                    "모든 목표를 측정한 조합 중 통과 수, 최저 상대 여유 순으로 추천합니다.",
                ));
                if !passed.is_empty() {
                    let ranges = (0..best.input.len())
                        .map(|i| {
                            let (lo, hi) = passed
                                .iter()
                                .map(|(c, _)| c.input[i].1)
                                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), v| {
                                    (a.min(v), b.max(v))
                                });
                            format!("{}  {lo:.2} ~ {hi:.2}", best.input[i].0)
                        })
                        .collect::<Vec<_>>()
                        .join("    ");
                    ui.label(format!("통과 표본 범위   {ranges}"));
                    ui.label(sub("변수별 최솟값과 최댓값입니다. 범위 안의 다른 조합은 별도 확인이 필요합니다."));
                }
            } else {
                ui.label(sub("추천하려면 측정 가능한 설계 목표를 먼저 등록하세요."));
            }
        }
        for (case, tex) in &r.done {
            ui.separator();
            ui.horizontal(|ui| {
                if let Some(t) = tex {
                    ui.image((t.id(), vec2(144., 65.)));
                }
                if case.result.is_ok() && ui.button("적용").clicked() {
                    match links::apply(p, &case.input) {
                        Ok(q) => apply = Some(q),
                        Err(e) => self.note = e,
                    }
                }
                ui.vertical(|ui| {
                    ui.label(title(
                        case.input
                            .iter()
                            .map(|(n, v)| format!("{n}  {v:.2}"))
                            .collect::<Vec<_>>()
                            .join("     "),
                    ));
                    match &case.result {
                        Ok((label, _, _)) => ui.label(label),
                        Err(e) => ui.colored_label(WARN, e),
                    };
                });
            });
        }
        apply
    }
}
#[test]
fn combinations_keep_the_center_and_validate_every_axis() {
    let p: Project = serde_json::from_str(include_str!("../examples/Target-DOE.json")).unwrap();
    let axes = vec![("WL_CD".into(), 2.), ("OX_THK".into(), 2.)];
    let cases = combinations(&p, &axes);
    assert_eq!(cases.len(), 9);
    assert_eq!(links::apply(&p, &cases[4]).unwrap(), p);
    let changed = links::apply(&p, &cases[0]).unwrap();
    assert_eq!(changed.masks[0].circles[0][2], 9.);
    assert_eq!(changed.steps[2].nm, 56.);
    let mut engine = Engine::default();
    let mut passes = 0;
    for case in cases {
        let result = compute(
            &mut engine,
            &p,
            3,
            Slice {
                axis: 1,
                pos: 55,
                ..Default::default()
            },
            &case,
        )
        .unwrap();
        passes += usize::from(result.0.contains("통과 3/3"));
    }
    assert!(passes > 0 && passes < 9);
}
