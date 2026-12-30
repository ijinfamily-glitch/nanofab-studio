use super::*;
#[path = "physics_controls.rs"]
mod physics_controls;

fn material(ui: &mut Ui, list: &Materials, mat: &mut u8, base: bool) {
    material_picker(ui, list, mat, base, false, 0);
}
pub(super) fn material_picker(
    ui: &mut Ui,
    list: &Materials,
    mat: &mut u8,
    base: bool,
    stop: bool,
    exclude: u8,
) {
    ComboBox::from_id_salt(("material", stop, exclude))
        .width(100.)
        .truncate()
        .selected_text(if stop && *mat == 0 {
            "없음"
        } else {
            list.name(*mat as usize)
        })
        .show_ui(ui, |ui| {
            if stop {
                ui.selectable_value(mat, 0, "없음");
            }
            for i in (MAT.len()..list.len()).chain(1..MAT.len()) {
                if i == exclude as usize
                    || i == 14
                    || base && i < MAT.len() && !matches!(i, 1 | 3 | 12 | 13)
                {
                    continue;
                }
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
                    ui.painter().rect_filled(r, 3, list.color(i as u8));
                    ui.selectable_value(mat, i as u8, list.name(i));
                });
            }
        });
}

pub(super) fn basic(ui: &mut Ui, list: &Materials, s: &mut Step, u: f32, top: Option<f32>) {
    let restricted = matches!(s.op.as_str(), "etch" | "hole");
    let stop_id = if s.op == "recess" {
        s.param("referenceMat", 0.) as u8
    } else if restricted {
        s.param("stopMat", 0.) as u8
    } else {
        0
    };
    let editable = fixed_mat(&s.op).is_none() && !matches!(s.op.as_str(), "multi" | "flip");
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(match s.op.as_str() {
                "cmp" => "디싱 대상",
                "base" => "기판 재료",
                _ => label(&s.op),
            })
            .font(bold(13.)),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if editable {
                material_picker(ui, list, &mut s.mat, s.op == "base", false, stop_id);
            } else if fixed_mat(&s.op).is_some() {
                ui.label(list.name(s.mat as usize));
            }
        });
    });
    if editable {
        let choices: &[u8] = match s.op.as_str() {
            "base" => &[1, 3, 12, 13],
            "metal" | "pvd" => &[7, 8, 5, 11, 16],
            "epi" => &[3, 19, 12, 13],
            _ => &[2, 6, 5, 7, 8],
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = 2.;
            let width = (ui.available_width() + 3.) / choices.len() as f32 - 3.;
            for &m in choices {
                let on = s.mat == m;
                let (r, resp) = ui.allocate_exact_size(vec2(width, 36.), Sense::click());
                let p = ui.painter();
                p.rect_filled(r, 8, if on { PALE } else { SOFT });
                let name = MAT[m as usize].0;
                resp.widget_info(|| {
                    WidgetInfo::selected(WidgetType::SelectableLabel, m != stop_id, on, name)
                });
                txt(
                    p,
                    r.center() + vec2(0., -3.),
                    Align2::CENTER_CENTER,
                    name,
                    12.,
                    true,
                    if on { BLUE } else { INK },
                );
                p.rect_filled(
                    Rect::from_center_size(r.center() + vec2(0., 9.), vec2(width * 0.6, 4.)),
                    2,
                    list.color(m),
                );
                if resp.hovered() || resp.has_focus() || on {
                    p.rect_stroke(
                        r,
                        8,
                        Stroke::new(if on { 1.6 } else { 1. }, chrome::ACCENT_STROKE),
                        StrokeKind::Inside,
                    );
                }
                if m == stop_id {
                    p.rect_filled(r, 6, Color32::from_white_alpha(140));
                    resp.on_hover_text(
                        "정지층 또는 기준막으로 사용 중입니다. 먼저 해당 설정을 바꾸세요.",
                    );
                } else if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    s.mat = m;
                }
            }
        });
    }
    if matches!(s.op.as_str(), "cmp" | "etch" | "hole" | "multi") {
        let mut stop = s.param("stopMat", 0.) as u8;
        ui.horizontal(|ui| {
            ui.label("정지층 · Stop").on_hover_text("STOP LAYER · 각 위치에서 위부터 처음 만난 정지층을 보존합니다. 정지층이 없는 곳은 원래 공정 조건을 따릅니다.");
            ui.with_layout(Layout::right_to_left(Align::Center),|ui| material_picker(ui,list,&mut stop,false,true,if restricted {s.mat}else{0}));
        });
        if stop == 0 {
            s.params.remove("stopMat");
        } else {
            s.params.insert("stopMat".into(), stop as f32);
        }
    }
    if matches!(s.op.as_str(), "deposit" | "selective" | "oxide") {
        let mut enabled = s.params.contains_key("lateralPct");
        let mut ratio = s.param("lateralPct", 100.);
        ui.horizontal(|ui| {
            ui.checkbox(&mut enabled, "입체 성장").on_hover_text(
                "노출된 윗면과 옆면에서 자랍니다. 끄면 이전 버전의 계산을 사용합니다.",
            );
            if enabled {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(
                        DragValue::new(&mut ratio)
                            .speed(0.5)
                            .range(1.0..=200.0)
                            .suffix("%"),
                    );
                    ui.label("측방 성장");
                });
            }
        });
        if enabled {
            s.params.insert("lateralPct".into(), ratio);
            ui.label(sub(
                "마스크는 반응 시작 영역입니다. 가장자리 밖으로도 자랍니다.",
            ));
        } else {
            s.params.remove("lateralPct");
            if s.op == "deposit" {
                ui.label(sub(
                    "수직 증착 · 윗면에만 쌓입니다. 옆벽에도 쌓으려면 입체 성장을 켜세요.",
                ));
            }
        }
    }
    if physics_controls::show(ui, list, s, u, top) {
        return;
    }
    if s.op == "recess" {
        let mut reference = s.param("referenceMat", 0.) as u8;
        ui.horizontal(|ui|{
            ui.label("주변 기준막").on_hover_text("가장 가까운 노출 기준막의 윗면부터 지정한 깊이까지 제거합니다. 없음으로 바꾸면 전체 기준을 씁니다.");
            ui.with_layout(Layout::right_to_left(Align::Center),|ui|material_picker(ui,list,&mut reference,false,true,s.mat));
        });
        if reference != 0 {
            s.params.remove("recessTarget");
            s.params.insert("referenceMat".into(), reference as f32);
            number(ui, s, "reachNm", "탐색 거리 nm", 0., 0., 50000.);
            ui.label(sub("0은 거리 제한 없음 · 기준막 없으면 유지"));
        } else {
            s.params.remove("referenceMat");
            s.params.remove("reachNm");
        }
    }
    let relative = s.cmp_removal() || (s.op == "recess" && !s.recess_target());
    if matches!(s.op.as_str(), "cmp" | "recess") && !s.params.contains_key("referenceMat") {
        let mut mode = usize::from(relative);
        segment(
            ui,
            &["목표 높이", "제거 두께"],
            &mut mode,
            (ui.available_width() - 6.) / 2.,
        );
        if (mode == 1) != relative {
            if let Some(h) = top {
                s.nm = crate::grid::snap((h - s.nm).clamp(0., 10000.), u);
            }
            let (key, enabled) = if s.op == "cmp" {
                ("cmpRemoval", mode == 1)
            } else {
                ("recessTarget", mode == 0)
            };
            if enabled {
                s.params.insert(key.into(), 1.);
            } else {
                s.params.remove(key);
            }
        }
    }
    if s.op == "ald" {
        let mut cycles = s.params.contains_key("cycles");
        if ui.checkbox(&mut cycles, "사이클로 두께 설정").changed() {
            if cycles {
                s.params.insert("cycles".into(), (s.nm * 10.).round());
            } else {
                s.nm = crate::grid::snap((s.depth_cells(u) as f32 * u).clamp(u, 10000.), u);
                s.params.remove("cycles");
                s.params.remove("gpcNm");
            }
        }
        if cycles {
            let mut count = s.param("cycles", 1.) as usize;
            ui.horizontal(|ui| {
                ui.label("반복 횟수");
                if ui
                    .add(DragValue::new(&mut count).range(1..=100000))
                    .changed()
                {
                    s.params.insert("cycles".into(), count as f32);
                }
            });
            number(ui, s, "gpcNm", "회당 성장 nm", 0.1, 0.001, 10.);
            let nm = count as f32 * s.param("gpcNm", 0.1);
            ui.label(
                sub(format!(
                    "합계 {nm:.3} → 격자 {} nm",
                    crate::grid::snap(nm, u)
                ))
                .color(BLUE),
            );
        }
        number(ui, s, "deepPct", "단차 아래 피복 %", 100., 0., 100.);
        number(ui, s, "blendNm", "연속 전이 깊이 nm", 0., 0., 10000.);
    }
    if s.op == "wet" {
        ratios(ui, list, s);
    }
    if has_nm(&s.op) && !(s.op == "ald" && s.params.contains_key("cycles")) {
        let text = match s.op.as_str() {
            "recess" if s.params.contains_key("referenceMat") => "기준 아래",
            "recess" if s.recess_target() => "목표 높이",
            "cmp" if s.cmp_removal() => "제거 두께",
            "fill" | "cmp" => "목표 높이",
            "etch" | "hole" | "recess" | "wet" | "lateral" | "release" => "식각 깊이",
            "base" => "기판 두께",
            _ => "막 두께",
        };
        let lo = if matches!(s.op.as_str(), "cmp" | "recess") {
            0.
        } else {
            u
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = 4.;
            ui.label(text);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_sized([24., 25.], Button::new("+").corner_radius(6))
                    .on_hover_text(format!("+{u} nm"))
                    .clicked()
                {
                    s.nm = crate::grid::snap((s.nm + u).min(10000.), u)
                }
                if ui
                    .add(
                        DragValue::new(&mut s.nm)
                            .range(lo..=10000.)
                            .speed(u / 2.)
                            .suffix(" nm"),
                    )
                    .changed()
                {
                    s.nm = crate::grid::snap(s.nm, u);
                }
                if ui
                    .add_sized([24., 25.], Button::new("−").corner_radius(6))
                    .on_hover_text(format!("-{u} nm"))
                    .clicked()
                {
                    s.nm = crate::grid::snap((s.nm - u).max(lo), u)
                }
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let width = (ui.available_width() + 3.) / 5. - 3.;
            let target = matches!(s.op.as_str(), "fill" | "cmp" | "recess");
            let numbers = if target {
                [-20., -5., 5., 10., 20.]
            } else {
                [5., 10., 20., 50., 100.]
            };
            ui.spacing_mut().button_padding.x = 2.;
            for n in numbers {
                let text = if target {
                    format!("{n:+}")
                } else {
                    format!("{n}")
                };
                let value = if target {
                    crate::grid::snap((s.nm + n).clamp(lo, 10000.), u)
                } else {
                    n
                };
                if ui
                    .add_sized(
                        [width, 23.],
                        Button::new(RichText::new(text).size(12.))
                            .selected(!target && s.nm == n)
                            .corner_radius(6),
                    )
                    .on_hover_text(format!("{value} nm"))
                    .clicked()
                {
                    s.nm = value;
                }
            }
        });
        let id = ui.make_persistent_id("nm-limit");
        let max =
            ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || (s.nm * 2.).clamp(100., 10000.)));
        let mut value = s.nm;
        ui.spacing_mut().slider_width = ui.available_width();
        let response = ui.add(
            Slider::new(&mut value, lo..=max.max(s.nm))
                .show_value(false)
                .step_by(u as f64),
        );
        if response.changed() {
            s.nm = crate::grid::snap(value, u).max(lo);
        }
        if !response.dragged() {
            ui.data_mut(|d| d.remove::<f32>(id));
        }
    }
    if matches!(s.op.as_str(), "cmp" | "recess") && !s.params.contains_key("referenceMat") {
        if let Some(h) = top {
            let target = if s.cmp_removal() || (s.op == "recess" && !s.recess_target()) {
                crate::grid::snap((h - s.nm).max(0.), u)
            } else {
                s.nm
            };
            let (name, tip) = if s.op == "cmp" {
                (
                    "연마",
                    "정지층과 디싱·침식을 반영하기 전의 연마 기준면입니다.",
                )
            } else {
                (
                    "식각",
                    "전체 최고점 기준입니다. 지정된 영역에서 노출된 대상 재료만 식각합니다.",
                )
            };
            ui.label(sub(format!("최고 {h} → {name} 기준 {target} nm")).color(BLUE))
                .on_hover_text(tip);
        } else if s.cmp_removal() || (s.op == "recess" && !s.recess_target()) {
            ui.label(sub("직전 최고 표면을 기준으로 제거"));
        }
    }
    if s.op == "stack" {
        let original = s.param("secondMat", 7.) as u8;
        let mut mat = original;
        ui.horizontal(|ui| {
            ui.label("두 번째 막");
            ui.push_id("second", |ui| material(ui, list, &mut mat, false));
        });
        if mat != original {
            s.params.insert("secondMat".into(), mat as f32);
        }
        let mut thick = s.param("secondNm", 10.);
        let mut count = s.param("cycles", 2.) as usize;
        ui.horizontal(|ui| {
            ui.label("두께");
            if ui
                .add(
                    DragValue::new(&mut thick)
                        .range(u..=10000.)
                        .speed(u)
                        .suffix(" nm"),
                )
                .changed()
            {
                s.params
                    .insert("secondNm".into(), crate::grid::snap(thick, u));
            }
        });
        ui.horizontal(|ui| {
            ui.label("반복");
            if ui
                .add(DragValue::new(&mut count).range(1..=4096).suffix("회"))
                .changed()
            {
                s.params.insert("cycles".into(), count as f32);
            }
        });
        let mut remove = None;
        for (i, f) in s.films.iter_mut().enumerate() {
            ui.push_id(("film", i), |ui| {
                film(ui, list, f, u, &format!("막 {}", i + 3), &mut remove, i);
            });
        }
        if let Some(i) = remove {
            s.films.remove(i);
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(s.films.len() < 30, Button::new("+ 반복막"))
                .clicked()
            {
                s.films.push(Film { mat: 6, nm: 10. });
            }
            if s.cap.is_none() && ui.button("+ 마감막").clicked() {
                s.cap = Some(Film { mat: 2, nm: 10. });
            }
        });
        if let Some(f) = s.cap.as_mut() {
            let mut remove = None;
            ui.push_id("cap", |ui| film(ui, list, f, u, "마감 ×1", &mut remove, 0));
            if remove.is_some() {
                s.cap = None;
            }
        }
        ui.label(
            sub(format!(
                "{}개 막 × {count}회 · 총 {} nm",
                s.films.len() + 2,
                crate::grid::snap(s.stack_cells(u) as f32 * u, u)
            ))
            .color(BLUE),
        );
    }
    match s.op.as_str() {
        "develop" => {
            ui.checkbox(&mut s.negative, "음성 PR");
            number(ui, s, "residueNm", "현상 잔막 nm", 0., 0., 500.);
        }
        "anneal" => {
            number(ui, s, "shrinkPct", "수축률 %", 0., 0., 100.);
            let mut passes = s.param("flowPasses", 4.) as usize;
            if ui
                .add(Slider::new(&mut passes, 0..=100).text("평탄화 반복"))
                .changed()
            {
                s.params.insert("flowPasses".into(), passes as f32);
            }
            ui.label(sub(
                "선택한 표면막 안에서만 이동합니다. 0회는 수축만 적용합니다.",
            ));
        }
        "resist" => {
            number(ui, s, "planarPct", "평탄화 %", 0., 0., 100.);
            number(ui, s, "minPrNm", "최소 PR 기준 nm", 0., 0., 10000.);
        }
        "ash" | "expose" => {
            let (key, title) = if s.op == "ash" {
                ("ashNm", "일부 두께만 제거")
            } else {
                ("exposeNm", "노광 깊이 제한")
            };
            let mut on = s.params.contains_key(key);
            if ui.checkbox(&mut on, title).changed() {
                if on {
                    s.params.insert(key.into(), u);
                } else {
                    s.params.remove(key);
                }
            }
            if let Some(v) = s.params.get_mut(key) {
                ui.horizontal(|ui| {
                    ui.label(if key == "ashNm" {
                        "제거 두께"
                    } else {
                        "노광 깊이"
                    });
                    if ui
                        .add(DragValue::new(v).range(u..=10000.).speed(u).suffix(" nm"))
                        .changed()
                    {
                        *v = crate::grid::snap(*v, u);
                    }
                });
            }
        }
        "multi" => {
            number(ui, s, "seconds", "식각 시간 (초)", 60., 0.01, 36000.);
            let mut t = s.param("seconds", 60.);
            let id = ui.make_persistent_id("time-limit");
            let max = ui
                .data_mut(|d| *d.get_temp_mut_or_insert_with(id, || (2. * t).clamp(120., 36000.)));
            let slider = ui.add_sized(
                [ui.available_width(), 18.],
                Slider::new(&mut t, 0.01..=max).show_value(false),
            );
            if slider.changed() {
                s.params.insert("seconds".into(), (t * 100.).round() / 100.);
            }
            if !slider.dragged() {
                ui.data_mut(|d| d.remove::<f32>(id));
            }
            number(ui, s, "angle", "측벽각 °", 90., 45., 90.);
            number(ui, s, "arde", "ARDE 계수", 0., 0., 2.);
            ui.label(sub("세부 조건에서 재료별 식각 속도 설정"));
        }
        "selective" => {
            primary_seed(ui, list, s);
            let mut seed = s.param("extraSeed", 0.) as u8;
            ui.horizontal(|ui| {
                ui.label("추가 시드");
                material_picker(
                    ui,
                    list,
                    &mut seed,
                    false,
                    true,
                    s.param("seedMat", 1.) as u8,
                );
            });
            if seed == 0 {
                s.params.remove("extraSeed");
            } else {
                s.params.insert("extraSeed".into(), seed as f32);
            }
            number(ui, s, "seedDelayNm", "시드 핵생성 지연 nm", 0., 0., 10000.);
            number(ui, s, "otherDelayNm", "비선택면 지연 nm", 0., 0., 10000.);
            number(ui, s, "leakPct", "비선택면 성장 %", 0., 0., 100.);
        }
        "cvd" => {
            number(ui, s, "blendNm", "피복 전이 깊이 nm", 0., 0., 10000.);
            if s.param("blendNm", 0.) > 0. {
                ui.label(sub(
                    "세부 조건의 상면 비율에서 바닥 비율까지 점진적으로 적용",
                ));
            }
        }
        "oxide" => {
            number(ui, s, "consumePct", "Si 소모율 %", 44., 0., 100.);
            if !s.params.contains_key("lateralPct") {
                number(ui, s, "wallNm", "측벽 산화 nm", 0., 0., 500.);
            }
        }
        "etch" | "hole" => {
            number(ui, s, "overPct", "추가 식각 %", 0., 0., 500.);
            if s.param("overPct", 0.) > 0. {
                ui.label(
                    sub(format!(
                        "총 식각 깊이 {} nm",
                        crate::grid::snap(s.depth_cells(u) as f32 * u, u)
                    ))
                    .color(BLUE),
                );
            }
        }
        "metal" => {
            ui.horizontal(|ui| {
                if ui.button("등각 성장").clicked() {
                    for k in ["topPct", "bottomPct", "side"] {
                        s.params.remove(k);
                    }
                }
                if ui
                    .button("바닥 우선")
                    .on_hover_text("바닥 150% · 상면 20% · 측벽 10%")
                    .clicked()
                {
                    for (k, v) in [("topPct", 20.), ("bottomPct", 150.), ("side", 10.)] {
                        s.params.insert(k.into(), v);
                    }
                }
            });
            let mut seed = s.param("seedMat", 0.) as u8;
            ui.horizontal(|ui| {
                ui.label("시드 접촉").on_hover_text(
                    "선택한 재료 또는 이번 단계에서 자란 금속에 닿은 곳만 성장합니다.",
                );
                material_picker(ui, list, &mut seed, false, true, 0);
            });
            if seed == 0 {
                s.params.remove("seedMat");
                s.params.remove("barrierMat");
            } else {
                s.params.insert("seedMat".into(), seed as f32);
            }
            number(ui, s, "bottomPct", "바닥 성장 %", 100., 0., 200.);
            number(ui, s, "topPct", "상면 성장 %", 100., 0., 200.);
            number(ui, s, "side", "측벽 성장 %", 100., 0., 100.);
        }
        "pvd" => {
            number(ui, s, "tilt", "입사각 °", 0., 0., 85.);
            if s.param("tilt", 0.) > 0. {
                ui.horizontal(|ui| {
                    ui.label("입사원");
                    let mut d = s.param("direction", 0.) as usize;
                    for (i, k) in ["−X", "+X", "−Y", "+Y"].iter().enumerate() {
                        if ui.selectable_value(&mut d, i, *k).clicked() {
                            s.params.insert("direction".into(), d as f32);
                        }
                    }
                });
            }
        }
        "spacer" => {
            number(ui, s, "cornerNm", "모서리 절삭 nm", 0., 0., 500.);
            let mut round = s.param("roundRim", 0.) == 1.;
            if ui.checkbox(&mut round, "원호 모서리").changed() {
                s.params.insert("roundRim".into(), round as u8 as f32);
            }
            if s.param("footNm", 0.) > s.nm {
                s.params.insert("footNm".into(), s.nm);
            }
            number(ui, s, "footNm", "하단 잔막 nm", 0., 0., s.nm);
        }
        "release" if s.mask >= 0 => {
            let mut on = s.param("undercut", 0.) == 1.;
            if ui
                .checkbox(&mut on, "개구에서 측방 제거")
                .on_hover_text("마스크 밖의 윗면을 보호하고, 개구에서 연결된 영역으로 파고듭니다.")
                .changed()
            {
                if on {
                    s.params.insert("undercut".into(), 1.);
                } else {
                    s.params.remove("undercut");
                }
            }
        }
        _ => {}
    }
    if matches!(
        s.op.as_str(),
        "ald" | "wet" | "spacer" | "coat" | "oxide" | "release"
    ) && !s.params.contains_key("lateralPct")
    {
        let mut exact = s.param("euclidean", 0.) == 1.;
        if ui
            .checkbox(
                &mut exact,
                if matches!(s.op.as_str(), "wet" | "release") {
                    "정밀 식각 · 26방향"
                } else {
                    "정밀 형상 · 실제 거리"
                },
            )
            .on_hover_text("물리 간격을 반영합니다. 큰 모델에서는 ROI 사용을 권장합니다.")
            .changed()
        {
            if exact {
                s.params.insert("euclidean".into(), 1.);
            } else {
                s.params.remove("euclidean");
            }
        }
    }
    if matches!(s.op.as_str(), "etch" | "multi" | "hole") {
        let mut enabled = s.param("profileCd", 0.) == 1.;
        if ui.checkbox(&mut enabled, "깊이별 CD 프로파일").changed() {
            if enabled {
                s.params.insert("profileCd".into(), 1.);
            } else {
                s.params.remove("profileCd");
            }
        }
        if enabled {
            ui.label(sub("CD 0은 자동 · 상부는 마스크, 하부는 각도 기준"));
            for (k, t) in [
                ("topCd", "상부 CD nm"),
                ("midCd", "중간 CD nm"),
                ("bottomCd", "하부 CD nm"),
            ] {
                number(ui, s, k, t, 0., 0., 10000.);
            }
            ui.collapsing("휨 · 목 좁아짐 · 기울기", |ui| {
                number(ui, s, "bow", "최대 Bow nm", 0., 0., 500.);
                number(ui, s, "bowAt", "Bow 깊이 %", 50., 0., 100.);
                number(ui, s, "neckNm", "Neck 한쪽 nm", 0., 0., 500.);
                number(ui, s, "neckAt", "Neck 깊이 %", 15., 0., 100.);
                number(ui, s, "roundNm", "바닥 반경 nm", 0., 0., 500.);
                number(ui, s, "notch", "바닥 Notch nm", 0., 0., 500.);
                number(ui, s, "interfaceNm", "막 경계 Notch nm", 0., 0., 500.);
                number(ui, s, "residualNm", "식각량 차감 nm", 0., 0., 10000.);
                number(ui, s, "tiltX", "X 기울기 °", 0., -45., 45.);
                number(ui, s, "tiltY", "Y 기울기 °", 0., -45., 45.);
                number(ui, s, "twist", "회전 °", 0., -360., 360.);
                number(ui, s, "loadingPct", "밀집부 감속 %", 0., 0., 100.);
            });
        }
    }
    if s.op == "expose" {
        number(ui, s, "blurNm", "노광 번짐 반경 nm", 0., 0., 1000.);
        if s.param("blurNm", 0.) > 0. {
            number(ui, s, "thresholdPct", "감광 문턱 %", 50., 1., 100.);
        }
        number(ui, s, "prAngle", "PR 개구 측벽각 °", 90., 45., 135.);
    }
    if matches!(s.op.as_str(), "cvd" | "metal") {
        number(ui, s, "overhangPct", "입구 측벽 추가 %", 0., 0., 200.);
    }
    if s.op == "pvd" {
        number(ui, s, "spreadDeg", "입사 분산 ±°", 0., 0., 85.);
        number(ui, s, "scatterPct", "산란 피복 %", 0., 0., 100.);
    }
}
pub(super) fn number(
    ui: &mut Ui,
    s: &mut Step,
    k: &str,
    label: &str,
    default: f32,
    lo: f32,
    hi: f32,
) {
    let mut val = s.param(k, default);
    ui.horizontal(|ui| {
        if appearance::parameter(ui, &mut s.params, k, label, default) {
            val = default;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    DragValue::new(&mut val)
                        .range(lo..=hi)
                        .max_decimals(3)
                        .speed(if k == "arde" {
                            0.005
                        } else if k == "gpcNm" {
                            0.001
                        } else if k.ends_with("Nm") {
                            0.1
                        } else {
                            0.5
                        }),
                )
                .changed()
            {
                if val == default {
                    s.params.remove(k);
                } else {
                    s.params.insert(k.into(), val);
                }
            }
        });
    });
}
fn film(
    ui: &mut Ui,
    list: &Materials,
    f: &mut Film,
    u: f32,
    label: &str,
    remove: &mut Option<usize>,
    i: usize,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        material(ui, list, &mut f.mat, false);
        if ui.small_button("삭제").clicked() {
            *remove = Some(i);
        }
    });
    ui.horizontal(|ui| {
        ui.label("두께");
        if ui
            .add(
                DragValue::new(&mut f.nm)
                    .range(u..=10000.)
                    .speed(u)
                    .suffix(" nm"),
            )
            .changed()
        {
            f.nm = crate::grid::snap(f.nm, u);
        }
    });
}
fn ratios(ui: &mut Ui, list: &Materials, s: &mut Step) {
    let cmp = s.op == "cmp";
    let wet = s.op == "wet";
    ui.collapsing(
        if wet {
            "재료별 식각률 %"
        } else if cmp {
            "재료별 연마율 %"
        } else {
            "재료별 하부 선택비"
        },
        |ui| {
            ui.label(sub(if wet {
                "기본값 · 대상 100% · 그 외 0%"
            } else if cmp && s.physics() > 0 {
                "재료별 기본값 사용 · 체크하면 기준막 대비 %"
            } else if cmp {
                "기준 100% · 0은 정지"
            } else {
                "체크 해제 시 공통값 적용"
            }));
            for i in (MAT.len()..list.len()).chain(1..MAT.len()) {
                let m = i as u8;
                if m == 14
                    || s.param("stopMat", 0.) == i as f32
                    || (!wet && !cmp && (m == s.mat || m == 9))
                {
                    continue;
                }
                ui.horizontal(|ui| {
                    let mut on = s.ratios.contains_key(&m);
                    if ui.checkbox(&mut on, list.name(i)).changed() {
                        if on {
                            s.ratios.insert(
                                m,
                                if cmp || wet {
                                    100.
                                } else {
                                    s.param("selectivity", 0.)
                                },
                            );
                        } else {
                            s.ratios.remove(&m);
                        }
                    }
                    if let Some(val) = s.ratios.get_mut(&m) {
                        ui.add(DragValue::new(val).range(0.0..=1000.).speed(0.1));
                    }
                });
            }
        },
    );
}
fn primary_seed(ui: &mut Ui, list: &Materials, s: &mut Step) {
    let original = s.param("seedMat", 1.) as u8;
    let mut seed = original;
    ui.horizontal(|ui| {
        ui.label("시드 재료");
        ui.push_id("seed", |ui| material(ui, list, &mut seed, false));
    });
    if seed != original {
        s.params.insert("seedMat".into(), seed as f32);
        if s.param("extraSeed", 0.) == seed as f32 {
            s.params.remove("extraSeed");
        }
    }
}
pub(super) fn advanced(ui: &mut Ui, list: &Materials, s: &mut Step) {
    if s.physics() > 0 && s.mask < 0 && s.op != "multi" {
        return;
    }
    if s.mask >= 0
        || matches!(
            s.op.as_str(),
            "multi" | "etch" | "hole" | "pvd" | "cvd" | "epi" | "spacer" | "cmp"
        )
    {
        ui.collapsing("세부 조건", |ui| {
            let use_physics = s.physics() > 0;
            let mut param = |k: &str, name: &str, def: f32, lo: f32, hi: f32| {
                let mut val = *s.params.get(k).unwrap_or(&def);
                ui.horizontal(|ui| {
                    if appearance::parameter(ui, &mut s.params, k, name, def) {
                        val = def;
                    }
                    if ui
                        .add(
                            DragValue::new(&mut val)
                                .range(lo..=hi)
                                .speed(if k == "arde" { 0.005 } else { 0.5 })
                                .max_decimals(2),
                        )
                        .changed()
                    {
                        s.params.insert(k.into(), val);
                    }
                });
            };
            if s.mask >= 0 {
                for (k, name) in [
                    ("dx", "X 이동 nm"),
                    ("dy", "Y 이동 nm"),
                    ("bias", "CD 보정 nm"),
                ] {
                    param(k, name, 0., -500., 500.)
                }
                param("corner", "사각 모서리 nm", 0., 0., 1000.);
            }
            if use_physics && s.op != "multi" {
                return;
            }
            match s.op.as_str() {
                "etch" | "hole" => {
                    param("bow", "Bowing nm", 0., 0., 500.);
                    param("notch", "Notch nm", 0., 0., 500.);
                    param("arde", "ARDE 계수", 0., 0., 2.);
                    param("angle", "측벽각 °", 90., 45., 90.);
                    param("selectivity", "하부 선택비", 0., 0., 1000.);
                    param("prRatio", "PR 선택비", 0., 0., 1000.);
                    ui.label(sub("0은 해당 막에서 식각 정지"));
                    ratios(ui, list, s);
                }
                "epi" => {
                    param("lateralNm", "측방 성장 nm", 0., 0., 500.);
                    param("epiX", "X 성장률 %", 100., 0., 200.);
                    param("epiY", "Y 성장률 %", 100., 0., 200.);
                    param("facet", "기본 경사면 각도 °", 54.7, 1., 89.);
                    let y = s.params.get("facet").copied().unwrap_or(54.7);
                    number(ui, s, "facetY", "Y 경사면 각도 °", y, 1., 89.);
                    primary_seed(ui, list, s);
                }
                "spacer" => {
                    param("wallLoss", "측벽 손실 nm", 0., 0., 500.);
                    param("clearPct", "바닥 제거 %", 100., 0., 300.);
                }
                "cvd" | "pvd" => {
                    param("topPct", "상면 비율 %", 100., 0., 200.);
                    param("bottomPct", "바닥 비율 %", 100., 0., 200.);
                    param(
                        "side",
                        "측벽 비율 %",
                        if s.op == "cvd" { 60. } else { 10. },
                        0.,
                        100.,
                    )
                }
                "cmp" => {
                    param("dish", "추가 연마 nm", 0., 0., 500.);
                    param("windowNm", "밀도 반경 nm", 0., 0., 1000.);
                    param("densityDish", "밀도 디싱 nm", 0., 0., 1000.);
                    param("erosion", "침식 nm", 0., 0., 1000.);
                    param("widthDish", "선폭 디싱 nm", 0., 0., 1000.);
                    param("densityPct", "밀도 연마 편차 %", 0., -100., 100.);
                    ratios(ui, list, s);
                }
                "multi" => {
                    ui.label(sub("재료별 속도 · nm/min"));
                    for i in (MAT.len()..list.len()).chain(1..MAT.len()) {
                        ui.horizontal(|ui| {
                            ui.label(list.name(i));
                            if s.param("stopMat", 0.) == i as f32 {
                                ui.label(sub("정지층 · 속도 무시").color(BLUE));
                                return;
                            }
                            let mut rate = s.rates.get(&i.to_string()).copied().unwrap_or(0.);
                            if ui
                                .add(DragValue::new(&mut rate).range(0.0..=10000.))
                                .changed()
                            {
                                s.rates.insert(i.to_string(), rate);
                            }
                        });
                    }
                }
                _ => {}
            }
        });
    }
}

