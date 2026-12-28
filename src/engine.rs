//! Runs Hybrid without a window and talks to its local HTTP API (`--clinput`).
use crate::model::*;
use eframe::egui::{ColorImage, Context};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::{fs::{DirBuilderExt, MetadataExt}, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

pub type Res<T> = Result<T, String>;

pub enum Cmd {
    Load(PathBuf),
    /// Reads a model's fields.
    Model(String),
    Set { model: String, field: String, value: String },
    Add { start: bool },
    /// `/jobs/<action>` for one run.
    Job { action: &'static str, id: String },
    /// `times`: into how many parts each frame of the source is divided; `frame` counts those.
    /// `ahead`: how many seconds from there on to make already.
    Preview { frame: u32, times: u32, ahead: u32 },
    /// Asks how full the preview's buffer is.
    Buffer,
    Script,
    /// Presses one of Hybrid's own buttons: it must be on the open tab.
    Click { tab: String, sub: Option<String>, widget: &'static str, model: String },
    Quit { save: bool },
}

pub enum Msg {
    Ready { version: String },
    Fatal(String),
    Busy(Option<String>),
    Notice { error: bool, text: String },
    Source(Source),
    /// The tabs of every tab bar in Hybrid's window, the main one first.
    Tabs(Vec<Vec<String>>),
    Log(Vec<String>),
    Model(String, Vec<Field>),
    Jobs(Vec<Run>),
    Progress { percent: f32, fps: f32, rest: String, app: String },
    /// `pars`: the pixel aspect ratio of each picture. `times`: how many frames the result has for one of the source.
    Preview { frame: u32, before: ColorImage, after: ColorImage, pars: [f32; 2], times: u32 },
    /// Frames of the preview that are made from the one on screen on, and how many will be.
    Buffer { ready: u32, goal: u32 },
    /// Frames per second of the result, and whether that is certain.
    Rate { fps: f64, sure: bool },
    Script(String),
    Update(crate::update::Update),
    Dialog(Option<Dialog>),
    Picked { output: bool, path: PathBuf },
    Closed,
}

#[derive(Clone, PartialEq)]
pub struct Dialog {
    pub id: i64,
    pub title: String,
    pub text: String,
    pub buttons: Vec<String>,
}

/// Sends messages to the window and wakes it.
#[derive(Clone)]
pub struct Out {
    pub tx: Sender<Msg>,
    pub ctx: Context,
}

impl Out {
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        self.ctx.request_repaint();
    }
    fn error(&self, text: String) {
        self.send(Msg::Notice { error: true, text });
    }
}

#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    url: String,
    token: String,
}

impl Client {
    fn new(handshake: &Value) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(180)))
            .proxy(None)
            .build()
            .into();
        Client { agent, url: text(&handshake["url"]), token: text(&handshake["token"]) }
    }

    /// Err carries Hybrid's own explanation.
    fn answer(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Res<Value> {
        let mut r = r.map_err(|e| format!("No answer from the engine: {e}"))?;
        let ok = r.status().is_success();
        // The filter descriptions are 8.8 MB in Hybrid 2026.12.02.1, close to ureq's default limit of 10 MB.
        let v: Value = r.body_mut().with_config().limit(256 << 20).read_json().map_err(|e| e.to_string())?;
        if ok { Ok(v) } else { Err(v["error"].as_str().unwrap_or("Hybrid refused the request").into()) }
    }

    pub fn get(&self, path: &str, query: &[(&str, &str)]) -> Res<Value> {
        let r = self.agent.get(format!("{}{path}", self.url)).header("X-Hybrid-Token", &self.token);
        Self::answer(r.query_pairs(query.iter().copied()).call())
    }

    pub fn post(&self, path: &str, body: Value) -> Res<Value> {
        let r = self.agent.post(format!("{}{path}", self.url)).header("X-Hybrid-Token", &self.token);
        Self::answer(r.send_json(body))
    }

    fn last_event(&self) -> Res<u64> {
        Ok(self.get("/status", &[])?["lastEvent"].as_u64().unwrap_or(0))
    }

    fn events(&self, since: u64, types: &str) -> Res<(Vec<Value>, u64)> {
        let v = self.get("/events", &[("since", &since.to_string()), ("types", types), ("limit", "1000")])?;
        let list = v["events"].as_array().cloned().unwrap_or_default();
        Ok((list, v["lastEvent"].as_u64().unwrap_or(since)))
    }

    fn value(&self, model: &str, field: &str) -> Res<String> {
        let v = self.get("/get", &[("model", model), ("field", field)])?;
        Ok(text(&v["field"]["value"]))
    }

    fn set(&self, model: &str, field: &str, value: &str) -> Res<Value> {
        self.post("/set", json!({"model": model, "field": field, "value": value}))
    }
}

