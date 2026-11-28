use std::path::{Path, PathBuf};
use std::process::Command;

pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Murmur")
}

pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}

pub fn tools_dir() -> PathBuf {
    data_dir().join("tools")
}

pub fn temp_dir() -> PathBuf {
    data_dir().join("temp")
}

pub fn library_dir() -> PathBuf {
    data_dir().join("library")
}

pub fn media_dir() -> PathBuf {
    data_dir().join("media")
}

pub fn ensure_dirs() -> anyhow::Result<()> {
    for dir in [
        data_dir(),
        models_dir(),
        tools_dir(),
        temp_dir(),
        library_dir(),
        media_dir(),
    ] {
        std::fs::create_dir_all(&dir)?;
    }
    Ok(())
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn whisper_cli() -> Option<PathBuf> {
    let candidates = [
        tools_dir().join("whisper").join("whisper-cli.exe"),
        exe_dir().join("whisper-cli.exe"),
        exe_dir().join("bin").join("whisper-cli.exe"),
    ];
    for path in candidates {
        if path.is_file() {
            return Some(path);
        }
    }
    find_recursive(&tools_dir().join("whisper"), "whisper-cli.exe")
}

pub fn ffmpeg() -> PathBuf {
    bundled_tool("ffmpeg.exe").unwrap_or_else(|| PathBuf::from("ffmpeg"))
}

pub fn ffprobe() -> PathBuf {
    bundled_tool("ffprobe.exe").unwrap_or_else(|| PathBuf::from("ffprobe"))
}

fn bundled_tool(name: &str) -> Option<PathBuf> {
    let candidates = [
        exe_dir().join(name),
        exe_dir().join("bin").join(name),
        tools_dir().join("ffmpeg").join("bin").join(name),
        tools_dir().join("ffmpeg").join(name),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

pub fn find_recursive(dir: &Path, name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(path);
        }
        if path.is_dir() {
            if let Some(found) = find_recursive(&path, name) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(windows)]
pub fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn hide_console(_cmd: &mut Command) {}
