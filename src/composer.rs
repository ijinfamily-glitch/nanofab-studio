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
    if matches!(op, "deposit" | "selective" | "oxide") {
        s.params.insert("lateralPct".into(), 100.);
    }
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

// Only choose a mode for a newly created row. Files, copied steps and
// previously edited drafts retain the user's recipe and exposure time.
fn initial_mode(mut step: Step, die: &Die) -> Step {
    if step.physics() > 0
        && (die.axes().iter().any(|&pitch| pitch <= 0.5) || die.w * die.d > 120_000)
    {
        step.params.remove("physics");
        step.params.remove("timeSec");
    }
    step
}

pub(super) fn new_step(op: &str, p: &Project) -> Step {
    initial_mode(preset(op, !p.masks.is_empty()), &p.die)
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
                "deposit" => "deposition 수직 증착",
                "ald" | "cvd" | "pvd" | "selective" | "coat" => "deposition",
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
// The catalog stays two columns wide, with a usable preview even at 1024×650.
#[derive(Debug)]
struct Sheet {
    width: f32,
    height: f32,
    catalog: f32,
    controls: f32,
    preview: f32,
}
impl Sheet {
    fn for_window(size: Vec2) -> Self {
        let width = (size.x - 84.).clamp(920., 1240.);
        let height = (size.y - 206.).clamp(360., 648.);
        let catalog = (width * 0.285).clamp(278., 352.).floor();
        let controls = (width * 0.28).clamp(268., 308.).floor();
        let preview = width - catalog - controls - 4. * Self::GAP - 2.;
        Self {
            width,
            height,
            catalog,
            controls,
            preview,
        }
    }
    const GAP: f32 = 13.;
}

impl Composer {
    fn select(&mut self, op: &str, project: &Project) {
        if self.draft.op != op {
            let next = self
                .saved
                .remove(op)
                .unwrap_or_else(|| new_step(op, project));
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
            c.draft = initial_mode(picked_step(k, mat, height), &self.p.die);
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
        self.composer = Some(Composer {
            after,
            query: String::new(),
            focus: true,
            materials: self.p.materials.clone(),
            material_dialog: None,
            draft: new_step("deposit", &self.p),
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
        let mut draw = None;
        let mut add = false;
        let mut keep = false;
        let mut cancel = false;
        let p = &self.p;
        let popup = ctx.memory(|m| m.any_popup_open());
        let chain = !popup && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let Sheet {
            width: w,
            height: h,
            catalog,
            controls,
            preview,
        } = Sheet::for_window(ctx.screen_rect().size());
        let shell = Frame::popup(&ctx.style())
            .fill(WHITE)
            .inner_margin(Margin::symmetric(19, 16))
            .stroke(Stroke::new(1., LINE))
            .corner_radius(18);
        let modal = Modal::new("add".into())
            .frame(shell)
            .backdrop_color(Color32::from_black_alpha(93))
            .show(ctx, |ui| {
                panel_scroll(ui);
                ui.set_width(w);
                ui.spacing_mut().item_spacing = vec2(8., 7.);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("공정 추가").font(bold(20.)));
                    ui.add_space(4.);
                    let prior = &p.steps[c.after].name;
                    ui.add_sized(
                        [ui.available_width() - 48., 32.],
                        Label::new(sub(format!("{:02}  {prior} 다음에 삽입", c.after + 1)))
                            .truncate()
                            .halign(Align::Min),
                    )
                    .on_hover_text(prior);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if tool(ui, Icon::Close, "닫기", false)
                            .on_hover_text("닫기  (Esc)")
                            .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
                ui.separator();
                let mut found = true;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = Sheet::GAP;
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        ui.set_width(catalog);
                        ui.set_min_height(h);
                        let input_id = ui.make_persistent_id("op-search");
                        let typing = !popup && ui.memory(|m| m.has_focus(input_id));
                        let key =
                            |k| typing && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
                        let (up, down, enter) =
                            (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter));
                        let input = ui.add(
                            TextEdit::singleline(&mut c.query)
                                .id(input_id)
                                .hint_text(sub("공정 검색"))
                                .margin(Margin {
                                    left: 34,
                                    right: 10,
                                    top: 8,
                                    bottom: 8,
                                })
                                .desired_width(f32::INFINITY),
                        );
                        chrome::icon(
                            ui.painter(),
                            input.rect.left_center() - vec2(17., 0.),
                            Icon::Search,
                            MUTED,
                        );
                        let reset = input.changed() || c.focus;
                        if c.focus {
                            input.request_focus();
                            c.focus = false;
                        }
                        let hits = operations(&c.query);
                        found = !hits.is_empty();
                        if !found {
                            ui.add_space(8.);
                            ui.label(title("검색 결과 없음"));
                            ui.label(sub("식각, ALD 등 공정 이름을 입력하세요."));
                            return;
                        }
                        let mut pos = hits.iter().position(|&op| op == c.draft.op).unwrap_or(0);
                        if up {
                            pos = (pos + hits.len() - 1) % hits.len();
                        }
                        if down {
                            pos = (pos + 1) % hits.len();
                        }
                        c.select(hits[pos], p);
                        if enter {
                            add = true;
                        }
                        let mut scroll = ScrollArea::vertical()
                            .id_salt("ops")
                            .max_height(h - 46.)
                            .auto_shrink([false, false]);
                        if reset {
                            scroll = scroll.vertical_scroll_offset(0.);
                        }
                        scroll.show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(4., 2.);
                            let cell = ((ui.available_width() - 4.) * 0.5).floor();
                            let mut group = hits.as_slice();
                            while let Some(&first) = group.first() {
                                let name = category(first);
                                let n =
                                    group.iter().take_while(|&&op| category(op) == name).count();
                                ui.add_space(5.);
                                ui.label(RichText::new(GROUPS[name]).font(bold(12.5)).color(MUTED));
                                ui.add_space(1.);
                                for row in group[..n].chunks(2) {
                                    ui.horizontal(|ui| {
                                        for &op in row {
                                            let on = c.draft.op == op;
                                            let response = chrome::op_button(ui, op, on, cell);
                                            if on && (up || down) {
                                                response.scroll_to_me(None);
                                            }
                                            if response.clicked() && !on {
                                                c.select(op, p);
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
                    ui.add_sized([1., h], Separator::default().vertical().spacing(1.));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.;
                        ui.set_width(controls);
                        if !found {
                            return;
                        }
                        ScrollArea::vertical()
                            .id_salt(("draft", &c.draft.op))
                            .max_height(h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(title("공정 설정"));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .link("+ 재료")
                                            .on_hover_text(
                                                "이 공정을 추가할 때 프로젝트에 저장됩니다",
                                            )
                                            .clicked()
                                        {
                                            c.material_dialog =
                                                Some(materials::Dialog::new(&c.materials));
                                        }
                                    });
                                });
                                ui.add(
                                    TextEdit::singleline(&mut c.draft.name)
                                        .hint_text("공정 이름")
                                        .font(bold(14.))
                                        .desired_width(f32::INFINITY)
                                        .char_limit(50)
                                        .margin(Margin::symmetric(9, 6)),
                                )
                                .on_hover_text("공정 이름 편집");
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
                    ui.add_sized([1., h], Separator::default().vertical().spacing(1.));
                    if found {
                        let size = vec2(preview, h);
                        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                            ui.set_width(size.x);
                            ui.set_max_height(size.y);

                            let mut draft = p.clone();
                            draft.materials = c.materials.clone();
                            let result =
                                insert(&mut draft, c.after, c.draft.clone()).map(|_| draft);
                            c.live.mask_panel(ui, p, c.after + 1, result, None, true);
                        });
                    }
                });
                ui.separator();
                if !c.error.is_empty() {
                    ui.colored_label(Color32::DARK_RED, &c.error);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding = vec2(16., 7.);
                    ui.label(sub(
                        "↑ ↓  공정 선택      Enter  추가      Ctrl+Enter  연속 추가",
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(found, |ui| {
                            if button(ui, "공정 추가", true).clicked() {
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
    fn add_sheet_keeps_etch_options_and_confirmation_visible() {
        let ctx = Context::default();
        let mut studio = Studio::new(&ctx);
        studio.open_composer(0);
        for size in [vec2(1024., 650.), vec2(1440., 920.)] {
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            let mut output = FullOutput::default();
            // Let the modal settle after each resize.
            for _ in 0..3 {
                output = ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| studio.composer_dialog(ctx),
                );
            }
            let visible = |name: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|s| {
                        let Shape::Text(t) = &s.shape else {
                            return None;
                        };
                        let rect = t.galley.rect.translate(t.pos.to_vec2());
                        (t.galley.text() == name
                            && s.clip_rect.intersect(screen).contains_rect(rect))
                        .then_some(rect)
                    })
                    .unwrap_or_else(|| panic!("missing or clipped {name} at {size:?}"))
            };
            let left = visible(label("etch"));
            let right = visible(label("hole"));
            assert!(left.right() < right.left());
            assert!((left.center().y - right.center().y).abs() < 2.);
            assert!(visible("추가 후 계속").top() > left.bottom());
        }
    }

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
        let p = example(2).resampled(0.5).unwrap();
        c.select("cvd", &p);
        assert_eq!(c.draft.physics(), 0);
        c.draft.nm = 50.;
        c.select("ald", &p);
        assert_eq!(c.draft, expected);
        c.select("cvd", &p);
        assert_eq!(c.draft.nm, 50.);
    }
    #[test]
    fn new_heavy_steps_follow_grid_cost_without_rewriting_existing_recipes() {
        let mut p = example(4);
        p.die = Die {
            w: 400,
            d: 300,
            unit: 1.,
            ..Default::default()
        };
        let mut explicit = preset("cvd", false);
        explicit.params.insert("physics".into(), 2.);
        explicit.params.insert("timeSec".into(), 17.);
        p.steps.push(explicit.clone());
        for &op in crate::kinetics::OPS {
            assert_eq!(new_step(op, &p).physics(), 1, "{op}");
        }
        p.die.pitch = Some([1., 1., 0.5]);
        for &op in crate::kinetics::OPS {
            let step = new_step(op, &p);
            assert_eq!(step.physics(), 0, "{op}");
            assert!(!step.params.contains_key("timeSec"));
        }
        p.die.pitch = None;
        p.die.w += 1;
        assert_eq!(new_step("etch", &p).physics(), 0);
        let saved = serde_json::to_string(&p).unwrap();
        let loaded: Project = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.steps.last(), Some(&explicit));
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
                let step = new_step(op, &p);
                insert(&mut p, 0, step).unwrap();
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

#[cfg(test)]
mod growth_tests {
    use super::*;

    fn island() -> Project {
        let mut p = example(4);
        p.die = Die {
            w: 48,
            d: 40,
            unit: 1.,
            ..Default::default()
        };
        p.steps[0].nm = 12.;
        p.masks = vec![Mask {
            name: "창".into(),
            rects: vec![[18, 14, 30, 26]],
            ..Default::default()
        }];
        p
    }

    #[test]
    fn rounded_selective_spreads_from_exposed_seed_without_crossing_a_wall() {
        let mut p = island();
        p.steps.push(Step::new("deposit", 6, 6., 0));
        p.masks.push(Mask {
            name: "벽".into(),
            rects: vec![[32, 0, 33, 40]],
            ..Default::default()
        });
        p.steps.push(Step::new("deposit", 4, 20., 1));
        let mut s = preset("selective", true);
        s.mat = 7;
        s.nm = 7.;
        s.params.insert("seedMat".into(), 6.);
        s.params.insert("seedDelayNm".into(), 1.);
        p.steps.push(s);
        let mut engine = Engine::default();
        let v = engine.run(&p, 3).unwrap();
        assert_eq!(v.col(20, 20).len(), 24);
        assert_eq!(v.at(13, 20, 15), 7);
        assert_eq!(v.at(13, 20, 20), 7);
        assert_eq!(v.at(13, 20, 21), 0);
        assert_eq!(v.at(13, 9, 15), 0);
        assert_eq!(v.at(31, 20, 15), 7);
        assert_eq!(v.at(32, 20, 15), 4);
        assert_eq!(v.at(33, 20, 15), 0);
        p.steps[3].params.remove("lateralPct");
        let legacy = engine.run(&p, 3).unwrap();
        assert_eq!(legacy.col(13, 20).len(), 12);
        assert_eq!(legacy.col(20, 20).len(), 24);
    }

    #[test]
    fn rounded_oxide_consumes_si_and_tapers_beyond_the_mask_in_all_modes() {
        let mut p = island();
        let mut s = preset("oxide", true);
        s.mask = 0;
        s.nm = 10.;
        s.params.insert("timeSec".into(), 550.);
        s.params.insert("consumePct".into(), 40.);
        p.steps.push(s);
        for physics in [1., 2., 0.] {
            if physics == 0. {
                p.steps[1].params.remove("physics");
            } else {
                p.steps[1].params.insert("physics".into(), physics);
            }
            let v = Engine::default().run(&p, 1).unwrap();
            assert_eq!(&v.col(22, 20)[7..], &[1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2]);
            assert_eq!(v.at(16, 20, 11), 2);
            assert!(v.col(13, 20).len() > 12 && v.col(13, 20).len() < 18);
            assert_eq!(v.col(10, 20).len(), 12);
            assert_eq!(v.at(13, 9, 12), 0);
        }
    }

    #[test]
    fn rounded_selective_uses_physical_pitch_and_only_the_mask_for_nucleation() {
        let mut p = island();
        p.die.unit = 0.5;
        p.die.pitch = Some([2.5, 0.5, 0.5]);
        p.masks[0].rects = vec![[50, 14, 105, 26]];
        p.version = p.die.format_version();
        let mut s = preset("selective", true);
        s.mask = 0;
        s.nm = 5.;
        p.steps.push(s);
        let v = Engine::default().run(&p, 1).unwrap();
        assert_eq!(v.col(10, 20).len(), 34);
        assert_eq!(v.col(9, 20).len(), 32);
        assert_eq!(v.col(10, 9).len(), 32);
        assert_eq!(v.col(8, 20).len(), 24);
    }
}
