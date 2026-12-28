use super::*;
use std::collections::BTreeSet;
#[derive(Default)]
pub(super) struct Batch {
    fill: usize,
    branch: String,
    bulk: Option<f32>,
    pub selected: BTreeSet<usize>,
    pub open: bool,
    copy: Vec<Step>,
    group: String,
    recipe: String,
    count: usize,
    sheet: String,
    pub(super) table: Option<Project>,
    live: Option<live::Preview>,
    pub(super) show_result: bool,
    error: String,
}
fn group(s: &Step) -> &str {
    s.extra
        .get("nativeGroup")
        .and_then(|a| a.as_str())
        .unwrap_or("")
}
fn parse(text: &str, p: &Project) -> Result<Vec<Step>, String> {
    let mut result = vec![];
    for (i, row) in text.lines().enumerate() {
        if row.trim().is_empty() {
            continue;
        }
        let cells: Vec<_> = row.split('\t').map(str::trim).collect();
        if i == 0 && matches!(cells[0], "이름" | "name") {
            continue;
        }
        let err = || format!("표의 {}행을 확인하세요", i + 1);
        if cells.len() < 4 || cells.len() > 6 || result.len() >= 1024 {
            return Err(err());
        }
        let op = OPS
            .iter()
            .skip(1)
            .find(|(code, name)| *code == cells[1] || *name == cells[1])
            .ok_or_else(err)?
            .0;
        let mat = cells[2]
            .parse::<u8>()
            .ok()
            .or_else(|| p.materials.find(cells[2]).map(|i| i as u8))
            .ok_or_else(err)?;
        let nm = if !has_nm(op) && cells[3].is_empty() {
            p.die.axes()[2]
        } else {
            cells[3].parse().map_err(|_| err())?
        };
        let mask = match cells.get(4).copied().unwrap_or("") {
            "" | "-1" | "전체" => -1,
            s => p
                .masks
                .iter()
                .position(|m| m.name == s)
                .map(|i| i as i32)
                .or_else(|| s.parse().ok())
                .ok_or_else(err)?,
        };
        let mut step = Step::new(op, mat, nm, mask);
        step.name = cells[0].into();
        for opt in cells
            .get(5)
            .copied()
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|a| !a.is_empty())
        {
            let (k, v) = opt.split_once('=').ok_or_else(err)?;
            let k = k.trim();
            let value = v.trim();
            let f = if matches!(
                k,
                "stopMat" | "secondMat" | "seedMat" | "referenceMat" | "extraSeed"
            ) {
                value
                    .parse::<u8>()
                    .ok()
                    .map(usize::from)
                    .or_else(|| p.materials.find(value))
                    .ok_or_else(err)? as f32
            } else {
                value.parse::<f32>().map_err(|_| err())?
            };
            if !f.is_finite() {
                return Err(err());
            }
            if let Some(m) = k.strip_prefix("rate.").or_else(|| k.strip_prefix("ratio.")) {
                let id = m
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .map(usize::from)
                    .or_else(|| p.materials.find(m))
                    .ok_or_else(err)?;
                if k.starts_with("ratio.") {
                    step.ratios.insert(id as u8, f);
                } else {
                    step.rates.insert(id.to_string(), f);
                }
            } else if k == "invert" {
                step.invert = f != 0.;
            } else {
                step.params.insert(k.trim().into(), f);
            }
        }
        result.push(step);
    }
    if result.is_empty() {
        return Err("표가 비어 있습니다".into());
    }
    Ok(result)
}

