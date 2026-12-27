use super::*;

pub(super) struct Composer {
    after: usize,
    query: String,
    focus: bool,
    materials: Materials,
    material_dialog: Option<materials::Dialog>,
    draft: Step,
    saved: std::collections::HashMap<String, Step>,
    live: live::Preview,
    error: String,
    // Keep the inserted step outside the live project until the mask editor applies.
    drawing: Option<Box<(Project, editor::Editor)>>,
}

pub(super) fn preset(op: &str, has_masks: bool) -> Step {
    let mat = match op {
        "metal" => 8,
        "spacer" => 6,
        "epi" => 3,
        _ => 2,
    };
    let mut s = Step::new(op, mat, 20., -1);
    if crate::kinetics::supported(op) {
        s.params.insert("physics".into(), 1.);
        if !matches!(op, "ald" | "spacer" | "multi") {
            s.params.insert("timeSec".into(), s.time_s());
        }
    }
    if op == "cmp" {
        s.params.insert("cmpRemoval".into(), 1.);
    }
    if op == "multi" {
        s.rates.insert("2".into(), 100.);
    }
    if op == "expose" && has_masks {
        s.mask = 0;
    }
    s
}

const GROUPS: [&str; 4] = [
    "증착 · 성장",
    "리소그래피",
    "식각 · 제거",
    "매립 · 평탄화 · 기타",
];
fn category(op: &str) -> usize {
    match op {
        "deposit" | "ald" | "cvd" | "pvd" | "selective" | "epi" | "oxide" | "silicide" | "coat"
        | "stack" => 0,
        "resist" | "expose" | "develop" | "ash" => 1,
        "etch" | "hole" | "multi" | "wet" | "lateral" | "release" | "strip" | "clean"
        | "recess" => 2,
        _ => 3,
    }
}

fn operations(q: &str) -> Vec<&'static str> {
    let q = quick::normalize(q);
    let mut result: Vec<_> = OPS
        .iter()
        .skip(1)
        .filter_map(|&(op, name)| {
            let aliases = match op {
                "resist" | "expose" | "develop" | "ash" => "photo 포토",
                "etch" | "hole" | "multi" | "wet" | "lateral" | "recess" => "etch",
                "deposit" | "ald" | "cvd" | "pvd" | "selective" | "coat" => "deposition",
                "fill" | "metal" => "fill",
                _ => "",
            };
            (q.is_empty()
                || [op, name, GROUPS[category(op)], aliases]
                    .iter()
                    .any(|t| quick::normalize(t).contains(&q)))
            .then_some(op)
        })
        .collect();
    result.sort_by_key(|&op| category(op));
    result
}

fn insert(p: &mut Project, after: usize, step: Step) -> Result<(), String> {
    if p.steps.len() >= 1024 {
        return Err("공정은 최대 1,024단계입니다".into());
    }
    p.steps.insert(after + 1, step);
    if let Err(e) = p.validate() {
        p.steps.remove(after + 1);
        return Err(e);
    }
    Ok(())
}

impl Composer {
    fn select(&mut self, op: &str, masks: bool) {
        if self.draft.op != op {
            let next = self.saved.remove(op).unwrap_or_else(|| preset(op, masks));
            self.saved.insert(
                self.draft.op.clone(),
                std::mem::replace(&mut self.draft, next),
            );
            self.error.clear();
        }
    }
}

