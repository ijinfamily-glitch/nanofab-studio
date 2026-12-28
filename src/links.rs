use super::*;
use std::collections::BTreeMap;

const KEY: &str = "nativeDriver";
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Site {
    Step(usize),
    Cd(usize),
    Pitch(usize),
}
#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Link {
    name: String,
    value: f32,
    scale: f32,
    offset: f32,
    kind: String,
}
impl Site {
    fn kind(self, p: &Project) -> &'static str {
        match self {
            Self::Step(i) => Control::get(&p.steps[i], p.die.axes()[2]).unit,
            Self::Cd(_) => "CD",
            Self::Pitch(_) => "Pitch",
        }
    }
    fn current(self, p: &Project) -> f32 {
        match self {
            Self::Step(i) => Control::get(&p.steps[i], p.die.axes()[2]).value,
            Self::Cd(i) => p.masks[i].circles[0][2] * 2. * p.die.unit,
            Self::Pitch(i) => pitch(&p.masks[i]) * p.die.unit,
        }
    }
    fn meta(self, p: &mut Project) -> &mut BTreeMap<String, serde_json::Value> {
        match self {
            Self::Step(i) => &mut p.steps[i].extra,
            Self::Cd(i) | Self::Pitch(i) => &mut p.masks[i].extra,
        }
    }
    fn label(self, p: &Project) -> String {
        match self {
            Self::Step(i) => format!("{:02}  {}", i + 1, p.steps[i].name),
            Self::Cd(i) => format!("{} · 모든 원 지름", p.masks[i].name),
            Self::Pitch(i) => format!("{} · 원 배열 X 간격", p.masks[i].name),
        }
    }
    fn set(self, p: &mut Project, v: f32) -> Result<(), String> {
        if !v.is_finite() || v <= 0. {
            return Err(format!("{} 값을 확인하세요", self.label(p)));
        }
        if let Self::Pitch(i) | Self::Cd(i) = self {
            if p.masks[i].extra.contains_key("nativeConstraints") {
                return Err("마스크의 그룹·잠금을 해제한 뒤 변수를 변경하세요".into());
            }
        }
        match self {
            Self::Step(i) => {
                let c = Control::get(&p.steps[i], p.die.axes()[2]);
                if v > c.max {
                    return Err(format!("{} 범위 초과", self.label(p)));
                }
                c.set(&mut p.steps[i], v)
            }
            Self::Cd(i) => {
                for circle in &mut p.masks[i].circles {
                    circle[2] = v / (2. * p.die.unit)
                }
            }
            Self::Pitch(i) => {
                let m = &mut p.masks[i];
                let old = pitch(m);
                let (a, b) = bounds(m);
                let center = (a + b) * 0.5;
                for circle in &mut m.circles {
                    circle[0] = center + (circle[0] - center) * v / (old * p.die.unit);
                }
                m.extra.remove("nativeArray");
                m.extra.remove("nativeArrays");
            }
        }
        Ok(())
    }
    fn key(self) -> &'static str {
        if matches!(self, Self::Pitch(_)) {
            "nativePitchDriver"
        } else {
            KEY
        }
    }
}
fn bounds(m: &Mask) -> (f32, f32) {
    m.circles
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), c| {
            (a.min(c[0]), b.max(c[0]))
        })
}
fn pitch(m: &Mask) -> f32 {
    let mut xs: Vec<_> = m.circles.iter().map(|c| c[0]).collect();
    xs.sort_by(f32::total_cmp);
    xs.windows(2)
        .map(|a| a[1] - a[0])
        .filter(|&x| x > 0.001)
        .fold(f32::INFINITY, f32::min)
}
fn sites(p: &Project) -> Vec<Site> {
    let mut all = vec![];
    for (i, m) in p.masks.iter().enumerate() {
        if !m.circles.is_empty() {
            all.push(Site::Cd(i))
        }
        if pitch(m).is_finite() {
            all.push(Site::Pitch(i))
        }
    }
    for (i, s) in p.steps.iter().enumerate() {
        if has_nm(&s.op) || s.op == "multi" {
            all.push(Site::Step(i))
        }
    }
    all
}
pub(super) struct Editor {
    names: Vec<String>,
    selected: String,
    name: String,
    value: f32,
    links: BTreeMap<Site, Link>,
    keys: Vec<Site>,
}
impl Editor {
    pub(super) fn new(p: &Project) -> Self {
        let keys = sites(p);
        let mut links = BTreeMap::new();
        for &k in &keys {
            let extra = match k {
                Site::Step(i) => &p.steps[i].extra,
                Site::Cd(i) | Site::Pitch(i) => &p.masks[i].extra,
            };
            if let Some(l) = extra
                .get(k.key())
                .and_then(|a| serde_json::from_value::<Link>(a.clone()).ok())
            {
                links.insert(k, l);
            }
        }
        let mut names: Vec<_> = links.values().map(|l| l.name.clone()).collect();
        names.sort();
        names.dedup();
        let selected = names.first().cloned().unwrap_or_default();
        let mut editor = Self {
            names,
            selected,
            name: String::new(),
            value: 1.,
            links,
            keys,
        };
        editor.load(p);
        editor
    }
    fn load(&mut self, p: &Project) {
        self.name = if self.selected.is_empty() {
            "CD".into()
        } else {
            self.selected.clone()
        };
        self.value = self
            .links
            .values()
            .find(|l| l.name == self.selected)
            .map_or_else(
                || self.keys.first().map_or(10., |k| k.current(p)),
                |l| l.value,
            );
    }
    fn change(&self, p: &Project) -> Result<Project, String> {
        let mut q = p.clone();
        let name = self.name.trim();
        if name.is_empty() || (name != self.selected && self.names.iter().any(|a| a == name)) {
            return Err("중복되지 않는 변수 이름을 입력하세요.".into());
        }
        let mut n = 0;
        for &k in &self.keys {
            if let Some(l) = self.links.get(&k) {
                if l.name != self.selected {
                    continue;
                }
                if l.kind != k.kind(p) {
                    return Err(
                        "계산 단위가 변경됐습니다. 해당 연결을 해제하고 다시 선택하세요.".into(),
                    );
                }
                k.set(&mut q, self.value * l.scale + l.offset)?;
                let data = Link {
                    name: name.into(),
                    value: self.value,
                    ..l.clone()
                };
                k.meta(&mut q)
                    .insert(k.key().into(), serde_json::json!(data));
                n += 1;
            } else {
                k.meta(&mut q).remove(k.key());
            }
        }
        if n == 0 && self.selected.is_empty() {
            return Err("연동할 대상을 선택하세요.".into());
        }
        q.validate()?;
        Ok(q)
    }
    pub(super) fn show(&mut self, ui: &mut Ui, p: &Project) -> Option<Result<Project, String>> {
        let old = self.selected.clone();
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("var")
                .selected_text(if old.is_empty() { "+ 새 변수" } else { &old })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected, String::new(), "+ 새 변수");
                    for n in &self.names {
                        ui.selectable_value(&mut self.selected, n.clone(), n);
                    }
                });
            if old != self.selected {
                let selected = self.selected.clone();
                *self = Self::new(p);
                self.selected = selected;
                self.load(p);
            }
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .desired_width(118.)
                    .char_limit(30),
            );
            ui.label("값");
            ui.add(
                DragValue::new(&mut self.value)
                    .range(0.001..=100000.)
                    .speed(0.1),
            );
        });
        ui.label(sub("변수 값 × 배율 + 보정값을 적용합니다. 단계는 격자에 맞추고 원 지름은 마스크 전체에 적용합니다."));
        ui.label(sub("체크를 모두 풀고 적용하면 연결만 삭제됩니다. 다른 변수로 전환하면 저장 전 편집은 취소됩니다."));
        ScrollArea::vertical()
            .max_height(310.)
            .id_salt("targets")
            .show(ui, |ui| {
                Grid::new("link-rows")
                    .num_columns(5)
                    .striped(true)
                    .spacing([14., 9.])
                    .show(ui, |ui| {
                        for t in ["연동 대상", "현재", "배율", "보정값", "계산값"] {
                            ui.label(sub(t));
                        }
                        ui.end_row();
                        for &k in &self.keys {
                            let cur = k.current(p);
                            let other = self.links.get(&k).filter(|l| l.name != self.selected);
                            let mut on = self.links.contains_key(&k);
                            let unit = if matches!(k, Site::Step(_)) {
                                k.kind(p)
                            } else {
                                "nm"
                            };
                            if ui
                                .add_enabled(other.is_none(), Checkbox::new(&mut on, k.label(p)))
                                .changed()
                            {
                                if on {
                                    self.links.insert(
                                        k,
                                        Link {
                                            name: self.selected.clone(),
                                            value: self.value,
                                            scale: 1.,
                                            offset: if matches!(k, Site::Step(_)) {
                                                cur - self.value
                                            } else {
                                                0.
                                            },
                                            kind: k.kind(p).into(),
                                        },
                                    );
                                } else {
                                    self.links.remove(&k);
                                }
                            }
                            if let Site::Cd(i) = k {
                                let (min, max) = p.masks[i]
                                    .circles
                                    .iter()
                                    .map(|c| 2. * p.die.unit * c[2])
                                    .fold((f32::INFINITY, 0f32), |(a, b), x| (a.min(x), b.max(x)));
                                if min != max {
                                    ui.label(format!("{min:.1}~{max:.1} nm"));
                                } else {
                                    ui.label(format!("{cur:.2} nm"));
                                }
                            } else {
                                ui.label(format!("{cur:.2} {unit}"));
                            }
                            if let Some(l) = self.links.get_mut(&k) {
                                if l.name == self.selected {
                                    ui.add(
                                        DragValue::new(&mut l.scale)
                                            .speed(0.01)
                                            .range(-10000.0..=10000.),
                                    );
                                    ui.add(
                                        DragValue::new(&mut l.offset)
                                            .speed(0.1)
                                            .range(-100000.0..=100000.),
                                    );
                                    ui.colored_label(
                                        BLUE,
                                        format!("{:.2} {unit}", self.value * l.scale + l.offset),
                                    );
                                } else {
                                    ui.label(sub(&l.name));
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
        button(ui, "연결 저장 및 적용", true)
            .clicked()
            .then(|| self.change(p))
    }
}
#[test]
fn variable_roundtrip_and_rollback() {
    let p: Project = serde_json::from_str(include_str!("../examples/Physics-Etch.json")).unwrap();
    let mut a = Editor::new(&p);
    a.value = 10.;
    for k in [Site::Cd(0), Site::Step(3)] {
        a.links.insert(
            k,
            Link {
                name: String::new(),
                value: 0.,
                scale: if matches!(k, Site::Step(_)) { 4. } else { 1. },
                offset: 0.,
                kind: k.kind(&p).into(),
            },
        );
    }
    let q: Project =
        serde_json::from_str(&serde_json::to_string(&a.change(&p).unwrap()).unwrap()).unwrap();
    assert_eq!(q.steps[3].time_s(), 40.);
    assert_eq!(q.masks[0].circles[2][2], 5.);
    let mut b = Editor::new(&q);
    b.value = 12.;
    assert_eq!(b.change(&q).unwrap().steps[3].time_s(), 48.);
    b.value = 1000.;
    assert!(b.change(&q).is_err());
    assert_eq!(q.steps[3].time_s(), 40.);
}
