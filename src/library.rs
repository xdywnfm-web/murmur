use anyhow::{bail, Context, Result};
use std::fs;
use std::path::PathBuf;

use crate::transcript::Transcript;

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn check_id(id: &str) -> Result<()> {
    if id.is_empty() || id.contains(['/', '\\', ':', '.']) {
        bail!("Некорректный id записи");
    }
    Ok(())
}

pub fn dir() -> PathBuf {
    crate::paths::library_dir()
}

pub fn save(transcript: &Transcript) -> Result<()> {
    crate::paths::ensure_dirs()?;
    check_id(&transcript.id)?;
    let path = dir().join(format!("{}.json", transcript.id));
    let json = serde_json::to_string_pretty(transcript)?;
    fs::write(path, json)?;
    Ok(())
}

pub fn list() -> Result<Vec<Transcript>> {
    crate::paths::ensure_dirs()?;
    let mut items = Vec::new();
    for entry in fs::read_dir(dir())? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut transcript) = serde_json::from_str::<Transcript>(&raw) else {
            continue;
        };
        if transcript.id.is_empty() {
            transcript.id = path
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_string();
        }
        items.push(transcript);
    }
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(items)
}

pub fn load(id: &str) -> Result<Transcript> {
    check_id(id)?;
    let path = dir().join(format!("{id}.json"));
    let raw = fs::read_to_string(&path)
        .with_context(|| format!("Запись не найдена: {}", path.display()))?;
    let mut transcript: Transcript = serde_json::from_str(&raw)?;
    if transcript.id.is_empty() {
        transcript.id = id.to_string();
    }
    Ok(transcript)
}

pub fn delete(id: &str) -> Result<()> {
    check_id(id)?;
    let path = dir().join(format!("{id}.json"));
    fs::remove_file(&path)
        .with_context(|| format!("Не удалось удалить запись: {}", path.display()))?;
    crate::media::remove_playback(id);
    Ok(())
}

pub fn rename(id: &str, title: &str) -> Result<()> {
    let mut transcript = load(id)?;
    transcript.title = title.to_string();
    save(&transcript)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal() {
        assert!(check_id("..\\secret").is_err());
        assert!(check_id("a/b").is_err());
        assert!(check_id("").is_err());
        assert!(check_id("0b8a3c4e-1111-2222-3333-444455556666").is_ok());
    }
}
