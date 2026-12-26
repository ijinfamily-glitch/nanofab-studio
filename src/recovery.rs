use crate::model::Project;
use std::{io::Write, path::PathBuf};
pub fn path() -> Option<PathBuf> {
    let dir = std::env::var_os(if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_STATE_HOME"
    })
    .map(PathBuf::from)
    .or_else(|| std::env::var_os("HOME").map(|s| PathBuf::from(s).join(".local/state")))?;
    Some(dir.join("NanoFabStudio").join("recovery.json"))
}
pub fn write(p: &Project) -> Result<(), String> {
    p.validate()?;
    let dest = path().ok_or("복구 폴더를 찾지 못했습니다")?;
    let dir = dest.parent().unwrap();
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(p).map_err(|e| e.to_string())?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("자동 저장 크기 한도 16 MiB 초과".into());
    }
    archive(p, &bytes, &dest)?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    file.flush()
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    file.persist(dest).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn identify(p: &mut Project) {
    if p.extra.get("nativeId").and_then(|a| a.as_u64()).is_none() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        p.extra.insert("nativeId".into(), stamp.into());
    }
}
// Older files have no persistent project id until they are explicitly saved.
pub fn identify_file(p: &mut Project, file: &std::path::Path) {
    if p.extra.get("nativeId").and_then(|a| a.as_u64()).is_none() {
        let path = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
        let id = path
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .fold(0xcbf29ce484222325_u64, |h, &b| {
                (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
        p.extra.insert("nativeId".into(), id.into());
    }
}
pub fn snapshot(p: &Project) -> Result<(), String> {
    let dest = path().ok_or("복구 폴더를 찾지 못했습니다")?;
    archive(p, &serde_json::to_vec(p).map_err(|e| e.to_string())?, &dest)
}
pub fn previous(p: &Project) -> Vec<PathBuf> {
    let Some(base) = path() else { return vec![] };
    versions(p, &base)
}
fn versions(p: &Project, base: &std::path::Path) -> Vec<PathBuf> {
    let Some(id) = p.extra.get("nativeId").and_then(|a| a.as_u64()) else {
        return vec![];
    };

    let dir = base.with_file_name("versions").join(id.to_string());
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|f| {
            f.extension().is_some_and(|x| x == "json")
                && f.file_stem()
                    .is_some_and(|s| s.to_string_lossy().parse::<u128>().is_ok())
        })
        .collect();
    files.sort_unstable_by(|a, b| b.cmp(a));
    files
}
fn archive(p: &Project, bytes: &[u8], base: &std::path::Path) -> Result<(), String> {
    let Some(id) = p.extra.get("nativeId").and_then(|a| a.as_u64()) else {
        return Ok(());
    };
    let dir = base.with_file_name("versions").join(id.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if versions(p, base)
        .first()
        .and_then(|f| std::fs::read(f).ok())
        .as_deref()
        == Some(bytes)
    {
        return Ok(());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut f = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    f.write_all(bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    f.persist_noclobber(dir.join(format!("{stamp}.json")))
        .map_err(|e| e.to_string())?;
    for old in versions(p, base).into_iter().skip(12) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}
pub fn is_backup(file: &std::path::Path) -> bool {
    path().is_some_and(|p| p == file || file.starts_with(p.with_file_name("versions")))
}

#[test]
fn version_history_is_per_file_and_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("recovery.json");
    let mut p = crate::model::example(0);
    let mut other = p.clone();
    identify_file(&mut p, &dir.path().join("a.json"));
    identify_file(&mut other, &dir.path().join("b.json"));
    for i in 0..15 {
        let data = format!("[{i}]");
        archive(&p, data.as_bytes(), &base).unwrap();
    }
    archive(&p, b"[14]", &base).unwrap();
    let history = versions(&p, &base);
    assert_eq!(history.len(), 12);
    assert_eq!(std::fs::read(&history[0]).unwrap(), b"[14]");
    assert_eq!(std::fs::read(&history[11]).unwrap(), b"[3]");
    assert!(versions(&other, &base).is_empty());
}
