//! Our own engine: builds the settings from what FFmpeg and VapourSynth say about themselves,
//! turns them into a script and commands, and hands those to the queue.
use crate::engine::{Cmd, Msg, Out, Res};
use crate::model::*;
use crate::problems;
use crate::update;
use crate::queue::{self, Step, boxed, data_dir, quote, runtime};
use eframe::egui::{Color32, ColorImage};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::io::{BufRead, BufReader, Read, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};

/// Apple's names, FFmpeg's names and the colour each is made for.
const PRORES: [(&str, &str, &str); 6] = [
    ("422 Proxy", "proxy", "yuv422p10le"),
    ("422 LT", "lt", "yuv422p10le"),
    ("422", "standard", "yuv422p10le"),
    ("422 HQ", "hq", "yuv422p10le"),
    ("4444", "4444", "yuv444p10le"),
    ("4444 XQ", "4444xq", "yuv444p10le"),
];
const MAIN: &str = "MainTabModel";
const FILTER: &str = "FilteringModel";
const AUDIO: &str = "AudioModel";
const SUBS: &str = "SubtitleModel";
const CHAPTERS: &str = "ChapterModel";
const TAGS: &str = "TagModel";
const CONFIG: &str = "GlobalDataModel";
const JOBS: &str = "JobManagerModel";

/// Name in the window, encoder in FFmpeg.
const CODECS: [(&str, &str); 19] = [
    ("x264", "libx264"),
    ("x265", "libx265"),
    ("SVT-AV1", "libsvtav1"),
    ("aomenc", "libaom-av1"),
    ("rav1e", "librav1e"),
    ("VPX", "libvpx-vp9"),
    ("VVenC", "libvvenc"),
    ("kvazaar", "libkvazaar"),
    ("Xvid", "libxvid"),
    ("NVEnc H.264", "h264_nvenc"),
    ("NVEnc H.265", "hevc_nvenc"),
    ("NVEnc AV1", "av1_nvenc"),
    ("ProRes", "prores_ks"),
    ("FFV1", "ffv1"),
    ("UT Video", "utvideo"),
    ("FFvHuff", "ffvhuff"),
    ("DNxHD", "dnxhd"),
    ("Cineform HD", "cfhd"),
    ("PNG", "png"),
];
const TWO_PASS: [&str; 5] = ["libx264", "libx265", "libvpx-vp9", "libaom-av1", "libxvid"];
const AUDIO_CODECS: [&str; 13] = [
    "copy", "aac", "libfdk_aac", "libopus", "libmp3lame", "ac3", "eac3", "flac", "alac", "libvorbis", "pcm_s16le", "pcm_s24le", "dca",
];

/// One option of `ffmpeg -h encoder=…`.
#[derive(Debug, PartialEq, Clone)]
struct Opt {
    name: String,
    kind: String,
    tip: String,
    min: f64,
    max: f64,
    default: String,
    values: Vec<String>,
}

fn parse_help(help: &str) -> (Vec<Opt>, Vec<String>) {
    let mut opts: Vec<Opt> = vec![];
    let mut pix = vec![];
    for line in help.lines() {
        if let Some(p) = line.trim().strip_prefix("Supported pixel formats:") {
            pix = p.split_whitespace().map(Into::into).collect();
        } else if let Some(rest) = line.strip_prefix("  -") {
            let mut words = rest.splitn(2, ' ');
            let name = words.next().unwrap_or("").to_string();
            let rest = words.next().unwrap_or("").trim_start();
            let Some((kind, rest)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) else { continue };
            let tip = rest.trim_start().split_once(' ').map_or("", |r| r.1).trim().to_string();
            let default = tip.rsplit_once("(default ").map_or("", |d| d.1.trim_end_matches(')').trim_matches('"')).to_string();
            let limit = |s: &str, or: f64| s.trim().parse().unwrap_or(or);
            let range = tip.rsplit_once("(from ").and_then(|r| r.1.split_once(')')).and_then(|r| r.0.split_once(" to "));
            let (min, max) = range.map_or((f64::MIN, f64::MAX), |(a, b)| (limit(a, f64::MIN), limit(b, f64::MAX)));
            if !matches!(name.as_str(), "passlogfile" | "x265-stats" | "stats") && !opts.iter().any(|o| o.name == name) {
                opts.push(Opt { name, kind: kind.into(), tip, min, max, default, values: vec![] });
            }
        } else if let (Some(value), Some(o)) = (line.strip_prefix("     ").and_then(|l| l.split_whitespace().next()), opts.last_mut())
            && line.contains("E..")
        {
            o.values.push(value.into());
        }
    }
    (opts, pix)
}

const FPS: &[&str] = &["24000/1001 = 23.976", "24", "25", "30000/1001 = 29.97", "30", "50", "60000/1001 = 59.94", "60"];
const BITRATES: &[&str] = &["96k", "128k", "160k", "192k", "256k", "320k", "448k", "640k"];

/// Collects fields in reading order, one per line.
#[derive(Default)]
struct Page {
    fields: Vec<Field>,
    tab: Vec<String>,
    group: String,
}

impl Page {
    fn at(&mut self, tab: &[&str], group: &str) -> &mut Self {
        self.tab = tab.iter().map(|t| t.to_string()).collect();
        self.group = group.into();
        self
    }
    fn add(&mut self, kind: Kind, name: &str, label: &str, value: &str, tip: &str) -> &mut Field {
        let order = self.fields.len();
        self.fields.push(Field {
            name: name.into(),
            label: label.into(),
            tip: tip.into(),
            tab: self.tab.clone(),
            kind,
            value: value.into(),
            enabled: true,
            min: f64::MIN,
            max: f64::MAX,
            step: 1.0,
            elements: vec![],
            default: None,
            named: true,
            pos: Some(Pos::new(order, &self.group)),
        });
        self.fields.last_mut().unwrap()
    }
    fn text(&mut self, name: &str, label: &str, value: &str, tip: &str) {
        self.add(Kind::Text, name, label, value, tip);
    }
    /// Text with a slider for the usual numbers.
    fn slide(&mut self, name: &str, label: &str, value: &str, range: (f64, f64, f64), tip: &str) {
        let f = self.add(Kind::Text, name, label, value, tip);
        (f.min, f.max, f.step) = range;
        f.default = Some(value.into());
    }
    /// Text with the usual values to pick from.
    fn pick(&mut self, name: &str, label: &str, values: &[&str], value: &str, tip: &str) {
        let f = self.add(Kind::Text, name, label, value, tip);
        f.elements = values.iter().map(|v| v.to_string()).collect();
        f.default = Some(value.into());
    }
    fn flag(&mut self, name: &str, label: &str, on: bool, tip: &str) {
        self.add(Kind::Bool, name, label, &on.to_string(), tip);
    }
    fn number(&mut self, name: &str, label: &str, value: i64, range: (i64, i64), tip: &str) {
        let f = self.add(Kind::Int, name, label, &value.to_string(), tip);
        (f.min, f.max) = (range.0 as f64, range.1 as f64);
    }
    fn list<S: AsRef<str>>(&mut self, name: &str, label: &str, values: &[S], value: &str, tip: &str) {
        self.add(Kind::List, name, label, value, tip).elements = values.iter().map(|v| v.as_ref().into()).collect();
    }
    fn done(mut self) -> Vec<Field> {
        self.fields.sort_by(|a, b| a.name.cmp(&b.name));
        self.fields
    }
}

/// An audio or subtitle stream: of the source, or of a file added beside it.
#[derive(Clone)]
struct Track {
    file: PathBuf,
    external: bool,
    index: u64,
    codec: String,
    lang: String,
    title: String,
    default: bool,
    forced: bool,
    about: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Video {
    index: u64,
    /// Always even; see `odd`.
    width: i64,
    height: i64,
    /// The file has one column or row more, as full PAL frames of 1135 samples. Halved colour cannot be worked on like that, so it is dropped.
    odd: bool,
    par: (i64, i64),
    fps: (i64, i64),
    vfr: bool,
    /// Every field in a packet of its own, as television sends it. L-SMASH mixes them up.
    fields: bool,
    /// Time of the first picture in the file.
    start: f64,
    frames: u64,
    /// "progressive", "tff" or "bff".
    scan: &'static str,
    /// More than 8 bits per colour.
    deep: bool,
    /// range, space, primaries, transfer; empty when unknown.
    color: [String; 4],
    /// Seconds from the start of the file to the first picture.
    offset: f64,
}

#[derive(Clone)]
struct Media {
    path: PathBuf,
    duration: f64,
    video: Video,
    videos: Vec<String>,
    /// Index, name and type.
    attachments: Vec<(u64, String, String)>,
    chapters: String,
    audio: Vec<Track>,
    subs: Vec<Track>,
    info: Source,
}

fn pair(v: &Value, by: char) -> (i64, i64) {
    let s = text(v);
    let (a, b) = s.split_once(by).unwrap_or(("0", "0"));
    (a.parse().unwrap_or(0), b.parse().unwrap_or(0))
}

fn probe(args: &[&str], path: &Path) -> Res<Value> {
    let out = queue::tool("ffprobe").args(["-v", "error", "-of", "json"]).args(args).arg("-i").arg(path).output();
    let out = out.map_err(|e| format!("ffprobe: {e}"))?;
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    if v["streams"].is_array() || v["frames"].is_array() { Ok(v) } else { Err(format!("FFmpeg could not open {}: {}\n\nFFPROBE {}\n{}", path.display(), problems::cause_or_first(&String::from_utf8_lossy(&out.stderr)), args.join(" "), String::from_utf8_lossy(&out.stderr).trim())) }
}

fn tracks(v: &Value, kind: &str, file: &Path, external: bool) -> Vec<Track> {
    let tag = |s: &Value, k: &str| text(&s["tags"][k]);
    let list = v["streams"].as_array().into_iter().flatten().filter(|s| s["codec_type"] == kind);
    list.map(|s| {
        let codec = text(&s["codec_name"]);
        let mut about = codec.clone();
        for extra in [text(&s["channel_layout"]), tag(s, "language"), tag(s, "title")] {
            if !extra.is_empty() {
                about += &format!(", {extra}");
            }
        }
        Track {
            file: file.into(),
            external,
            index: s["index"].as_u64().unwrap_or(0),
            codec,
            lang: tag(s, "language"),
            title: tag(s, "title"),
            default: s["disposition"]["default"] == 1,
            forced: s["disposition"]["forced"] == 1,
            about,
        }
    })
    .collect()
}

fn read_media(path: &Path, wanted: usize) -> Res<Media> {
    let v = probe(&["-show_format", "-show_streams", "-show_chapters"], path)?;
    let streams: Vec<&Value> = v["streams"].as_array().into_iter().flatten().collect();
    let is_video = |s: &&&Value| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1;
    let videos: Vec<&Value> = streams.iter().filter(is_video).copied().collect();
    let s = *videos.get(wanted).or(videos.first()).ok_or("The file has no video")?;
    let seconds = |v: &Value| text(v).parse::<f64>().unwrap_or(0.0);
    let duration = seconds(&v["format"]["duration"]);
    let (real, avg) = (pair(&s["r_frame_rate"], '/'), pair(&s["avg_frame_rate"], '/'));
    let rate = |f: (i64, i64)| if f.1 > 0 { f.0 as f64 / f.1 as f64 } else { 0.0 };
    let fps = if rate(avg) > 0.0 { avg } else { real };
    // The flag of the container and the one of the picture may differ; the decoder follows the picture.
    let index = text(&s["index"]);
    let frames = probe(&["-select_streams", &index, "-read_intervals", "%+#3", "-show_entries", "frame=interlaced_frame,top_field_first"], path);
    let frame = frames.map(|f| f["frames"].as_array().and_then(|f| f.last().cloned()).unwrap_or_default()).unwrap_or_default();
    let scan = match (&frame["interlaced_frame"], &frame["top_field_first"]) {
        (i, _) if i != 1 => "progressive",
        (_, t) if t == 1 => "tff",
        _ => "bff",
    };
    let fields = scan != "progressive" && (rate(real) / rate(fps) - 2.0).abs() < 0.001;
    let color = ["color_range", "color_space", "color_primaries", "color_transfer"].map(|k| text(&s[k])).map(|c| if c == "unknown" { String::new() } else { c });
    let par = pair(&s["sample_aspect_ratio"], ':');
    let size = (s["width"].as_i64().unwrap_or(0), s["height"].as_i64().unwrap_or(0));
    let video = Video {
        index: s["index"].as_u64().unwrap_or(0),
        width: size.0 & !1,
        height: size.1 & !1,
        odd: (size.0 | size.1) & 1 == 1,
        par: if par.0 > 0 && par.1 > 0 { par } else { (1, 1) },
        fps,
        // Twice the rate means fields, not a variable rate.
        vfr: rate(real) > 0.0 && !fields && (rate(real) / rate(fps) - 1.0).abs() > 0.001,
        fields,
        start: seconds(&s["start_time"]),
        frames: s["nb_frames"].as_str().and_then(|n| n.parse().ok()).unwrap_or((duration * rate(fps)).round() as u64),
        scan,
        deep: ["9", "10", "12", "14", "16", "f32"].iter().any(|b| text(&s["pix_fmt"]).trim_end_matches("le").trim_end_matches("be").ends_with(b)),
        color,
        offset: seconds(&s["start_time"]) - seconds(&v["format"]["start_time"]),
    };
    let chapters = v["chapters"].as_array().into_iter().flatten().map(|c| format!("{} {}", clock(seconds(&c["start_time"])), text(&c["tags"]["title"])));
    let audio = tracks(&v, "audio", path, false);
    let info = Source {
        video: vec![
            ("Format".into(), text(&s["codec_name"])),
            ("Resolution".into(), format!("{} × {}", size.0, size.1)),
            ("PAR".into(), format!("{}:{}", video.par.0, video.par.1)),
            ("Frame rate".into(), format!("{:.3}{}", rate(fps), if video.vfr { " (variable)" } else { "" })),
            ("Scan".into(), video.scan.into()),
            ("Colour".into(), text(&s["pix_fmt"])),
            ("Duration".into(), clock(duration)),
        ],
        audio: audio.iter().map(|a| a.about.clone()).collect(),
        frames: video.frames as u32,
        fps: rate(fps),
        size,
    };
    Ok(Media {
        path: path.into(),
        duration,
        videos: videos.iter().enumerate().map(|(i, s)| format!("{i}: {} {}x{}", text(&s["codec_name"]), s["width"], s["height"])).collect(),
        video,
        attachments: streams
            .iter()
            .filter(|s| s["codec_type"] == "attachment")
            .map(|s| {
                let tag = |k: &str, or: &str| Some(text(&s["tags"][k])).filter(|t| !t.is_empty()).unwrap_or(or.into());
                (s["index"].as_u64().unwrap_or(0), tag("filename", "attachment"), tag("mimetype", "application/octet-stream"))
            })
            .collect(),
        chapters: chapters.collect::<Vec<_>>().join("; "),
        subs: tracks(&v, "subtitle", path, false),
        audio,
        info,
    })
}

fn clock(s: f64) -> String {
    let ms = (s * 1000.0).round() as u64;
    format!("{}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// "1:02:03.5", "62:03" or "3723.5" in seconds.
fn seconds(t: &str) -> Option<f64> {
    t.split(':').try_fold(0.0, |sum, part| Some(sum * 60.0 + part.parse::<f64>().ok().filter(|p| *p >= 0.0)?))
}

/// FFmpeg's chapter file from "0:00 Intro; 5:00 Part 2".
fn chapter_file(list: &str, duration: f64) -> Res<String> {
    let mut marks = vec![];
    for c in list.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        let (at, name) = c.split_once(' ').unwrap_or((c, ""));
        marks.push((seconds(at).ok_or(format!("Chapter without a valid time: \"{c}\""))?, name));
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = String::from(";FFMETADATA1\n");
    for (i, (at, name)) in marks.iter().enumerate() {
        let end = marks.get(i + 1).map_or(duration.max(*at), |n| n.0);
        let mut title = String::new();
        for c in name.trim().chars() {
            if "=;#\\".contains(c) {
                title.push('\\');
            }
            title.push(c);
        }
        let _ = write!(out, "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={title}\n", (at * 1000.0) as u64, (end * 1000.0) as u64);
    }
    Ok(out)
}

/// "0-99; 500-800" as frame numbers, both ends included.
pub fn parse_cuts(s: &str) -> Res<Vec<(u64, u64)>> {
    s.split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (a, b) = p.split_once('-').ok_or(format!("Invalid range: \"{p}\". Use 0-99; 500-800"))?;
            match (a.trim().parse(), b.trim().parse()) {
                (Ok(a), Ok(b)) if a <= b => Ok((a, b)),
                _ => Err(format!("Invalid range: \"{p}\". Use 0-99; 500-800")),
            }
        })
        .collect()
}

/// Size and pixel shape after cropping and resizing. Without a new shape the picture keeps its proportions on screen.
fn geometry(crop: (i64, i64), par: (i64, i64), width: Option<i64>, height: Option<i64>, square: bool) -> (i64, i64, (i64, i64)) {
    let even = |n: f64| ((n / 2.0).round() as i64 * 2).max(2);
    let ratio = crop.0 as f64 / crop.1 as f64 * if square { par.0 as f64 / par.1 as f64 } else { 1.0 };
    let (w, h) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, even(w as f64 / ratio)),
        (None, Some(h)) => (even(h as f64 * ratio), h),
        (None, None) if square => (even(crop.1 as f64 * ratio), crop.1),
        (None, None) => crop,
    };
    if square || (w, h) == crop || width.is_none() || height.is_none() {
        return (w, h, if square { (1, 1) } else { par });
    }
    (w, h, reduce(par.0 * crop.0 * h, par.1 * crop.1 * w))
}