impl Studio {
    pub(super) fn insert_after(&mut self, after: usize, step: Step) -> Result<(), String> {
        insert(&mut self.p, after, step)?;
        self.jump(after + 1);
        self.play = None;
        self.tab = 0;
        Ok(())
    }
    pub(super) fn duplicate(&mut self, i: usize) {
        if i == 0 {
            return;
        }
        if let Err(e) = self.insert_after(i, self.p.steps[i].clone()) {
            self.message(Err(e));
        }
    }
    pub(super) fn open_composer(&mut self, after: usize) {
        self.play = None;
        self.composer = Some(Composer {
            after,
            query: String::new(),
            focus: true,
            materials: self.p.materials.clone(),
            material_dialog: None,
            draft: preset("deposit", !self.p.masks.is_empty()),
            saved: Default::default(),
            live: Default::default(),
            error: String::new(),
            drawing: None,
        });
    }
    pub(super) fn drawing_new_step(&self) -> bool {
        self.composer.as_ref().is_some_and(|c| c.drawing.is_some())
    }
    pub(super) fn composer_dialog(&mut self, ctx: &Context) {
        let Some(mut c) = self.composer.take() else {
            return;
        };
        if let Some(d) = &mut c.material_dialog {
            if d.show(ctx, &mut c.materials, &mut c.draft) {
                c.material_dialog = None;
                ctx.request_repaint();
            }
            self.composer = Some(c);
            return;
        }
        if let Some(pair) = c.drawing.as_deref_mut() {
            let (draft, ed) = pair;
            match ed.show(ctx, draft, c.after + 1) {
                editor::Outcome::Apply(next, cut) => {
                    self.p = *next;
                    self.jump(c.after + 1);
                    self.pending_cut = cut;
                    self.tab = 0;
                    return;
                }
                editor::Outcome::Cancel => {
                    c.drawing = None;
                    ctx.request_repaint();
                }
                editor::Outcome::Editing => {}
            }
            self.composer = Some(c);
            return;
        }
        let mut draw = false;
        let mut add = false;
        let mut keep = false;
        let mut cancel = false;
        let p = &self.p;
        let popup = ctx.memory(|m| m.any_popup_open());
        let chain = !popup && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let modal = Modal::new("add".into()).show(ctx, |ui| {
            panel_scroll(ui);
            ui.set_width(694.);
            ui.spacing_mut().item_spacing = vec2(8., 7.);
            ui.horizontal(|ui| {
                ui.label(RichText::new("공정 추가").font(bold(18.)));
                ui.separator();
                ui.add(
                    Label::new(sub(format!(
                        "{:02}   {}   다음에 삽입",
                        c.after + 1,
                        p.steps[c.after].name
                    )))
                    .truncate(),
                );
            });
            ui.separator();
            let h = (ctx.screen_rect().height() - 184.).clamp(320., 638.);
            let mut found = true;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(371.);
                    ui.set_min_height(h);
                    let input_id = ui.make_persistent_id("op-search");
                    let typing = !popup && ui.memory(|m| m.has_focus(input_id));
                    let key = |k| typing && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
                    let (up, down, enter) =
                        (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter));
                    let input = ui.add(
                        TextEdit::singleline(&mut c.query)
                            .id(input_id)
                            .hint_text("공정 검색   예) 식각, ALD, CMP")
                            .margin(Margin::symmetric(9, 7))
                            .desired_width(f32::INFINITY),
                    );
                    let reset = input.changed() || c.focus;
                    if c.focus {
                        input.request_focus();
                        c.focus = false;
                    }
                    let hits = operations(&c.query);
                    found = !hits.is_empty();
                    if !found {
                        ui.label(sub("일치하는 공정 없음"));
                        return;
                    }
                    let mut pos = hits.iter().position(|&op| op == c.draft.op).unwrap_or(0);
                    if up {
                        pos = (pos + hits.len() - 1) % hits.len();
                    }
                    if down {
                        pos = (pos + 1) % hits.len();
                    }
                    c.select(hits[pos], !p.masks.is_empty());
                    if enter {
                        add = true;
                    }
                    let mut scroll = ScrollArea::vertical()
                        .id_salt("ops")
                        .max_height(h - 42.)
                        .auto_shrink([false, false]);
                    if reset {
                        scroll = scroll.vertical_scroll_offset(0.);
                    }
                    scroll.show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(6., 4.);
                        let mut group = hits.as_slice();
                        while let Some(&first) = group.first() {
                            let name = category(first);
                            let n = group.iter().take_while(|&&op| category(op) == name).count();
                            ui.add_space(3.);
                            ui.label(sub(GROUPS[name]));
                            for row in group[..n].chunks(2) {
                                ui.horizontal(|ui| {
                                    for &op in row {
                                        let on = c.draft.op == op;
                                        let b =
                                            Button::new(
                                                RichText::new(label(op))
                                                    .font(bold(13.))
                                                    .color(if on { WHITE } else { INK }),
                                            )
                                            .fill(if on { BLUE } else { SOFT })
                                            .stroke(Stroke::NONE)
                                            .corner_radius(7);
                                        let response = ui.add_sized([176., 30.], b);
                                        if on && (up || down) {
                                            response.scroll_to_me(None);
                                        }
                                        if response.clicked() && !on {
                                            c.select(op, !p.masks.is_empty());
                                        }
                                        if response.double_clicked() {
                                            add = true;
                                        }
                                    }
                                });
                            }
                            group = &group[n..];
                        }
                    });
                });
                ui.add_sized([1., h], Separator::default().vertical());
                ui.vertical(|ui| {
                    ui.set_width(300.);
                    if !found {
                        return;
                    }
                    ScrollArea::vertical()
                        .id_salt(("draft", &c.draft.op))
                        .max_height(h - 157.)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(title("공정 설정"));
                                if ui
                                    .link("+ 재료")
                                    .on_hover_text("이 공정을 추가할 때 프로젝트에 저장됩니다")
                                    .clicked()
                                {
                                    c.material_dialog = Some(materials::Dialog::new(&c.materials));
                                }
                            });
                            let prior = p.steps[..=c.after]
                                .iter()
                                .rev()
                                .find(|s| s.op == c.draft.op);
                            if let Some(last) = prior {
                                let text = format!("이전 조건 불러오기  ·  {}", last.name);
                                if ui
                                    .add(
                                        Button::new(RichText::new(text).size(12.).color(BLUE))
                                            .truncate()
                                            .fill(PALE),
                                    )
                                    .on_hover_text(
                                        "같은 공정의 최근 재료, 치수, 마스크와 세부 조건 사용",
                                    )
                                    .clicked()
                                {
                                    let name = c.draft.name.clone();
                                    c.draft = Step {
                                        name,
                                        off: false,
                                        extra: c.draft.extra.clone(),
                                        ..last.clone()
                                    };
                                }
                            }
                            let s = &mut c.draft;
                            ui.add(
                                TextEdit::singleline(&mut s.name)
                                    .font(bold(14.))
                                    .desired_width(f32::INFINITY)
                                    .char_limit(50)
                                    .margin(Margin::symmetric(9, 6)),
                            );
                            conditions::basic(
                                ui,
                                &c.materials,
                                s,
                                p.die.axes()[2],
                                c.live.before.as_ref().map(|v| v.coordinate(2, v.height())),
                            );
                            if has_mask(&s.op) {
                                ui.separator();
                                let counts = conditions::usage(&p.steps, p.masks.len());
                                conditions::mask_picker(ui, s, &p.masks, &p.die, &counts);
                                if let Some(m) = p.masks.get(s.mask as usize) {
                                    let (r, _) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 82.),
                                        Sense::hover(),
                                    );
                                    conditions::applied_mask(ui, r, m, &p.die, s);
                                }
                                if p.masks.len() < 320
                                    && ui
                                        .add_sized(
                                            [ui.available_width(), 30.],
                                            Button::new(
                                                RichText::new("+ 새 마스크로 추가")
                                                    .font(bold(13.))
                                                    .color(BLUE),
                                            )
                                            .fill(PALE)
                                            .corner_radius(7),
                                        )
                                        .on_hover_text(
                                            "마스크를 그린 뒤 적용하면 공정도 함께 추가됩니다",
                                        )
                                        .clicked()
                                {
                                    draw = true;
                                }
                            }
                            conditions::advanced(ui, &c.materials, s);
                        });
                    c.live.ui(ui, c.after + 1, || {
                        let mut draft = p.clone();
                        draft.materials = c.materials.clone();
                        insert(&mut draft, c.after, c.draft.clone())?;
                        Ok(draft)
                    });
                });
            });
            ui.separator();
            if !c.error.is_empty() {
                ui.colored_label(Color32::DARK_RED, &c.error);
            }
            ui.horizontal(|ui| {
                ui.label(sub("더블클릭으로 추가   ·   검색 중 ↑ ↓ 선택, Enter 추가"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(found, |ui| {
                        if button(ui, "추가", true).clicked() {
                            add = true;
                        }
                        if button(ui, "추가 후 계속", false)
                            .on_hover_text("Ctrl+Enter")
                            .clicked()
                            || found && chain
                        {
                            add = true;
                            keep = true;
                        }
                    });
                    if button(ui, "취소", false).clicked() {
                        cancel = true;
                    }
                });
            });
        });
        if cancel || modal.should_close() {
            return;
        }
        if draw {
            let mut draft = self.p.clone();
            draft.materials = c.materials.clone();
            let mut step = c.draft.clone();
            conditions::choose_mask(&mut step, -1);
            match insert(&mut draft, c.after, step) {
                Ok(()) => {
                    let editor = editor::Editor::new(&draft, draft.masks.len());
                    c.drawing = Some(Box::new((draft, editor)));
                    ctx.request_repaint();
                }
                Err(e) => c.error = e,
            }
        } else if add {
            let old = std::mem::replace(&mut self.p.materials, c.materials.clone());
            match self.insert_after(c.after, c.draft.clone()) {
                Ok(()) => {
                    if keep {
                        self.open_composer(self.index);
                    }
                    return;
                }
                Err(e) => {
                    self.p.materials = old;
                    c.error = e;
                }
            }
        }
        self.composer = Some(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_and_filtering_preserve_uncommitted_parameters() {
        let mut c = Composer {
            after: 0,
            query: String::new(),
            focus: false,
            materials: Default::default(),
            material_dialog: None,
            draft: preset("ald", true),
            saved: Default::default(),
            live: Default::default(),
            error: String::new(),
            drawing: None,
        };
        c.draft.mat = 5;
        c.draft.nm = 5.;
        c.draft.mask = 1;
        c.draft.invert = true;
        c.draft.params.insert("bias".into(), 5.);
        let expected = c.draft.clone();
        c.select("cvd", true);
        c.draft.nm = 50.;
        c.select("ald", true);
        assert_eq!(c.draft, expected);
        c.select("cvd", true);
        assert_eq!(c.draft.nm, 50.);
    }
    #[test]
    fn operation_search_and_defaults_cover_all_insertable_ops() {
        let all = operations("");
        assert_eq!(all.len(), OPS.len() - 1);
        assert!(!all.contains(&"base"));
        assert_eq!(operations("aLd"), vec!["ald"]);
        assert!(operations("식각").contains(&"multi"));
        assert!(operations("포토").contains(&"expose"));
        assert!(operations("unrecognized").is_empty());
        for u in crate::grid::UNITS {
            let mut p = example(4);
            p.die.unit = u;
            p.set_auto(true);
            for &(op, name) in OPS.iter().skip(1) {
                assert!(all.contains(&op) && operations(name).contains(&op));
                insert(&mut p, 0, preset(op, false)).unwrap();
                assert_eq!(p.steps[1].op, op);
            }
        }
        assert_eq!(preset("expose", true).mask, 0);
        assert!(preset("cmp", false).cmp_removal());
    }

    #[test]
    fn draft_insert_and_failed_validation_preserve_surrounding_steps() {
        let mut p = example(0);
        let original = p.clone();
        let mut s = preset("ald", true);
        s.mat = 5;
        s.mask = 1;
        s.nm = 5.;
        insert(&mut p, 3, s.clone()).unwrap();
        assert_eq!(p.steps.remove(4), s);
        assert_eq!(p, original);
        s.nm = 0.1;
        assert!(insert(&mut p, 3, s).is_err());
        assert_eq!(p, original);
        p.steps.resize(1024, preset("ald", true));
        assert!(insert(&mut p, 1023, preset("cvd", true)).is_err());
        assert_eq!(p.steps.len(), 1024);
    }

    #[test]
    fn clearing_mask_preserves_independent_etch_settings() {
        let p = example(0);
        assert_eq!(conditions::usage(&p.steps, p.masks.len()), vec![1, 3, 2]);
        let mut step = p.steps[3].clone();
        for key in ["bias", "corner", "dx", "dy", "angle"] {
            step.params.insert(key.into(), 45.);
        }
        conditions::choose_mask(&mut step, -1);
        assert_eq!(step.mask, -1);
        assert!(!step.invert);
        assert_eq!(step.params.len(), 1);
        assert_eq!(step.params["angle"], 45.);
    }
}
