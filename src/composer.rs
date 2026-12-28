use super::*;

pub(super) struct Composer {
    pins: Vec<String>,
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

fn pin_file() -> Option<std::path::PathBuf> {
    crate::recovery::path().map(|p| p.with_file_name("favorites.json"))
}
fn load_pins() -> Vec<String> {
    let mut pins: Vec<String> = pin_file()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|v| serde_json::from_slice(&v).ok())
        .unwrap_or_default();
    pins.retain(|op| OPS.iter().skip(1).any(|&(k, _)| k == op));
    pins
}
fn save_pins(pins: &[String]) -> std::io::Result<()> {
    if let Some(p) = pin_file() {
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(p, serde_json::to_vec(pins)?)?;
    }
    Ok(())
}
fn suggestions(op: &str) -> &'static [&'static str] {
    match op {
        "resist" => &["expose", "etch"],
        "expose" => &["develop"],
        "develop" => &["etch", "hole", "multi"],
        "etch" | "hole" | "multi" | "wet" => &["ash", "ald", "fill"],
        "fill" | "metal" => &["cmp", "recess"],
        "deposit" | "cvd" | "ald" | "pvd" => &["resist", "etch", "cmp"],
        _ => &["deposit", "ald", "resist"],
    }
}
fn mask_actions(
    list: &Materials,
    after: usize,
    ui: &mut Ui,
    s: &mut Step,
    p: &Project,
    draw: &mut Option<usize>,
) {
    if has_mask(&s.op) {
        let counts = conditions::usage(&p.steps, p.masks.len());
        conditions::mask_picker(ui, s, list, &p.masks, &p.die, &counts);
        if s.follows() {
            return;
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(p.masks.len() < 320, Button::new("+ 새 마스크"))
                .on_hover_text("그린 뒤 적용하면 공정도 함께 추가됩니다")
                .clicked()
            {
                *draw = Some(p.masks.len());
            }
            if s.mask >= 0 {
                if ui
                    .button("마스크 편집")
                    .on_hover_text("공유 마스크는 사본을 만들어 따로 수정할 수 있습니다")
                    .clicked()
                {
                    *draw = Some(s.mask as usize);
                }
            } else if let Some(prev) = p.steps[..=after].iter().rev().find(|s| s.mask >= 0) {
                if ui
                    .button("직전 마스크 사용")
                    .on_hover_text(&p.masks[prev.mask as usize].name)
                    .clicked()
                {
                    conditions::choose_mask(s, prev.mask);
                }
            }
        });
        if let Some(m) = p.masks.get(s.mask as usize) {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.), Sense::hover());
            conditions::applied_mask(ui, r, m, &p.die, s);
        }
        ui.separator();
    }
}
impl Composer {
    fn pin_button(&mut self, ui: &mut Ui) {
        let pinned = self.pins.contains(&self.draft.op);
        if ui
            .link(if pinned {
                "고정 해제"
            } else {
                "즐겨찾기"
            })
            .clicked()
        {
            if pinned {
                self.pins.retain(|op| op != &self.draft.op)
            } else {
                self.pins.push(self.draft.op.clone())
            }
            if let Err(e) = save_pins(&self.pins) {
                self.error = e.to_string();
            }
        }
    }
    fn shortcuts(&mut self, ui: &mut Ui, p: &Project) {
        let mut recent = Vec::new();
        for s in p.steps[1..=self.after].iter().rev() {
            if !recent.contains(&s.op.as_str()) {
                recent.push(s.op.as_str());
            }
            if recent.len() == 3 {
                break;
            }
        }
        let pins: Vec<_> = self.pins.clone();
        for (header, ops) in [
            (
                "즐겨찾기",
                pins.iter().map(String::as_str).collect::<Vec<_>>(),
            ),
            (
                "다음 공정 추천",
                suggestions(&p.steps[self.after].op).to_vec(),
            ),
            ("최근 사용", recent),
        ] {
            if ops.is_empty() {
                continue;
            }
            ui.label(sub(header));
            ui.horizontal_wrapped(|ui| {
                for op in ops {
                    if ui
                        .selectable_label(self.draft.op == op, label(op))
                        .clicked()
                    {
                        self.select(op, !p.masks.is_empty());
                    }
                }
            });
        }
        ui.separator();
    }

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

fn picked_step(action: usize, mat: u8, height: f32) -> Step {
    let op = ["etch", "deposit", "strip", "cmp", "cmp", "etch"][action];
    let mut s = preset(op, false);
    s.mat = mat;
    if s.params.contains_key("timeSec") {
        s.params.remove("timeSec");
        s.params.insert("timeSec".into(), s.time_s());
    }
    if action == 3 {
        s.params.clear();
        s.nm = height;
    } else if action == 4 {
        s.params.insert("stopMat".into(), mat as f32);
    }
    s
}

impl Studio {
    pub(super) fn picked_dialog(&mut self, ctx: &Context) {
        let Some((xyz, mat)) = self.picked else {
            return;
        };
        let Some(v) = self.view.as_ref().map(|ws| ws.v.clone()) else {
            self.picked = None;
            return;
        };
        let after = self.end();
        let height = v.coordinate(2, xyz[2] + 1);
        let material = self.p.materials.name(mat as usize);
        let mut action = None;
        let mut close = false;
        let options = [
            format!("{material} 식각"),
            format!("{material} 증착"),
            format!("{material} 전체 제거"),
            format!("이 높이까지 CMP  ·  {height} nm"),
            format!("{material} 정지층으로 CMP"),
            "같은 높이의 재료 영역으로 마스크 만들기".into(),
        ];
        let popup=Modal::new("pick-process".into()).show(ctx,|ui|{
            ui.set_width(326.);
            ui.label(title(format!("{material}  ·  {}단계 다음에 추가",after+1)));
            ui.label(sub(format!("선택한 셀 상단  {height} nm")));
            for (k,text) in options.iter().enumerate(){
                if ui.add_enabled(k!=5||self.p.masks.len()<320,Button::new(text).min_size(vec2(326.,30.))).clicked(){action=Some(k);}
            }
            ui.label(sub("마스크 만들기는 해당 영역을 식각할 새 공정을 엽니다. 적용 전까지 원본이 유지됩니다."));
            if ui.button("취소").clicked(){close=true;}
        });
        if close || popup.should_close() {
            self.picked = None;
            return;
        }
        if let Some(k) = action {
            self.picked = None;
            self.open_composer(after);
            let c = self.composer.as_mut().unwrap();
            c.draft = picked_step(k, mat, height);
            if k == 5 {
                let mut p = self.p.clone();
                match insert(&mut p, after, c.draft.clone()).and_then(|_| {
                    let mut e = editor::Editor::new(&p, p.masks.len());
                    e.capture(&v, &p.die.layout(), xyz[2], mat)?;
                    Ok(e)
                }) {
                    Ok(e) => c.drawing = Some(Box::new((p, e))),
                    Err(e) => c.error = e,
                }
            }
            ctx.request_repaint();
        }
    }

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
            pins: load_pins(),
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
            if d.show(ctx, &mut c.materials, &mut c.draft, &mut self.library) {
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
        let mut draw = None;
        let mut add = false;
        let mut keep = false;
        let mut cancel = false;
        let p = &self.p;
        let popup = ctx.memory(|m| m.any_popup_open());
        let chain = !popup && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let modal = Modal::new("add".into()).show(ctx, |ui| {
            panel_scroll(ui);
            let w = (ctx.screen_rect().width() - 60.).clamp(916., 1240.);
            let catalog = if w < 1100. { 202. } else { 366. };
            ui.set_width(w);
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
                    ui.set_width(catalog);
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
                        if c.query.is_empty() {
                            c.shortcuts(ui, p);
                        }
                        let mut group = hits.as_slice();
                        while let Some(&first) = group.first() {
                            let name = category(first);
                            let n = group.iter().take_while(|&&op| category(op) == name).count();
                            ui.add_space(3.);
                            ui.label(sub(GROUPS[name]));
                            for row in group[..n].chunks(if catalog > 300. { 2 } else { 1 }) {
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
                        .max_height(h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(title(label(&c.draft.op)));
                                c.pin_button(ui);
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

                            mask_actions(&c.materials, c.after, ui, s, p, &mut draw);
                            if matches!(
                                s.op.as_str(),
                                "etch" | "wet" | "strip" | "lateral" | "recess"
                            ) && !c.live.exposed().is_empty()
                            {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(sub("직전 표면"));
                                    for &id in c.live.exposed().iter().take(4) {
                                        if (matches!(s.op.as_str(), "etch")
                                            && s.param("stopMat", 0.) == id as f32)
                                            || (s.op == "recess"
                                                && s.param("referenceMat", 0.) == id as f32)
                                        {
                                            continue;
                                        }
                                        if ui
                                            .selectable_label(
                                                s.mat == id,
                                                c.materials.name(id as usize),
                                            )
                                            .clicked()
                                        {
                                            s.mat = id;
                                        }
                                    }
                                });
                            }
                            conditions::basic(
                                ui,
                                &c.materials,
                                s,
                                p.die.axes()[2],
                                c.live.before.as_ref().map(|v| v.coordinate(2, v.height())),
                            );
                            conditions::advanced(ui, &c.materials, s);
                        });
                });
                ui.add_sized([1., h], Separator::default().vertical());
                if found {
                    let size = vec2((w - catalog - 338.).max(244.), h);
                    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                        ui.set_width(size.x);
                        ui.set_max_height(size.y);

                        let mut draft = p.clone();
                        draft.materials = c.materials.clone();
                        let result = insert(&mut draft, c.after, c.draft.clone()).map(|_| draft);
                        c.live.mask_panel(ui, p, c.after + 1, result, None, true);
                    });
                }
            });
            ui.separator();
            if !c.error.is_empty() {
                ui.colored_label(Color32::DARK_RED, &c.error);
            }
            ui.horizontal(|ui| {
                ui.label(sub("↑ ↓ 선택  ·  Enter 추가  ·  Ctrl+Enter 연속 추가"));
                if found && has_mask(&c.draft.op) && c.draft.mask < 0 && !c.draft.follows() {
                    ui.label(sub("마스크 없음  ·  전체 영역").color(BLUE));
                }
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
        if let Some(index) = draw {
            let mut draft = self.p.clone();
            draft.materials = c.materials.clone();
            let mut step = c.draft.clone();
            if index == draft.masks.len() {
                conditions::choose_mask(&mut step, -1);
            }
            match insert(&mut draft, c.after, step) {
                Ok(()) => {
                    let editor = editor::Editor::new(&draft, index);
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
                        c.after = self.index;
                        c.live = Default::default();
                        c.query.clear();
                        c.error.clear();
                        c.focus = true;
                        self.composer = Some(c);
                        ctx.request_repaint();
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
            pins: Vec::new(),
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
    fn picked_process_respects_material_and_height() {
        let mut p = example(0);
        for k in 0..6 {
            let s = picked_step(k, 3, 52.5);
            assert_eq!(s.mat, 3);
            if k == 3 {
                assert_eq!(s.nm, 52.5);
                assert_eq!(s.physics(), 0);
                assert!(!s.cmp_removal());
            }
            if k == 4 {
                assert_eq!(s.param("stopMat", 0.), 3.);
            }
            insert(&mut p, 0, s).unwrap();
        }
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
