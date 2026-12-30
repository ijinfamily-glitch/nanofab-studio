use super::*;
use crate::kinetics::{reference_temp, supported};
fn knob(ui: &mut Ui, s: &mut Step, key: &str, name: &str, base: f32, limits: [f32; 2]) {
    let mut v = s.param(key, base);
    let span = limits[1] - limits[0];
    ui.horizontal(|ui| {
        if appearance::parameter(ui, &mut s.params, key, name, base) {
            v = base;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    DragValue::new(&mut v)
                        .range(limits[0]..=limits[1])
                        .speed((span / 600.).clamp(0.001, 0.5))
                        .max_decimals(4),
                )
                .changed()
            {
                s.params.insert(key.into(), v);
            }
        });
    });
}
fn amount(ui: &mut Ui, s: &mut Step, unit: f32) {
    let (key, label, mut v, lo, hi, by) = match s.op.as_str() {
        "spacer" => ("", "증착 두께 nm", s.nm, unit, 10000., unit),
        "ald" => (
            "cycles",
            "반복 횟수",
            s.param("cycles", (s.nm * 10.).round()),
            1.,
            100000.,
            1.,
        ),
        "multi" => ("seconds", "공정 시간 (초)", s.time_s(), 0.01, 36000., 0.1),
        _ => ("timeSec", "공정 시간 (초)", s.time_s(), 0.001, 36000., 0.1),
    };
    let original = v;
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("+").clicked() {
                v += by;
            }
            ui.add(
                DragValue::new(&mut v)
                    .speed(if key == "cycles" { 1. } else { by * 0.5 })
                    .range(lo..=hi)
                    .max_decimals(if key == "cycles" { 0 } else { 3 }),
            );
            if ui.small_button("−").clicked() {
                v -= by;
            }
        });
    });
    amount_slider(ui, key, &mut v, original, lo, hi);
    if original != v {
        v = v.clamp(lo, hi);
        if key.is_empty() {
            s.nm = crate::grid::snap(v, unit);
        } else {
            if key == "cycles" {
                v = v.round();
            } else {
                v = (v * 1000.).round() / 1000.;
            }
            s.params.insert(key.into(), v);
        }
    }
}
// The slider is a local zoom around the previous value. Typing another
// digit in the numeric editor can legitimately exceed that zoom.
fn amount_slider(ui: &mut Ui, key: &str, v: &mut f32, original: f32, lo: f32, hi: f32) {
    let id = ui.make_persistent_id(("physics-limit", key));
    let range =
        ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || (original * 2.).clamp(lo * 2., hi)));
    // Only a slider interaction may write back to the recipe. In particular,
    // a range cached while dragging is not a constraint on keyboard input.
    let mut thumb = *v;
    ui.spacing_mut().slider_width = ui.available_width();
    let slider = ui.add_sized(
        [ui.available_width(), 17.],
        Slider::new(&mut thumb, lo..=range.max(original).max(*v))
            .clamping(SliderClamping::Edits)
            .show_value(false),
    );
    if slider.changed() {
        *v = thumb;
    }
    if !slider.dragged() {
        ui.data_mut(|d| d.remove::<f32>(id));
    }
}

#[test]
fn typed_time_survives_the_slider_zoom_from_the_first_digit() {
    let mut seconds = 16.;
    let _ = Context::default().run(Default::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            amount_slider(ui, "timeSec", &mut seconds, 1., 0.001, 36000.);
        });
    });
    assert_eq!(seconds, 16.);
}

