//! Looks for a newer release on GitHub when the program opens, and installs it when the person says so.
use crate::engine::{Msg, Out, Res};
use crate::queue;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

const LATEST: &str = "https://api.github.com/repos/Samuelzin-jgs/transmuta/releases/latest";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub version: String,
    /// What is new, for people.
    pub page: String,
    /// Address, size and SHA-256 of the package for this computer. None if there is none, or if this copy was built here.
    pub file: Option<(String, u64, String)>,
}

pub enum Update {
    Found(New),
    Percent(u8),
    /// The download is checked, `after` installs it.
    Ready,
    Failed(String),
}

/// What to start once the window is gone and the settings are saved.
static NEXT: Mutex<Option<Command>> = Mutex::new(None);

/// Called when the window has closed.
pub fn after() {
    if let Some(mut c) = NEXT.lock().unwrap().take() {
        if let Err(e) = c.spawn() {
            crate::problems::save("Update", &format!("Could not start the new version: {e}"));
        }
    }
}

fn python(args: &[&str]) -> Command {
    let mut c = queue::tool(queue::PYTHON);
    c.args(["-I", "-B", "-X", "utf8", "-c", include_str!("update.py")]).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

/// The file of an AppImage or what `instalar.sh` installed, which an AppImage can replace. For the other systems the place
/// of the program inside a package. None when it only was built here.
fn installed() -> Option<PathBuf> {
    if cfg!(target_os = "linux") {
        if let Some(image) = std::env::var_os("APPIMAGE") {
            return Some(PathBuf::from(image)).filter(|p| p.is_file());
        }
        // Without FUSE an AppImage does not open, and the copy that works would be gone.
        let opens = ["/usr/bin/fusermount3", "/usr/bin/fusermount", "/bin/fusermount3", "/bin/fusermount"].iter().any(|f| Path::new(f).exists());
        let own = PathBuf::from(std::env::var_os("HOME")?).join(".local/bin/transmuta");
        return std::env::current_exe().ok().filter(|p| opens && *p == own);
    }
    let exe = std::env::current_exe().ok()?;
    let mark = if cfg!(windows) { "unins000.exe" } else { "../Resources/runtime" };
    exe.parent()?.join(mark).exists().then_some(exe)
}

fn ending() -> String {
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
    match std::env::consts::OS {
        "windows" => format!("-windows-{arch}-setup.exe"),
        "macos" => format!("-macos-{arch}.dmg"),
        _ => format!("-linux-{arch}.AppImage"),
    }
}

fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>();
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if a > b)
}

/// The release in GitHub's answer, if it is newer than `now`.
fn read(answer: &Value, now: &str, ending: &str) -> Option<New> {
    let version = answer["tag_name"].as_str()?.trim_start_matches('v').to_string();
    let file = answer["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(ending)));
    let file = file.and_then(|a| Some((a["browser_download_url"].as_str()?.into(), a["size"].as_u64()?, a["digest"].as_str()?.strip_prefix("sha256:")?.into())));
    newer(&version, now).then_some(New { version, page: answer["html_url"].as_str()?.into(), file })
}

/// Without a connection there is simply nothing to say.
pub fn look(out: Out) {
    std::thread::spawn(move || {
        let Ok(answer) = python(&[LATEST]).output() else { return };
        let answer = serde_json::from_slice(&answer.stdout).unwrap_or_default();
        if let Some(mut new) = read(&answer, VERSION, &ending()) {
            new.file = new.file.filter(|_| installed().is_some());
            out.send(Msg::Update(Update::Found(new)));
        }
    });
}

/// Downloads the package and prepares what happens after the window closes.
pub fn get(new: New, out: Out) {
    std::thread::spawn(move || {
        out.send(Msg::Update(match download(&new, |n| out.send(Msg::Update(Update::Percent(n)))) {
            Ok(()) => Update::Ready,
            Err(e) => Update::Failed(e),
        }));
    });
}

fn download(new: &New, percent: impl Fn(u8)) -> Res<()> {
    let (Some((url, size, sum)), Some(own)) = (&new.file, installed()) else { return Err("There is no package for this computer".into()) };
    // An AppImage is replaced at once, which works only within a folder.
    let folder = if cfg!(target_os = "linux") { own.parent().unwrap_or(Path::new("/")).to_path_buf() } else { std::env::temp_dir() };
    let to = folder.join(format!("Transmuta-{}-update{}", new.version, ending()));
    let done = fetch(url, *size, sum, &to, percent).and_then(|_| prepare(&to, &own));
    if done.is_err() {
        let _ = std::fs::remove_file(&to);
    }
    done
}

fn fetch(url: &str, size: u64, sum: &str, to: &Path, percent: impl Fn(u8)) -> Res<()> {
    let mut child = python(&[url, &to.to_string_lossy(), &size.to_string(), sum]).spawn().map_err(|e| e.to_string())?;
    BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok).filter_map(|l| l.trim().parse().ok()).for_each(percent);
    let mut said = String::new();
    let _ = child.stderr.take().unwrap().read_to_string(&mut said);
    if child.wait().is_ok_and(|s| s.success()) { Ok(()) } else { Err(said.trim().lines().last().unwrap_or("The download failed").into()) }
}

