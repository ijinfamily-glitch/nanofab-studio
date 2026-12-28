use super::*;

const SWATCHES: [[u8; 3]; 12] = [
    [26, 177, 161],
    [213, 91, 145],
    [79, 124, 239],
    [239, 174, 58],
    [145, 102, 211],
    [59, 179, 102],
    [186, 101, 71],
    [68, 84, 109],
    [120, 198, 231],
    [238, 116, 97],
    [178, 196, 84],
    [143, 160, 184],
];

pub(super) struct Dialog {
    index: usize,
    draft: Material,
    focus: bool,
}
impl Dialog {
    pub fn new(list: &Materials) -> Self {
        let i = list.0.len();
        if list.len() >= MATERIAL_CAP {
            return Self {
                index: 0,
                draft: list.0[0].clone(),
                focus: false,
            };
        }
        Self {
            index: i,
            draft: Material {
                rgb: SWATCHES
                    .into_iter()
                    .find(|c| !list.0.iter().any(|m| m.rgb == *c))
                    .unwrap_or(SWATCHES[0]),
                ..Default::default()
            },
            focus: true,
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        list: &mut Materials,
        step: &mut Step,
        library: &mut library::Library,
    ) -> bool {
        let mut close = false;
        let modal = Modal::new("materials".into()).show(ctx, |ui| {
            ui.set_width(430.);
            ui.spacing_mut().item_spacing = vec2(8., 9.);
            ui.horizontal(|ui| {
                ui.label(RichText::new("프로젝트 재료").font(bold(18.)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(sub(format!(
                        "사용자 재료  {} / {}",
                        list.0.len(),
                        MATERIAL_CAP - MAT.len()
                    )));
                });
            });
            if !list.empty() {
                ui.horizontal(|ui| {
                    let mut selected = self.index;
                    ComboBox::from_id_salt("custom-list")
                        .width(275.)
                        .selected_text(
                            list.0
                                .get(self.index)
                                .map_or("새 재료", |m| m.name.as_str()),
                        )
                        .show_ui(ui, |ui| {
                            for (i, m) in list.0.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::splat(14.), Sense::hover());
                                    ui.painter().rect_filled(
                                        r,
                                        3,
                                        list.color((MAT.len() + i) as u8),
                                    );
                                    ui.selectable_value(&mut selected, i, &m.name);
                                });
                            }
                        });
                    if selected != self.index {
                        self.index = selected;
                        self.draft = list.0[selected].clone();
                    }
                    if ui
                        .add_enabled(list.len() < MATERIAL_CAP, Button::new("+ 새 재료"))
                        .clicked()
                    {
                        *self = Self::new(list);
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("이름");
                let r = ui.add(
                    TextEdit::singleline(&mut self.draft.name)
                        .hint_text("Ru, Al₂O₃, Low-k")
                        .desired_width(295.)
                        .char_limit(24)
                        .margin(Margin::symmetric(9, 7)),
                );
                if std::mem::take(&mut self.focus) {
                    r.request_focus();
                }
                ui.label(sub(format!("ID {}", MAT.len() + self.index)));
            });
            ui.horizontal(|ui| {
                ui.label("색상");
                ui.color_edit_button_srgb(&mut self.draft.rgb);
                ui.spacing_mut().item_spacing.x = 5.;
                for rgb in SWATCHES {
                    let (r, response) = ui.allocate_exact_size(Vec2::splat(23.), Sense::click());
                    let [r1, g, b] = rgb;
                    ui.painter().rect_filled(r, 6, Color32::from_rgb(r1, g, b));
                    if self.draft.rgb == rgb {
                        ui.painter().rect_stroke(
                            r.expand(2.),
                            7,
                            Stroke::new(1.5, BLUE),
                            StrokeKind::Outside,
                        );
                    }
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.draft.rgb = rgb;
                    }
                }
            });
            let mut class = match self.draft.kind {
                Kind::Other => 0,
                Kind::Conductor => 1,
                Kind::Insulator => 2,
            };
            segment(ui, &["기타", "도체", "절연체"], &mut class, 141.);
            self.draft.kind = [Kind::Other, Kind::Conductor, Kind::Insulator][class];
            ui.label(sub(match self.draft.kind {
                Kind::Other => "증착·식각·매립 등에서 이름과 색상으로 구분합니다.",
                Kind::Conductor => "다른 도체에 닿으면 배선 연결 검사에서 연결된 것으로 봅니다.",
                Kind::Insulator => "구조 분석에서 이 재료의 수직 최소 두께를 검사할 수 있습니다.",
            }));
            library.film_ui(ui, &mut self.draft);
            ui.collapsing("물리 모드 · 재료 반응 계수", |ui| {
                let mut k = self
                    .draft
                    .kinetics
                    .unwrap_or_else(|| crate::kinetics::law(MAT.len() as u8));
                ui.label(sub("별도 설정이 없는 단계에서 이 값을 사용합니다."));
                let mut changed = false;
                Grid::new("material-reaction")
                    .num_columns(2)
                    .show(ui, |ui| {
                        for (label, v, lo, hi, speed) in [
                            (
                                "기준 건식 식각 속도 (nm/min)",
                                &mut k.rate,
                                0.001,
                                10000.,
                                0.1,
                            ),
                            ("반응 문턱 (eV)", &mut k.threshold, 0., 1000., 0.1),
                            ("건식 식각 부착 확률", &mut k.stick, 0., 1., 0.001),
                            ("CMP 계수 (nm/(kPa·m))", &mut k.preston, 0.0001, 100., 0.001),
                        ] {
                            ui.label(label);
                            changed |= ui
                                .add(
                                    DragValue::new(v)
                                        .range(lo..=hi)
                                        .speed(speed)
                                        .max_decimals(4),
                                )
                                .changed();
                            ui.end_row();
                        }
                    });
                if changed {
                    self.draft.kinetics = Some(k);
                }
                if self.draft.kinetics.is_some() && ui.small_button("기본 계수 복원").clicked()
                {
                    self.draft.kinetics = None;
                }
            });
            let new = self.index == list.0.len();
            let mut candidate = list.clone();
            let mut material = self.draft.clone();
            material.name = material.name.trim().to_owned();
            if new {
                candidate.0.push(material);
            } else {
                candidate.0[self.index] = material;
            }
            let error = candidate.validate().err();
            if let Some(msg) = &error {
                if !self.draft.name.is_empty() {
                    ui.colored_label(Color32::DARK_RED, msg);
                }
            } else if !new {
                ui.label(sub(
                    "수정한 이름·색상·분류는 이 재료를 쓰는 모든 단계에 반영됩니다.",
                ));
            }
            ui.separator();
            ui.horizontal(|ui| {
                if button(ui, "취소", false).clicked() {
                    close = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(error.is_none(), |ui| {
                        let id = (MAT.len() + self.index) as u8;
                        let can_select = fixed_mat(&step.op).is_none()
                            && !matches!(step.op.as_str(), "multi" | "flip")
                            && !(matches!(step.op.as_str(), "etch" | "hole")
                                && step.param("stopMat", 0.) == id as f32);
                        let select = can_select
                            && button(
                                ui,
                                if new {
                                    "추가 후 선택"
                                } else {
                                    "저장 후 선택"
                                },
                                true,
                            )
                            .clicked();
                        if button(
                            ui,
                            if new {
                                "재료 추가"
                            } else {
                                "변경 저장"
                            },
                            !can_select,
                        )
                        .clicked()
                            || select
                        {
                            *list = candidate;
                            if select {
                                step.mat = id;
                            }
                            close = true;
                        }
                    });
                });
            });
        });
        close || modal.should_close()
    }
}