type Variant<'a> = (&'a str, &'a [(&'a str, f32)]);
fn variants(ui: &mut Ui, s: &mut Step, options: &[Variant<'_>]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        ui.spacing_mut().button_padding.x = 3.;
        let width = (ui.available_width() + 3.) / options.len() as f32 - 3.;
        for &(text, params) in options {
            let selected = params.iter().all(|&(k, v)| s.params.get(k) == Some(&v));
            if ui
                .add_sized(
                    [width, 26.],
                    Button::new(RichText::new(text).size(12.)).selected(selected),
                )
                .clicked()
            {
                for &(k, v) in params {
                    s.params.insert(k.into(), v);
                }
            }
        }
    });
}
pub(super) fn show(ui: &mut Ui, list: &Materials, s: &mut Step, u: f32, top: Option<f32>) -> bool {
    if !supported(&s.op) {
        return false;
    }
    let mut mode = s.physics() as usize;
    segment(
        ui,
        &["빠르게", "물리", "정밀"],
        &mut mode,
        (ui.available_width() - 6.) / 3.,
    );
    if mode != s.physics() as usize {
        if mode == 0 {
            s.params.remove("physics");
            if s.op == "ald" && s.depth_cells(u) == 0 {
                s.params
                    .insert("cycles".into(), (u / s.param("gpcNm", 0.1)).ceil());
            }
        } else {
            s.params.insert("physics".into(), mode as f32);
            if !matches!(s.op.as_str(), "multi" | "ald" | "spacer") {
                let mut t = s.time_s();
                if s.op == "cmp" && !s.cmp_removal() {
                    if let Some(h) = top {
                        t = ((h - s.nm).max(0.001) * 60. / crate::kinetics::ref_rate(s))
                            .clamp(0.001, 36000.);
                    }
                }
                s.params.entry("timeSec".into()).or_insert(t);
            }
        }
    }
    if mode == 0 {
        ui.label(sub("직접 형상 설정 · 물리 모드는 반응 조건으로 계산"));
        return false;
    }
    let op = s.op.clone();
    let op = op.as_str();
    let dry = matches!(op, "multi" | "hole" | "etch" | "spacer");
    let hint = match op {
        "ald" | "coat" => "노출량을 높이면 깊은 곳까지 막이 자랍니다.",
        "cvd" => "부착 확률을 높이면 입구가 먼저 좁아집니다.",
        "metal" => "시드면과 새로 자란 금속에서 성장합니다.",
        "pvd" => "입사 방향과 가림에 따라 두께가 달라집니다.",
        "spacer" => "등각 증착 후 바닥을 방향성 식각합니다.",
        "cmp" => "높은 곳부터 압력에 따라 연마합니다.",
        "oxide" => "기존 산화막 두께와 온도로 성장을 계산합니다.",
        "epi" => "마스크 안의 노출된 시드에서 시작해 가장자리 밖으로도 자랍니다.",
        "wet" | "release" => "열린 경로를 따라 마스크 아래도 식각됩니다.",
        _ => "시간을 늘리면 깊어지고 측벽 보호가 강할수록 옆면이 덜 깎입니다.",
    };
    ui.label(sub(hint));
    if mode == 2 {
        ui.label(
            sub(match op {
                "cmp" => "접촉압을 더 작은 제거 간격으로 갱신합니다.",
                "oxide" | "epi" => "두 모드가 동일한 해석식을 사용합니다.",
                _ => "확산 보정과 세분화된 표면 이동을 사용합니다.",
            })
            .color(BLUE),
        );
    }
    amount(ui, s, u);
    let material = list.reaction(s.mat);
    ui.collapsing("물리 조건 · 반응과 수송", |ui| {
        if dry {
            variants(
                ui,
                s,
                &[
                    (
                        "수직 우선",
                        &[("coneDeg", 1.5), ("passivation", 4.), ("chemical", 0.03)],
                    ),
                    (
                        "균형",
                        &[("coneDeg", 4.), ("passivation", 1.8), ("chemical", 0.08)],
                    ),
                    (
                        "측방 확대",
                        &[("coneDeg", 12.), ("passivation", 0.08), ("chemical", 0.5)],
                    ),
                ],
            );
            knob(ui, s, "ionEv", "이온 에너지 eV", 150., [0., 2000.]);
            knob(ui, s, "passivation", "측벽 보호 계수", 1.8, [0., 50.]);
        }
        match op {
            "ald" | "coat" => {
                variants(
                    ui,
                    s,
                    &[
                        ("짧은 노출", &[("dose", 1.)]),
                        ("표준", &[("dose", 12.)]),
                        ("깊은 홀", &[("dose", 80.)]),
                    ],
                );
                if op == "ald" {
                    knob(ui, s, "gpcNm", "회당 성장 nm", 0.1, [0.001, 10.]);
                    if s.params.contains_key("gpcNm") {
                        s.params
                            .entry("cycles".into())
                            .or_insert((s.nm * 10.).round());
                    }
                }
                knob(ui, s, "dose", "전구체 노출량 ×", 12., [0., 200.]);
            }
            "spacer" => knob(ui, s, "clearPct", "식각량 %", 110., [0., 300.]),
            "cvd" => variants(
                ui,
                s,
                &[
                    ("깊은 피복", &[("stick", 0.01)]),
                    ("균형", &[("stick", 0.23)]),
                    ("입구 우선", &[("stick", 0.85)]),
                ],
            ),
            "pvd" => {
                knob(ui, s, "tilt", "입사각 °", 0., [0., 85.]);
                let mut spin = s.param("rotation", 0.) == 1.;
                if ui.checkbox(&mut spin, "웨이퍼 회전").changed() {
                    s.params.insert("rotation".into(), f32::from(spin));
                }
                if !spin {
                    let mut dir = s.param("direction", 0.) as usize;
                    segment(
                        ui,
                        &["−X", "+X", "−Y", "+Y"],
                        &mut dir,
                        (ui.available_width() - 6.) / 4.,
                    );
                    if dir as f32 != s.param("direction", 0.) {
                        s.params.insert("direction".into(), dir as f32);
                    }
                }
            }
            "metal" | "epi" => {
                let mut seed = s.param("seedMat", if op == "epi" { 1. } else { 0. }) as u8;
                ui.horizontal(|ui| {
                    ui.label("성장 시드");
                    ui.push_id("physics-seed", |ui| {
                        material_picker(ui, list, &mut seed, false, op == "metal", 0)
                    });
                });
                if seed != s.param("seedMat", if op == "epi" { 1. } else { 0. }) as u8 {
                    if seed == 0 {
                        s.params.remove("seedMat");
                    } else {
                        s.params.insert("seedMat".into(), seed as f32);
                    }
                    if seed == 0 || seed as f32 == s.param("barrierMat", 0.) {
                        s.params.remove("barrierMat");
                    }
                }
                if op == "metal" {
                    knob(ui, s, "enhance", "바닥 성장 가속", 0.8, [0., 5.]);
                } else {
                    knob(ui, s, "r110", "(110) / (100)", 0.85, [0.01, 3.]);
                    knob(ui, s, "r111", "(111) / (100)", 0.72, [0.01, 3.]);
                }
            }
            "wet" | "release" => knob(ui, s, "factor", "상대 농도 ×", 1., [0., 10.]),
            "cmp" => {
                knob(ui, s, "pressureKpa", "압력 kPa", 20., [0., 500.]);
                knob(ui, s, "speedMs", "상대 속도 m/s", 1., [0., 10.]);
            }
            _ => {}
        }
        if matches!(op, "oxide" | "wet" | "release" | "cvd" | "epi") {
            knob(ui, s, "tempC", "온도 °C", reference_temp(op), [0., 1400.]);
        }
        if !matches!(op, "ald" | "multi" | "oxide" | "spacer" | "cmp") {
            knob(
                ui,
                s,
                "rateNm",
                "기준 속도 nm/min",
                if dry { material.rate } else { 60. },
                [0.001, 10000.],
            );
        }
    });
    let amount = s.with_reaction(list).nominal();
    ui.label(
        sub(format!(
            "{} {:.2} nm  ·  격자 {} nm",
            if op == "multi" {
                "최고 속도 기준"
            } else {
                "평면 기준"
            },
            amount,
            u
        ))
        .color(BLUE),
    )
    .on_hover_text(
        "형상에 따른 차이를 반영하기 전의 기준량입니다. 계수는 장비별 검증이 필요한 예시값입니다.",
    );
    if op == "multi" {
        ui.label(sub("세부 조건에서 막별 반응 속도를 지정하세요."));
    }
    if matches!(
        op,
        "etch"
            | "multi"
            | "hole"
            | "ald"
            | "cvd"
            | "coat"
            | "metal"
            | "wet"
            | "release"
            | "spacer"
            | "cmp"
    ) {
        ui.collapsing("형상 보정 · 주변 패턴", |ui| {
            ui.label(sub("기존 모델에 더하는 근사 계수입니다. 0이면 꺼집니다."));
            match op {
                "etch" | "hole" | "multi" => {
                    knob(
                        ui,
                        s,
                        "shapeDepth",
                        "기준 깊이 nm",
                        s.nominal().max(0.1),
                        [0.1, 100000.],
                    );
                    knob(ui, s, "sideBow", "Bowing · 중앙 확장", 0., [0., 1.]);
                    knob(ui, s, "sideNeck", "Necking · 입구 보호", 0., [0., 1.]);
                    knob(ui, s, "sideTaper", "Taper · 하부 보호", 0., [0., 1.]);
                    knob(ui, s, "loadingPct", "개구 밀도 감속 %", 0., [0., 95.]);
                    knob(ui, s, "loadingNm", "주변 반경 nm", 40., [1., 1000.]);
                    ui.label(sub("마스크 개구율이 높은 곳에서 식각 속도를 낮춥니다."));
                }
                "ald" | "coat" | "cvd" | "metal" => {
                    knob(ui, s, "wallRatio", "측벽 피복 배율", 1., [0., 2.]);
                    if matches!(op, "cvd" | "metal") {
                        knob(ui, s, "gapLip", "좁은 입구 폐쇄", 0., [0., 2.]);
                    }
                    if op != "metal" {
                        knob(ui, s, "depthLoss", "깊이 방향 공급 손실", 0., [0., 3.]);
                        ui.label(sub("좁고 깊은 개구의 전구체 공급을 줄입니다."));
                    }
                }
                "spacer" => {
                    knob(ui, s, "footShield", "하단 계면 보호", 0., [0., 1.]);
                    knob(ui, s, "rimClear", "모서리 제거", 0., [0., 1.]);
                }
                "wet" | "release" => knob(ui, s, "interfaceBoost", "이종 계면 가속", 0., [0., 3.]),
                _ => {
                    knob(ui, s, "padMix", "이종막 경계 압력", 0., [-1., 1.]);
                    knob(ui, s, "padDish", "대상막 디싱", 0., [0., 2.]);
                    knob(ui, s, "padErosion", "주변막 침식", 0., [0., 2.]);
                }
            }
        });
    }
    ui.collapsing("반응 계수 · 고급", |ui| {
        if dry {
            knob(ui, s, "ionFlux", "이온 플럭스 ×", 1., [0., 10.]);
            knob(ui, s, "neutralFlux", "중성종 플럭스 ×", 1., [0., 10.]);
            knob(
                ui,
                s,
                "thresholdEv",
                "반응 문턱 eV",
                material.threshold,
                [0., 1000.],
            );
            knob(ui, s, "chemical", "화학 식각 비중", 0.08, [0., 1.]);
            if matches!(op, "etch" | "hole") {
                knob(ui, s, "prRatio", "PR 선택비", 0., [0., 1000.]);
                ratios(ui, list, s);
            }
        }
        if dry && s.param("stopMat", 0.) > 0. {
            knob(
                ui,
                s,
                "stopLateral",
                "정지층 인접 측방 반응 ×",
                0.,
                [0., 5.],
            );
        }
        if op == "cvd" {
            knob(ui, s, "overhangPct", "입구 측벽 추가 %", 0., [0., 200.]);
        }
        if dry || op == "pvd" {
            knob(
                ui,
                s,
                "coneDeg",
                "입사 반각 °",
                if dry { 4. } else { 28. },
                [0., 80.],
            );
            knob(ui, s, "reflect", "측벽 반사율", 0.12, [0., 1.]);
        }
        if op == "pvd" {
            knob(ui, s, "sputter", "재스퍼터 손실률", 0., [0., 1.]);
        }
        if matches!(op, "ald" | "coat" | "spacer") {
            knob(ui, s, "purge", "퍼지 시간 / τ", 6., [0., 100.]);
        }
        if !matches!(op, "oxide" | "cmp" | "epi") {
            let stick = match op {
                "ald" | "coat" | "spacer" => 0.02,
                "wet" | "release" => 0.005,
                "pvd" => 0.03,
                "cvd" => 0.23,
                "metal" => 0.025,
                _ => material.stick,
            };
            knob(
                ui,
                s,
                "stick",
                if op == "pvd" {
                    "산란 비율"
                } else {
                    "부착 확률"
                },
                stick,
                [0., 1.],
            );
        }
        if matches!(op, "oxide" | "wet" | "release" | "cvd" | "epi") {
            knob(
                ui,
                s,
                "activation",
                "활성화 에너지 eV",
                if op == "oxide" { 1.23 } else { 0.25 },
                [0., 4.],
            );
        }
        match op {
            "wet" => ratios(ui, list, s),
            "oxide" => {
                knob(ui, s, "consumePct", "Si 소모율 %", 44., [0., 100.]);
                knob(ui, s, "linearNm", "A (nm)", 100., [0.001, 10000.]);
                knob(ui, s, "parabolic", "B (nm²/min)", 120., [0.001, 100000.]);
            }
            "cmp" => {
                knob(
                    ui,
                    s,
                    "preston",
                    "K · nm/(kPa·m)",
                    material.preston,
                    [0., 100.],
                );
                knob(ui, s, "compliance", "패드 변형 nm", 10., [0.1, 10000.]);
                knob(
                    ui,
                    s,
                    "densityPct",
                    "노출 밀도별 압력 보정 %",
                    0.,
                    [-100., 100.],
                );
                knob(ui, s, "windowNm", "평균 반경 nm", 50., [0., 1000.]);
                ratios(ui, list, s);
            }
            _ => {}
        }
        ui.label(sub(
            "계수는 예시값입니다. 빠르게 모드의 형상 지정값은 적용되지 않습니다.",
        ));
    });
    true
}
