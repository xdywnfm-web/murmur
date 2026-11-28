use anyhow::{Context, Result};
use std::collections::HashSet;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, OnceLock};

static CHILDREN: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();

fn children() -> &'static Mutex<HashSet<u32>> {
    CHILDREN.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn register(pid: u32) {
    if let Ok(mut set) = children().lock() {
        set.insert(pid);
    }
}

pub fn unregister(pid: u32) {
    if let Ok(mut set) = children().lock() {
        set.remove(&pid);
    }
}

/// Runs a short-lived tool (ffmpeg/ffprobe) and makes sure its PID is known
/// while it runs, so an app exit can kill it.
pub fn output(mut command: Command) -> Result<Output> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = command.spawn().context("Не удалось запустить процесс")?;
    let pid = child.id();
    register(pid);
    let result = child.wait_with_output();
    unregister(pid);
    result.context("Процесс завершился с ошибкой")
}

/// Spawns a long-running tool and keeps its PID registered.
pub fn spawn(mut command: Command) -> Result<Child> {
    let child = command.spawn().context("Не удалось запустить процесс")?;
    register(child.id());
    Ok(child)
}

/// Kills every registered child and its process tree.
pub fn kill_all() {
    let pids: Vec<u32> = children()
        .lock()
        .map(|set| set.iter().copied().collect())
        .unwrap_or_default();

    for pid in pids {
        kill_tree(pid);
    }

    if let Ok(mut set) = children().lock() {
        set.clear();
    }
}

#[cfg(windows)]
fn kill_tree(pid: u32) {
    let mut command = Command::new("taskkill");
    command
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::paths::hide_console(&mut command);
    let _ = command.status();
}

#[cfg(not(windows))]
fn kill_tree(pid: u32) {
    let _ = Command::new("kill")
        .args(["-9", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn kills_registered_child() {
        let mut command = Command::new("ping");
        command.args(["-n", "30", "127.0.0.1"]);
        let mut child = spawn(command).expect("spawn ping");
        kill_all();
        std::thread::sleep(Duration::from_millis(700));
        let status = child.wait().expect("wait for ping");
        assert!(!status.success(), "ping should have been killed");
    }
}
