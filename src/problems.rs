//! Error reports, one text file each, for the "Erros" tab. Files, because a job may fail without the window.
use crate::queue::data_dir;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const KEEP: usize = 100;

#[derive(Clone)]
pub struct Problem {
    /// Time and what was being done.
    pub title: String,
    pub cause: String,
    pub full: String,
}

fn dir() -> PathBuf {
    data_dir().join("erros")
}

fn files() -> Vec<PathBuf> {
    let mut f: Vec<PathBuf> = fs::read_dir(dir()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "txt")).collect();
    f.sort();
    f
}

/// Writes a report. `text` is the cause, then an empty line, then everything else that is known.
pub fn save(doing: &str, text: &str) {
    let now = Command::new("date").arg("+%d/%m/%Y %H:%M:%S").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let (cause, detail) = text.split_once("\n\n").unwrap_or((text, ""));
    let memory = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let memory: Vec<&str> = memory.lines().filter(|l| ["MemTotal", "MemAvailable", "SwapFree"].iter().any(|k| l.starts_with(k))).collect();
    let id = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let report = format!("{now}  {}\n{}\n\n{detail}\n\nMEMÓRIA DO COMPUTADOR\n{}\n", doing.replace('\n', " "), cause.trim(), memory.join("\n"));
    let _ = fs::create_dir_all(dir()).and_then(|_| fs::write(dir().join(format!("{id}.txt")), report));
    let old = files();
    old.iter().take(old.len().saturating_sub(KEEP)).for_each(|f| drop(fs::remove_file(f)));
}

/// Newest first.
pub fn load() -> Vec<Problem> {
    files()
        .iter()
        .rev()
        .filter_map(|f| {
            let full = fs::read_to_string(f).ok()?;
            let (head, _) = full.split_once("\n\n")?;
            let (title, cause) = head.split_once('\n').unwrap_or((head, ""));
            Some(Problem { title: title.into(), cause: cause.into(), full: full.clone() })
        })
        .collect()
}

pub fn clear() {
    files().iter().for_each(|f| drop(fs::remove_file(f)));
}

/// What an exit code of a shell command means.
pub fn exit_text(status: std::process::ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    // A shell reports a signal as 128 + its number, but FFmpeg uses codes of its own in that range.
    let signal = status.signal().or(status.code().map(|c| c - 128).filter(|s| [6, 9, 11, 15].contains(s)));
    match signal {
        // systemd ends the rest of the conversion with 15 after the kernel has killed one program with 9.
        Some(s @ (9 | 15)) => format!("encerrado pelo sistema (sinal {s}). Quase sempre é falta de memória: o limite fica em Jobs."),
        Some(11) => "um programa ou plugin quebrou (sinal 11, acesso inválido à memória).".into(),
        Some(6) => "um programa ou plugin abortou (sinal 6).".into(),
        Some(s) => format!("encerrado pelo sinal {s}."),
        None if status.code() == Some(127) => "programa não encontrado (código 127).".into(),
        None => format!("código de saída {}.", status.code().unwrap_or(-1)),
    }
}

/// The lines that name the cause. FFmpeg marks its own ones; the first is the cause, later ones follow from it.
pub fn cause(log: &str) -> String {
    let marked = |l: &&str| l.contains("[error]") || l.contains("[fatal]");
    let other = |l: &&str| !l.contains("[info]") && !l.contains("[warning]") && ["rror", "ailed", "not found"].iter().any(|b| l.contains(b));
    // vspipe comes first in the pipe: if it failed, FFmpeg only complains about missing input.
    let mut lines: Vec<&str> = log.lines().filter(|l| !l.contains("[error]") && !l.contains("[fatal]")).filter(other).take(2).collect();
    if lines.is_empty() {
        let all: Vec<&str> = log.lines().collect();
        if let Some(first) = all.iter().position(|l| marked(&l)) {
            // The reason is often a warning right before: "YUV422P not supported", then "No capable devices found".
            let from = if first > 0 && all[first - 1].contains("[warning]") { first - 1 } else { first };
            lines = all[from..].iter().copied().filter(|l| marked(&l) || l.contains("[warning]")).take(2).collect();
        }
    }
    lines.join("\n")
}

pub fn cause_or_first(log: &str) -> String {
    let c = cause(log);
    if c.is_empty() { log.lines().next().unwrap_or("sem mensagem").into() } else { c }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_failure_is_the_cause() {
        let ffmpeg = "[info] Stream #0\n[libkvazaar @ 0x1] [error] Video dimensions are not a multiple of 8 (320x246).\n[vost @ 0x2] [error] Task finished with error\n[fatal] Conversion failed!";
        assert!(cause(ffmpeg).starts_with("[libkvazaar @ 0x1] [error] Video dimensions"));
        let nvenc = "[info] x\n[hevc_nvenc] [warning] YUV422P not supported\n[hevc_nvenc] [fatal] No capable devices found\n[error] y";
        assert_eq!(cause(nvenc).lines().count(), 2);
        assert!(cause(nvenc).contains("YUV422P"));
        let script = "Script evaluation failed:\nRuntimeError: QTGMC: bad\n[in#0] [error] Header too large.";
        assert_eq!(cause(script), "Script evaluation failed:\nRuntimeError: QTGMC: bad");
        let s = std::process::Command::new("bash").args(["-c", "exit 137"]).status().unwrap();
        assert!(exit_text(s).contains("falta de memória"));
        let s = std::process::Command::new("bash").args(["-c", "exit 187"]).status().unwrap();
        assert_eq!(exit_text(s), "código de saída 187.");
    }
}
