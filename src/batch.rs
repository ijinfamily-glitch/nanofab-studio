use super::*;
use std::collections::BTreeSet;
#[derive(Default)]
pub(super) struct Batch {
    pub selected: BTreeSet<usize>,
    pub open: bool,
    copy: Vec<Step>,
    group: String,
    recipe: String,
    count: usize,
    sheet: String,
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
            self.batch_contents(ui);
        });
        if modal.should_close() {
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
        let steps: Vec<_> = selected.iter().map(|&i| self.p.steps[i].clone()).collect();
        if !steps.is_empty() {
            ui.label(sub(steps
                .iter()
                .take(5)
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("  →  ")));
        }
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
