use super::*;

#[derive(Default)]
pub(super) struct Search {
    pub open: bool,
    query: String,
    steps_only: bool,
    selected: usize,
    focus: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Go {
    Step(usize),
    Mask(usize),
    Add(usize),
    Edit,
    New,
    Layers,
    Grid,
    Fit,
    Compare,
    Analysis,
    Batch,
    View(usize),
}
struct Hit {
    go: Go,
    title: String,
    detail: String,
    tag: String,
    mat: Option<u8>,
}
pub(super) fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            '₂' => '2',
            '₃' => '3',
            '₄' => '4',
            _ => c,
        })
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '·'))
        .collect()
}
fn results(p: &Project, index: usize, q: &str, only: bool) -> Vec<Hit> {
    let q = q.trim();
    let number = q.trim_start_matches('#').parse::<usize>().ok();
    let tokens: Vec<_> = q.split_whitespace().map(normalize).collect();
    let mut hits = vec![];
    let mut push = |h: Hit, extra: &str| {
        if let Some(n) = number {
            if !matches!(h.go,Go::Step(i) if i+1==n) {
                return;
            }
        } else if !tokens.is_empty() {
            let corpus = [&h.title, &h.detail, &h.tag, extra]
                .map(normalize)
                .join(" ");
            if !tokens.iter().all(|word| corpus.contains(word)) {
                return;
            }
        }
        hits.push(h);
    };
    let commands = [
        (Go::Edit, "현재 마스크 편집", "M", "mask edit"),
        (Go::Layers, "층 정보 열기", "L", "thickness 두께 적층"),
        (
            Go::Grid,
            "격자와 관심 영역",
            "G",
            "grid roi 해상도 자동 확장",
        ),
        (
            Go::Compare,
            "단면 비교 기준 설정 · 해제",
            "B",
            "compare 차이",
        ),
        (Go::Fit, "화면 맞춤", "F", "fit 초기화"),
        (Go::New, "새 마스크 그리기", "Shift M", "new mask"),
        (Go::Analysis, "구조 분석", "", "검사 자유 단면 analysis"),
        (Go::Batch, "일괄 편집 · 표 가져오기", "", "excel paste 엑셀"),
        (Go::View(0), "분할 보기", "1", "split"),
        (Go::View(1), "3D 보기", "2", "입체"),
        (Go::View(2), "단면 보기", "3", "section"),
    ];
    if !only {
        for (go, t, k, alias) in commands {
            if matches!(go, Go::Edit | Go::New) && !has_mask(&p.steps[index].op) {
                continue;
            }
            push(
                Hit {
                    go,
                    title: t.into(),
                    tag: "실행".into(),
                    detail: k.into(),
                    mat: None,
                },
                alias,
            );
        }
    }
    for (i, s) in p.steps.iter().enumerate() {
        let group = s
            .extra
            .get("nativeGroup")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let mask = p.masks.get(s.mask as usize).map_or("", |m| m.name.as_str());
        let state = if s.off {
            "꺼짐"
        } else if index == i {
            "현재"
        } else {
            ""
        };
        let detail = [
            p.materials.name(s.mat as usize),
            label(&s.op),
            mask,
            group,
            state,
        ]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ");
        push(
            Hit {
                go: Go::Step(i),
                title: s.name.clone(),
                detail,
                tag: format!("단계 {:02}", i + 1),
                mat: Some(s.mat),
            },
            &s.op,
        );
    }
    if !only {
        for (i, m) in p.masks.iter().enumerate() {
            if let Some(j) = p.steps.iter().position(|s| s.mask == i as i32) {
                let j = if p.steps[index].mask == i as i32 {
                    index
                } else {
                    j
                };
                push(
                    Hit {
                        go: Go::Mask(j),
                        title: m.name.clone(),
                        detail: format!("{}단계에서 편집", j + 1),
                        tag: "마스크".into(),
                        mat: None,
                    },
                    "mask",
                );
            }
        }
        for (i, &(op, name)) in OPS.iter().enumerate().skip(1) {
            push(
                Hit {
                    go: Go::Add(i),
                    title: name.into(),
                    detail: format!("{}단계 다음에 추가", index + 1),
                    tag: "공정 +".into(),
                    mat: None,
                },
                &format!("{op} add +"),
            );
        }
    }
    hits
}