pub(super) fn usage(steps: &[Step], len: usize) -> Vec<usize> {
    let mut counts = vec![0; len];
    for s in steps {
        if let Some(c) = counts.get_mut(s.mask as usize) {
            *c += 1;
        }
    }
    counts
}

pub(super) fn choose_mask(s: &mut Step, id: i32) {
    s.detach_surface();
    s.mask = id;
    if id < 0 {
        s.invert = false;
        for k in ["bias", "dx", "dy", "corner", "undercut"] {
            s.params.remove(k);
        }
    }
}

pub(super) fn mask_picker(
    ui: &mut Ui,
    s: &mut Step,
    list: &Materials,
    masks: &[Mask],
    die: &Die,
    usage: &[usize],
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("마스크").font(bold(13.)));
        if s.follows() {
            if s.invert {
                if ui.selectable_label(true, "반전").clicked() {
                    s.invert = false;
                }
            } else {
                ui.menu_button("반전", |ui| {
                    ui.set_max_width(235.);
                    ui.label("선택한 재료가 사라지면 공정이 전체 영역에 적용됩니다.");
                    if ui.button("반전 적용").clicked() {
                        s.invert = true;
                        ui.close_menu();
                    }
                });
            }
            if ui.link("연동 해제").clicked() {
                choose_mask(s, -1);
            }
        } else if s.mask >= 0 {
            ui.checkbox(&mut s.invert, "반전");
            let count = usage[s.mask as usize];
            if count > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(sub(format!("{count}단계 사용")));
                });
            }
        }
    });
    if s.follows() {
        let mut mat = s.param("followMat", 1.) as u8;
        ui.horizontal(|ui| {
            ui.label(sub("하부 연동").color(BLUE));
            material_picker(ui, list, &mut mat, false, false, 0);
        });
        s.params.insert("followMat".into(), mat as f32);
        ui.horizontal(|ui| {
            let mut plane = s.params.contains_key("followZ");
            ui.selectable_value(&mut plane, false, "표면");
            ui.selectable_value(&mut plane, true, "XY");
            if plane {
                let z = s.params.entry("followZ".into()).or_default();
                ui.add(
                    DragValue::new(z)
                        .speed(die.axes()[2])
                        .range(0.0..=29999.9)
                        .suffix(" nm"),
                );
            } else {
                s.params.remove("followZ");
            }
        });
        if s.invert {
            ui.colored_label(
                Color32::DARK_RED,
                "기준 재료가 없으면 반전으로 전체 영역에 적용됩니다.",
            );
        } else {
            ui.label(sub("직전 구조의 해당 재료 영역을 자동으로 따라갑니다."));
        }
        return;
    }
    let id = ui.make_persistent_id("mask-choice");
    let name = masks
        .get(s.mask as usize)
        .map_or("전체 영역", |m| m.name.as_str());
    let (r, button) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click());
    let p = ui.painter();
    button.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), name));
    p.rect_filled(r, 7, if button.hovered() { PALE } else { SOFT });
    if button.has_focus() {
        p.rect_stroke(
            r,
            7,
            Stroke::new(1.5, chrome::ACCENT_STROKE),
            StrokeKind::Inside,
        );
    }
    txt(
        &p.with_clip_rect(
            ui.clip_rect()
                .intersect(r.shrink2(vec2(22., 0.)).translate(vec2(-12., 0.))),
        ),
        r.left_center() + vec2(10., 0.),
        Align2::LEFT_CENTER,
        name,
        13.,
        true,
        INK,
    );
    let a = r.right_center() - vec2(15., 2.);
    p.add(Shape::line(
        vec![a - vec2(4., 0.), a + vec2(0., 4.), a + vec2(4., 0.)],
        Stroke::new(1.6, chrome::SYMBOL),
    ));
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
        ui.data_mut(|d| d.remove::<String>(id));
    }
    let above = r.center().y > ui.ctx().screen_rect().center().y;
    let side = if above {
        AboveOrBelow::Above
    } else {
        AboveOrBelow::Below
    };
    popup::popup_above_or_below_widget(
        ui,
        id,
        &button,
        side,
        PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            let old = ui.data(|d| d.get_temp::<String>(id));
            let fresh = old.is_none();
            let mut query = old.unwrap_or_default();
            let search = ui.add(
                TextEdit::singleline(&mut query)
                    .hint_text("마스크 이름 검색")
                    .desired_width(f32::INFINITY),
            );
            if fresh {
                search.request_focus();
            }
            let q = quick::normalize(&query);
            ui.data_mut(|d| d.insert_temp(id, query));
            let mut chosen = None;
            if s.op!="expose"&&ui.selectable_label(false,"하부 재료에 자동 연동…").on_hover_text("직전 표면이나 XY 단면을 매번 다시 읽습니다. 현재 마스크 위치 보정은 해제됩니다.").clicked(){
                choose_mask(s,-1);
                s.params.insert("followMat".into(),s.mat as f32);
                ui.memory_mut(|m|m.close_popup());
                return;
            }
            if ui.selectable_label(s.mask < 0, "전체 영역").clicked() {
                chosen = Some(-1);
            }
            let matches: Vec<_> = masks
                .iter()
                .enumerate()
                .filter(|(_, m)| q.is_empty() || quick::normalize(&m.name).contains(&q))
                .collect();
            if matches.is_empty() {
                ui.label(sub("일치하는 마스크 없음"));
            }
            if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                chosen = matches.first().map(|(i, _)| *i as i32);
            }
            let layout = die.layout();
            let mut scroll = ScrollArea::vertical().max_height(206.);
            if search.changed() || fresh {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show_rows(ui, 46., matches.len(), |ui, rows| {
                for &(i, m) in &matches[rows] {
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::click());
                    if s.mask == i as i32 || resp.hovered() {
                        ui.painter().rect_filled(r, 6, PALE);
                    }
                    paint_mask(
                        ui,
                        Rect::from_min_size(r.min + vec2(4., 3.), vec2(58., 40.)),
                        m,
                        &layout,
                    );
                    let p = ui
                        .painter()
                        .with_clip_rect(ui.clip_rect().intersect(r.shrink(3.)));
                    txt(
                        &p,
                        r.left_center() + vec2(69., -9.),
                        Align2::LEFT_CENTER,
                        &m.name,
                        12.,
                        true,
                        INK,
                    );
                    txt(
                        &p,
                        r.left_center() + vec2(69., 10.),
                        Align2::LEFT_CENTER,
                        format!("{}단계 사용", usage[i]),
                        11.,
                        false,
                        MUTED,
                    );
                    if resp.on_hover_text(&m.name).clicked() {
                        chosen = Some(i as i32);
                    }
                }
            });
            if let Some(i) = chosen {
                choose_mask(s, i);
                ui.memory_mut(|m| m.close_popup());
            }
        },
    );
}