#[cfg(target_os = "linux")]
fn base_dir() -> Res<PathBuf> {
    let me = fs::metadata("/proc/self").map_err(|e| e.to_string())?.uid();
    let dir = std::env::temp_dir().join(format!("transmuta-{me}"));
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(format!("{}: {e}", dir.display()));
    }
    // /tmp is shared: a folder made by someone else could hand us a fake engine.
    let owner = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
    if !owner.is_dir() || owner.uid() != me {
        return Err(format!("{} belongs to another user", dir.display()));
    }
    Ok(dir)
}

#[cfg(target_os = "linux")]
fn find_appimage() -> Res<PathBuf> {
    if let Some(p) = std::env::var_os("HYBRID_APPIMAGE") {
        return Ok(p.into());
    }
    let dir = std::env::home_dir().unwrap_or_default().join("Applications/Hybrid");
    fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "AppImage"))
        .max()
        .ok_or_else(|| {
            format!("No Hybrid AppImage in {}. Set the variable HYBRID_APPIMAGE to the file.", dir.display())
        })
}

#[cfg(target_os = "linux")]
fn hybrid_running() -> bool {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim() == "Hybrid"))
}

#[cfg(not(target_os = "linux"))]
fn connect() -> Res<Client> {
    Err("The original engine is only for Linux".into())
}