fn process_table(ui: &mut Ui, p: &mut Project, h: f32) {
    let z = p.die.axes()[2];
    let w = (ui.available_width() - 634.).clamp(100., 270.);
    ui.spacing_mut().item_spacing = vec2(6., 5.);
    let widths = [40., w, 106., 100., 104., 122., 100.];
    ui.horizontal(|ui| {
        for (label, width) in [
            "사용",
            "단계 이름",
            "공정",
            "재료",
            "주 조건",
            "마스크",
            "정지층",
        ]
        .into_iter()
        .zip(widths)
        {
            ui.add_sized([width, 22.], Label::new(sub(label)));
        }
    });
    ScrollArea::vertical()
        .max_height(h)
        .auto_shrink([false, false])
        .show_rows(ui, 32., p.steps.len() - 1, |ui, range| {
            for k in range {
                let i = k + 1;
                let s = &mut p.steps[i];
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(32.);
                        let mut enabled = !s.off;
                        ui.allocate_ui_with_layout(
                            vec2(widths[0], 26.),
                            Layout::centered_and_justified(Direction::LeftToRight),
                            |ui| {
                                if ui.checkbox(&mut enabled, "").changed() {
                                    s.off = !enabled;
                                }
                            },
                        );
                        ui.add_sized([w, 26.], TextEdit::singleline(&mut s.name).char_limit(50));
                        ui.add_sized(
                            [widths[2], 26.],
                            Label::new(format!("{} {}", i + 1, label(&s.op))).truncate(),
                        );
                        let stop = s.param("stopMat", 0.) as u8;
                        let restricted = matches!(s.op.as_str(), "etch" | "hole");
                        if fixed_mat(&s.op).is_none() && !matches!(s.op.as_str(), "multi" | "flip")
                        {
                            let exclude = if restricted {
                                stop
                            } else if s.op == "recess" {
                                s.param("referenceMat", 0.) as u8
                            } else {
                                0
                            };
                            conditions::material_picker(
                                ui,
                                &p.materials,
                                &mut s.mat,
                                false,
                                false,
                                exclude,
                            );
                        } else {
                            ui.add_sized(
                                [100., 26.],
                                Label::new(
                                    fixed_mat(&s.op)
                                        .map_or("—", |m| p.materials.name(m as usize)),
                                )
                                .truncate(),
                            );
                        }
                        if has_nm(&s.op) || s.op == "multi" {
                            let c = design::Control::get(s, z);
                            let mut v = c.value;
                            if ui
                                .add_sized(
                                    [widths[4], 26.],
                                    DragValue::new(&mut v)
                                        .speed(c.step)
                                        .range(c.step..=c.max)
                                        .suffix(format!(" {}", c.unit)),
                                )
                                .changed()
                            {
                                c.set(s, v);
                            }
                        } else {
                            ui.add_sized([widths[4], 26.], Label::new("—"));
                        }
                        if s.follows() {
                            let text = format!(
                                "연동 · {}",
                                p.materials.name(s.param("followMat", 1.) as usize)
                            );
                            ui.add_sized(
                                [widths[5], 26.],
                                Label::new(sub(text).color(BLUE)).truncate(),
                            )
                            .on_hover_text("하부 재료 연동은 공정 설정에서 변경합니다");
                        } else if has_mask(&s.op) {
                            let mut m = s.mask;
                            ComboBox::from_id_salt("table-mask")
                                .width(widths[5])
                                .truncate()
                                .selected_text(
                                    p.masks
                                        .get(m as usize)
                                        .map_or("전체 영역", |v| v.name.as_str()),
                                )
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut m, -1, "전체 영역");
                                    for (idx, mask) in p.masks.iter().enumerate() {
                                        ui.selectable_value(&mut m, idx as i32, &mask.name);
                                    }
                                });
                            if m != s.mask {
                                conditions::choose_mask(s, m);
                            }
                        } else {
                            ui.add_sized([widths[5], 26.], Label::new("—"));
                        }
                        if restricted || matches!(s.op.as_str(), "cmp" | "multi") {
                            let mut id = stop;
                            conditions::material_picker(
                                ui,
                                &p.materials,
                                &mut id,
                                false,
                                true,
                                if restricted { s.mat } else { 0 },
                            );
                            if id != stop {
                                if id == 0 {
                                    s.params.remove("stopMat");
                                } else {
                                    s.params.insert("stopMat".into(), id as f32);
                                }
                            }
                        } else {
                            ui.add_sized([widths[6], 26.], Label::new("—"));
                        }
                    });
                });
            }
        });
}
impl Studio {
    pub(super) fn batch_click(&mut self, i: usize, m: Modifiers) {
        if m.shift {
            self.batch.selected = (self.index.min(i).max(1)..=self.index.max(i)).collect();
        } else if m.command && i > 0 {
            if self.batch.selected.is_empty() && self.index > 0 {
                self.batch.selected.insert(self.index);
            }
            if !self.batch.selected.insert(i) {
                self.batch.selected.remove(&i);
            }
        } else {
            self.batch.selected.clear();
        }
        self.index = i;
        self.play = None;
    }
    fn insert_batch(&mut self, steps: Vec<Step>) -> Result<(), String> {
        if steps.is_empty() || self.p.steps.len() + steps.len() > 1024 {
            return Err("공정 수를 1~1024개로 맞추세요".into());
        }
        let at = self.index + 1;
        let last = self.index + steps.len();
        let mut next = self.p.clone();
        next.steps.splice(at..at, steps);
        next.validate()?;
        self.p = next;
        self.batch.selected = (at..=last).collect();
        self.jump(last);
        Ok(())
    }
    pub(super) fn batch_dialog(&mut self, ctx: &Context) {
        if !self.batch.open {
            return;
        }
        self.play = None;
        let modal = Modal::new("batch".into()).show(ctx, |ui| {
            if let Some(mut draft) = self.batch.table.take() {
                let available = ctx.screen_rect().width() - 76.;
                let wide = available >= 1180. && draft.steps.len() > 1;
                let w = if wide {
                    available.min(1370.)
                } else {
                    available.clamp(800., 910.)
                };
                ui.set_width(w);
                let inserted = draft.steps.len() != self.p.steps.len();
                let changed: Vec<_> = draft
                    .steps
                    .iter()
                    .zip(&self.p.steps)
                    .enumerate()
                    .filter_map(|(i, (s, old))| (s != old).then_some(i))
                    .collect();
                ui.horizontal(|ui| {
                    ui.label(title("공정 표 편집"));
                    if inserted {
                        ui.label(sub(format!(
                            "보관함에서 {}단계 추가 · 표 적용으로 확정",
                            draft.steps.len() - self.p.steps.len()
                        )));
                    } else if let Some(&first) = changed.first() {
                        ui.label(
                            sub(format!(
                                "수정 {}개  ·  {}단계부터 다시 계산",
                                changed.len(),
                                first + 1
                            ))
                            .color(BLUE),
                        );
                    } else {
                        ui.label(sub("변경 사항은 표 적용을 누르면 함께 저장됩니다."));
                    }
                    if !wide && draft.steps.len() > 1 {
                        ui.checkbox(&mut self.batch.show_result, "최종 구조 보기");
                    }
                });
                if draft.steps.len() > 2 {
                    self.batch.fill = self.batch.fill.clamp(1, draft.steps.len() - 1);
                    ui.horizontal(|ui| {
                        ui.label(sub("아래로 채우기"));
                        ui.add(
                            DragValue::new(&mut self.batch.fill)
                                .range(1..=draft.steps.len() - 1)
                                .custom_formatter(|n, _| format!("{}단계", n as usize + 1)),
                        );
                        let i = self.batch.fill;
                        let src = draft.steps[i].clone();
                        ui.label(sub(format!("같은 {} 공정에", label(&src.op))));
                        for (k, label) in ["마스크 복사", "사용 여부 복사", "재료 복사"]
                            .iter()
                            .enumerate()
                        {
                            if ui.small_button(*label).clicked() {
                                let mut next = draft.clone();
                                for s in next.steps[i + 1..].iter_mut().filter(|s| s.op == src.op) {
                                    match k {
                                        0 => {
                                            s.mask = src.mask;
                                            s.invert = src.invert;
                                        }
                                        1 => s.off = src.off,
                                        _ => s.mat = src.mat,
                                    }
                                }
                                match next.validate() {
                                    Ok(()) => {
                                        draft = next;
                                        self.batch.error.clear();
                                    }
                                    Err(e) => self.batch.error = e,
                                }
                            }
                        }
                    });
                }
                let h = (ctx.screen_rect().height() - 250.).clamp(290., 650.);
                let rows = draft.steps.len() - 1;
                ui.horizontal_top(|ui| {
                    let table_w = if wide { (w - 328.).min(910.) } else { w };
                    if wide || !self.batch.show_result {
                        ui.vertical(|ui| {
                            ui.set_width(table_w);
                            process_table(
                                ui,
                                &mut draft,
                                (h - 46.).min((rows.max(2) * 37 + 8) as f32),
                            );
                            if !inserted && !changed.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(sub("단계별 복원"));
                                    for &i in changed.iter().take(10) {
                                        if ui
                                            .button(format!("{}", i + 1))
                                            .on_hover_text(&self.p.steps[i].name)
                                            .clicked()
                                        {
                                            draft.steps[i] = self.p.steps[i].clone();
                                        }
                                    }
                                });
                            }
                        });
                    }
                    if (wide || self.batch.show_result) && rows > 0 {
                        let size = vec2(if wide { w - table_w - 14. } else { w }, h);
                        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                            ui.set_width(size.x);
                            // Reserve the preview before its worker returns so the
                            // centered dialog doesn't move beneath the pointer.
                            ui.set_height(h);
                            let live = self.batch.live.get_or_insert_default();
                            live.follow = Some(1);
                            let preview = draft.validate().map(|_| draft.clone());
                            live.mask_panel(ui, &self.p, rows, preview, None, false);
                        });
                    }
                });
                if !self.batch.error.is_empty() {
                    ui.colored_label(Color32::DARK_RED, &self.batch.error);
                }
                let mut back = false;
                ui.horizontal(|ui| {
                    if button(ui, "표 적용", true).clicked() {
                        match draft.validate() {
                            Ok(()) => {
                                self.p = draft.clone();
                                self.sequence.moved = true;
                                self.batch.open = false;
                                self.batch.error.clear();
                                back = true;
                            }
                            Err(e) => self.batch.error = e,
                        }
                    }
                    if button(ui, "변경 취소", false).clicked() {
                        back = true;
                        self.batch.error.clear();
                    }
                });
                if back {
                    self.batch.live = None;
                } else {
                    self.batch.table = Some(draft);
                }
            } else {
                ui.set_width(612.);
                ui.set_height((ctx.screen_rect().height() - 90.).min(718.));
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(ctx.screen_rect().height() - 90.)
                    .show(ui, |ui| self.batch_contents(ui));
            }
        });
        if modal.should_close() {
            self.batch.live = None;
            self.batch.table = None;
            self.batch.error.clear();
            self.batch.open = false;
        }
    }
    fn batch_contents(&mut self, ui: &mut Ui) {
        ui.set_width(580.);
        let mut selected = self.batch.selected.clone();
        selected.retain(|&i| i > 0 && i < self.p.steps.len());
        if selected.is_empty() && self.index > 0 {
            selected.insert(self.index);
        }
        ui.label(title(format!(
            "공정 일괄 편집    ·    {}단계 선택",
            selected.len()
        )));
        ui.label(sub(
            "목록에서 Ctrl 클릭으로 여러 단계, Shift 클릭으로 범위를 선택하세요.",
        ));
        if button(ui, "전체 공정을 표에서 편집", true).clicked() {
            self.batch.show_result = false;
            self.batch.table = Some(self.p.clone());
            self.batch.error.clear();
        }
        let steps: Vec<_> = selected.iter().map(|&i| self.p.steps[i].clone()).collect();
        if !steps.is_empty() {
            ui.label(sub(steps
                .iter()
                .take(5)
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("  →  ")));
        }
        self.library_panel(ui, &steps);
        self.recipe_tools(ui, &selected);
        let mut insertion = None;
        ui.collapsing("공정 라이브러리 · 프로젝트에 저장",|ui|{
            let mut library=self.p.extra.get("nativeRecipes").and_then(|r|serde_json::from_value::<Vec<(String,Vec<Step>)>>(r.clone()).ok()).unwrap_or_default();
            let mut save=false;
            ui.horizontal(|ui|{
                ui.add(TextEdit::singleline(&mut self.batch.recipe).hint_text("묶음 이름").char_limit(36));
                let name=self.batch.recipe.trim();
                if ui.add_enabled(!name.is_empty()&&!steps.is_empty()&&library.len()<64&&!library.iter().any(|(n,_)|n==name),Button::new("선택 저장")).clicked(){
                    library.push((name.to_owned(),steps.clone()));self.batch.recipe.clear();save=true;
                }
            });
            ui.label(sub("현재 프로젝트의 마스크와 재료 번호를 공유합니다. 이름은 중복 없이 최대 64개까지 저장됩니다."));
            let mut remove=None;
            ScrollArea::vertical().id_salt("library").max_height(120.).show(ui,|ui|{
                for (i,(name,group)) in library.iter().enumerate(){
                    ui.horizontal(|ui|{
                        if ui.button("뒤에 추가").clicked(){insertion=Some(Ok(group.clone()));}
                        if ui.small_button("삭제").clicked(){remove=Some(i);}
                        ui.label(format!("{name} · {}단계",group.len()));
                    });
                }
            });
            if let Some(i)=remove{library.remove(i);save=true;}
            if save{self.p.extra.insert("nativeRecipes".into(),serde_json::json!(library));}
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!steps.is_empty(), Button::new("선택 복사"))
                .clicked()
            {
                self.batch.copy = steps.clone();
                self.batch.error.clear();
            }
            if ui
                .add_enabled(
                    !self.batch.copy.is_empty(),
                    Button::new(format!("뒤에 붙이기 ({})", self.batch.copy.len())),
                )
                .clicked()
            {
                insertion = Some(Ok(self.batch.copy.clone()));
            }
            self.batch.count = self.batch.count.max(1);
            ui.add(
                DragValue::new(&mut self.batch.count)
                    .range(1..=1023)
                    .suffix("회"),
            );
            if ui
                .add_enabled(!steps.is_empty(), Button::new("선택 반복 추가"))
                .clicked()
            {
                let n = self.batch.count;
                insertion = Some(if steps.len() * n + self.p.steps.len() > 1024 {
                    Err("최대 1,024단계입니다".into())
                } else {
                    Ok(steps
                        .iter()
                        .cycle()
                        .take(steps.len() * n)
                        .cloned()
                        .collect())
                });
            }
        });
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("groups-preset")
                .width(79.)
                .selected_text("모듈")
                .show_ui(ui, |ui| {
                    for name in [
                        "STI",
                        "WL",
                        "BLC",
                        "BL",
                        "Storage Node",
                        "Capacitor",
                        "Channel",
                        "Slit",
                        "Staircase",
                        "BEOL",
                    ] {
                        if ui.selectable_label(false, name).clicked() {
                            self.batch.group = name.into();
                        }
                    }
                });
            ui.add(
                TextEdit::singleline(&mut self.batch.group)
                    .desired_width(115.)
                    .hint_text("그룹 이름")
                    .char_limit(24),
            );
            if ui
                .add_enabled(!steps.is_empty(), Button::new("그룹 지정"))
                .clicked()
            {
                for &i in &selected {
                    let props = &mut self.p.steps[i].extra;
                    if self.batch.group.trim().is_empty() {
                        props.remove("nativeGroup");
                    } else {
                        props.insert("nativeGroup".into(), self.batch.group.trim().into());
                    }
                }
                self.batch.open = false;
            }
            let groups: BTreeSet<_> = self
                .p
                .steps
                .iter()
                .skip(1)
                .map(group)
                .filter(|g| !g.is_empty())
                .collect();
            ComboBox::from_id_salt("batchgroups")
                .selected_text("그룹 선택")
                .show_ui(ui, |ui| {
                    for g in groups {
                        if ui.selectable_label(false, g).clicked() {
                            self.batch.selected = self
                                .p
                                .steps
                                .iter()
                                .enumerate()
                                .skip(1)
                                .filter_map(|(i, s)| (group(s) == g).then_some(i))
                                .collect();
                            self.batch.group = g.into();
                            if let Some(&last) = self.batch.selected.last() {
                                self.index = last;
                                self.scroll_to = true;
                            }
                        }
                    }
                });
        });
        ui.separator();
        ui.label(title("Excel 표 붙여넣기"));
        ui.label(sub("이름   공정   재료   두께(nm)   마스크   옵션      ·      탭으로 구분, 마지막 두 열은 선택"));
        ui.add(
            TextEdit::multiline(&mut self.batch.sheet)
                .desired_rows(7)
                .desired_width(560.)
                .char_limit(256000),
        );
        ui.horizontal(|ui| {
            if ui.button("예제 채우기").clicked() {
                self.batch.sheet =
                    "산화막\tdeposit\tSiO2\t20\n전극\tpvd\tW\t10\t-1\tside=20,bottomPct=50".into();
            }
            if button(ui, "표를 현재 단계 뒤에 추가", true).clicked() {
                insertion = Some(parse(&self.batch.sheet, &self.p));
            }
            if button(ui, "닫기", false).clicked() {
                self.batch.open = false;
            }
        });
        if let Some(result) = insertion {
            match result.and_then(|v| self.insert_batch(v)) {
                Ok(()) => {
                    self.batch.open = false;
                    self.batch.error.clear();
                }
                Err(e) => self.batch.error = e,
            }
        }
        if !self.batch.error.is_empty() {
            ui.colored_label(Color32::DARK_RED, &self.batch.error);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tsv() {
        let mut p = example(4);
        let s = parse(
            "공정1\tdeposit\tSiO2\t20\n막\tpvd\tW\t10\t-1\tside=15,bottomPct=20",
            &p,
        )
        .unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].param("bottomPct", 0.), 20.);
        p.steps.extend(s);
        p.validate().unwrap();
        let named = parse("개구\tmulti\tW\t\t-1\trate.W=10,stopMat=SiO2", &p).unwrap();
        assert_eq!(named[0].param("stopMat", 0.), 2.);
        assert_eq!(named[0].rates["7"], 10.);
        assert!(parse("X\tpvd\tW\tabc", &p).is_err());
        p.materials.0.push(Material {
            name: "Ru".into(),
            ..Default::default()
        });
        assert_eq!(parse("Metal\tdeposit\tru\t20", &p).unwrap()[0].mat, 20);
    }
}

