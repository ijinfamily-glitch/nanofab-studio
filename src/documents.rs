use super::*;
use std::{fs, io::Write, path::Path};

#[derive(Default)]
pub(super) struct Documents {
    pub recent: Vec<PathBuf>,
    // Keep the original bytes to detect external changes before a quick save.
    pub current: Option<(PathBuf, Vec<u8>)>,
}

fn recent_path() -> Option<PathBuf> {
    Some(crate::recovery::path()?.with_file_name("recent.json"))
}

fn list(path: &Path) -> Vec<PathBuf> {
    if !path.metadata().is_ok_and(|m| m.len() <= 128 * 1024) {
        return vec![];
    }
    let mut files: Vec<PathBuf> = fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    files.truncate(8);
    files
}

fn remember(files: &mut Vec<PathBuf>, path: PathBuf) {
    files.retain(|p| p != &path);
    files.insert(0, path);
    files.truncate(8);
}

fn unchanged(path: &Path, data: &[u8]) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.len() == data.len() as u64)
        && fs::read(path).is_ok_and(|b| b == data)
}

pub(super) fn read_project(path: &Path) -> Result<(Project, Option<Vec<u8>>), String> {
    if path.metadata().map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024 {
        return Err("16 MiB 이하 JSON만 열 수 있습니다".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut p: Project = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let original = p
        .extra
        .get("nativeId")
        .and_then(|v| v.as_u64())
        .map(|_| bytes);
    p.extra.remove("editorIndex");
    crate::recovery::identify_file(&mut p, path);
    p.validate()?;
    Ok((p, original))
}
pub(super) fn write_project(path: &Path, project: &Project) -> Result<Vec<u8>, String> {
    let data = serde_json::to_vec(project).map_err(|e| e.to_string())?;
    if data.len() > 16 * 1024 * 1024 {
        return Err("프로젝트 파일 한도 16 MiB 초과".into());
    }
    let mut f = tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))
        .map_err(|e| e.to_string())?;
    f.write_all(&data).map_err(|e| e.to_string())?;
    f.as_file().sync_all().map_err(|e| e.to_string())?;
    f.persist(path).map_err(|e| e.to_string())?;
    Ok(data)
}
impl Documents {
    pub fn load() -> Self {
        Self {
            recent: recent_path().map_or_else(Vec::new, |p| list(&p)),
            current: None,
        }
    }
    pub fn opened(&mut self, path: PathBuf, original: Option<Vec<u8>>) {
        let path = path.canonicalize().unwrap_or(path);
        self.current = original.map(|bytes| (path.clone(), bytes));
        remember(&mut self.recent, path);
        self.persist();
    }
    fn persist(&self) {
        let Some(path) = recent_path() else { return };
        let Some(parent) = path.parent() else { return };
        if fs::create_dir_all(parent).is_err() {
            return;
        }
        let Ok(mut f) = tempfile::NamedTempFile::new_in(parent) else {
            return;
        };
        if serde_json::to_writer(&mut f, &self.recent).is_ok() && f.flush().is_ok() {
            let _ = f.persist(path);
        }
    }
}
impl Studio {
    pub(super) fn recent_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("최근 프로젝트", |ui| {
            if self.docs.recent.is_empty() {
                ui.label(sub("아직 연 파일이 없습니다."));
                return;
            }
            for path in self.docs.recent.clone() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if ui
                    .button(&*name)
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    ui.close_menu();
                    self.open(path);
                    return;
                }
            }
            ui.separator();
            if ui.button("목록만 지우기").clicked() {
                self.docs.recent.clear();
                self.docs.persist();
                ui.close_menu();
            }
        });
    }
    pub(super) fn save(&mut self) -> bool {
        self.save_as(false)
    }
    pub(super) fn save_as(&mut self, force: bool) -> bool {
        if let Err(e) = self.p.validate() {
            self.message(Err(e));
            return false;
        }
        let mut target = None;
        let mut conflict = false;
        if let Some((path, data)) = self.docs.current.as_ref().filter(|_| !force) {
            if unchanged(path, data) {
                target = Some(path.clone());
            } else {
                conflict = true;
            }
        }
        let path = if let Some(p) = target {
            p
        } else {
            let Some(mut p) = dialog(
                Some(if conflict {
                    "NanoFab-copy.json"
                } else {
                    "NanoFab.json"
                }),
                "json",
            ) else {
                if conflict {
                    self.message(Ok(
                        "원본이 변경되거나 이동되어 빠른 저장을 중단했습니다".into()
                    ));
                }
                return false;
            };
            if p.extension().is_none() {
                let candidate = p.with_extension("json");
                if !p.exists() && !candidate.exists() {
                    p = candidate;
                }
            }
            p
        };
        match write_project(&path, &self.p) {
            Ok(bytes) => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                self.docs.opened(path, Some(bytes));
                self.saved = self.p.clone();
                self.recovered = false;
                self.backup = None;
                self.message(
                    crate::recovery::snapshot(&self.p)
                        .map(|_| {
                            if conflict {
                                format!("다른 이름으로 저장 완료 · {name}")
                            } else {
                                format!("저장 완료 · {name}")
                            }
                        })
                        .map_err(|e| format!("저장 완료 · 이전 버전 보관 실패 {e}")),
                );
                true
            }
            Err(e) => {
                self.message(Err(e));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recents_are_bounded_unique_and_local() {
        let mut files = vec![];
        for i in 0..10 {
            remember(&mut files, format!("/data/{i}.json").into());
        }
        remember(&mut files, "/data/3.json".into());
        assert_eq!(files.len(), 8);
        assert_eq!(files[0], Path::new("/data/3.json"));
        assert_eq!(files[1], Path::new("/data/9.json"));
        assert_eq!(files.iter().filter(|f| f.ends_with("3.json")).count(), 1);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("list.json");
        fs::write(&p, serde_json::to_vec(&files).unwrap()).unwrap();
        assert_eq!(list(&p), files);
    }
    #[test]
    fn quick_save_rejects_modified_or_missing_original() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("test.json");
        fs::write(&p, b"123").unwrap();
        assert!(unchanged(&p, b"123"));
        fs::write(&p, b"456").unwrap();
        assert!(!unchanged(&p, b"123"));
        fs::remove_file(&p).unwrap();
        assert!(!unchanged(&p, b"123"));
    }
}
