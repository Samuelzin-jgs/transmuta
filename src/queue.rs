//! The queue of our own engine: one folder per job. A separate process works through it,
//! so a conversion goes on without the window.
//!
//! In a job's folder: `job.json` (never changes), `ir` (may run), `parar` (was stopped),
//! `estado` (one state per step, written by the runner), `pid`, `progresso`, `log`.
use crate::engine::{Msg, Out, Res};
use crate::model::*;
use crate::problems;
use serde_json::Value;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct Step {
    pub kind: String,
    pub command: String,
}

pub fn data_dir() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join(".local/share/transmuta")
}

fn root() -> PathBuf {
    data_dir().join("fila")
}

pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// VapourSynth with its plugins: next to the program in a release, else where `instalar.sh` puts it.
pub fn runtime() -> PathBuf {
    let exe = std::env::current_exe().and_then(|e| e.canonicalize()).unwrap_or_default();
    let here = exe.parent().unwrap_or(Path::new(""));
    // The second is a macOS application.
    [here.join("runtime"), here.join("../Resources/runtime")].into_iter().find(|r| r.is_dir()).unwrap_or_else(|| data_dir().join("runtime"))
}

/// Python's name in the runtime. It is on the PATH of `tool`.
pub const PYTHON: &str = if cfg!(windows) { "python" } else { "python3.14" };

/// A program of the package or, without one there, of the system.
pub fn tool(name: impl AsRef<OsStr>) -> Command {
    let own = [runtime(), runtime().join("bin")];
    let system = std::env::var_os("PATH").unwrap_or_default();
    let mut c = Command::new(name);
    c.env("PATH", std::env::join_paths(own.into_iter().chain(std::env::split_paths(&system))).unwrap_or(system.clone()));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    c
}

/// Runs a line of shell. Windows has none, so BusyBox is in the package.
pub fn shell(line: &str) -> Command {
    let mut c = tool(if cfg!(windows) { "busybox" } else { "bash" });
    c.args(if cfg!(windows) { &["bash", "-c"][..] } else { &["-c"] }).arg(line);
    c
}

/// The same command with a lower priority and, on Linux with systemd, a memory limit of its own (percent of the
/// machine), so that when memory runs out the system ends the conversion and not the window or other programs.
#[cfg(unix)]
pub fn boxed(memory: i64, nice: i64, command: Command) -> Command {
    use std::os::unix::process::CommandExt;
    static SCOPES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let scopes = *SCOPES.get_or_init(|| {
        Command::new("systemd-run").args(["--user", "--scope", "-q", "true"]).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    });
    let mut c = tool(if scopes { "systemd-run" } else { "nice" });
    if scopes {
        c.args(["--user", "--scope", "-q", "-p", &format!("MemoryMax={memory}%"), "-p", "MemorySwapMax=0", "nice"]);
    }
    c.args(["-n", &nice.to_string()]).arg(command.get_program()).args(command.get_args());
    // A group of its own, to end all of it at once.
    c.process_group(0);
    c
}

#[cfg(windows)]
pub fn boxed(_memory: i64, nice: i64, mut command: Command) -> Command {
    // Without a window, and below the normal priority.
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000 | if nice > 0 { 0x4000 } else { 0 });
    command
}

pub fn new_dir() -> Res<PathBuf> {
    let id = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let dir = root().join(id.to_string());
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap_or_default()
}

fn dirs() -> Vec<PathBuf> {
    let mut d: Vec<PathBuf> = fs::read_dir(root()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("job.json").is_file()).collect();
    d.sort();
    d
}

fn lock() -> Res<File> {
    fs::create_dir_all(root()).map_err(|e| e.to_string())?;
    File::create(root().join("trava")).map_err(|e| e.to_string())
}

