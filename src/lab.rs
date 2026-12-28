use super::*;
use serde::{Deserialize, Serialize};
use targets::{Goal, Metric};

#[derive(Default)]
pub(super) struct Lab {
    pub open: bool,
    pub(super) tab: usize,
    goal: Goal,
    all: bool,
    initialized: bool,
    sort: usize,
    experiment: experiment::Experiment,
    textures: Vec<(u64, Slice, TextureHandle)>,
    pub locate: Option<([usize; 3], usize)>,
    tracking: Option<(usize, Goal, [usize; 3])>,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
struct Track(usize, f32);
const TRACKS: &str = "nativeTracks";
fn profiles(ui: &mut Ui, ws: &Workspace, p: &Project, sort: &mut usize) -> Option<usize> {
    ui.horizontal(|ui| {
        segment(ui, &["시간순", "메모리순", "공정순"], sort, 78.);
        ui.label(sub(format!(
            "3D {:.1} ms  ·  캐시 {:.1} MiB",
            ws.last_draw,
            ws.cache_bytes as f32 / 1048576.
        )));
    });
    ui.label(sub("경과 시간 · 앱 전체 CPU 시간 · 압축 구조 크기입니다. 동시 작업이나 부분 갱신이 포함될 수 있습니다."));
    let mut costs: Vec<_> = ws
        .costs
        .iter()
        .enumerate()
        .take(p.steps.len())
        .filter_map(|(i, c)| c.map(|c| (i, c)))
        .collect();
    if *sort == 0 {
        costs.sort_by(|a, b| b.1.ms.total_cmp(&a.1.ms));
    }
    if *sort == 1 {
        costs.sort_by_key(|(_, c)| std::cmp::Reverse(c.bytes));
    }
    let max = costs.iter().map(|(_, c)| c.ms).fold(0.001, f32::max);
    let peak = costs.iter().map(|(_, c)| c.bytes).max().unwrap_or(1).max(1);
    let mut jump = None;
    for (i, c) in costs {
        ui.horizontal(|ui| {
            if ui
                .add_sized(
                    [220., 28.],
                    Button::new(format!("{:02}   {}", i + 1, p.steps[i].name)).truncate(),
                )
                .clicked()
            {
                jump = Some(i);
            }
            ui.add(
                ProgressBar::new(c.ms / max)
                    .desired_width(140.)
                    .fill(PALE)
                    .text(format!(
                        "{:.2} ms {}",
                        c.ms,
                        if c.partial { " · 부분" } else { "" }
                    )),
            );
            ui.label(sub(format!("CPU {:.2} ms", c.cpu_ms)));
            ui.add(
                ProgressBar::new(c.bytes as f32 / peak as f32)
                    .desired_width(140.)
                    .fill(Color32::from_rgb(191, 233, 217))
                    .text(format!("{:.2} MiB", c.bytes as f32 / 1048576.)),
            );
        });
    }
    jump
}
impl Lab {
    pub(super) fn track(
        &mut self,
        end: usize,
        rows: &[targets::Row],
        probe: Option<[usize; 3]>,
    ) -> Option<[usize; 3]> {
        let (stage, goal, old) = self.tracking.take()?;
        if stage != end || probe != Some(old) {
            return None;
        }
        let (_, next) = rows
            .iter()
            .find(|r| r.stage == stage && r.goal == goal)?
            .hit
            .as_ref()
            .ok()?;
        self.tracking = Some((stage, goal, *next));
        Some(*next)
    }
    pub(super) fn cancel_run(&mut self) {
        self.experiment.cancel();
    }
    fn tracks(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        ws: &Workspace,
        s: Slice,
        gen: u64,
    ) -> Option<Slice> {
        let mut tracks: Vec<Track> = p
            .extra
            .get(TRACKS)
            .and_then(|a| serde_json::from_value(a.clone()).ok())
            .unwrap_or_default();
        tracks.retain(|t| t.0 < 3);
        tracks.truncate(6);
        let axis = ["X", "Y", "Z"];
        let t = Track(s.axis, ws.v.coordinate(s.axis, s.pos));
        let mut changed = false;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !tracks.contains(&t) && tracks.len() < 6,
                    Button::new(format!("+ {} {:.1} nm 고정", axis[t.0], t.1)),
                )
                .clicked()
            {
                tracks.push(t);
                changed = true;
            }
            ui.label(sub(
                "주 화면의 직교 단면을 최대 6곳까지 저장합니다. 위치는 유지하고 구조는 갱신합니다.",
            ));
        });
        let mut remove = None;
        let mut jump = None;
        self.textures.retain(|(id, _, _)| *id == gen);
        if self.textures.len() > 12 {
            self.textures.clear();
        }
        for (j, pair) in tracks.chunks(2).enumerate() {
            ui.columns(2, |cols| {
                for (i, &Track(a, nm)) in pair.iter().enumerate() {
                    let ui = &mut cols[i];
                    let v = &ws.v;
                    let f = (nm - v.coordinate(a, 0)) / v.pitch[a];
                    let valid = f >= -0.0001 && (f + 0.0001).floor() < s.dims(v)[a] as f32;
                    let cut = Slice {
                        axis: a,
                        pos: (f + 0.0001).floor() as usize,
                        cut: true,
                        hidden: s.hidden,
                    };
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(valid, Button::new(format!("{}  {:.1} nm", axis[a], nm)))
                            .clicked()
                        {
                            jump = Some(cut);
                        }
                        if ui.small_button("삭제").clicked() {
                            remove = Some(j * 2 + i);
                        }
                    });
                    if !valid {
                        ui.label("현재 구조 범위 밖");
                        continue;
                    }
                    let (nx, ny) = cut.size(v);
                    let ext = vec2(
                        nx as f32 * v.pitch[usize::from(a == 0)],
                        ny as f32 * v.pitch[if a == 2 { 1 } else { 2 }],
                    );
                    let size = ext * (vec2(ui.available_width(), 175.) / ext).min_elem();
                    let tex =
                        if let Some((_, _, t)) = self.textures.iter().find(|(_, k, _)| *k == cut) {
                            t.id()
                        } else {
                            let img = views::section_image(
                                v,
                                cut,
                                [size.x, size.y].map(|x| ((x * 1.5).ceil() as usize).clamp(1, 900)),
                                ny,
                            );
                            let tex = ui.ctx().load_texture("track", img, TextureOptions::NEAREST);
                            let id = tex.id();
                            self.textures.push((gen, cut, tex));
                            id
                        };
                    if ui
                        .add(Image::new((tex, size)).sense(Sense::click()))
                        .clicked()
                    {
                        jump = Some(cut);
                    }
                }
            });
            ui.separator();
        }
        if let Some(i) = remove {
            tracks.remove(i);
            changed = true;
        }
        if changed {
            if tracks.is_empty() {
                p.extra.remove(TRACKS);
            } else {
                p.extra.insert(TRACKS.into(), serde_json::json!(tracks));
            }
        }
        jump
    }
    fn goals(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        ws: &Workspace,
        stage: usize,
        probe: Option<[usize; 3]>,
    ) -> Option<(usize, [usize; 3], usize)> {
        let v = &ws.v;
        let g = &mut self.goal;
        let site = probe.unwrap_or([v.w / 2, v.d / 2, 0]);
        if !self.initialized {
            g.xyz = v.position_nm(site);
            self.initialized = true;
        }
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("criterion")
                .width(142.)
                .selected_text(g.metric.label())
                .show_ui(ui, |ui| {
                    for m in Metric::ALL {
                        if ui.selectable_value(&mut g.metric, m, m.label()).clicked() {
                            g.min = !matches!(
                                m,
                                Metric::Loss | Metric::Film | Metric::Void | Metric::Deep
                            );
                        }
                    }
                });
            if g.metric.material() {
                metrics::choose(ui, &p.materials, "goal-material", &mut g.mat, 115.);
            }
            if g.metric.axial() {
                ui.selectable_value(&mut g.yz, false, "X");
                ui.selectable_value(&mut g.yz, true, "Y");
            }
            if g.metric != Metric::Void {
                ui.selectable_value(&mut g.min, true, "이상");
                ui.selectable_value(&mut g.min, false, "이하");
                ui.add(
                    DragValue::new(&mut g.limit)
                        .range(0.0..=1e6)
                        .speed(0.1)
                        .suffix(if g.metric == Metric::Landing {
                            " %"
                        } else {
                            " nm"
                        }),
                );
            }
        });
        ui.label(sub(g.metric.hint()));
        if !g.metric.global() {
            ui.horizontal(|ui| {
                for (k, label) in ["X ", "Y ", "Z "]
                    .into_iter()
                    .enumerate()
                    .take(if g.metric == Metric::Side { 3 } else { 2 })
                {
                    ui.add(
                        DragValue::new(&mut g.xyz[k])
                            .speed(v.pitch[k])
                            .prefix(label)
                            .suffix(" nm"),
                    );
                }
                if ui.button("선택 지점 사용").clicked() {
                    g.xyz = v.position_nm(site);
                }
                ui.checkbox(&mut self.all, "모든 활성 단계에 등록");
            });
        }
        ui.horizontal(|ui|{
            if button(ui, &format!("+ {}단계 목표 등록",stage+1),true).clicked(){
                for (i,s) in p.steps.iter_mut().enumerate(){
                    if i!=stage && !(self.all && !g.metric.global() && !s.off){continue}
                    let mut items=targets::read(s);
                    if !items.contains(g){items.push(g.clone());targets::write(s,items);}
                }
            }
            ui.label(sub("결과는 현재 표시 단계까지 계산합니다. 위치를 누르면 해당 공정과 단면으로 이동합니다."));
        });
        ui.separator();
        let mut jump = None;
        let mut remove = None;
        let rows = &ws.targets;
        let ok = rows.iter().filter(|r| r.pass()).count();
        ui.label(title(format!("설계 목표   {ok} / {} 통과", rows.len())));
        for row in rows {
            let g = &row.goal;
            let m = g.metric;
            let mat = if m.material() {
                p.materials.name(g.mat as usize)
            } else {
                ""
            };
            let axis = if m.axial() {
                if g.yz {
                    "Y"
                } else {
                    "X"
                }
            } else {
                ""
            };
            let lim = if m == Metric::Void {
                "없음".into()
            } else {
                format!(
                    "{} {:.2} {}",
                    if g.min { "≥" } else { "≤" },
                    g.limit,
                    if m == Metric::Landing { "%" } else { "nm" }
                )
            };
            ui.horizontal_wrapped(|ui| {
                let (text, color) = if row.pass() {
                    ("통과", Color32::from_rgb(0, 132, 95))
                } else if row.hit.is_err() {
                    ("미확인", MUTED)
                } else {
                    ("미달", WARN)
                };
                ui.colored_label(color, RichText::new(text).strong());
                ui.label(format!(
                    "{:02}  {mat} {} {axis}  {lim}",
                    row.stage + 1,
                    m.label()
                ))
                .on_hover_text(&p.steps[row.stage].name);
                match &row.hit {
                    Ok(hit) => {
                        let (val, xyz) = *hit;
                        ui.colored_label(
                            color,
                            if m == Metric::Void {
                                if val == 0. {
                                    "없음".into()
                                } else {
                                    "있음".into()
                                }
                            } else {
                                format!(
                                    "{val:.2} {}",
                                    if m == Metric::Landing { "%" } else { "nm" }
                                )
                            },
                        );
                        if m != Metric::Void || val != 0. {
                            let [x, y, z] = v.position_nm(xyz);
                            if ui.link(format!("위치  {x} · {y} · {z}")).clicked() {
                                self.tracking = Some((row.stage, g.clone(), xyz));
                                jump = Some((row.stage, xyz, usize::from(!g.yz)));
                            }
                        }
                    }
                    Err(e) => {
                        ui.label(sub(e));
                    }
                }
                if ui.small_button("불러오기").clicked() {
                    self.goal = g.clone();
                }
                if ui.small_button("삭제").clicked() {
                    remove = Some((row.stage, row.index));
                }
            });
            if !row.pass() && row.hit.is_ok() {
                let hint=match m{
                    Metric::Void=>"입구가 먼저 닫혔는지 이력을 확인하고 입구 성장 계수와 바닥 성장 배율을 비교하세요.",
                    Metric::Landing=>"미도달 개구에서 정지층, 마스크 정렬, 잔여막을 확인하세요.",
                    Metric::Film if !g.min=>"잔여막이 두껍습니다. 식각량을 늘린 뒤 하부막 손실을 함께 확인하세요.",
                    Metric::Loss if !g.min=>"정지층과 선택비를 확인하고 과식각량을 줄여 비교하세요.",
                    Metric::Bottom|Metric::Gap=>"마스크 CD와 측벽 경사를 바꾸고 바닥 폭을 비교하세요.",
                    Metric::Deep|Metric::Depth=>"식각량과 깊이별 공급 손실을 함께 확인하세요.",
                    _=>"증착량과 측벽 피복 배율을 바꿔 해당 위치의 막 두께를 비교하세요."
                };
                ui.label(sub(format!("점검 후보 · {hint}")));
            }
        }
        if let Some((i, k)) = remove {
            let s = &mut p.steps[i];
            let mut a = targets::read(s);
            if k < a.len() {
                a.remove(k);
                targets::write(s, a);
            }
        }
        jump
    }
}
impl Studio {
    pub(super) fn lab_window(&mut self, ctx: &Context) {
        if !self.lab.open {
            return;
        }
        let mut open = true;
        let end = self.end();
        let mut jump = None;
        let mut cut = None;
        Window::new("설계 검증")
            .open(&mut open)
            .default_width(695.)
            .default_height(730.)
            .max_height(ctx.screen_rect().height() - 130.)
            .vscroll(true)
            .show(ctx, |ui| {
                segment(
                    ui,
                    &["설계 목표", "단면 추적", "변수 실험 DOE", "성능 분석"],
                    &mut self.lab.tab,
                    155.,
                );
                let mut more = self.lab.tab.wrapping_sub(4);
                segment(
                    ui,
                    &["형상 분석", "정밀 계산", "공정 이력", "3D 도구"],
                    &mut more,
                    155.,
                );
                if more < 4 {
                    self.lab.tab = more + 4;
                }
                let Some(ws) = self.view.as_ref().filter(|_| !self.pending) else {
                    ui.label("계산 결과 대기 중");
                    return;
                };
                match self.lab.tab {
                    0 => {
                        if let Some((i, xyz, axis)) =
                            self.lab.goals(ui, &mut self.p, ws, end, self.probe)
                        {
                            jump = Some(i);
                            if i == end {
                                self.focus_location(xyz, &ws.v.clone());
                                self.through(axis, xyz);
                            } else {
                                self.lab.locate = Some((xyz, axis));
                            }
                        }
                    }
                    1 => {
                        if self.ab.is_some() {
                            ui.label("XZ, YZ, XY 중 하나를 먼저 선택하세요.");
                        } else {
                            cut = self.lab.tracks(ui, &mut self.p, ws, self.slice, self.gen);
                        }
                    }
                    2 => {
                        if self.ab.is_some() {
                            ui.label("DOE 비교에는 직교 단면을 선택하세요.");
                            return;
                        }
                        if let Some(p) = self
                            .lab
                            .experiment
                            .show(ui, &self.p, end, self.slice, self.gen)
                        {
                            self.p = p;
                            self.lab.tab = 0;
                        }
                    }
                    3 => jump = profiles(ui, ws, &self.p, &mut self.lab.sort),
                    _ => jump = self.tools_panel(ui, self.lab.tab),
                }
            });
        if let Some(i) = jump {
            self.sequence.mode = 0;
            self.jump(i);
            open = false;
        }
        if let Some(s) = cut {
            self.slice = s;
            self.mode = 0;
            self.section_zoom = 1.;
            self.section_pan = Vec2::ZERO;
            open = false;
        }
        self.lab.open = open;
    }
}
#[test]
fn marker_follows_film_boundary_until_another_site_is_selected() {
    let mut p: Project = serde_json::from_str(include_str!("../examples/Target-DOE.json")).unwrap();
    let mut engine = Engine::default();
    let before = targets::evaluate(&mut engine, &p, 3);
    let site = before[1].hit.as_ref().unwrap().1;
    let mut lab = Lab {
        tracking: Some((3, before[1].goal.clone(), site)),
        ..Default::default()
    };
    p.steps[3].nm = 56.;
    let after = targets::evaluate(&mut engine, &p, 3);
    assert_eq!(lab.track(3, &after, Some(site)), Some([65, 55, 25]));
    assert_eq!(lab.track(3, &after, Some([70, 55, 25])), None);
    assert!(lab.tracking.is_none());
}