pub(super) fn dependency(a: &Step, b: &Step, i: usize, j: usize) -> Option<&'static str> {
    if i == j || b.off {
        return None;
    }
    if a.mask >= 0 && a.mask == b.mask {
        return Some("공유 마스크 · 도형 변경 시 함께 바뀝니다");
    }
    if j < i || a.off {
        return None;
    }
    if b.param("followMat", 0.) == a.mat as f32 {
        return Some("하부 재료 연동 · 영역 변경 가능");
    }
    if ["stopMat", "seedMat"]
        .iter()
        .any(|k| b.param(k, 0.) == a.mat as f32)
    {
        return Some("정지층 또는 시드 재료 참조");
    }
    if a.mat == b.mat || b.rates.contains_key(&a.mat.to_string()) || b.ratios.contains_key(&a.mat) {
        return Some("같은 재료를 사용하는 후속 단계");
    }
    None
}
pub(super) fn scrub(ui: &mut Ui, s: &mut Step, z: f32) {
    if s.physics() > 0 || (!has_nm(&s.op) && s.op != "multi") {
        return;
    }
    let c = design::Control::get(s, z);
    let id = ui.make_persistent_id(("scrub", &s.op, c.unit));
    let base = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(c.value);
    let spread = ((base * 0.5 / c.step).round().max(10.)) * c.step;
    let mut v = c.value;
    ui.horizontal(|ui| {
        ui.label(sub("미세 조절"));
        ui.spacing_mut().slider_width = (ui.available_width() - 10.).max(50.);
        let r = ui
            .add(
                Slider::new(
                    &mut v,
                    (base - spread).max(c.step)..=(base + spread).min(c.max),
                )
                .clamping(SliderClamping::Edits)
                .step_by(c.step as f64)
                .show_value(false),
            )
            .on_hover_text(format!("주 조건 · {} {}", c.value, c.unit));
        if r.drag_started() {
            ui.data_mut(|d| d.insert_temp(id, c.value));
        }
        if r.drag_stopped() {
            ui.data_mut(|d| d.remove::<f32>(id));
        }
        if r.changed() {
            c.set(s, v);
        }
    });
}
fn apply_conditions(
    p: &Project,
    from: usize,
    ids: &BTreeSet<usize>,
    value: Option<f32>,
) -> Result<Project, String> {
    let mut q = p.clone();
    let src = &p.steps[from];
    let z = p.die.axes()[2];
    let keep = |k: &str| {
        matches!(
            k,
            "dx" | "dy" | "corner" | "bias" | "followMat" | "followZ" | "undercut"
        )
    };
    for &i in ids {
        let s = &mut q.steps[i];
        if i == 0 || s.op != src.op {
            return Err("같은 종류의 공정만 선택하세요".into());
        }
        if let Some(v) = value {
            let c = design::Control::get(s, z);
            if c.unit != design::Control::get(src, z).unit || !(c.step..=c.max).contains(&v) {
                return Err("단위와 입력 범위를 확인하세요".into());
            }
            c.set(s, v);
        } else {
            s.nm = src.nm;
            s.params.retain(|k, _| keep(k));
            s.params.extend(
                src.params
                    .iter()
                    .filter(|(k, _)| !keep(k))
                    .map(|(k, v)| (k.clone(), *v)),
            );
            s.ratios.clone_from(&src.ratios);
            s.rates.clone_from(&src.rates);
            s.films.clone_from(&src.films);
            s.cap.clone_from(&src.cap);
        }
    }
    q.validate()?;
    Ok(q)
}
const BRANCHES: &str = "nativeBranches";
fn branch(p: &Project, name: &str, switch: bool) -> Result<Project, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("분기 이름을 입력하세요".into());
    }
    let mut current = p.clone();
    let mut data = current
        .extra
        .remove(BRANCHES)
        .unwrap_or_else(|| serde_json::json!({}));
    let map = data.as_object_mut().ok_or("분기 형식 오류")?;
    let mut next = if switch {
        let raw = map
            .get(name)
            .and_then(|v| v.as_str())
            .ok_or("분기를 찾을 수 없습니다")?;
        let mut q: Project = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        q.validate()?;
        if let Some(id) = p.extra.get("nativeId") {
            q.extra.insert("nativeId".into(), id.clone());
        }
        q
    } else {
        if map.contains_key(name) {
            return Err("이미 저장된 분기 이름입니다".into());
        }
        current.clone()
    };
    map.insert(
        name.into(),
        serde_json::to_string(&current)
            .map_err(|e| e.to_string())?
            .into(),
    );
    next.extra.insert(BRANCHES.into(), data);
    next.validate()?;
    if serde_json::to_vec_pretty(&next)
        .map_err(|e| e.to_string())?
        .len()
        > 16 * 1024 * 1024
    {
        return Err("분기를 포함한 파일이 16 MiB를 넘습니다".into());
    }
    Ok(next)
}
impl Studio {
    fn reset_branch_view(&mut self) {
        self.batch = Default::default();
        self.sequence.folded.clear();
        self.focus = Default::default();
        self.probe = None;
        self.inspection_mask = 0;
        self.roi = [0, 0, self.p.die.w, self.p.die.d];
        self.detail = self.p.die.axes();
        self.grid_state = self.p.die.clone();
        self.slice = Slice {
            axis: 1,
            pos: self.p.die.d / 2,
            cut: true,
            hidden: 0,
        };
        self.reference = None;
        self.ab = None;
        self.review = Default::default();
        self.jump(self.p.steps.len() - 1);
    }
    fn recipe_tools(&mut self, ui: &mut Ui, selected: &BTreeSet<usize>) {
        let k = self.index;
        let z = self.p.die.axes()[2];
        if k > 0 {
            ui.collapsing(format!("{}단계 기준 · 조건 복사와 일괄 변경",k+1),|ui|{
                let s=&self.p.steps[k];
                let c=design::Control::get(s,z);
                if ui.button(format!("{} · {} 공정 모두 선택", self.p.materials.name(s.mat as usize),label(&s.op))).clicked(){
                    self.batch.selected=self.p.steps.iter().enumerate().skip(1).filter_map(|(i,t)|(s.op==t.op&&s.mat==t.mat).then_some(i)).collect();
                    self.batch.bulk=None;
                }
                let mut action=None;
                ui.horizontal(|ui|{
                    if ui.button("선택 단계에 조건 복사").on_hover_text("단계 이름, 주 재료, 마스크와 위치 보정은 유지합니다. 적층 목록과 반응 조건은 복사합니다.").clicked(){action=Some(None);}
                    if has_nm(&s.op)||s.op=="multi"{
                        let v=self.batch.bulk.get_or_insert(c.value);
                        ui.add(DragValue::new(v).speed(c.step).range(c.step..=c.max).suffix(c.unit));
                        if ui.button("주 조건 일괄 변경").clicked(){action=Some(Some(*v));}
                    }
                });
                if let Some(val)=action{match apply_conditions(&self.p,k,selected,val){
                    Ok(q)=>{self.batch.table=Some(q);self.batch.error.clear();self.batch.live=None;self.batch.bulk=None;}
                    Err(e)=>self.batch.error=e,
                }}
            });
        }
        ui.collapsing("공정 분기 · 현재 설계와 교환",|ui|{
            ui.label(sub("현재 설계를 저장한 뒤 다른 조건을 시도하세요. 교환 시 현재 설계가 해당 슬롯에 남습니다."));
            let mut action=None;
            ui.horizontal(|ui|{
                ui.add(TextEdit::singleline(&mut self.batch.branch).hint_text("분기 이름").char_limit(32));
                if ui.button("분기 저장").clicked(){action=Some((self.batch.branch.clone(),false));}
            });
            let mut remove=None;
            if let Some(list)=self.p.extra.get(BRANCHES).and_then(|v|v.as_object()){
                for name in list.keys(){ui.horizontal(|ui|{
                    if ui.button("교환").clicked(){action=Some((name.clone(),true));}
                    if ui.small_button("삭제").clicked(){remove=Some(name.clone());}
                    ui.label(name);
                });}
            }
            if let Some(key)=remove{if let Some(m)=self.p.extra.get_mut(BRANCHES).and_then(|v|v.as_object_mut()){m.remove(&key);self.sequence.moved=true;}}
            if let Some((name,switch))=action{
                match branch(&self.p,&name,switch){
                    Ok(q)=>{self.p=q;self.sequence.moved=true;self.batch.error.clear();self.batch.branch.clear();
                        if switch{ self.reset_branch_view(); }
                    }
                    Err(e)=>self.batch.error=e
                }
            }
        });
        ui.collapsing("연결된 공정 · 초록색 표시", |ui| {
            let mut found = false;
            for (j, s) in self.p.steps.iter().enumerate() {
                if let Some(reason) = dependency(&self.p.steps[k], s, k, j) {
                    found = true;
                    if ui
                        .link(format!("{}  {}  ·  {}", j + 1, s.name, reason))
                        .clicked()
                    {
                        self.index = j;
                        self.scroll_to = true;
                        self.batch.open = false;
                    }
                }
            }
            if !found {
                ui.label(sub("직접 참조 없음"));
            }
            ui.label(sub(
                "재료·마스크 참조 기준입니다. 실제 형상 변화는 표의 최종 단면에서 확인하세요.",
            ));
        });
    }
}
#[test]
fn branch_exchange_and_condition_scope() {
    let mut p = example(0);
    p.steps.truncate(1);
    p.steps.extend([
        Step::new("deposit", 2, 5., 0),
        Step::new("deposit", 2, 10., 1),
    ]);
    let saved = branch(&p, "A", false).unwrap();
    let q = apply_conditions(&saved, 1, &[2].into(), None).unwrap();
    assert_eq!(q.steps[2].mask, 1);
    assert_eq!(q.steps[2].nm, 5.);
    let old = branch(&q, "A", true).unwrap();
    assert_eq!(old.steps, p.steps);
    assert_eq!(branch(&old, "A", true).unwrap().steps, q.steps);
}
#[test]
fn simply_displaying_a_scrubber_preserves_odd_grid_amounts() {
    let ctx = Context::default();
    for (step, nm) in [(1., 55.), (0.5, 12.5), (1., 0.)] {
        let mut s: Step = example(0).steps[0].clone();
        s.op = if nm == 0. {
            "cmp".into()
        } else {
            "etch".into()
        };
        s.nm = nm;
        let old = s.clone();
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| scrub(ui, &mut s, step));
        });
        assert_eq!(s, old);
    }
}