impl Studio {
    pub(super) fn open_search(&mut self, only: bool) {
        self.play = None;
        self.search = Search {
            open: true,
            steps_only: only,
            focus: true,
            ..Default::default()
        };
    }
    pub(super) fn open_grid(&mut self) {
        self.roi = if let Some([x, y, r, t]) = self.review.box_xy {
            [x, y, r - x, t - y]
        } else if let Some((roi, _)) = self.focus.target {
            roi
        } else {
            [0, 0, self.p.die.w, self.p.die.d]
        };
        self.detail = self.focus.target.map_or(self.p.die.axes(), |(_, a)| a);
        self.grid = true;
    }
    pub(super) fn edit_mask_at(&mut self, i: usize) {
        if i != self.index {
            self.jump(i);
        }
        self.execute(Go::Edit);
    }
    fn execute(&mut self, go: Go) {
        self.play = None;
        match go {
            Go::Step(i) => {
                self.jump(i);
                self.tab = 0;
            }
            Go::Mask(i) => {
                self.jump(i);
                self.tab = 0;
                self.mask = Some(self.p.steps[i].mask as usize);
            }
            Go::Add(i) => {
                if let Err(e) = self.insert_after(
                    self.index,
                    composer::preset(OPS[i].0, !self.p.masks.is_empty()),
                ) {
                    self.message(Err(e));
                }
            }
            Go::Edit | Go::New => {
                let s = &self.p.steps[self.index];
                if !has_mask(&s.op) {
                    self.message(Ok("이 단계는 마스크를 사용하지 않습니다".into()));
                    return;
                }
                self.mask = Some(if go == Go::New || s.mask < 0 {
                    self.p.masks.len()
                } else {
                    s.mask as usize
                });
            }
            Go::Layers => {
                self.tab = 2;
                self.reveal_layer = true;
            }
            Go::Analysis => self.tab = 1,
            Go::Grid => self.open_grid(),
            Go::Fit => {
                self.cam = Camera::default();
                self.section_zoom = 1.;
                self.section_pan = Vec2::ZERO;
                self.split = 0.5;
            }
            Go::Batch => self.batch.open = true,
            Go::View(n) => self.mode = n,
            Go::Compare => {
                if self.sequence.mode == 2 {
                    self.sequence.mode = 0;
                }
                if self.reference.take().is_some() {
                    self.message(Ok("단면 비교 해제".into()));
                } else if let Some(w) = self.view.as_ref().filter(|_| !self.pending) {
                    let name = self.p.steps[self.end()].name.clone();
                    self.reference = Some((w.v.clone(), name.clone()));
                    if self.mode == 1 {
                        self.mode = 0;
                    }
                    self.message(Ok(format!("{name} 기준 고정 · 좌우 키로 비교 · B로 해제")));
                } else {
                    self.message(Ok("계산 완료 후 비교할 수 있습니다".into()));
                }
            }
        }
    }
    pub(super) fn quick_keys(&mut self, ctx: &Context) {
        let mods = ctx.input(|i| i.modifiers);
        if !mods.alt && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D)) {
            self.duplicate(self.index);
            return;
        }
        if mods.command || mods.alt {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F11)) {
            self.layout.focus = !self.layout.focus;
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::A)) {
            self.open_composer(self.index);
            return;
        }
        for (key, go) in [
            (Key::M, if mods.shift { Go::New } else { Go::Edit }),
            (Key::L, Go::Layers),
            (Key::B, Go::Compare),
            (Key::G, Go::Grid),
            (Key::F, Go::Fit),
            (Key::Num1, Go::View(0)),
            (Key::Num2, Go::View(1)),
            (Key::Num3, Go::View(2)),
            (Key::Num4, Go::View(3)),
        ] {
            if ctx.input(|i| i.key_pressed(key)) {
                self.execute(go);
                return;
            }
        }
        if let Some(w) = self
            .view
            .as_ref()
            .filter(|_| self.ab.is_none() && !self.pending)
        {
            let delta = ctx.input(|i| {
                i.key_pressed(Key::ArrowUp) as isize - i.key_pressed(Key::ArrowDown) as isize
            });
            if delta != 0 {
                self.slice.pos = self
                    .slice
                    .pos
                    .saturating_add_signed(delta * if mods.shift { 10 } else { 1 })
                    .min(self.slice.dims(&w.v)[self.slice.axis] - 1);
            }
        }
    }

    pub(super) fn search_dialog(&mut self, ctx: &Context) {
        let s = &mut self.search;
        let mut chosen = None;
        let dialog = Modal::new("quick-search".into()).show(ctx, |ui| {
            ui.set_width(550.);
            ui.horizontal(|ui| {
                ui.label(title(if s.steps_only {
                    "공정 단계 찾기"
                } else {
                    "빠른 실행"
                }));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.selectable_label(s.steps_only, "단계만").clicked() {
                        s.steps_only = !s.steps_only;
                        s.selected = 0;
                        s.focus = true;
                    }
                });
            });
            ui.add_space(4.);
            let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
            let (up, down, enter) = (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter));
            let input = ui.add(
                TextEdit::singleline(&mut s.query)
                    .hint_text("단계 번호, 공정명, 재료, 마스크 또는 기능 검색")
                    .font(FontId::proportional(17.))
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(12, 10)),
            );
            let reset = input.changed() || s.focus;
            if s.focus {
                input.request_focus();
                s.focus = false;
            }
            if input.changed() {
                s.selected = 0;
            }
            let hits = results(&self.p, self.index, &s.query, s.steps_only);
            let n = hits.len();
            if n > 0 {
                s.selected = s.selected.min(n - 1);
                if up {
                    s.selected = (s.selected + n - 1) % n;
                }
                if down {
                    s.selected = (s.selected + 1) % n;
                }
                if enter {
                    chosen = Some(hits[s.selected].go);
                }
            }
            ui.add_space(6.);
            let row = 46.;
            let gap = ui.spacing().item_spacing.y;
            let height = (ctx.screen_rect().height() - 225.)
                .clamp(170., 375.)
                .min((n.max(2) as f32) * (row + gap));
            let mut scroll = ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height(height);
            if up || down || reset {
                scroll = scroll.vertical_scroll_offset(
                    ((s.selected as f32 + 0.5) * (row + gap) - height * 0.5).max(0.),
                );
            }
            scroll.show_rows(ui, row, n, |ui, range| {
                for j in range {
                    let h = &hits[j];
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), row), Sense::click());
                    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
                    if j == s.selected || resp.hovered() {
                        p.rect_filled(r, 8, if j == s.selected { PALE } else { SOFT });
                    }
                    if let Some(mat) = h.mat {
                        p.rect_filled(
                            Rect::from_min_size(r.min + vec2(8., 9.), vec2(5., 28.)),
                            3,
                            self.p.materials.color(mat),
                        );
                    }
                    txt(
                        &p,
                        r.left_center() + vec2(23., 0.),
                        Align2::LEFT_CENTER,
                        &h.tag,
                        12.,
                        true,
                        BLUE,
                    );
                    txt(
                        &p,
                        r.min + vec2(101., 14.),
                        Align2::LEFT_CENTER,
                        &h.title,
                        14.,
                        true,
                        INK,
                    );
                    txt(
                        &p,
                        r.min + vec2(101., 33.),
                        Align2::LEFT_CENTER,
                        &h.detail,
                        12.,
                        false,
                        MUTED,
                    );
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        chosen = Some(h.go);
                    }
                }
            });
            if n == 0 {
                ui.label(sub(
                    "검색 결과가 없습니다. 이름이나 단계 번호를 확인하세요.",
                ));
            }
            ui.separator();
            ui.label(sub(format!(
                "{n}개   ·   위아래 키로 선택    Enter 실행    Esc 닫기    ·    + 공정 추가 검색"
            )));
            if chosen.is_some() {
                input.surrender_focus();
            }
        });
        if dialog.should_close() || chosen.is_some() {
            s.open = false;
        }
        if let Some(go) = chosen {
            self.execute(go);
            ctx.request_repaint();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_search_understands_material_step_mask_and_operation() {
        let p = example(0);
        assert_eq!(results(&p, 0, "#11", false)[0].go, Go::Step(10));
        assert_eq!(results(&p, 0, "Cu S/D", true)[0].go, Go::Step(10));
        assert_eq!(normalize("Si₃N₄"), "si3n4");
        assert!(results(&p, 0, "SiO2", true)
            .iter()
            .any(|a| a.mat == Some(2)));
        assert!(results(&p, 0, "+ ald", false)
            .iter()
            .any(|a| matches!(a.go, Go::Add(_))));
        assert!(results(&p, 0, "0", false).is_empty());
    }
}