#[derive(Clone)]
struct Tile {
    mask: Mask,
    die: Die,
    settings: (bool, [f32; 4]),
    tex: TextureHandle,
}
pub(super) fn applied_mask(ui: &Ui, wrap: Rect, mask: &Mask, die: &Die, s: &Step) -> Rect {
    let settings = (
        s.invert,
        ["dx", "dy", "bias", "corner"].map(|k| s.param(k, 0.)),
    );
    if settings == (false, [0.; 4]) {
        return paint_mask(ui, wrap, mask, &die.layout());
    }
    let key = ui.id().with("effective-mask");
    let texture = ui
        .data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<Option<Tile>>(key);
            cache
                .as_ref()
                .filter(|t| t.mask == *mask && t.die == *die && t.settings == settings)
                .map(|t| t.tex.clone())
        })
        .unwrap_or_else(|| {
            let [w, h] = [die.w.min(512), die.d.min(320)];
            let bits = crate::engine::raster(die, mask, s, [w, h]);
            let mut img = ColorImage::new([w, h], Color32::from_rgb(228, 233, 241));
            for (k, &on) in bits.iter().enumerate() {
                if on {
                    img.pixels[(h - 1 - k / w) * w + k % w] = BLUE;
                }
            }
            let tex = ui
                .ctx()
                .load_texture("mask-area", img, TextureOptions::NEAREST);
            ui.data_mut(|d| {
                d.insert_temp(
                    key,
                    Some(Tile {
                        mask: mask.clone(),
                        die: die.clone(),
                        settings,
                        tex: tex.clone(),
                    }),
                )
            });
            tex
        });
    let d = die.layout();
    let extent = vec2(d.w as f32, d.d as f32);
    let r = Rect::from_center_size(
        wrap.center(),
        extent * ((wrap.size() - vec2(8., 6.)) / extent).min_elem(),
    );
    ui.painter().rect_filled(wrap, 8, SOFT);
    ui.painter().image(
        texture.id(),
        r,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        WHITE,
    );
    r
}