pub fn runs() -> Vec<Run> {
    // A runner that was killed leaves "STARTED" behind; the lock tells whether it still lives.
    let alive = lock().is_ok_and(|l| l.try_lock().is_err());
    dirs()
        .iter()
        .filter_map(|dir| {
            let job: Value = serde_json::from_str(&read(dir, "job.json")).ok()?;
            let states = read(dir, "estado");
            let mut states = states.lines();
            let jobs: Vec<Job> = job["steps"]
                .as_array()?
                .iter()
                .map(|s| {
                    let state = match states.next() {
                        Some("STARTED") if !alive => "ABORTED",
                        Some(s) => s,
                        None => "WAITING",
                    };
                    Job { kind: text(&s["kind"]), state: state.into(), command: text(&s["command"]) }
                })
                .collect();
            let state = if jobs.iter().all(|j| j.state == "FINISHED") { "FINISHED" } else { jobs.iter().map(|j| j.state.as_str()).find(|s| !matches!(*s, "FINISHED")).unwrap_or("WAITING") };
            Some(Run { id: dir.file_name()?.to_string_lossy().into(), state: state.into(), output: text(&job["output"]), jobs })
        })
        .collect()
}

/// "start", "stop" or "remove" for one job.
pub fn act(action: &str, id: &str) -> Res<()> {
    let dir = root().join(id);
    let err = |e: std::io::Error| e.to_string();
    let active = runs().iter().any(|r| r.id == id && r.active());
    match action {
        "start" => {
            fs::write(dir.join("ir"), "").map_err(err)?;
            let mut me = std::env::current_exe().map_err(err)?;
            // An AppImage is gone with its window, so the queue opens it again.
            if let (Some(dir), Some(image)) = (std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE"))
                && me.starts_with(dir)
            {
                me = image.into();
            }
            let mut queue = Command::new(me);
            queue.arg("--fila");
            // In a scope of its own too: what ends the window must not end the queue.
            let mut child = boxed(40, 0, queue).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(err)?;
            std::thread::spawn(move || child.wait());
        }
        "stop" | "remove" => {
            fs::write(dir.join("parar"), "").map_err(err)?;
            if active {
                kill(&dir);
            }
            if action == "remove" {
                // The runner still writes here until its commands are gone.
                for _ in 0..50 {
                    if !runs().iter().any(|r| r.id == id && r.active()) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                fs::remove_dir_all(&dir).map_err(err)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn kill(dir: &Path) {
    let pid = read(dir, "pid");
    // All of it: VapourSynth and ffmpeg together. Not asked politely: ffmpeg may go on reading for minutes.
    if pid.parse::<u32>().is_ok_and(|p| p > 1) {
        let mut c = if cfg!(windows) { tool("taskkill") } else { tool("kill") };
        let group = format!("-{pid}");
        let _ = c.args(if cfg!(windows) { ["/F", "/T", "/PID", &pid] } else { ["-s", "KILL", "--", &group] }).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

/// The process behind `transmuta --fila`: runs what may run, one job at a time, and ends.
pub fn work() -> Res<()> {
    let lock = lock()?;
    // The runner before us may be about to end.
    let mut tries = 0;
    while lock.try_lock().is_err() {
        tries += 1;
        if tries > 20 {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    while let Some(dir) = dirs().into_iter().find(|d| d.join("ir").exists() && !d.join("estado").exists() && !d.join("parar").exists()) {
        run(&dir)?;
    }
    Ok(())
}

fn run(dir: &Path) -> Res<()> {
    let err = |e: std::io::Error| e.to_string();
    let job: Value = serde_json::from_str(&read(dir, "job.json")).map_err(|e| e.to_string())?;
    let mut states: Vec<&str> = vec![];
    for step in job["steps"].as_array().into_iter().flatten() {
        states.push("STARTED");
        // Not in place: the window may read at any moment.
        let save = |states: &[&str]| fs::write(dir.join("estado.novo"), states.join("\n")).and_then(|_| fs::rename(dir.join("estado.novo"), dir.join("estado")));
        save(&states).map_err(err)?;
        let log = File::options().create(true).append(true).open(dir.join("log")).map_err(err)?;
        let line = shell(&format!("set -o pipefail; {}", text(&step["command"])));
        let child = boxed(job["memory"].as_i64().unwrap_or(40), job["nice"].as_i64().unwrap_or(10), line)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(err)?)
            .stderr(log)
            .spawn();
        let ended;
        let ok = match child {
            Ok(mut c) => {
                fs::write(dir.join("pid"), c.id().to_string()).map_err(err)?;
                if dir.join("parar").exists() {
                    kill(dir);
                }
                let status = c.wait().map_err(err)?;
                ended = problems::exit_text(status);
                status.success()
            }
            Err(e) => {
                ended = format!("the step did not start: {e}");
                false
            }
        };
        let _ = fs::remove_file(dir.join("pid"));
        *states.last_mut().unwrap() = if ok { "FINISHED" } else if dir.join("parar").exists() { "STOPPED" } else { "CRASHED" };
        if states.last() == Some(&"CRASHED") {
            let log = read(dir, "log");
            let mut cause = problems::cause(&log);
            if cause.is_empty() || ended.contains("signal") {
                cause = format!("{ended}\n{cause}").trim().into();
            }
            let script: String = read(dir, "script.vpy").lines().enumerate().map(|(i, l)| format!("{:>4}  {l}\n", i + 1)).collect();
            let lines: Vec<&str> = log.lines().collect();
            let detail = format!(
                "OUTPUT\n{}\n\nSTEP \"{}\"\nHow it ended: {ended}\n\nCOMMAND\n{}\n\nFULL LOG\n{}\n\nVAPOURSYNTH SCRIPT\n{}",
                text(&job["output"]),
                text(&step["kind"]),
                text(&step["command"]),
                lines[lines.len().saturating_sub(2000)..].join("\n"),
                if script.is_empty() { "(not used)" } else { &script },
            );
            problems::save("Conversion", &format!("{cause}\n\n{detail}"));
            fs::write(dir.join("causa"), cause).map_err(err)?;
        }
        save(&states).map_err(err)?;
        if !ok {
            let _ = fs::remove_file(text(&job["part"]));
            break;
        }
    }
    Ok(())
}

/// Value of the last `key=` line in FFmpeg's progress report.
fn last(report: &str, key: &str) -> f32 {
    report.lines().rev().find_map(|l| l.strip_prefix(key)).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
}

pub fn watch(out: Out) {
    let mut before: Vec<Run> = runs();
    loop {
        let now = runs();
        out.send(Msg::Jobs(now.clone()));
        for r in &now {
            let dir = root().join(&r.id);
            if r.active() {
                let report = read(&dir, "progresso");
                let job: Value = serde_json::from_str(&read(&dir, "job.json")).unwrap_or_default();
                let (frames, frame, fps) = (job["frames"].as_f64().unwrap_or(0.0) as f32, last(&report, "frame="), last(&report, "fps="));
                // Two passes count as one long conversion.
                let passes = || r.jobs.iter().filter(|j| j.kind != "rename");
                let done = passes().filter(|j| j.state == "FINISHED").count() as f32 * frames + frame;
                let total = passes().count() as f32 * frames;
                let left = if fps > 0.0 { ((total - done) / fps).max(0.0) as u32 } else { 0 };
                let app = r.jobs.iter().find(|j| j.state == "STARTED").map(|j| j.kind.clone()).unwrap_or_default();
                let rest = if fps > 0.0 { format!("{}:{:02}:{:02}", left / 3600, left / 60 % 60, left % 60) } else { String::new() };
                out.send(Msg::Progress { percent: (done / total.max(1.0) * 100.0).min(100.0), fps, rest, app });
            }
            if r.state == "CRASHED" && before.iter().any(|o| o.id == r.id && o.state != r.state) {
                let log = read(&dir, "log");
                out.send(Msg::Log(log.lines().filter(|l| !l.trim().is_empty()).map(Into::into).collect()));
                out.send(Msg::Notice { error: true, text: format!("The conversion failed: {}", read(&dir, "causa")) });
            }
        }
        before = now;
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_survives_a_shell() {
        let nasty = "a'b $(x) \"c\" \\ ;&.mkv";
        let out = shell(&format!("printf %s {}", quote(nasty))).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), nasty);
        assert_eq!(last("frame=1\nfps=2\nframe=30\nfps= 12.5\n", "fps="), 12.5);
    }
}