fn prepare(file: &Path, own: &Path) -> Res<()> {
    let next = if cfg!(windows) {
        let mut c = Command::new(file);
        // It shows its progress and opens the program at the end.
        c.args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE=1"]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        let app = own.ancestors().nth(3).unwrap_or(own);
        match replace_app(file, app) {
            Ok(()) => {
                let _ = std::fs::remove_file(file);
                c.arg("-n").arg(app)
            }
            // Not allowed there, or opened from the disk image: the person drags it.
            Err(_) => c.arg(file),
        };
        c
    } else {
        #[cfg(unix)]
        std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| e.to_string())?;
        std::fs::rename(file, own).map_err(|e| format!("{}: {e}", own.display()))?;
        Command::new(own)
    };
    *NEXT.lock().unwrap() = Some(next);
    Ok(())
}

/// Puts the program of a disk image in the place of `app`, which stays as it is if anything fails.
fn replace_app(image: &Path, app: &Path) -> Res<()> {
    let run = |c: &mut Command| match c.output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).into_owned()),
        Err(e) => Err(e.to_string()),
    };
    let (mount, new, old) = (image.with_extension("mount"), app.with_extension("new"), app.with_extension("old"));
    run(Command::new("hdiutil").args(["attach", "-quiet", "-nobrowse", "-mountpoint"]).arg(&mount).arg(image))?;
    let copied = run(Command::new("ditto").arg(mount.join("Transmuta.app")).arg(&new));
    let _ = run(Command::new("hdiutil").args(["detach", "-quiet", "-force"]).arg(&mount));
    let done = copied.and_then(|_| std::fs::rename(app, &old).map_err(|e| e.to_string())).and_then(|_| {
        std::fs::rename(&new, app).map_err(|e| {
            let _ = std::fs::rename(&old, app);
            e.to_string()
        })
    });
    let _ = std::fs::remove_dir_all(if done.is_ok() { &old } else { &new });
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn replaces_the_app() {
        let dir = std::env::temp_dir().join("transmuta-update");
        let _ = std::fs::remove_dir_all(&dir);
        let (image, app) = (dir.join("T-1.2-update.dmg"), dir.join("Applications/Transmuta.app"));
        for (place, text) in [(&dir.join("image/Transmuta.app"), "new"), (&app, "old")] {
            std::fs::create_dir_all(place).unwrap();
            std::fs::write(place.join("file"), text).unwrap();
        }
        let file = || std::fs::read_to_string(app.join("file")).unwrap();
        assert!(replace_app(&image, &app).is_err() && file() == "old");
        assert!(Command::new("hdiutil").args(["create", "-quiet", "-srcfolder"]).arg(dir.join("image")).arg(&image).status().unwrap().success());
        replace_app(&image, &app).unwrap();
        assert_eq!((file().as_str(), std::fs::read_dir(dir.join("Applications")).unwrap().count()), ("new", 1));
    }

    #[test]
    fn only_a_newer_release_counts() {
        assert!(newer("1.10.0", "1.9.3") && newer("2.0", "1.9.9") && !newer("1.1.0", "1.1.0") && !newer("1.0.9", "1.1.0") && !newer("beta", "1.0"));
        let answer = serde_json::json!({"tag_name": "v1.2.0", "html_url": "page", "assets": [
            {"name": "T-1.2.0-linux-arm64.AppImage", "browser_download_url": "arm", "size": 1, "digest": "sha256:aa"},
            {"name": "T-1.2.0-linux-x86_64.AppImage", "browser_download_url": "x86", "size": 2, "digest": "sha256:bb"},
            {"name": "T-1.2.0-macos-arm64.dmg", "browser_download_url": "mac", "size": 3, "digest": null}]});
        assert_eq!(read(&answer, "1.1.0", "-linux-x86_64.AppImage").unwrap().file, Some(("x86".into(), 2, "bb".into())));
        // Without a sum to check it against, or without a package, there is only the page.
        assert!(["-macos-arm64.dmg", "-macos-x86_64.dmg"].iter().all(|e| read(&answer, "1.1.0", e).unwrap().file.is_none()));
        assert_eq!(read(&answer, "1.2.0", "-linux-x86_64.AppImage"), None);
        assert_eq!(read(&Value::Null, "1.1.0", ""), None);
    }
}
