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
    serde_json::to_writer(&mut file, p).map_err(|e| e.to_string())?;
    file.flush()
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    file.persist(dest).map_err(|e| e.to_string())?;
    Ok(())
}