fn reduce(n: i64, d: i64) -> (i64, i64) {
    let (mut a, mut b) = (n, d);
    while b > 0 {
        (a, b) = (b, a % b);
    }
    (n / a.max(1), d / a.max(1))
}

fn py(s: &str) -> String {
    // JSON strings are valid Python strings.
    Value::from(s).to_string()
}

struct Native {
    out: Out,
    models: HashMap<String, Vec<Field>>,
    /// What the tool itself uses when nothing is given, per "model/field".
    defaults: HashMap<String, String>,
    /// Filter fields without which the filter does not run.
    required: HashSet<String>,
    encoders: String,
    codecs: Vec<(&'static str, &'static str)>,
    media: Option<Media>,
    extra_audio: Vec<Track>,
    extra_subs: Vec<Track>,
    saved: Value,
    /// Runs while the preview is in use.
    player: Option<Player>,
}

pub fn run(rx: Receiver<Cmd>, out: Out) {
    let mut n = match Native::new(out.clone()) {
        Ok(n) => n,
        Err(e) => return out.send(Msg::Fatal(e)),
    };
    n.send_tabs();
    for m in [MAIN, FILTER] {
        n.send(m);
    }
    out.send(Msg::Ready { version: "own engine".into() });
    if n.on(CONFIG, "updates") {
        update::look(out.clone());
    }
    let watcher = out.clone();
    std::thread::spawn(move || queue::watch(watcher));
    let mut rate = None;
    let mut later = VecDeque::new();
    loop {
        let cmd = match later.pop_front().map_or_else(|| rx.recv_timeout(std::time::Duration::from_secs(300)), Ok) {
            Ok(c) => c,
            // Nobody is looking at the preview: give its memory back.
            Err(RecvTimeoutError::Timeout) => {
                n.player = None;
                out.send(Msg::Buffer { ready: 0, goal: 0 });
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let quit = matches!(cmd, Cmd::Quit { .. });
        let label = match &cmd {
            Cmd::Load(_) => Some("Analysing the file…"),
            Cmd::Add { .. } => Some("Checking the filters…"),
            Cmd::Set { field, .. } if field == "autoCrop" => Some("Looking for borders…"),
            _ => None,
        };
        out.send(Msg::Busy(label.map(Into::into)));
        let doing = match &cmd {
            Cmd::Load(p) => format!("Open {}", p.display()),
            Cmd::Set { model, field, value } => format!("Change {field} ({model}) to \"{value}\""),
            Cmd::Preview { frame, times, .. } => format!("Preview of frame {}", frame / times),
            Cmd::Add { .. } => "Create the conversion".into(),
            Cmd::Job { action, .. } => format!("Queue: {action}"),
            Cmd::Script => "Show the script".into(),
            _ => "Other action".into(),
        };
        let playing = matches!(cmd, Cmd::Preview { .. });
        if let Err(text) = n.handle(cmd) {
            if playing {
                // The next frames would only fail in the same way.
                later.extend(rx.try_iter().filter(|c| !matches!(c, Cmd::Preview { .. })));
            }
            let file = n.media.as_ref().map(|m| format!("\n\nOPEN FILE\n{}\n{:?}", m.path.display(), m.video)).unwrap_or_default();
            let text = if text.contains("\n\n") { text } else { text + "\n\n" };
            problems::save(&doing, &(text.clone() + &file));
            out.send(Msg::Notice { error: true, text: text.split("\n\n").next().unwrap_or("").into() });
        }
        out.send(Msg::Busy(None));
        let new = n.result_fps();
        if new != rate {
            rate = new;
            if let Some((fps, sure)) = new {
                out.send(Msg::Rate { fps, sure });
            }
        }
        if quit {
            return out.send(Msg::Closed);
        }
    }
}

/// Our helper in the Python of the package, apart from any other Python of the system.
const HELPER: [&str; 6] = ["-I", "-B", "-X", "utf8", "-X", "faulthandler"];

fn python(memory: i64, args: &[&str]) -> Command {
    let mut c = queue::tool(runtime().join(if cfg!(windows) { "python.exe" } else { "bin/python3.14" }));
    c.args(HELPER).arg(data_dir().join("motor.py")).args(args);
    boxed(memory, 0, c)
}

fn motor(memory: i64, args: &[&str]) -> Res<Vec<u8>> {
    let out = python(memory, args).output().map_err(|e| format!("Could not start VapourSynth: {e}"))?;
    if out.status.success() { Ok(out.stdout) } else { Err(failure(out.status, &String::from_utf8_lossy(&out.stderr), args)) }
}

/// The report about a helper that failed.
fn failure(status: ExitStatus, err: &str, args: &[&str]) -> String {
    let last = err.lines().rev().find(|l| !l.trim().is_empty() && !l.starts_with("Information"));
    let ended = problems::exit_text(status);
    let short = last.map_or(format!("VapourSynth {ended}"), |l| l.trim_start_matches("RuntimeError: ").into());
    // The script is the argument after the mode.
    let script = args.get(1).and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
    let script: String = script.lines().enumerate().map(|(i, l)| format!("{:>4}  {l}\n", i + 1)).collect();
    format!("{short}\n\nVAPOURSYNTH ({})\nHow it ended: {ended}\n\nMESSAGES\n{}\n\nVAPOURSYNTH SCRIPT\n{script}", args.join(" "), err.trim())
}

/// The helper with one script loaded, so that playing and searching do not load it again for every frame.
struct Player {
    script: String,
    /// Frames per second of the result, known from the first frame on. 0 if it varies.
    fps: f64,
    child: Child,
    ask: ChildStdin,
    answer: BufReader<ChildStdout>,
}

impl Player {
    fn frame(&mut self, n: u32, times: u32, ahead: u32) -> std::io::Result<([ColorImage; 2], [u32; 2])> {
        writeln!(self.ask, "{n} {times} {ahead}")?;
        let [a, b, c, d, num, den, ready, goal] = self.numbers()?;
        self.fps = num as f64 / den.max(1) as f64;
        let mut picture = |w: usize, h: usize| {
            let mut planes = vec![0; w * h * 3];
            self.answer.read_exact(&mut planes)?;
            let (r, gb) = planes.split_at(w * h);
            let (g, b) = gb.split_at(w * h);
            Ok::<_, std::io::Error>(ColorImage::new([w, h], r.iter().zip(g).zip(b).map(|((r, g), b)| Color32::from_rgb(*r, *g, *b)).collect()))
        };
        Ok(([picture(a, b)?, picture(c, d)?], [ready as u32, goal as u32]))
    }

    fn buffer(&mut self) -> std::io::Result<[u32; 2]> {
        writeln!(self.ask, "?")?;
        Ok(self.numbers()?.map(|n| n as u32))
    }

    fn numbers<const N: usize>(&mut self) -> std::io::Result<[usize; N]> {
        let mut line = String::new();
        self.answer.read_line(&mut line)?;
        let all: Vec<usize> = line.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        all.try_into().map_err(|_| std::io::ErrorKind::UnexpectedEof.into())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Describing 400 filters takes a second or two, so the answer is kept until VapourSynth or the helper changes.
fn filters() -> Res<Value> {
    let source = include_str!("motor.py");
    let dir = data_dir();
    let r = runtime();
    let python = r.join(if cfg!(windows) { "python.exe" } else { "bin/python3.14" });
    let meta = fs::metadata(&python).map_err(|_| format!("VapourSynth is missing in {}. Install Transmuta again.", r.display()))?;
    let err = |e: std::io::Error| e.to_string();
    let limits = include_str!("limits.txt");
    fs::write(dir.join("motor.py"), source).map_err(err)?;
    let explain = include_str!("explain.txt");
    fs::write(dir.join("limits.txt"), limits).map_err(err)?;
    fs::write(dir.join("explain.txt"), explain).map_err(err)?;
    let mtime = meta.modified().map_err(err)?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut h = DefaultHasher::new();
    (source, limits, explain, mtime, env!("CARGO_PKG_VERSION")).hash(&mut h);
    let cache = dir.join(format!("filtros-{:x}.json", h.finish()));
    if let Some(v) = fs::read(&cache).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        return Ok(v);
    }
    let answer = motor(40, &["describe"])?;
    let v = serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
    fs::write(cache, answer).map_err(err)?;
    Ok(v)
}

fn store(settings: &Value) -> Res<()> {
    let file = settings_file();
    fs::create_dir_all(file.parent().unwrap()).and_then(|_| fs::write(&file, settings.to_string())).map_err(|e| format!("{}: {e}", file.display()))
}

fn settings_file() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join(".config/transmuta/ajustes.json")
}

fn ffmpeg(args: &[&str]) -> Res<String> {
    let o = queue::tool("ffmpeg").arg("-hide_banner").args(args).output().map_err(|e| format!("ffmpeg not found: {e}"))?;
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

impl Native {
    fn new(out: Out) -> Res<Self> {
        fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
        let encoders = ffmpeg(&["-encoders"])?;
        let has = |name: &str| encoders.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
        let codecs = CODECS.into_iter().filter(|c| has(c.1)).collect();
        let saved = fs::read(settings_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut n = Native {
            out,
            models: HashMap::new(),
            defaults: HashMap::new(),
            required: HashSet::new(),
            encoders,
            codecs,
            media: None,
            extra_audio: vec![],
            extra_subs: vec![],
            player: None,
            saved,
        };
        let filters = filters()?;
        n.build_main();
        n.build_filters(&filters);
        n.build_audio();
        n.build_subs();
        n.build_rest();
        Ok(n)
    }

    /// Puts remembered values back, unless they no longer fit.
    fn insert(&mut self, model: &str, mut fields: Vec<Field>) {
        for f in &mut fields {
            f.default = Some(self.defaults.entry(format!("{model}/{}", f.name)).or_insert(f.value.clone()).clone());
            if let Some(v) = self.saved[model][&f.name].as_str()
                && check(f, v).is_ok()
            {
                f.value = v.into();
            }
        }
        self.models.insert(model.into(), fields);
    }

    fn get(&self, model: &str, name: &str) -> &str {
        let list = self.models.get(model).map(Vec::as_slice).unwrap_or_default();
        list.binary_search_by(|f| f.name.as_str().cmp(name)).map_or("", |i| &list[i].value)
    }

    /// None for an empty field.
    fn given(&self, model: &str, name: &str) -> Option<&str> {
        Some(self.get(model, name)).filter(|v| !v.is_empty())
    }

    fn on(&self, model: &str, name: &str) -> bool {
        self.get(model, name) == "true"
    }

    fn number(&self, model: &str, name: &str) -> i64 {
        self.get(model, name).parse().unwrap_or(0)
    }

    /// Pixels taken off a side. Colour is stored for every second pixel, so odd numbers do not work.
    fn crop(&self, side: &str) -> i64 {
        self.number(FILTER, side) & !1
    }

    fn put(&mut self, model: &str, name: &str, value: &str) {
        if let Some(f) = self.models.get_mut(model).and_then(|l| l.iter_mut().find(|f| f.name == name)) {
            f.value = value.into();
        }
    }

    fn send(&self, model: &str) {
        self.out.send(Msg::Model(model.into(), self.models.get(model).cloned().unwrap_or_default()));
    }

    fn build_main(&mut self) {
        let mut p = Page::default();
        p.text("input", "", "", "");
        p.text("output", "", "", "");
        p.at(&["Base"], "groupBox_2");
        p.list("videoStream", "Video", &[""; 0], "", "Which video track of the file to use.");
        p.at(&["Base"], "handlingGroupBox");
        let codecs: Vec<&str> = self.codecs.iter().map(|c| c.0).chain(["passthrough"]).collect();
        p.list("videoHandling", "Video", &codecs, "x264", "Video codec of the output. \"passthrough\" copies the video without converting; filters do not apply.");
        p.list("audioHandling", "Audio", &["passthrough all", "convert all", "custom", "ignore"], "passthrough all", "passthrough all: copies every track.\nconvert all: converts every track with the codec chosen in the Audio tab.\ncustom: each track follows its settings in the Audio tab.\nignore: no audio in the output.");
        p.list("subtitleHandling", "Subtitle", &["custom", "ignore"], "custom", "custom: the tracks enabled in the Subtitle tab.");
        p.list("chapterHandling", "Chapter", &["custom", "ignore"], "custom", "custom: the chapters of the Chapter tab, which starts with those of the file.");
        p.list("tagHandling", "Tags", &["passthrough", "ignore"], "passthrough", "passthrough: copies the file's information. The Tags tab always applies.");
        p.flag("attachments", "Copy attachments (MKV)", true, "Fonts and other files stored inside the MKV.");
        self.insert(MAIN, p.done());
    }

    fn build_filters(&mut self, filters: &Value) {
        let mut p = Page::default();
        const SIZE: [&str; 1] = ["Crop/Resize"];
        p.at(&SIZE, "croppingGroupBox");
        p.flag("autoCrop", "Find black borders", false, "Looks for black borders at several points of the video and fills in the four values.");
        for (n, l) in [("cropLeft", "Left"), ("cropTop", "Top"), ("cropRight", "Right"), ("cropBottom", "Bottom")] {
            p.number(n, l, 0, (0, 2000), "Pixels to cut from this side.");
        }
        p.at(&SIZE, "resizeGroupBox");
        p.slide("resizeWidth", "Width", "", (16.0, 4096.0, 2.0), "Empty: unchanged, or follows the height.");
        p.slide("resizeHeight", "Height", "", (16.0, 4096.0, 2.0), "Empty: unchanged, or follows the width.");
        p.list("resizeKernel", "Method", &["Spline36", "Spline64", "Lanczos", "Bicubic", "Bilinear", "Point", "NNEDI3"], "Spline36", "How the new pixels are made. NNEDI3 is a neural network that keeps lines sharp and free of steps when enlarging; it is slow without a graphics card. Where the picture gets smaller, Spline36 does it.");
        p.flag("squarePixels", "Convert to square pixels", false, "Resizes so that the PAR of the output is 1:1.");
        p.at(&SIZE, "expandGroupBox");
        p.text("expand", "Size with borders", "", "Centres the picture on a black canvas, for example 1920x1080.");
        p.at(&SIZE, "parGroupBox");
        p.number("inputParW", "Source PAR, width", 1, (1, 100_000), "Pixel shape. Correct it here if the file is marked wrong.");
        p.number("inputParH", "Source PAR, height", 1, (1, 100_000), "");
        p.text("outputPar", "Output PAR", "", "Empty: calculated. Or force it, for example 852:1000.");
        const DEINTERLACE: &str = "Deinterlacing";
        p.at(&[DEINTERLACE], "");
        p.list("scan", "Scan of the file", &["auto", "progressive", "tff", "bff"], "auto", "tff: top field first. bff: bottom field first.");
        const TIME: [&str; 2] = ["Filtering", "Time"];
        p.at(&TIME, "");
        p.text("cuts", "Keep only frames", "", "Ranges of frame numbers of the source, for example 0-999; 5000-7500. Empty: everything. The buttons under the preview fill this in.");
        p.pick("assumeFps", "Treat as (fps)", FPS, "", "Changes only the speed, without adding or dropping frames. The audio does not follow. Example: 25 or 24000/1001");
        p.pick("changeFps", "Convert to (fps)", FPS, "", "Repeats or drops frames and keeps the duration. Example: 30000/1001");
        p.at(&["Filtering"], "");
        p.flag("filtersOn", "Use the filters", true, "Turns all filters off and on again at once, deinterlacing too. Their settings stay. Size, crop and cuts still apply.");
        p.at(&["Filtering", "FFmpeg"], "");
        p.text("ffmpegFilter", "Video filters", "", "FFmpeg filter chain, after the Vapoursynth filters. Example: hflip,eq=contrast=1.1\nNot shown in the preview.");
        for f in filters.as_array().into_iter().flatten() {
            let (key, tab) = (text(&f["key"]), text(&f["tab"]));
            if tab == DEINTERLACE {
                p.at(&[DEINTERLACE], "");
            } else {
                p.at(&["Filtering", "Vapoursynth", &tab], "");
            }
            p.flag(&format!("vsUse{key}"), &text(&f["title"]), false, &text(&f["tip"]));
            for a in f["params"].as_array().into_iter().flatten() {
                let (param, default) = (text(&a["name"]), text(&a["default"]));
                let name = format!("vs{key}:{param}");
                let label = text(&a["label"]);
                let mut tip = text(&a["tip"]);
                if !default.is_empty() {
                    tip += &format!("\nDefault: {default}");
                }
                if a["required"] == true {
                    tip += "\nThe filter needs this.";
                    self.required.insert(name.clone());
                }
                match a["type"].as_str() {
                    Some("bool") => p.flag(&name, &label, default == "True", &tip),
                    Some("enum") => {
                        let mut values: Vec<String> = a["values"].as_array().into_iter().flatten().map(text).collect();
                        if !values.contains(&default) {
                            values.insert(0, default.clone());
                        }
                        p.list(&name, &label, &values, &default, &tip);
                    }
                    _ => {
                        let t = p.add(Kind::Text, &name, &label, &default, &tip);
                        t.elements = a["values"].as_array().into_iter().flatten().map(text).collect();
                        if let [min, max, step] = a["range"].as_array().into_iter().flatten().filter_map(Value::as_f64).collect::<Vec<_>>()[..] {
                            (t.min, t.max, t.step) = (min, max, step);
                        }
                    }
                }
            }
            p.number(&format!("vs{key}GimmickPosition"), "Position in the chain", f["order"].as_i64().unwrap_or(50), (0, 100), "Filters with a lower number run first. Crop and resize are at position 50.");
            p.text(&format!("vs{key}GimmickOnly"), "Only on frames", "", "Example: 100-500");
            p.text(&format!("vs{key}GimmickRegion"), "Only in region", "", "x,y,width,height");
            p.number(&format!("vs{key}GimmickMerge"), "Merge (%)", 100, (0, 100), "100 uses only the result; 50 mixes in half of the original.");
        }
        self.insert(FILTER, p.done());
    }

    fn build_audio(&mut self) {
        let mut p = Page::default();
        let has = |c: &&&str| **c == "copy" || self.encoders.lines().any(|l| l.split_whitespace().nth(1) == Some(c));
        let codecs: Vec<&str> = AUDIO_CODECS.iter().filter(has).copied().collect();
        p.at(&["Audio"], "General ");
        p.list("codecAll", "Codec for convert all", &codecs[1..], "aac", "");
        p.pick("bitrateAll", "Bit rate for convert all", BITRATES, "192k", "Example: 192k. Does not apply to FLAC, ALAC and PCM.");
        p.text("audioInput", "Extra files", "", "Paths of other audio files, separated by semicolons.");
        for (i, t) in self.all_tracks(AUDIO).iter().enumerate() {
            let n = |s: &str| format!("a{i}.{s}");
            p.at(&["Audio"], &format!("Track {} ({})", i + 1, t.about));
            p.flag(&n("use"), "Use", true, "");
            p.list(&n("codec"), "Codec", &codecs, "copy", "Applies when Audio is \"custom\". copy: does not convert.");
            p.pick(&n("bitrate"), "Bit rate", BITRATES, "", "Example: 192k");
            p.pick(&n("channels"), "Channels", &["1 = mono", "2 = stereo", "6 = 5.1", "8 = 7.1"], "", "Example: 2");
            p.pick(&n("rate"), "Sample rate", &["32000", "44100", "48000", "96000"], "", "Example: 48000");
            p.slide(&n("gain"), "Gain (dB)", "", (-30.0, 30.0, 0.5), "Example: 3 or -2.5");
            p.list(&n("sides"), "Channels to use", &["both", "left", "right"], "both", "For a tape with a dead or bad channel: the good one goes to both sides.");
            p.list(&n("hum"), "Remove hum (Hz)", &["off", "50", "60"], "off", "The hum of the mains and its overtones. 60 in the Americas, 50 in Europe.");
            p.flag(&n("rumble"), "Remove rumble", false, "Cuts what is below 70 Hz: motors, wind, touching the microphone.");
            p.list(&n("hiss"), "Remove hiss", &["off", "light", "medium", "strong"], "off", "The even noise of tapes. Strong may dull the sound.");
            p.flag(&n("clicks"), "Remove clicks", false, "Short clicks and crackle.");
            p.flag(&n("clipping"), "Repair clipping", false, "Rebuilds peaks that were cut off by recording too loud.");
            p.flag(&n("normalize"), "Normalise volume", false, "loudnorm, EBU R128");
            p.slide(&n("tempo"), "Speed", "", (0.5, 2.0, 0.01), "Changes the duration without changing the pitch. Example: 1.04");
            p.text(&n("filter"), "FFmpeg filters", "", "Example: highpass=f=80");
            p.slide(&n("delay"), "Delay (ms)", "", (-3000.0, 3000.0, 1.0), "Negative: earlier.");
            p.text(&n("lang"), "Language", &t.lang, "Three-letter code, such as por or eng.");
            p.text(&n("title"), "Title", &t.title, "");
            p.flag(&n("default"), "Default track", t.default, "");
        }
        self.insert(AUDIO, p.done());
    }

    fn build_subs(&mut self) {
        let mut p = Page::default();
        p.at(&["Subtitle"], "General ");
        p.text("subtitleInput", "Extra files", "", "Paths of subtitle files, separated by semicolons.");
        for (i, t) in self.all_tracks(SUBS).iter().enumerate() {
            let n = |s: &str| format!("s{i}.{s}");
            p.at(&["Subtitle"], &format!("Subtitle {} ({})", i + 1, t.about));
            p.flag(&n("use"), "Use", true, "");
            p.flag(&n("burn"), "Burn into the picture", false, "The subtitle becomes part of the video. Not shown in the preview.");
            p.slide(&n("delay"), "Delay (ms)", "", (-3000.0, 3000.0, 1.0), "Negative: earlier. Does not apply to a burned subtitle.");
            p.text(&n("lang"), "Language", &t.lang, "Three-letter code, such as por or eng.");
            p.text(&n("title"), "Title", &t.title, "");
            p.flag(&n("default"), "Default track", t.default, "");
            p.flag(&n("forced"), "Forced", t.forced, "");
        }
        self.insert(SUBS, p.done());
    }

    fn build_rest(&mut self) {
        let mut p = Page::default();
        p.at(&["Chapter"], "");
        p.text("chapters", "Chapters", "", "Time and name, separated by semicolons. Example: 0:00 Opening; 5:30 Part 2");
        p.slide("every", "Or one every (minutes)", "", (1.0, 60.0, 1.0), "Fills in the list above.");
        self.insert(CHAPTERS, p.done());

        let mut p = Page::default();
        p.at(&["Tags"], "File");
        for (n, l) in [("title", "Title"), ("artist", "Artist"), ("album", "Album"), ("date", "Date"), ("genre", "Genre"), ("comment", "Comment"), ("description", "Description"), ("copyright", "Copyright")] {
            p.text(n, l, "", "Empty: keeps the file's own.");
        }
        p.text("custom", "Others", "", "name=value, separated by semicolons.");
        p.text("cover", "Cover picture", "", "Path of a JPG or PNG. MKV, MP4 and MOV.");
        p.at(&["Tags"], "Video");
        p.text("videoTitle", "Track title", "", "");
        p.text("videoLang", "Track language", "", "Three-letter code.");
        self.insert(TAGS, p.done());

        let mut p = Page::default();
        p.at(&["Config"], "Window");
        p.flag("classic", "Classic layout (like Hybrid)", false, "Shows every tab and setting, arranged as in Hybrid, instead of the simple window.");
        p.flag("updates", "Look for a new version on opening", true, "Asks GitHub for the number of the latest release, and nothing is installed without your answer.");
        p.at(&["Config"], "Output");
        p.text("folder", "Output folder", "", "Empty: the same as the file's.");
        p.text("suffix", "Name ending", " - converted", "");
        p.list("container", "Container", &["mkv", "mp4", "mov", "webm", "avi", "ts"], "mkv", "For the next files.");
        p.at(&["Config"], "Processing");
        p.flag("gpu", "QTGMC and NNEDI3 on the graphics card", true, "Uses the GPU for motion search, interpolation and enlarging. Turn it off if it fails.");
        p.flag("autoDeinterlace", "Enable QTGMC for interlaced video", true, "");
        p.list("reader", "Video reader", &["auto", "L-SMASH", "BestSource", "FFMS2"], "auto", "auto: L-SMASH, BestSource for a variable frame rate, or FFMS2 for television recordings with separate fields. An odd width or height always uses BestSource.\nBestSource is the most exact and the slowest to open.");
        self.insert(CONFIG, p.done());

        let mut p = Page::default();
        p.at(&["Jobs", "Queue"], "");
        p.number("memory", "Maximum memory (%)", 40, (10, 90), "A conversion that needs more is ended, and nothing else. Applies to the next jobs.");
        p.number("nice", "Niceness (0 to 19)", 10, (0, 19), "The higher, the more the conversion yields the processor to other programs.");
        self.insert(JOBS, p.done());
    }

    fn encoder(&self) -> Option<&'static str> {
        self.codecs.iter().find(|c| c.0 == self.get(MAIN, "videoHandling")).map(|c| c.1)
    }

    fn codec_model(&self) -> Option<&'static str> {
        encoder_model(self.get(MAIN, "videoHandling"))
    }

    fn build_codec(&mut self) -> Res<()> {
        let (Some(encoder), Some(model)) = (self.encoder(), self.codec_model()) else { return Ok(()) };
        let tab = self.get(MAIN, "videoHandling").to_string();
        let (opts, mut pix) = parse_help(&ffmpeg(&["-h", &format!("encoder={encoder}")])?);
        let mut p = Page::default();
        p.at(&[&tab], "General");
        if encoder == "prores_ks" {
            let names: Vec<&str> = ["auto"].into_iter().chain(PRORES.iter().map(|p| p.0)).collect();
            p.list("profile", "Preset", &names, "auto", "auto: 422 HQ, or 4444 for 4:4:4 video.\n422 Proxy, 422 LT, 422, 422 HQ: from the smallest file to the best quality.\n4444, 4444 XQ: full colour, larger files. To keep transparency, also choose yuva444p10le as pixel format.");
        }
        pix.insert(0, "auto".into());
        p.list("pix_fmt", "Pixel format", &pix, "auto", "auto: the closest to the video, without losing bits when the codec allows it.");
        p.pick("b:v", "Bit rate", &["1M", "2M", "5M", "8M", "12M", "20M", "35M", "50M", "100M"], "", "Example: 5M. Empty: by quality.");
        if TWO_PASS.contains(&encoder) {
            p.flag("twoPass", "Two passes", false, "Only with a bit rate.");
        }
        let f = p.add(Kind::Text, "g", "Frames between keyframes (GOP)", "", "");
        (f.min, f.max, f.step) = (1.0, 600.0, 1.0);
        let f = p.add(Kind::Text, "bf", "B-frames", "", "");
        (f.min, f.max, f.step) = (0.0, 16.0, 1.0);
        let f = p.add(Kind::Text, "threads", "Threads", "", "");
        (f.min, f.max, f.step) = (0.0, 64.0, 1.0);
        p.text("extra", "Free arguments", "", "Passed to FFmpeg as they are. Example: -x265-params aq-mode=3:zones=0,99,q=20");
        p.at(&[&tab], "Codec options");
        for mut o in opts {
            if encoder == "prores_ks" && o.name == "profile" {
                continue;
            }
            let known: &[&str] = match (encoder, o.name.as_str()) {
                ("libx264" | "libx265", "preset") => &["ultrafast", "superfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow", "placebo"],
                ("libx264", "tune") => &["film", "animation", "grain", "stillimage", "psnr", "ssim", "fastdecode", "zerolatency"],
                ("libx265", "tune") => &["psnr", "ssim", "grain", "zerolatency", "fastdecode", "animation"],
                ("libx264", "profile") => &["baseline", "main", "high", "high10", "high422", "high444"],
                ("libx265", "profile") => &["main", "main10", "main12", "main422-10", "main422-12", "main444-8", "main444-10", "main444-12"],
                _ => &[],
            };
            o.values.extend(known.iter().map(|k| k.to_string()));
            if o.kind == "boolean" && o.default != "true" && o.default != "false" {
                o.values = vec!["true".into(), "false".into()];
            }
            let number = o.default.parse::<f64>().is_ok();
            if o.kind == "boolean" && o.values.is_empty() {
                p.flag(&o.name, &o.name, o.default == "true", &o.tip);
            } else if !o.values.is_empty() && o.kind != "flags" {
                if !o.values.contains(&o.default) {
                    o.values.insert(0, o.default.clone());
                }
                p.list(&o.name, &o.name, &o.values, &o.default, &o.tip);
            } else if number && matches!(o.kind.as_str(), "int" | "float" | "double") {
                let kind = if o.kind == "int" { Kind::Int } else { Kind::Float };
                let f = p.add(kind, &o.name, &o.name, &o.default, &o.tip);
                (f.min, f.max, f.step) = (o.min, o.max, if o.kind == "int" { 1.0 } else { 0.1 });
            } else {
                p.text(&o.name, &o.name, &o.default, &format!("{}\n{}", o.tip, o.values.join(", ")));
            }
        }
        self.insert(model, p.done());
        if self.saved[model].is_null() {
            let better: &[(&str, &str)] = match encoder {
                // Without a quality these pick a low one.
                "libx264" | "libx265" => &[("crf", "18")],
                // Plain DNxHD only takes a few frame sizes; DNxHR takes any.
                "dnxhd" => &[("profile", "dnxhr_hqx"), ("pix_fmt", "yuv422p10le")],
                _ => &[],
            };
            better.iter().for_each(|(n, v)| self.put(model, n, v));
        }
        Ok(())
    }

    fn send_tabs(&self) {
        let mut main = vec!["Base".to_string()];
        main.extend(self.encoder().map(|_| self.get(MAIN, "videoHandling").to_string()));
        main.extend(["Crop/Resize", "Deinterlacing", "Filtering", "Audio", "Subtitle", "Chapter", "Tags", "Config", "Jobs", "Log"].map(String::from));
        let mut kinds: Vec<String> = vec![];
        for f in self.models[FILTER].iter().filter(|f| f.tab.len() == 3) {
            if !kinds.contains(&f.tab[2]) {
                kinds.push(f.tab[2].clone());
            }
        }
        kinds.sort();
        let more = ["Vapoursynth", "Time", "FFmpeg"].map(String::from).to_vec();
        self.out.send(Msg::Tabs(vec![main, more, kinds, vec!["Queue".into()]]));
    }

    fn all_tracks(&self, model: &str) -> Vec<Track> {
        let (own, extra) = match model {
            AUDIO => (self.media.as_ref().map(|m| &m.audio), &self.extra_audio),
            _ => (self.media.as_ref().map(|m| &m.subs), &self.extra_subs),
        };
        own.into_iter().flatten().chain(extra).cloned().collect()
    }

    fn handle(&mut self, cmd: Cmd) -> Res<()> {
        match cmd {
            Cmd::Load(p) => self.load(&p, 0),
            Cmd::Model(m) => {
                if self.codec_model() == Some(m.as_str()) && !self.models.contains_key(&m) {
                    self.build_codec()?;
                }
                self.send(&m);
                Ok(())
            }
            Cmd::Set { model, field, value } => {
                let r = self.set(&model, &field, value.trim());
                self.send(&model);
                if model != MAIN {
                    self.send(MAIN);
                }
                r
            }
            Cmd::Add { start } => {
                self.player = None;
                self.add(start)
            }
            Cmd::Job { action, id } => {
                // The conversion needs the graphics card's memory.
                if action == "start" {
                    self.player = None;
                }
                queue::act(action, &id)?;
                self.out.send(Msg::Jobs(queue::runs()));
                Ok(())
            }
            Cmd::Preview { frame, times, ahead } => self.preview(frame, times, ahead),
            Cmd::Buffer => {
                // A helper that died is reported by the next picture.
                let [ready, goal] = self.player.as_mut().and_then(|p| p.buffer().ok()).unwrap_or([0; 2]);
                self.out.send(Msg::Buffer { ready, goal });
                Ok(())
            }
            Cmd::Script => {
                let m = self.media.as_ref().ok_or("Open a video first")?;
                self.out.send(Msg::Script(self.script(m, false)?.0));
                Ok(())
            }
            Cmd::Click { .. } => Ok(()),
            Cmd::Quit { save } => if save { self.save() } else { Ok(()) },
        }
    }

    fn set(&mut self, model: &str, name: &str, value: &str) -> Res<()> {
        let f = self.models.get(model).and_then(|l| l.iter().find(|f| f.name == name)).ok_or("Unknown setting")?;
        check(f, value)?;
        self.put(model, name, value);
        match (model, name) {
            (MAIN, "videoHandling") => {
                self.build_codec()?;
                self.send_tabs();
            }
            (MAIN, "videoStream") => {
                let n = value.split(':').next().and_then(|n| n.parse().ok()).unwrap_or(0);
                if let Some(path) = self.media.as_ref().map(|m| m.path.clone()) {
                    self.load(&path, n)?;
                }
            }
            (AUDIO, "audioInput") | (SUBS, "subtitleInput") => {
                let kind = if model == AUDIO { "audio" } else { "subtitle" };
                let mut found = vec![];
                for file in value.split(';').map(str::trim).filter(|f| !f.is_empty()) {
                    let t = tracks(&probe(&["-show_streams"], Path::new(file))?, kind, Path::new(file), true);
                    if t.is_empty() {
                        return Err(format!("Nothing to use in {file}"));
                    }
                    found.extend(t);
                }
                let old: Vec<(String, String)> = self.models[model].iter().map(|f| (f.name.clone(), f.value.clone())).collect();
                if model == AUDIO {
                    self.extra_audio = found;
                    self.build_audio();
                } else {
                    self.extra_subs = found;
                    self.build_subs();
                }
                old.iter().for_each(|(n, v)| self.put(model, n, v));
            }
            (CHAPTERS, "every") if !value.is_empty() => {
                let step = value.replace(',', ".").parse::<f64>().ok().filter(|m| *m >= 0.1).ok_or("Minutes: a number from 0.1")? * 60.0;
                let end = self.media.as_ref().ok_or("Open a video first")?.duration;
                let list: Vec<String> = (0..).map(|i| i as f64 * step).take_while(|t| *t < end).enumerate().map(|(i, t)| format!("{} Chapter {}", clock(t), i + 1)).collect();
                self.put(CHAPTERS, "chapters", &list.join("; "));
            }
            (FILTER, "autoCrop") if value == "true" => self.auto_crop()?,
            (CONFIG, "classic") => {
                if !self.saved.is_object() {
                    self.saved = Value::Object(Default::default());
                }
                self.saved[CONFIG]["classic"] = value.into();
                store(&self.saved)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn save(&mut self) -> Res<()> {
        // Values that belong to one file are not kept.
        let per_file = |m: &str, n: &str| {
            matches!(m, CHAPTERS | TAGS | SUBS)
                || matches!(n, "input" | "output" | "videoStream" | "audioInput" | "autoCrop" | "cuts" | "scan" | "inputParW" | "inputParH" | "vsUseQTGMC" | "filtersOn")
                || n.starts_with("crop")
                || (m == AUDIO && n.contains('.'))
        };
        let mut all = self.saved.as_object().cloned().unwrap_or_default();
        for (m, fields) in &self.models {
            let keep = fields.iter().filter(|f| !per_file(m, &f.name)).map(|f| (f.name.clone(), Value::from(f.value.clone())));
            all.insert(m.clone(), Value::Object(keep.collect()));
        }
        store(&Value::Object(all))
    }

    fn load(&mut self, path: &Path, stream: usize) -> Res<()> {
        path.to_str().ok_or("The file's path is not UTF-8")?;
        let m = read_media(path, stream)?;
        let new_file = self.media.as_ref().is_none_or(|old| old.path != m.path);
        self.put(MAIN, "input", &path.to_string_lossy());
        if let Some(f) = self.models.get_mut(MAIN).and_then(|l| l.iter_mut().find(|f| f.name == "videoStream")) {
            f.value = m.videos.get(stream).cloned().unwrap_or_default();
            f.elements = m.videos.clone();
            f.default = None;
        }
        for n in ["cropLeft", "cropTop", "cropRight", "cropBottom"] {
            self.put(FILTER, n, "0");
        }
        for (n, v) in [("autoCrop", "false"), ("cuts", ""), ("scan", "auto")] {
            self.put(FILTER, n, v);
        }
        self.put(FILTER, "inputParW", &m.video.par.0.to_string());
        self.put(FILTER, "inputParH", &m.video.par.1.to_string());
        let interlaced = m.video.scan != "progressive";
        if self.on(CONFIG, "autoDeinterlace") {
            self.put(FILTER, "vsUseQTGMC", &interlaced.to_string());
        }
        self.put(CHAPTERS, "chapters", &m.chapters);
        self.put(CHAPTERS, "every", "");
        if new_file {
            let folder = match self.get(CONFIG, "folder") {
                "" => path.parent().unwrap_or(Path::new("/")).to_path_buf(),
                f => f.into(),
            };
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let name = format!("{stem}{}.{}", self.get(CONFIG, "suffix"), self.get(CONFIG, "container"));
            let output = safe_output(&folder.join(name).to_string_lossy(), "", |p| p.exists());
            self.put(MAIN, "output", &output.to_string_lossy());
            (self.extra_audio, self.extra_subs) = (vec![], vec![]);
            for f in self.models.get_mut(TAGS).into_iter().flatten() {
                f.value.clear();
            }
        }
        self.out.send(Msg::Source(m.info.clone()));
        if interlaced && self.on(CONFIG, "autoDeinterlace") {
            self.out.send(Msg::Notice { error: false, text: format!("Interlaced video ({}): QTGMC enabled.", m.video.scan) });
        }
        self.media = Some(m);
        if new_file {
            // The fields of the old tracks would come back as defaults.
            self.defaults.retain(|k, _| !(k.starts_with(AUDIO) || k.starts_with(SUBS)));
            self.build_audio();
            self.build_subs();
        }
        for m in [MAIN, FILTER, AUDIO, SUBS, CHAPTERS, TAGS] {
            self.send(m);
        }
        Ok(())
    }

    fn auto_crop(&mut self) -> Res<()> {
        let m = self.media.as_ref().ok_or("Open a video first")?;
        let (mut left, mut top, mut right, mut bottom) = (i64::MAX, i64::MAX, 0, 0);
        for i in 1..=5 {
            let at = (m.duration * i as f64 / 6.0).to_string();
            let map = format!("0:{}", m.video.index);
            let o = queue::tool("ffmpeg")
                .args(["-hide_banner", "-nostdin", "-ss", &at, "-i"])
                .arg(&m.path)
                .args(["-map", &map, "-frames:v", "12", "-vf", "cropdetect=limit=24/255:round=2:reset=0", "-f", "null", "-"])
                .output()
                .map_err(|e| e.to_string())?;
            let log = String::from_utf8_lossy(&o.stderr);
            let Some(found) = log.rsplit_once("crop=").map(|c| c.1.split_whitespace().next().unwrap_or("")) else { continue };
            // A black picture gives negative sizes.
            if let [w, h, x, y] = found.split(':').filter_map(|n| n.parse::<i64>().ok()).collect::<Vec<_>>()[..]
                && w > 0
                && h > 0
            {
                (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x + w), bottom.max(y + h));
            }
        }
        if right == 0 {
            return Err("Found only black frames".into());
        }
        let sides = [("cropLeft", left), ("cropTop", top), ("cropRight", m.video.width - right), ("cropBottom", m.video.height - bottom)];
        sides.iter().for_each(|(n, v)| self.put(FILTER, n, &v.to_string()));
        Ok(())
    }

    /// Frame size and pixel shape of the result.
    fn shape(&self, m: &Media) -> Res<(i64, i64, (i64, i64))> {
        let side = |n: &str| self.number(FILTER, n);
        let crop = (m.video.width - self.crop("cropLeft") - self.crop("cropRight"), m.video.height - self.crop("cropTop") - self.crop("cropBottom"));
        if crop.0 < 2 || crop.1 < 2 {
            return Err("The crop leaves nothing of the picture".into());
        }
        let size = |n: &str| match self.get(FILTER, n) {
            "" => Ok(None),
            t => t.parse::<i64>().ok().filter(|n| (16..=16384).contains(n)).map(|n| Some(n & !1)).ok_or(format!("Invalid size: {t}")),
        };
        let par = (side("inputParW"), side("inputParH"));
        let (w, h, mut par) = geometry(crop, par, size("resizeWidth")?, size("resizeHeight")?, self.on(FILTER, "squarePixels"));
        if let Some(t) = self.given(FILTER, "outputPar") {
            let (a, b) = t.split_once([':', '/']).ok_or("Output PAR: use width:height")?;
            par = match (a.trim().parse(), b.trim().parse()) {
                (Ok(a @ 1..), Ok(b @ 1..)) => reduce(a, b),
                _ => return Err("Output PAR: use width:height".into()),
            };
        }
        Ok((w, h, par))
    }

    /// Frames per second of the result, and whether that is certain: any filter may change it, and only the preview tells.
    fn result_fps(&self) -> Option<(f64, bool)> {
        let m = self.media.as_ref()?;
        let source = m.video.fps.0 as f64 / m.video.fps.1.max(1) as f64;
        if self.encoder().is_none() {
            return Some((source, true));
        }
        if let Some((n, d)) = ["changeFps", "assumeFps"].iter().find_map(|f| rate(self.given(FILTER, f)?).ok()) {
            return Some((n as f64 / d as f64, true));
        }
        let script = self.script(m, true).ok()?.0;
        if let Some(p) = self.player.as_ref().filter(|p| p.script == script && p.fps > 0.0) {
            return Some((p.fps, true));
        }
        let on = self.on(FILTER, "filtersOn");
        let double = on && self.on(FILTER, "vsUseQTGMC") && self.get(FILTER, "vsQTGMC:fps") == "double";
        let others = on && self.models[FILTER].iter().any(|f| f.name.starts_with("vsUse") && !matches!(f.name.as_str(), "vsUseQTGMC" | "vsUseYCDelay" | "vsUseSMDegrain" | "vsUseSpotLess" | "vsUseStabilize" | "vsUseAntialias" | "vsUseTweak") && f.value == "true");
        Some((source * if double { 2.0 } else { 1.0 }, !others))
    }

    /// The VapourSynth script, and whether it does anything that FFmpeg alone would not.
    fn script(&self, m: &Media, preview: bool) -> Res<(String, bool)> {
        let v = &m.video;
        let get = |n: &str| self.get(FILTER, n);
        let (w, h, _) = self.shape(m)?;
        let mut needed = false;
        let mut s = format!("import sys\nsys.path.insert(0, {})\nimport motor\nfrom motor import core, vs\n", py(&data_dir().to_string_lossy()));
        let file = py(&m.path.to_string_lossy());
        let mut id = DefaultHasher::new();
        (&m.path, fs::metadata(&m.path).and_then(|f| f.modified()).ok()).hash(&mut id);
        let cache = std::env::home_dir().unwrap_or_default().join(".cache/transmuta");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let index = py(&cache.join(format!("{:x}", id.finish())).to_string_lossy());
        s += "core.max_cache_size = motor.cache_size()\n";
        let matrix = match v.color[1].as_str() {
            "bt470bg" => 5,
            "smpte170m" => 6,
            "bt2020nc" => 9,
            "bt709" => 1,
            _ if v.height >= 720 => 1,
            _ if v.height > 486 => 5,
            _ => 6,
        };
        let _ = writeln!(s, "motor.MATRIX = {matrix}");
        let reader = match self.get(CONFIG, "reader") {
            // The others stop at such a size.
            _ if v.odd => "BestSource",
            "auto" if v.vfr => "BestSource",
            "auto" if v.fields => "FFMS2",
            "auto" => "L-SMASH",
            r => r,
        };
        let start = s.len();
        let _ = match reader {
            // A variable rate becomes constant here, so that the sound stays in step.
            "BestSource" => writeln!(s, "clip = core.bs.VideoSource({file}, track={}, cachepath={index}, fpsnum={}, fpsden={})", v.index, if v.vfr { v.fps.0 } else { -1 }, v.fps.1),
            "FFMS2" => writeln!(s, "clip = motor.begin(core.ffms2.Source({file}, track={}, cachefile={index} + '.ffindex'), {})", v.index, v.start),
            _ => writeln!(s, "clip = core.lsmas.LWLibavSource({file}, stream_index={}, cachefile={index} + '.lwi')", v.index),
        };
        if v.odd {
            needed = true;
            s += "clip = core.std.Crop(clip, right=clip.width % 2, bottom=clip.height % 2)\n";
        }
        let scan = if get("scan") == "auto" { v.scan } else { get("scan") };
        let field = ["progressive", "bff", "tff"].iter().position(|s| *s == scan).unwrap_or(0);
        let _ = writeln!(s, "clip = core.std.SetFrameProps(clip, _FieldBased={field}, _Matrix={matrix})");
        if !preview && !get("cuts").is_empty() {
            s += "frames = clip.num_frames\n";
        }
        if preview {
            // A reader of its own: the filters are read far ahead, and one reader would jump between the two places.
            let again = s[start..].to_string();
            s = s + "source = clip\n" + &again;
        }

        let mut chain: Vec<(i64, String)> = vec![];
        let sides = ["cropLeft", "cropRight", "cropTop", "cropBottom"].map(|n| self.crop(n));
        if sides != [0; 4] {
            chain.push((50, format!("clip = core.std.Crop(clip, {}, {}, {}, {})", sides[0], sides[1], sides[2], sides[3])));
        }
        if (w, h) != (v.width - sides[0] - sides[1], v.height - sides[2] - sides[3]) {
            chain.push((50, match get("resizeKernel") {
                "NNEDI3" => format!("clip = motor.enlarge(clip, {w}, {h}{})", if self.on(CONFIG, "gpu") { ", gpu=True" } else { "" }),
                kernel => format!("clip = core.resize.{kernel}(clip, {w}, {h})"),
            }));
        }
        if let Some(t) = self.given(FILTER, "expand") {
            let (a, b) = t.split_once('x').and_then(|(a, b)| Some((a.trim().parse::<i64>().ok()?, b.trim().parse::<i64>().ok()?))).ok_or("Size with borders: use 1920x1080")?;
            let (x, y) = (a - w, b - h);
            if x < 0 || y < 0 {
                return Err(format!("The picture ({w}x{h}) does not fit in {t}"));
            }
            // Chroma needs even positions.
            let (l, u) = (x / 4 * 2, y / 4 * 2);
            chain.push((50, format!("clip = core.std.AddBorders(clip, {l}, {}, {u}, {})", x - l, y - u)));
        }
        let fields = &self.models[FILTER];
        for f in fields.iter().filter(|f| f.value == "true" && self.on(FILTER, "filtersOn")) {
            let Some(key) = f.name.strip_prefix("vsUse") else { continue };
            let prefix = format!("vs{key}:");
            let missing: Vec<&str> = fields.iter().filter(|a| a.name.starts_with(&prefix) && a.value.trim().is_empty() && self.required.contains(&a.name)).map(|a| a.label.as_str()).collect();
            if !missing.is_empty() {
                return Err(format!("{}: fill in {} first", f.label, missing.join(", ")));
            }
            let args: Vec<String> = fields
                .iter()
                .filter_map(|a| Some((a.name.strip_prefix(&prefix)?, a)))
                .filter(|(_, a)| self.defaults[&format!("{FILTER}/{}", a.name)] != a.value)
                .map(|(n, a)| format!("{}: {}", py(n), py(&a.value)))
                .collect();
            let g = |n: &str| get(&format!("vs{key}Gimmick{n}"));
            let mut line = format!("clip = motor.apply(clip, {}, {{{}}}", py(key), args.join(", "));
            for (n, arg) in [("Only", "only"), ("Region", "region")] {
                if !g(n).is_empty() {
                    let _ = write!(line, ", {arg}={}", py(g(n)));
                }
            }
            if g("Merge") != "100" {
                let _ = write!(line, ", merge={}", g("Merge"));
            }
            if key == "QTGMC" && self.on(CONFIG, "gpu") {
                line += ", gpu=True";
            }
            chain.push((g("Position").parse().unwrap_or(50), line + ")"));
        }
        chain.sort_by_key(|c| c.0);
        needed |= !chain.is_empty();
        for (_, line) in chain {
            s += &line;
            s.push('\n');
        }
        if !preview {
            if !parse_cuts(get("cuts"))?.is_empty() {
                needed = true;
                let _ = writeln!(s, "clip = motor.keep(clip, {}, frames)", py(get("cuts")));
            }
            if let Some(t) = self.given(FILTER, "assumeFps") {
                needed = true;
                let (n, d) = rate(t)?;
                let _ = writeln!(s, "clip = core.std.AssumeFPS(clip, fpsnum={n}, fpsden={d})");
            }
        }
        s += "clip.set_output(0)\n";
        if preview {
            s += "source.set_output(1)\n";
        }
        Ok((s, needed))
    }

    fn preview(&mut self, frame: u32, times: u32, ahead: u32) -> Res<()> {
        let m = self.media.as_ref().ok_or("Open a video first")?;
        let script = self.script(m, true)?.0;
        let pars = [m.video.par, self.shape(m)?.2].map(|(w, h)| w as f32 / h as f32);
        let dir = data_dir().join("previa");
        let (file, log) = (dir.join("script.vpy"), dir.join("log"));
        let args = ["serve", &file.to_string_lossy()];
        let err = |e: std::io::Error| e.to_string();
        // The old one goes first: two would need twice the memory.
        let mut player = match self.player.take().filter(|p| p.script == script) {
            Some(p) => p,
            None => {
                fs::create_dir_all(&dir).and_then(|_| fs::write(&file, &script)).map_err(err)?;
                let mut c = python(self.number(JOBS, "memory"), &args);
                c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(fs::File::create(&log).map_err(err)?);
                let mut child = c.spawn().map_err(|e| format!("Could not start VapourSynth: {e}"))?;
                let (ask, answer) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
                Player { script, fps: 0.0, child, ask, answer }
            }
        };
        match player.frame(frame, times, ahead) {
            Ok(([before, after], [ready, goal])) => {
                let times = (player.fps * m.video.fps.1 as f64 / m.video.fps.0.max(1) as f64).round().clamp(1.0, 8.0) as u32;
                self.out.send(Msg::Preview { frame, before, after, pars, times });
                self.out.send(Msg::Buffer { ready, goal });
            }
            Err(_) => {
                let status = player.child.wait().map_err(err)?;
                return Err(failure(status, &String::from_utf8_lossy(&fs::read(&log).unwrap_or_default()), &args));
            }
        }
        self.player = Some(player);
        Ok(())
    }

    fn add(&mut self, start: bool) -> Res<()> {
        let m = self.media.clone().ok_or("Open a video first")?;
        let wanted = self.get(MAIN, "output").to_string();
        if !Path::new(&wanted).parent().is_some_and(Path::is_dir) || Path::new(&wanted).extension().is_none() {
            return Err("Choose an output file, with an extension, in a folder that exists".into());
        }
        let queued: Vec<PathBuf> = queue::runs().into_iter().filter(|r| r.state != "FINISHED").map(|r| r.output.into()).collect();
        let output = safe_output(&wanted, "", |p| p.exists() || queued.iter().any(|q| q == p));
        if output != Path::new(&wanted) {
            self.put(MAIN, "output", &output.to_string_lossy());
            self.send(MAIN);
            self.out.send(Msg::Notice { error: false, text: format!("Output changed to {}", output.display()) });
        }
        if self.encoder().is_some() && !self.models.contains_key(self.codec_model().unwrap_or("")) {
            self.build_codec()?;
        }
        let dir = queue::new_dir()?;
        let made = self.job(&m, &output, &dir).and_then(|job| fs::write(dir.join("job.json"), job.to_string()).map_err(|e| e.to_string()));
        if let Err(e) = made {
            let _ = fs::remove_dir_all(&dir);
            return Err(e);
        }
        if start {
            queue::act("start", &dir.file_name().unwrap_or_default().to_string_lossy())?;
        }
        self.out.send(Msg::Jobs(queue::runs()));
        Ok(())
    }

    /// Writes the files a job needs and returns its description.
    fn job(&self, m: &Media, output: &Path, dir: &Path) -> Res<Value> {
        let copy = self.encoder().is_none();
        let (script, needed) = self.script(m, false)?;
        let mut frames = m.video.frames;
        let piped = needed && !copy;
        let mut info = Value::Null;
        if piped {
            let file = dir.join("script.vpy");
            fs::write(&file, &script).map_err(|e| e.to_string())?;
            // Finds a filter that does not fit before the job starts, not hours later in the queue.
            info = serde_json::from_slice(&motor(self.number(JOBS, "memory"), &["info", &file.to_string_lossy()])?).map_err(|e| e.to_string())?;
            frames = info["frames"].as_u64().unwrap_or(frames);
        }
        // FFmpeg repeats or drops frames after the script, and counts the ones that come out.
        if let (false, Some(t)) = (copy, self.given(FILTER, "changeFps")) {
            let (n, d) = rate(t)?;
            let own = [&info["fps"][0], &info["fps"][1]].map(|v| v.as_f64().unwrap_or(0.0));
            let own = if own[0] > 0.0 { own[0] / own[1] } else { m.video.fps.0 as f64 / m.video.fps.1.max(1) as f64 };
            frames = (frames as f64 * n as f64 / d as f64 / own).round() as u64;
        }
        let name = output.file_name().unwrap_or_default().to_string_lossy();
        let part = output.with_file_name(format!(".parcial-{}-{name}", dir.file_name().unwrap_or_default().to_string_lossy()));
        let mut steps = vec![];
        let two = self.codec_model().is_some_and(|c| self.on(c, "twoPass"));
        for pass in if two { &[1, 2][..] } else { &[0] } {
            let command = self.command(m, &part, dir, piped, *pass)?;
            self.out.send(Msg::Log(vec![command.clone()]));
            steps.push(Step { kind: if *pass == 1 { "analysis".into() } else { "conversion".into() }, command });
        }
        steps.push(Step { kind: "rename".into(), command: format!("mv -n -- {0} {1} && test ! -e {0}", quote(&part.to_string_lossy()), quote(&output.to_string_lossy())) });
        let steps: Vec<Value> = steps.into_iter().map(|s| json!({"kind": s.kind, "command": s.command})).collect();
        Ok(json!({"output": output, "part": part, "frames": frames, "steps": steps,
            "memory": self.number(JOBS, "memory"), "nice": self.number(JOBS, "nice")}))
    }

    /// `pass`: 0 for a single one.
    fn command(&self, m: &Media, output: &Path, dir: &Path, piped: bool, pass: u8) -> Res<String> {
        let ext = output.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let mp4 = matches!(ext.as_str(), "mp4" | "mov" | "m4v");
        let v = &m.video;
        let mut inputs: Vec<String> = vec![];
        let source = quote(&m.path.to_string_lossy());
        if piped {
            inputs.push("-f yuv4mpegpipe -i -".into());
            // The script starts at the first picture, the file maybe earlier.
            let offset = if v.offset.abs() > 0.001 { format!("-itsoffset {:.3} ", -v.offset) } else { String::new() };
            inputs.push(format!("{offset}-i {source}"));
        } else {
            inputs.push(format!("-i {source}"));
        }
        let main = piped as usize;
        let picture = if piped { "0:v:0".to_string() } else { format!("0:{}", v.index) };
        let mut o: Vec<String> = vec![];
        let mut burn = None;
        for (i, t) in self.all_tracks(SUBS).into_iter().enumerate() {
            if self.get(MAIN, "subtitleHandling") != "ignore" && self.on(SUBS, &format!("s{i}.use")) && self.on(SUBS, &format!("s{i}.burn")) && burn.replace((i, t)).is_some() {
                return Err("Only one subtitle can be burned into the picture".into());
            }
        }

        let encoder = self.encoder();
        if let Some(encoder) = encoder {
            let model = self.codec_model().ok_or("Unknown codec")?;
            let mut vf: Vec<String> = vec![];
            if piped {
                let names = ["range", "colorspace", "color_primaries", "color_trc"];
                let set: Vec<String> = names.iter().zip(&v.color).filter(|(_, c)| !c.is_empty()).map(|(n, c)| format!("{n}={c}")).collect();
                if !set.is_empty() {
                    vf.push(format!("setparams={}", set.join(":")));
                }
            }
            if let Some(t) = self.given(FILTER, "changeFps") {
                let (n, d) = rate(t)?;
                vf.push(format!("fps={n}/{d}"));
            }
            if let Some(t) = self.given(FILTER, "ffmpegFilter").filter(|_| self.on(FILTER, "filtersOn")) {
                vf.push(t.into());
            }
            let par = self.shape(m)?.2;
            // The default limit of 100 would round the ratio.
            vf.push(format!("setsar=sar={}/{}:max=1000000", par.0, par.1));
            match &burn {
                Some((_, t)) if matches!(t.codec.as_str(), "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle") => {
                    let input = if t.external { inputs.push(format!("-i {}", quote(&t.file.to_string_lossy()))); inputs.len() - 1 } else { main };
                    let graph = format!("[{picture}]{}[v];[v][{input}:{}]overlay=eof_action=pass[o]", vf.join(","), t.index);
                    o.push(format!("-filter_complex {} -map '[o]'", quote(&graph)));
                }
                other => {
                    if let Some((_, t)) = other {
                        let same = if t.external { &self.extra_subs } else { &m.subs };
                        let nth = same.iter().filter(|s| s.file == t.file).position(|s| s.index == t.index).unwrap_or(0);
                        vf.push(format!("subtitles=filename={}:si={nth}", filter_text(&t.file.to_string_lossy())));
                    }
                    o.push(format!("-map {picture} -vf {}", quote(&vf.join(","))));
                }
            }
            o.push(format!("-c:v:0 {encoder}"));
            let value = |n: &str| self.get(model, n);
            let prores = PRORES.iter().find(|p| encoder == "prores_ks" && p.0 == value("profile"));
            if value("pix_fmt") != "auto" {
                o.push(format!("-pix_fmt:v:0 {}", value("pix_fmt")));
            } else if encoder.ends_with("_nvenc") {
                // FFmpeg would pick 4:2:2, which only the newest cards encode.
                o.push(format!("-pix_fmt:v:0 {}", if v.deep && encoder != "h264_nvenc" { "p010le" } else { "yuv420p" }));
            } else if let Some(p) = prores {
                // FFmpeg would keep the colour of the source, also where the preset is made for another.
                o.push(format!("-pix_fmt:v:0 {}", p.2));
            }
            for f in &self.models[model] {
                let own = matches!(f.name.as_str(), "pix_fmt" | "twoPass" | "extra");
                if !own && !f.value.is_empty() && self.defaults[&format!("{model}/{}", f.name)] != f.value {
                    let name = if f.name == "b:v" { "b" } else { &f.name };
                    let value = prores.filter(|_| name == "profile").map_or(f.value.as_str(), |p| p.1);
                    o.push(format!("-{name}:v:0 {}", quote(value)));
                }
            }
            if matches!(encoder, "libvpx-vp9" | "libaom-av1") && value("b:v").is_empty() {
                o.push("-b:v:0 0".into());
            }
            if matches!(encoder, "libx265" | "hevc_nvenc") && mp4 {
                o.push("-tag:v:0 hvc1".into());
            }
            if !value("extra").is_empty() {
                // Runs in a shell: only plain words, no operators.
                let words = shell_words(value("extra"))?;
                o.extend(words.iter().map(|w| quote(w)));
            }
            if pass > 0 {
                if value("b:v").is_empty() {
                    return Err("Two passes need a bit rate".into());
                }
                o.push(format!("-pass {pass} -passlogfile {}", quote(&dir.join("passagem").to_string_lossy())));
            }
        } else {
            if burn.is_some() {
                return Err("To burn a subtitle, the video must be converted".into());
            }
            o.push(format!("-map {picture} -c:v:0 copy"));
        }

        if pass == 1 {
            o.push("-an -sn -f null -".into());
        } else {
            self.other_streams(m, &ext, dir, main, piped, burn.map(|b| b.0), &mut inputs, &mut o)?;
            if mp4 {
                o.push("-movflags +faststart".into());
            }
            o.push(quote(&format!("file:{}", output.display())));
        }
        let ffmpeg = format!("ffmpeg -hide_banner -nostdin -nostats -y -v level+info -progress progresso {} {}", inputs.join(" "), o.join(" "));
        if !piped {
            return Ok(ffmpeg);
        }
        // The pipe hands over the whole chain, so -nostdin must not cut it off.
        Ok(format!("{} {} {} pipe script.vpy | {}", queue::PYTHON, HELPER.join(" "), quote(&data_dir().join("motor.py").to_string_lossy()), ffmpeg.replace(" -nostdin", "")))
    }

    #[allow(clippy::too_many_arguments)]
    fn other_streams(&self, m: &Media, ext: &str, dir: &Path, main: usize, piped: bool, burned: Option<usize>, inputs: &mut Vec<String>, o: &mut Vec<String>) -> Res<()> {
        let mp4 = matches!(ext, "mp4" | "mov" | "m4v");
        let cuts = if piped { parse_cuts(self.get(FILTER, "cuts"))? } else { vec![] };
        let fps = m.video.fps.0 as f64 / m.video.fps.1.max(1) as f64;
        let meta = |o: &mut Vec<String>, at: &str, key: &str, value: &str| {
            if !value.is_empty() {
                o.push(format!("-metadata{at} {}", quote(&format!("{key}={value}"))));
            }
        };
        let mut place = |t: &Track, delay: &str| -> Res<usize> {
            let ms = if delay.is_empty() { 0.0 } else { delay.parse::<f64>().map_err(|_| format!("Invalid delay: {delay}"))? };
            if !t.external && ms == 0.0 {
                return Ok(main);
            }
            let base = if t.external || !piped { 0.0 } else { m.video.offset };
            inputs.push(format!("-itsoffset {:.3} -i {}", ms / 1000.0 - base, quote(&t.file.to_string_lossy())));
            Ok(inputs.len() - 1)
        };

        let handling = self.get(MAIN, "audioHandling");
        let mut n = 0;
        for (i, t) in self.all_tracks(AUDIO).iter().enumerate() {
            let get = |s: &str| self.get(AUDIO, &format!("a{i}.{s}"));
            if handling == "ignore" || get("use") != "true" {
                continue;
            }
            let (codec, bitrate) = match handling {
                "convert all" => (self.get(AUDIO, "codecAll"), if get("bitrate").is_empty() { self.get(AUDIO, "bitrateAll") } else { get("bitrate") }),
                "custom" => (get("codec"), get("bitrate")),
                _ => ("copy", ""),
            };
            let mut af: Vec<String> = vec![];
            if !cuts.is_empty() {
                let parts: Vec<String> = cuts.iter().map(|(a, b)| format!("between(t,{:.6},{:.6})", *a as f64 / fps, (*b + 1) as f64 / fps)).collect();
                af.push(format!("aselect='{}',asetpts=N/SR/TB", parts.join("+")));
            }
            af.extend(sound_repair(get));
            for (field, filter) in [("gain", "volume"), ("tempo", "atempo")] {
                if !get(field).is_empty() {
                    let x: f64 = get(field).parse().map_err(|_| format!("Invalid number in track {}: {}", i + 1, get(field)))?;
                    af.push(format!("{filter}={x}{}", if field == "gain" { "dB" } else { "" }));
                }
            }
            if get("normalize") == "true" {
                af.push("loudnorm".into());
            }
            if !get("filter").is_empty() {
                af.push(get("filter").into());
            }
            if codec == "copy" && (!af.is_empty() || !get("channels").is_empty() || !get("rate").is_empty()) {
                return Err(format!("Audio track {} has cuts or settings that need conversion. Set Audio to \"convert all\" or \"custom\" with a codec.", i + 1));
            }
            let input = place(t, get("delay"))?;
            o.push(format!("-map {input}:{} -c:a:{n} {codec}", t.index));
            if codec != "copy" {
                if codec == "libopus" {
                    // Its encoder refuses the "side" variants of 5.1.
                    af.push("aformat=channel_layouts=7.1|5.1|stereo|mono".into());
                }
                if codec == "dca" {
                    o.push("-strict -2".into());
                }
                let lossless = matches!(codec, "flac" | "alac") || codec.starts_with("pcm");
                for (flag, value) in [("b", if lossless { "" } else { bitrate }), ("ac", get("channels")), ("ar", get("rate"))] {
                    if !value.is_empty() {
                        o.push(format!("-{flag}:a:{n} {}", quote(value)));
                    }
                }
                if !af.is_empty() {
                    o.push(format!("-filter:a:{n} {}", quote(&af.join(","))));
                }
            }
            meta(o, &format!(":s:a:{n}"), "language", get("lang"));
            meta(o, &format!(":s:a:{n}"), "title", get("title"));
            o.push(format!("-disposition:a:{n} {}", if get("default") == "true" { "default" } else { "0" }));
            n += 1;
        }

        let mut n = 0;
        for (i, t) in self.all_tracks(SUBS).iter().enumerate() {
            let get = |s: &str| self.get(SUBS, &format!("s{i}.{s}"));
            if self.get(MAIN, "subtitleHandling") == "ignore" || get("use") != "true" || burned == Some(i) {
                continue;
            }
            if !cuts.is_empty() {
                return Err("Subtitles do not follow the cuts. Burn the subtitle into the picture or turn it off.".into());
            }
            let image = matches!(t.codec.as_str(), "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle");
            let codec = match ext {
                "mkv" if t.codec == "mov_text" => "srt",
                "mkv" => "copy",
                "webm" if !image => "webvtt",
                _ if mp4 && !image => "mov_text",
                _ if mp4 && t.codec == "dvd_subtitle" => "copy",
                _ => return Err(format!("Subtitle {} ({}) does not fit in {ext}. Turn it off, burn it into the picture or use MKV.", i + 1, t.codec)),
            };
            let input = place(t, get("delay"))?;
            o.push(format!("-map {input}:{} -c:s:{n} {codec}", t.index));
            meta(o, &format!(":s:s:{n}"), "language", get("lang"));
            meta(o, &format!(":s:s:{n}"), "title", get("title"));
            let flags: Vec<&str> = ["default", "forced"].into_iter().filter(|f| get(f) == "true").collect();
            o.push(format!("-disposition:s:{n} {}", if flags.is_empty() { "0".into() } else { flags.join("+") }));
            n += 1;
        }

        let mut attached = 0;
        if ext == "mkv" && self.on(MAIN, "attachments") {
            // Not mapped from the source: FFmpeg would read the whole file waiting for their packets, and hold the picture back.
            let mut dump = queue::tool("ffmpeg");
            dump.current_dir(dir).args(["-v", "error", "-nostdin", "-y"]);
            for (index, name, kind) in &m.attachments {
                let file = format!("anexo{attached}");
                dump.args([&format!("-dump_attachment:{index}"), &file]);
                o.push(format!("-attach {file}"));
                meta(o, &format!(":s:t:{attached}"), "filename", name);
                meta(o, &format!(":s:t:{attached}"), "mimetype", kind);
                attached += 1;
            }
            if attached > 0 {
                // It always ends with an error, as it has nothing to convert.
                let said = dump.arg("-i").arg(&m.path).output().map_err(|e| e.to_string())?;
                if !(0..attached).all(|n| dir.join(format!("anexo{n}")).is_file()) {
                    return Err(format!("The attachments could not be read. Turn off \"Copy attachments\".\n{}", String::from_utf8_lossy(&said.stderr)));
                }
            }
        }
        if let Some(cover) = self.given(TAGS, "cover") {
            if !Path::new(cover).is_file() {
                return Err(format!("Cover picture not found: {cover}"));
            }
            let png = cover.to_lowercase().ends_with(".png");
            if ext == "mkv" {
                let (kind, name) = if png { ("image/png", "cover.png") } else { ("image/jpeg", "cover.jpg") };
                o.push(format!("-attach {} -metadata:s:t:{attached} mimetype={kind} -metadata:s:t:{attached} filename={name}", quote(cover)));
            } else if mp4 {
                inputs.push(format!("-i {}", quote(cover)));
                o.push(format!("-map {}:0 -c:v:1 copy -disposition:v:1 attached_pic", inputs.len() - 1));
            } else {
                return Err(format!("{ext} does not accept a cover picture"));
            }
        }
        // Times in the list are those of the whole file.
        let chapters = if self.get(MAIN, "chapterHandling") == "ignore" || !cuts.is_empty() { "" } else { self.get(CHAPTERS, "chapters") };
        if chapters.is_empty() {
            o.push("-map_chapters -1".into());
        } else {
            fs::write(dir.join("capitulos.txt"), chapter_file(chapters, m.duration)?).map_err(|e| e.to_string())?;
            inputs.push("-f ffmetadata -i capitulos.txt".into());
            o.push(format!("-map_chapters {}", inputs.len() - 1));
        }
        o.push(format!("-map_metadata {}", if self.get(MAIN, "tagHandling") == "ignore" { "-1".into() } else { main.to_string() }));
        for f in &self.models[TAGS] {
            match f.name.as_str() {
                "cover" => {}
                "videoTitle" => meta(o, ":s:v:0", "title", &f.value),
                "videoLang" => meta(o, ":s:v:0", "language", &f.value),
                "custom" => {
                    for pair in f.value.split(';').map(str::trim).filter(|p| !p.is_empty()) {
                        let (k, v) = pair.split_once('=').ok_or(format!("Tag without \"=\": {pair}"))?;
                        meta(o, "", k.trim(), v.trim());
                    }
                }
                name => meta(o, "", name, &f.value),
            }
        }
        Ok(())
    }
}

/// "25", "23.976" or "24000/1001".
/// The FFmpeg filters for the repairs of a sound track, from the damage to the noise.
fn sound_repair<'a>(get: impl Fn(&str) -> &'a str) -> Vec<String> {
    let mut af: Vec<String> = vec![];
    match get("sides") {
        "left" => af.push("pan=stereo|c0=c0|c1=c0".into()),
        "right" => af.push("pan=stereo|c0=c1|c1=c1".into()),
        _ => {}
    }
    for (field, filter) in [("clipping", "adeclip"), ("clicks", "adeclick"), ("rumble", "highpass=f=70")] {
        if get(field) == "true" {
            af.push(filter.into());
        }
    }
    if let Ok(hum) = get("hum").parse::<u32>() {
        af.extend((1..=6).map(|n| format!("bandreject=f={}:width_type=h:w=4", n * hum)));
    }
    if let Some(n) = ["light", "medium", "strong"].iter().position(|v| *v == get("hiss")) {
        // Follows the noise by itself, which differs from tape to tape.
        af.push(format!("afftdn=nr={}:nf=-40:tn=1", [8, 14, 24][n]));
    }
    af
}

fn rate(t: &str) -> Res<(u64, u64)> {
    let bad = || format!("Invalid frame rate: {t}");
    let (n, d) = match t.split_once('/') {
        Some((n, d)) => (n.trim().parse().map_err(|_| bad())?, d.trim().parse().map_err(|_| bad())?),
        None => {
            let x: f64 = t.replace(',', ".").parse().map_err(|_| bad())?;
            let ntsc = (x * 1.001).round();
            // 23.976 means 24000/1001.
            if (ntsc / 1.001 - x).abs() < 0.001 && (x - x.round()).abs() > 0.001 { (ntsc as u64 * 1000, 1001) } else { ((x * 1000.0).round() as u64, 1000) }
        }
    };
    if n == 0 || d == 0 { Err(bad()) } else { Ok((n, d)) }
}

/// Splits like a shell, quotes included, so that every word can be quoted again.
fn shell_words(s: &str) -> Res<Vec<String>> {
    let (mut words, mut word, mut open, mut any) = (vec![], String::new(), None, false);
    for c in s.chars() {
        match (open, c) {
            (Some(q), c) if c == q => open = None,
            (None, '\'' | '"') => (open, any) = (Some(c), true),
            (None, c) if c.is_whitespace() => {
                if any {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            _ => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    if open.is_some() { Err("Unmatched quote in the free arguments".into()) } else { Ok(words) }
}

/// A file name inside a filter graph: once for the option, once for the graph.
fn filter_text(s: &str) -> String {
    let option: String = s.chars().flat_map(|c| if "\\':".contains(c) { vec!['\\', c] } else { vec![c] }).collect();
    option.chars().flat_map(|c| if "\\'[],;".contains(c) { vec!['\\', c] } else { vec![c] }).collect()
}

fn check(f: &Field, value: &str) -> Res<()> {
    let ok = match f.kind {
        Kind::Bool => matches!(value, "true" | "false"),
        Kind::List => f.elements.iter().any(|e| e == value),
        Kind::Int => value.parse::<i64>().is_ok_and(|n| (f.min..=f.max).contains(&(n as f64))),
        Kind::Float => value.parse::<f64>().is_ok_and(|n| (f.min..=f.max).contains(&n)),
        Kind::Text => !value.contains(['\n', '\0']),
    };
    if ok { Ok(()) } else { Err(format!("{}: value not accepted ({value})", f.label)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_help_becomes_options() {
        let help = "Encoder x:\n    Supported pixel formats: yuv420p yuv422p10le\nx AVOptions:\n\
                    \x20 -crf               <float>      E..V....... Quality (from -1 to FLT_MAX) (default -1)\n\
                    \x20 -coder             <int>        E..V....... Coder (from -2 to 2) (default rice)\n\
                    \x20    rice            0            E..V....... Golomb rice\n\
                    \x20    ac              1            E..V.......\n\
                    \x20 -preset            <string>     E..V....... Preset (default \"medium\")\n";
        let (o, pix) = parse_help(help);
        assert_eq!(pix, ["yuv420p", "yuv422p10le"]);
        assert_eq!((o[0].name.as_str(), o[0].min, o[0].max, o[0].default.as_str()), ("crf", -1.0, f64::MAX, "-1"));
        assert_eq!((o[1].default.as_str(), o[1].values.join(" ")), ("rice", "rice ac".into()));
        assert_eq!(o[2].default, "medium");
    }

    #[test]
    fn picture_keeps_its_proportions() {
        // 720x480 at 8:9 shows as 640x480.
        assert_eq!(geometry((720, 480), (8, 9), None, None, true), (640, 480, (1, 1)));
        assert_eq!(geometry((720, 480), (8, 9), Some(1440), None, true), (1440, 1080, (1, 1)));
        assert_eq!(geometry((910, 526), (852, 1000), None, None, false), (910, 526, (852, 1000)));
        assert_eq!(geometry((720, 480), (8, 9), Some(640), Some(480), false), (640, 480, (1, 1)));
    }

    /// The filters are described first because that also writes motor.py, which the script imports.
    #[test]
    #[ignore]
    fn gpu_expressions_match() {
        filters().unwrap();
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/src/test_motor.py");
        let line = format!("import runpy, sys; sys.path.insert(0, {}); runpy.run_path({})", py(&data_dir().to_string_lossy()), py(script));
        let out = queue::tool(runtime().join(if cfg!(windows) { "python.exe" } else { "bin/python3.14" })).args(HELPER).args(["-c", &line]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    /// Needs FFmpeg and the runtime: `cargo test -- --ignored`. Uses the queue and settings under $HOME.
    #[test]
    #[ignore]
    fn odd_frames_open() {
        let dir = std::env::temp_dir().join("transmuta-impar");
        fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut n = Native::new(Out { tx, ctx: Default::default() }).unwrap();
        for (name, height, colour) in [("a.mkv", 626, "yuv422p10le"), ("b.mkv", 625, "yuv444p10le")] {
            let made = queue::tool("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg(format!("testsrc2=s=1200x{height}:r=25:d=1,format=yuv444p10le,crop=1135:{height}:0:0:exact=1,format={colour},setsar=259/311:max=1000,setfield=tff"))
                .args(["-c:v", "ffv1"])
                .arg(dir.join(name))
                .status();
            assert!(made.unwrap().success());
            n.load(&dir.join(name), 0).unwrap();
            for (w, h, size) in [("", "", [1134, height / 2 * 2]), ("1632", "1080", [1632, 1080])] {
                n.set(FILTER, "resizeWidth", w).unwrap();
                n.set(FILTER, "resizeHeight", h).unwrap();
                n.preview(10, 1, 0).unwrap();
                let (before, after) = rx.try_iter().find_map(|m| if let Msg::Preview { before, after, .. } = m { Some((before, after)) } else { None }).unwrap();
                assert_eq!((before.resolution(), after.resolution()), ([1134, height / 2 * 2], size));
            }
        }
        drop(n); // Windows does not delete a file that the preview has open.
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[ignore = "needs FFmpeg and the runtime"]
    fn converts_real_files() {
        let dir = std::env::temp_dir().join("transmuta-teste");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("it's [a] clip.mkv");
        // Interlaced, 10 bits, odd pixel shape, two languages, a subtitle and a chapter.
        fs::write(dir.join("s.srt"), "1\n00:00:00,200 --> 00:00:01,500\nHello\n").unwrap();
        fs::write(dir.join("c.txt"), ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=500\nEND=2000\ntitle=Two\n").unwrap();
        let made = queue::tool("ffmpeg")
            .current_dir(&dir)
            .args("-v error -f lavfi -i testsrc2=s=720x480:r=60000/1001:d=2 -f lavfi -i sine=440:d=2 -i s.srt -i c.txt -map 0 -map 1 -map 1 -map 2 -map_chapters 3 -vf format=yuv422p10le,interlace,setsar=852/1000:max=10000 -c:v ffv1 -c:a flac -metadata:s:a:0 language=jpn -metadata:s:a:1 language=por -attach s.srt -metadata:s:t mimetype=text/plain".split(' '))
            .arg(&clip)
            .status();
        assert!(made.unwrap().success());
        let (tx, rx) = std::sync::mpsc::channel();
        let mut n = Native::new(Out { tx, ctx: Default::default() }).unwrap();
        n.load(&clip, 0).unwrap();
        let v = n.media.as_ref().unwrap().video.clone();
        assert_eq!((v.par, v.scan, n.get(FILTER, "vsUseQTGMC")), ((213, 250), "tff", "true"));
        // Near the end, so that reading ahead has to stop there; then one far back; then with another script.
        for (frame, crop) in [(57, "0"), (58, "0"), (59, "0"), (3, "0"), (3, "8"), (3, "9")] {
            n.set(FILTER, "cropTop", crop).unwrap();
            n.preview(frame, 1, 0).unwrap();
            let (before, after) = rx.try_iter().find_map(|m| if let Msg::Preview { before, after, .. } = m { Some((before, after)) } else { None }).unwrap();
            assert_eq!((before.resolution(), after.resolution()), ([720, 480], [720, 480 - crop.parse::<usize>().unwrap() / 2 * 2]));
        }
        n.set(FILTER, "cropTop", "0").unwrap();
        n.set(CONFIG, "reader", "FFMS2").unwrap();
        n.preview(3, 1, 0).unwrap();
        n.set(CONFIG, "reader", "auto").unwrap();
        // The preview shows the new shape of the result, and the file's own for the original.
        n.set(FILTER, "outputPar", "2:1").unwrap();
        n.preview(3, 1, 0).unwrap();
        assert!(rx.try_iter().any(|m| matches!(m, Msg::Preview { pars, .. } if pars == [213.0 / 250.0, 2.0])));
        n.set(FILTER, "outputPar", "").unwrap();
        // The frame rate foretold is the one that comes out.
        let fps = |n: &Native| n.result_fps().map(|(fps, sure)| ((fps * 100.0).round(), sure)).unwrap();
        assert_eq!(fps(&n), (2997.0, true));
        n.set(FILTER, "vsQTGMC:fps", "double").unwrap();
        assert_eq!(fps(&n), (5994.0, true));
        // Both fields of a source frame can be seen, up to the last one.
        rx.try_iter().for_each(drop);
        for frame in [116, 117, 118, 119] {
            n.preview(frame, 2, 1).unwrap();
        }
        let seen: Vec<_> = rx.try_iter().filter_map(|m| if let Msg::Preview { before, after, times, .. } = m { Some((before, after, times)) } else { None }).collect();
        assert!(seen.iter().all(|s| s.2 == 2) && seen[0].0 == seen[1].0 && seen[1].0 != seen[2].0);
        assert!(seen.windows(2).all(|s| s[0].1 != s[1].1));
        // Made ahead without a picture being asked for, and never past the end.
        for (frame, goal) in [(20, 59), (100, 20)] {
            n.preview(frame, 2, 1).unwrap();
            while n.player.as_mut().unwrap().buffer().unwrap() != [goal, goal] {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        n.set(FILTER, "vsUsestd.SelectEvery", "true").unwrap();
        n.set(FILTER, "vsstd.SelectEvery:cycle", "4").unwrap();
        n.set(FILTER, "vsstd.SelectEvery:offsets", "0").unwrap();
        assert_eq!(fps(&n), (5994.0, false));
        n.preview(3, 1, 0).unwrap();
        assert_eq!(fps(&n), (1499.0, true));
        n.set(FILTER, "vsUsestd.SelectEvery", "false").unwrap();
        n.set(FILTER, "changeFps", "25").unwrap();
        assert_eq!(fps(&n), (2500.0, true));
        n.set(FILTER, "changeFps", "").unwrap();
        n.set(FILTER, "vsQTGMC:fps", "normal").unwrap();
        n.set(FILTER, "vsUsestd.BoxBlur", "true").unwrap();
        n.set(FILTER, "vsstd.BoxBlur:hradius", "-5").unwrap();
        let report = n.preview(3, 1, 0).unwrap_err();
        assert!(report.contains("radius") && report.contains("VAPOURSYNTH SCRIPT"), "{report}");
        n.set(FILTER, "vsstd.BoxBlur:hradius", "").unwrap();
        n.set(FILTER, "vsUsezsmooth.RemoveGrain", "true").unwrap();
        assert!(n.preview(3, 1, 0).unwrap_err().ends_with("fill in Method first"));
        n.set(FILTER, "vszsmooth.RemoveGrain:mode", "4").unwrap();
        n.preview(3, 1, 0).unwrap();
        n.set(FILTER, "vsUsezsmooth.RemoveGrain", "false").unwrap();
        for (on, used) in [("false", false), ("true", true)] {
            n.set(FILTER, "filtersOn", on).unwrap();
            assert_eq!(n.script(n.media.as_ref().unwrap(), true).unwrap().0.contains("motor.apply"), used);
        }
        n.set(FILTER, "vsUsestd.BoxBlur", "false").unwrap();
        let convert = |n: &mut Native, name: &str, set: &[(&str, &str, &str)]| {
            n.set(MAIN, "output", &dir.join(name).to_string_lossy()).unwrap();
            for (m, f, v) in set {
                n.set(m, f, v).unwrap();
            }
            n.add(false).unwrap();
            let id = queue::runs().last().unwrap().id.clone();
            fs::write(data_dir().join("fila").join(&id).join("ir"), "").unwrap();
            queue::work().unwrap();
            let run = queue::runs().into_iter().find(|r| r.id == id).unwrap();
            let log = fs::read_to_string(data_dir().join("fila").join(&id).join("log")).unwrap_or_default();
            assert_eq!(run.state, "FINISHED", "{name}: {log}\n{}", run.jobs[0].command);
            // The remaining time is worked out from the frames foretold.
            let file = |n: &str| fs::read_to_string(data_dir().join("fila").join(&id).join(n)).unwrap();
            let foretold = serde_json::from_str::<Value>(&file("job.json")).unwrap()["frames"].as_i64().unwrap();
            let made: i64 = file("progresso").lines().rev().find_map(|l| l.strip_prefix("frame=")).unwrap().trim().parse().unwrap();
            assert!((made - foretold).abs() <= 2, "{name}: {made} frames, not {foretold}");
            queue::act("remove", &id).unwrap();
            let m = read_media(Path::new(&run.output), 0).unwrap();
            let s = probe(&["-show_streams", "-show_chapters"], Path::new(&run.output)).unwrap();
            (m, s)
        };
        let (m, s) = convert(&mut n, "a.mkv", &[(MAIN, "videoHandling", "FFV1")]);
        assert_eq!((m.video.par, m.video.scan, s["streams"][0]["pix_fmt"].as_str()), ((213, 250), "progressive", Some("yuv422p10le")));
        assert_eq!((m.audio.len(), m.subs.len(), m.attachments.len(), m.audio[1].lang.as_str(), m.audio[0].codec.as_str()), (2, 1, 1, "por", "flac"));
        assert!(m.chapters.contains("Two") && (m.duration - 2.0).abs() < 0.1);
        let sound = [(MAIN, "videoHandling", "x265"), (MAIN, "audioHandling", "convert all"), (AUDIO, "a1.use", "false"), (AUDIO, "a0.delay", "250"), (AUDIO, "a0.sides", "left"), (AUDIO, "a0.hum", "60"), (AUDIO, "a0.hiss", "medium"), (AUDIO, "a0.rumble", "true"), (AUDIO, "a0.clicks", "true"), (AUDIO, "a0.clipping", "true"), (FILTER, "squarePixels", "true"), (FILTER, "cropTop", "8"), (FILTER, "changeFps", "25")];
        let (m, _) = convert(&mut n, "b.mp4", &sound);
        assert_eq!((m.video.par, m.audio.len(), m.audio[0].codec.as_str(), m.subs[0].codec.as_str()), ((1, 1), 1, "aac", "mov_text"));
        assert_eq!((m.video.width, m.video.height), (614, 472));
        let cut = [(MAIN, "videoHandling", "x264"), (FILTER, "changeFps", ""), (FILTER, "cuts", "0-9; 30-39"), (SUBS, "s0.burn", "true"), ("x264Model", "b:v", "1M"), ("x264Model", "twoPass", "true"), (FILTER, "vsUsestd.BoxBlur", "true"), (FILTER, "vsstd.BoxBlur:hradius", "2"), (FILTER, "vsUseQTGMC", "true"), (FILTER, "vsQTGMC:fps", "double")];
        let (m, _) = convert(&mut n, "c.mkv", &cut);
        assert!((m.duration - 20.0 * 1001.0 / 30000.0).abs() < 0.1, "{}", m.duration);
        // Cut by the time of the source, though there are twice as many frames now.
        assert_eq!((m.subs.len(), (m.video.fps.0 as f64 / m.video.fps.1 as f64).round()), (0, 60.0));
        n.handle(Cmd::Set { model: FILTER.into(), field: "vsQTGMC:fps".into(), value: "normal".into() }).unwrap();
        for (codec, _) in n.codecs.clone() {
            // The driver may be missing.
            if !codec.starts_with("NVEnc") {
                let set = [(MAIN, "videoHandling", codec), (FILTER, "resizeWidth", "320"), (FILTER, "resizeHeight", "240"), (FILTER, "vsUseQTGMC", "false")];
                convert(&mut n, &format!("{codec}.mkv"), &set);
            }
        }
        for ((name, _, pix), profile) in PRORES.into_iter().zip(["Proxy", "LT", "Standard", "HQ", "4444", "XQ"]) {
            let (_, s) = convert(&mut n, &format!("{name}.mov"), &[(MAIN, "videoHandling", "ProRes"), ("ProResModel", "profile", name)]);
            let (got, colour) = (text(&s["streams"][0]["profile"]), text(&s["streams"][0]["pix_fmt"]));
            assert!(got.ends_with(profile) && colour[..7] == pix[..7], "{name}: {got} {colour}");
        }
        drop((rx, n));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn typed_lists_are_read() {
        assert_eq!(parse_cuts("0-99; 500-800"), Ok(vec![(0, 99), (500, 800)]));
        assert!(parse_cuts("9-1").is_err() && parse_cuts("x").is_err());
        assert_eq!((rate("23.976"), rate("25"), rate("30000/1001")), (Ok((24000, 1001)), Ok((25000, 1000)), Ok((30000, 1001))));
        assert_eq!(shell_words("-a 'b c' \"\""), Ok(vec!["-a".into(), "b c".into(), String::new()]));
        let c = chapter_file("1:00 B=2; 0:00 A", 90.0).unwrap();
        assert!(c.contains("START=0\nEND=60000\ntitle=A\n") && c.contains("START=60000\nEND=90000\ntitle=B\\=2\n"));
    }
}
