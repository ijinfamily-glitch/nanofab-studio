use super::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs};
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Library {
    pub films: Vec<Material>,
    blocks: Vec<Block>,
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub note: String,
}
#[derive(Serialize, Deserialize)]
struct Block {
    name: String,
    steps: Vec<Step>,
    masks: Vec<Mask>,
    films: Materials,
    grid: Die,
}
fn path() -> Option<PathBuf> {
    Some(crate::recovery::path()?.with_file_name("library.json"))
}
impl Library {
    pub fn load() -> Self {
        let Some(path) = path() else {
            return Self::default();
        };
        if !path.exists() {
            return Self::default();
        }
        if path.metadata().is_ok_and(|m| m.len() <= 16 << 20) {
            if let Ok(v) = fs::read(&path)
                .map_err(|_| ())
                .and_then(|v| serde_json::from_slice(&v).map_err(|_| ()))
            {
                return v;
            }
        }
        Self {
            note: "라이브러리 읽기 실패 · 원본 보존을 위해 저장을 중단합니다".into(),
            ..Default::default()
        }
    }
    fn save(&self) -> Result<(), String> {
        let dest = path().ok_or("저장 경로 없음")?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > 16 << 20 {
            return Err("개인 라이브러리 한도 16 MiB".into());
        }
        let dir = dest.parent().unwrap();
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut file, &bytes).map_err(|e| e.to_string())?;
        file.persist(dest).map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn film_ui(&mut self, ui: &mut Ui, draft: &mut Material) {
        if self.note.starts_with("라이브러리 읽기") {
            ui.label(sub(&self.note));
            return;
        }
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("personal-films")
                .selected_text("내 재료 불러오기")
                .show_ui(ui, |ui| {
                    if self.films.is_empty() {
                        ui.label("저장된 재료 없음");
                    }
                    for film in &self.films {
                        if ui.button(&film.name).clicked() {
                            *draft = film.clone();
                            ui.close_menu();
                        }
                    }
                });
            let duplicate = self.films.iter().any(|f| f.name == draft.name);
            if ui
                .add_enabled(
                    !duplicate && Materials(vec![draft.clone()]).validate().is_ok(),
                    Button::new("개인 보관함에 저장"),
                )
                .on_hover_text("이름과 색상, 분류, 반응 계수를 다른 프로젝트에서도 사용합니다.")
                .clicked()
            {
                self.films.push(draft.clone());
                self.note = match self.save() {
                    Ok(()) => "개인 보관함에 저장됨".into(),
                    Err(e) => {
                        self.films.pop();
                        e
                    }
                };
            }
        });
        if !self.note.is_empty() {
            ui.label(sub(&self.note));
        }
    }
}
impl Block {
    fn from(p: &Project, steps: &[Step], name: &str) -> Result<Self, String> {
        if steps.is_empty() || name.trim().is_empty() {
            return Err("공정을 선택하고 묶음 이름을 입력하세요".into());
        }
        let mut steps = steps.to_vec();
        let mut ids = BTreeMap::new();
        let mut masks = vec![];
        for s in &mut steps {
            if s.mask >= 0 {
                s.mask = *ids.entry(s.mask).or_insert_with(|| {
                    masks.push(p.masks[s.mask as usize].clone());
                    masks.len() as i32 - 1
                });
            }
        }
        Ok(Self {
            name: name.trim().to_owned(),
            steps,
            masks,
            films: p.materials.clone(),
            grid: p.die.clone(),
        })
    }
    fn insert(&self, p: &Project, at: usize) -> Result<Project, String> {
        let mut q = p.clone();
        if at > p.steps.len() || self.steps.is_empty() {
            return Err("삽입 위치를 확인하세요".into());
        }
        if !self.masks.is_empty()
            && (self.grid.unit != q.die.unit || self.grid.origin != q.die.origin)
        {
            return Err("마스크의 도면 격자와 원점을 일치시킨 뒤 불러오세요".into());
        }
        self.films.validate()?;
        let mut mat = |id: u8| -> Result<u8, String> {
            if (id as usize) < MAT.len() {
                return Ok(id);
            }
            let film = self
                .films
                .0
                .get(id as usize - MAT.len())
                .ok_or("사용자 재료 없음")?;
            if let Some(i) = q.materials.find(&film.name) {
                if q.materials.0.get(i.wrapping_sub(MAT.len())) != Some(film) {
                    return Err(format!("{} 이름이 같고 설정이 다릅니다", film.name));
                }
                Ok(i as u8)
            } else {
                if q.materials.len() >= MATERIAL_CAP {
                    return Err("사용자 재료 12개 한도".into());
                }
                q.materials.0.push(film.clone());
                Ok((q.materials.len() - 1) as u8)
            }
        };
        let mut steps = self.steps.clone();
        for s in &mut steps {
            if s.mask >= 0 {
                if s.mask as usize >= self.masks.len() {
                    return Err("마스크 없음".into());
                }
                s.mask += p.masks.len() as i32;
            }
            s.mat = mat(s.mat)?;
            for k in [
                "seedMat",
                "stopMat",
                "followMat",
                "secondMat",
                "barrierMat",
                "referenceMat",
                "extraSeed",
            ] {
                if let Some(m) = s.params.get_mut(k) {
                    *m = mat(*m as u8)? as f32;
                }
            }
            for film in s.films.iter_mut().chain(&mut s.cap) {
                film.mat = mat(film.mat)?;
            }
            for (m, r) in std::mem::take(&mut s.ratios) {
                s.ratios.insert(mat(m)?, r);
            }
            for (m, r) in std::mem::take(&mut s.rates) {
                s.rates.insert(
                    mat(m.parse().map_err(|_| "재료 번호 오류")?)?.to_string(),
                    r,
                );
            }
            let mut goals = targets::read(s);
            for g in &mut goals {
                g.mat = mat(g.mat)?;
            }
            targets::write(s, goals);
            s.extra
                .insert("nativeGroup".into(), self.name.clone().into());
        }
        for m in &self.masks {
            let mut m = m.clone();
            if q.masks.iter().any(|a| a.name == m.name) {
                m.name = format!("{} · {}", m.name, q.masks.len() + 1);
            }
            q.masks.push(m);
        }
        q.steps.splice(at..at, steps);
        q.validate()?;
        Ok(q)
    }
}
impl Studio {
    pub(super) fn library_panel(&mut self, ui: &mut Ui, steps: &[Step]) {
        let lib = &mut self.library;
        ui.collapsing(
            "개인 보관함 · 프로젝트 간 공정 재사용",
            |ui| {
                if lib.note.starts_with("라이브러리 읽기") {
                    ui.label(&lib.note);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut lib.name)
                            .hint_text("새 묶음 이름")
                            .char_limit(24)
                            .desired_width(160.),
                    );
                    if ui.button("선택 단계와 마스크 저장").clicked() {
                        lib.note = match Block::from(&self.p, steps, &lib.name) {
                            Err(e) => e,
                            Ok(b) if lib.blocks.iter().any(|a| a.name == b.name) => {
                                "이미 있는 묶음입니다".into()
                            }
                            Ok(b) => {
                                lib.blocks.push(b);
                                match lib.save() {
                                    Ok(()) => {
                                        lib.name.clear();
                                        "저장 완료".into()
                                    }
                                    Err(e) => {
                                        lib.blocks.pop();
                                        e
                                    }
                                }
                            }
                        };
                    }
                });
                ui.label(sub(
                    "현재 단계 뒤에 삽입합니다. 동일 이름의 연결 변수는 공유됩니다.",
                ));
                for b in &lib.blocks {
                    if ui
                        .button(format!(
                            "+ {}    {}단계 · 마스크 {}개",
                            b.name,
                            b.steps.len(),
                            b.masks.len()
                        ))
                        .clicked()
                    {
                        match b.insert(&self.p, self.index + 1) {
                            Ok(q) => {
                                self.batch.table = Some(q);
                                self.batch.show_result = false;
                                lib.note.clear();
                            }
                            Err(e) => lib.note = e,
                        }
                    }
                }
                ui.label(sub(&lib.note));
            },
        );
    }
}
#[test]
fn library_remaps_custom_materials_and_mask_references() {
    let mut p: Project = serde_json::from_str(include_str!("../examples/Target-DOE.json")).unwrap();
    p.materials.0.push(Material {
        name: "ZrO2".into(),
        ..Default::default()
    });
    p.steps[3].mat = 20;
    let b = Block::from(&p, &p.steps[2..4], "도막").unwrap();
    p.materials.0[0].name = "Ru".into();
    let q = b.insert(&p, 4).unwrap();
    assert_eq!(q.steps[5].mat, 21);
    assert_eq!(q.steps[5].mask, 1);
    assert_eq!(q.materials.name(21), "ZrO2");
    assert_eq!(p.masks.len(), 1);
}