/// Attaches to an engine left running by an earlier window, or starts one.
#[cfg(target_os = "linux")]
fn connect() -> Res<Client> {
    let dir = base_dir()?;
    let file = dir.join("hybrid-clinput.json");
    let read = || -> Option<Client> {
        let c = Client::new(&serde_json::from_str(&fs::read_to_string(&file).ok()?).ok()?);
        c.get("/status", &[]).ok().map(|_| c)
    };
    if let Some(c) = read() {
        return Ok(c);
    }
    if hybrid_running() {
        return Err("The original Hybrid is open. Close it first: both write the same queue in ~/.hybrid.".into());
    }
    let _ = fs::remove_file(&file);
    let app = find_appimage()?;
    let log = fs::File::create(dir.join("engine.log")).map_err(|e| e.to_string())?;
    let mut child = Command::new(&app)
        .args(["--clinput=0", "-platform", "offscreen"])
        .env("TMPDIR", &dir)
        .stdin(Stdio::null())
        .stderr(log.try_clone().map_err(|e| e.to_string())?)
        .stdout(log)
        .process_group(0) // Ctrl+C in a terminal must not kill a running encode.
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", app.display()))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(90) {
        if let Some(c) = read() {
            std::thread::spawn(move || child.wait());
            return Ok(c);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("Hybrid closed while starting ({status}). See {}/engine.log", dir.display()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    Err(format!("Hybrid did not answer within 90 s. See {}/engine.log", dir.display()))
}

const FILTERS: &str = "FilteringModel";

struct Worker {
    c: Client,
    out: Out,
    meta: HashMap<String, HashMap<String, Meta>>,
    tabs: Vec<Vec<String>>,
}

/// Models whose tabs are always there. The others move when a tab is added or the codec changes.
pub const FIXED: [&str; 5] = ["MainTabModel", "FilteringModel", "GlobalDataModel", "ChapterModel", "JobManagerModel"];

/// Present when the person chose the original engine.
pub fn original_flag() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join(".config/transmuta/motor-original")
}

pub fn run(rx: Receiver<Cmd>, out: Out) {
    let c = match connect().and_then(|c| {
        c.get("/waitFor", &[("state", "ready"), ("since", "0"), ("timeout", "90000")])?;
        Ok(c)
    }) {
        Ok(c) => c,
        Err(e) => return out.send(Msg::Fatal(e)),
    };
    let version = c.get("/status", &[]).map(|s| text(&s["version"])).unwrap_or_default();
    let mut w = Worker { c: c.clone(), out: out.clone(), meta: HashMap::new(), tabs: vec![] };
    if let Err(e) = w.tabs().and_then(|_| w.model("MainTabModel")) {
        return out.send(Msg::Fatal(e));
    }
    // After attaching to a running engine its source is still loaded.
    if let Ok(path) = c.value("MainTabModel", "input")
        && !path.is_empty()
        && let Ok(a) = c.get("/analysis", &[])
    {
        out.send(Msg::Source(parse_source(&a)));
    }
    out.send(Msg::Ready { version });
    let watcher = out.clone();
    std::thread::spawn(move || watch(c, watcher));
    if let Err(e) = w.model("FilteringModel") {
        out.error(e);
    }
    for cmd in rx {
        let quit = matches!(cmd, Cmd::Quit { .. });
        let label = match &cmd {
            Cmd::Load(_) => Some("Analysing the file…"),
            Cmd::Preview { .. } => Some("Rendering the preview…"),
            Cmd::Add { .. } => Some("Building the jobs…"),
            _ => None,
        };
        out.send(Msg::Busy(label.map(Into::into)));
        if let Err(e) = w.handle(cmd) {
            out.error(e);
        }
        out.send(Msg::Busy(None));
        if quit {
            return out.send(Msg::Closed);
        }
    }
}

impl Worker {
    fn handle(&mut self, cmd: Cmd) -> Res<()> {
        match cmd {
            Cmd::Load(p) => self.load(&p),
            Cmd::Model(m) => self.model(&m),
            Cmd::Set { model, field, value } => {
                let r = self.c.set(&model, &field, &value);
                // Hybrid changes dependent fields too, and a refused value must be undone on screen.
                self.tabs()?;
                self.model(&model)?;
                if model != "MainTabModel" {
                    self.model("MainTabModel")?;
                }
                r.map(|_| ())
            }
            Cmd::Add { start } => self.add(start),
            Cmd::Job { action, id } => {
                self.c.post(&format!("/jobs/{action}"), json!({"parentID": id}))?;
                self.jobs()
            }
            Cmd::Preview { frame, .. } => self.preview(frame),
            // Hybrid has none.
            Cmd::Buffer => Ok(()),
            Cmd::Script => {
                let v = self.c.get("/script", &[("type", "vs"), ("jobScript", "")])?;
                self.out.send(Msg::Script(text(&v["script"])));
                Ok(())
            }
            Cmd::Click { tab, sub, widget, model } => {
                let since = self.c.last_event()?;
                self.c.post("/tab", json!({"name": tab}))?;
                if let Some(sub) = sub {
                    self.c.post("/tab", json!({"widget": "tagTabWidget", "name": sub}))?;
                }
                self.c.post("/click", json!({"widget": widget}))?;
                let (events, _) = self.c.events(since, "HERROR,HPOPUP")?;
                self.model(&model)?;
                let why: Vec<String> = events.iter().map(|e| plain(&text(&e["text"]))).collect();
                if why.is_empty() { Ok(()) } else { Err(why.join("\n")) }
            }
            Cmd::Quit { save } => self.c.post("/quit", json!({"saveDefaults": save})).map(|_| ()),
        }
    }

    fn tabs(&mut self) -> Res<()> {
        let v = self.c.get("/tabs", &[("widget", "*")])?;
        let bars = v["tabWidgets"].as_array().into_iter().flatten();
        let tabs: Vec<Vec<String>> =
            bars.map(|b| b["tabs"].as_array().into_iter().flatten().map(text).collect()).collect();
        if tabs != self.tabs {
            self.meta.retain(|m, _| FIXED.contains(&m.as_str()));
            self.tabs = tabs.clone();
            self.out.send(Msg::Tabs(tabs));
        }
        Ok(())
    }

    fn model(&mut self, name: &str) -> Res<()> {
        if !self.meta.contains_key(name) {
            let mut meta = HashMap::new();
            // /find needs a text; every field name has at least one vowel.
            for vowel in ["a", "e", "i", "o", "u"] {
                let q = [("text", vowel), ("model", name), ("limit", "50000"), ("full", "1")];
                parse_meta(&self.c.get("/find", &q)?, &mut meta);
            }
            self.meta.insert(name.into(), meta);
        }
        let pages: &[&str] = match name {
            "MainTabModel" => &["HMainTab"],
            "FilteringModel" => &["HFilteringTab", "HResizeTab"],
            "AudioModel" => &["HAudioTab"],
            "SubtitleModel" => &["HSubtitleTab"],
            "TagModel" => &["HTagTab"],
            "ChapterModel" => &["HChapterTab"],
            "GlobalDataModel" => &["HMiscTab"],
            "JobManagerModel" => &["HJobManagerTab"],
            _ => &["VideoTabView"],
        };
        let mut layout = HashMap::new();
        for page in pages {
            // Fails for a tab that is not there now; its fields then have no place, as in Hybrid.
            if let Ok(v) = self.c.get("/sizes", &[("widget", page)]) {
                parse_layout(&v, &mut layout);
            }
        }
        let dump = self.c.get("/dump", &[("model", name), ("full", "1")])?;
        self.out.send(Msg::Model(name.into(), parse_fields(&dump, &self.meta[name], &layout)));
        Ok(())
    }

    fn jobs(&self) -> Res<()> {
        self.out.send(Msg::Jobs(parse_runs(&self.c.get("/jobs", &[])?)));
        Ok(())
    }

    fn load(&mut self, path: &Path) -> Res<()> {
        let path_text = path.to_str().ok_or("The file's path is not UTF-8")?;
        let mut since = self.c.last_event()?;
        self.c.post("/input", json!({"path": path_text}))?;
        let start = Instant::now();
        'wait: loop {
            let (events, last) = self.c.events(since, "HERROR,HANALYSE")?;
            since = last;
            for e in events {
                let t = text(&e["text"]);
                if e["types"].as_array().is_some_and(|a| a.iter().any(|t| t == "HERROR")) {
                    return Err(plain(&t));
                }
                if t.contains("completely analysed") {
                    break 'wait;
                }
            }
            if start.elapsed() > Duration::from_secs(300) {
                return Err("The analysis took more than 5 minutes".into());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        self.out.send(Msg::Source(parse_source(&self.c.get("/analysis", &[])?)));
        let ext = Path::new(&self.c.value("MainTabModel", "output")?).extension().map(|e| e.to_string_lossy().into_owned());
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let out = path.with_file_name(format!("{stem} - convertido.{}", ext.unwrap_or("mkv".into())));
        let out = safe_output(&out.to_string_lossy(), &self.c.value("MainTabModel", "videoHandling")?, |p| p.exists());
        self.c.set("MainTabModel", "output", &out.to_string_lossy())?;
        self.model("MainTabModel")?;
        if self.c.value(FILTERS, "inputParW")? == "1000"
            && let Ok(n @ 1..1000) = self.c.value(FILTERS, "inputParH")?.parse()
        {
            self.set_par("inputPar", n)?;
        }
        // The analysis also changes filter fields such as the scan type.
        self.model("FilteringModel")
    }

    fn set_par(&self, field: &str, n: u32) -> Res<()> {
        let (w, h) = safe_par(n);
        self.c.set(FILTERS, &format!("{field}W"), &w.to_string())?;
        self.c.set(FILTERS, &format!("{field}H"), &h.to_string())?;
        Ok(())
    }

    fn add(&mut self, start: bool) -> Res<()> {
        // Someone may have typed the form that Hybrid turns around.
        for field in ["inputPar", "outputPar"] {
            if self.c.value(FILTERS, &format!("{field}H"))? == "1000"
                && let Ok(n @ 1..1000) = self.c.value(FILTERS, &format!("{field}W"))?.parse()
            {
                self.set_par(field, n)?;
                self.model(FILTERS)?;
            }
        }
        let wanted = self.c.value("MainTabModel", "output")?;
        let parent = Path::new(&wanted).parent().filter(|p| p.is_dir());
        if parent.is_none() {
            return Err("Choose an output file in a folder that exists".into());
        }
        let queued: Vec<PathBuf> = parse_runs(&self.c.get("/jobs", &[])?)
            .into_iter()
            .filter(|r| r.state != "FINISHED")
            .map(|r| r.output.into())
            .collect();
        let output = safe_output(&wanted, &self.c.value("MainTabModel", "videoHandling")?, |p| p.exists() || queued.iter().any(|q| q == p));
        if output != Path::new(&wanted) {
            self.c.set("MainTabModel", "output", &output.to_string_lossy())?;
            self.model("MainTabModel")?;
            let text = format!("Output changed to {}", output.display());
            self.out.send(Msg::Notice { error: false, text });
        }
        let since = self.c.last_event()?;
        // These codecs get their aspect ratio only from mkvmerge, which Hybrid skips for a lone video track.
        // An empty tag makes it run and adds no text to the file.
        let force_mux = output.extension().is_some_and(|e| e.eq_ignore_ascii_case("mkv"))
            && matches!(self.c.value("MainTabModel", "videoHandling")?.as_str(), "FFV1" | "FFvHuff" | "UT Video" | "Cineform HD")
            && self.c.value(FILTERS, "outputParW")? != self.c.value(FILTERS, "outputParH")?
            && self.c.value("TagModel", "taggingList")?.is_empty();
        if force_mux {
            self.c.set("TagModel", "taggingList", "Container;;;;;")?;
        }
        let added = self.c.post("/jobs/add", json!({"brief": true}));
        if force_mux {
            self.c.set("TagModel", "taggingList", "")?;
        }
        let ids = added.as_ref().ok().and_then(|v| v["added"].as_array().cloned()).unwrap_or_default();
        if ids.is_empty() {
            let (events, _) = self.c.events(since, "HERROR,HPOPUP")?;
            let why: Vec<String> = events.iter().map(|e| plain(&text(&e["text"]))).collect();
            return Err(if why.is_empty() { "Hybrid did not create the job".into() } else { why.join("\n") });
        }
        if start {
            for id in ids {
                self.c.post("/jobs/start", json!({"parentID": id}))?;
            }
        }
        self.jobs()
    }

    fn preview(&self, frame: u32) -> Res<()> {
        let since = self.c.last_event()?;
        let body = json!({"outputs": ["filtered", "original"], "frames": [frame], "maxWidth": 1280});
        self.c.post("/inspect/start", body)?;
        let since = since.to_string();
        self.c.get("/waitFor", &[("state", "inspect"), ("since", &since), ("timeout", "170000")])?;
        let v = self.c.get("/inspect", &[])?;
        let load = |which: &str| -> Res<ColorImage> {
            let png = v["result"]["frames"][0][which]["png"].as_str().ok_or_else(|| {
                let e = text(&v["error"]);
                if e.is_empty() { "The preview gave no picture".to_string() } else { plain(&e) }
            })?;
            let img = image::open(png).map_err(|e| e.to_string())?.to_rgba8();
            Ok(ColorImage::from_rgba_unmultiplied([img.width() as _, img.height() as _], &img))
        };
        self.out.send(Msg::Preview { frame, before: load("original")?, after: load("filtered")?, pars: [1.0; 2], times: 1 });
        Ok(())
    }
}

/// Strips the HTML Hybrid puts into its messages.
pub fn plain(s: &str) -> String {
    let s = s.rsplit("</style>").next().unwrap_or(s).replace("</p>", "\n").replace("<br />", "\n");
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&nbsp;", " ").replace("&amp;", "&");
    out.trim().into()
}

/// Follows progress, jobs and dialogs on its own thread, so that a long command does not freeze them.
fn watch(c: Client, out: Out) {
    let mut since = c.last_event().unwrap_or(0);
    let mut log_since = 0;
    let mut failures = 0;
    let mut dialog: Option<Dialog> = None;
    loop {
        let mut tick = || -> Res<(u64, Option<Dialog>)> {
            let (events, last) = c.events(since, "progress")?;
            if let Some(e) = events.iter().rev().find(|e| e["application"].is_string()) {
                out.send(Msg::Progress {
                    percent: e["percent"].as_f64().unwrap_or(0.0) as f32,
                    fps: e["fps"].as_f64().unwrap_or(0.0) as f32,
                    rest: text(&e["restTime"]),
                    app: text(&e["application"]),
                });
            }
            let (lines, _) = c.events(log_since, "HYLOG,HERROR,HPOPUP")?;
            if let Some(e) = lines.last() {
                log_since = e["seq"].as_u64().unwrap_or(last);
                out.send(Msg::Log(lines.iter().map(|e| plain(&text(&e["text"]))).filter(|l| !l.is_empty()).collect()));
            }
            out.send(Msg::Jobs(parse_runs(&c.get("/jobs", &[])?)));
            let v = c.get("/dialogs", &[])?;
            let open = v["dialogs"].as_array().and_then(|a| a.first()).map(|d| Dialog {
                id: d["id"].as_i64().unwrap_or(0),
                title: text(&d["title"]),
                text: plain(&text(&d["text"])),
                buttons: d["buttons"].as_array().into_iter().flatten().map(|b| text(&b["text"])).collect(),
            });
            Ok((last, open))
        };
        match tick() {
            Ok((last, open)) => {
                since = last;
                failures = 0;
                if open != dialog {
                    out.send(Msg::Dialog(open.clone()));
                    dialog = open;
                }
            }
            Err(e) => {
                failures += 1;
                if failures == 5 {
                    return out.send(Msg::Fatal(format!("Hybrid's engine stopped answering. {e}")));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Answers a dialog. Runs outside the worker, which may be waiting for this very answer.
pub fn answer_dialog(id: i64, button: Option<String>, out: Out) {
    std::thread::spawn(move || {
        let body = match button {
            Some(b) => json!({"id": id, "button": b}),
            None => json!({"id": id, "reject": true}),
        };
        if let Err(e) = connect().and_then(|c| c.post("/dialog", body)) {
            out.error(e);
        }
    });
}
