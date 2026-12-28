#![windows_subsystem = "windows"]
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod engine;
mod model;
mod native;
mod preview;
mod problems;
mod queue;
mod search;
mod simple;
mod update;

use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Ui, Vec2, vec2};
use engine::{Cmd, Dialog, Msg, Out};
use model::*;
use preview::Preview;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use update::Update;

const ACCENT: Color32 = Color32::from_rgb(232, 145, 70);
const OK: Color32 = Color32::from_rgb(120, 190, 130);
const BAD: Color32 = Color32::from_rgb(235, 110, 100);

fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some("--fila") {
        if let Err(e) = queue::work() {
            eprintln!("{e}");
        }
        return Ok(());
    }
    let show = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        problems::save("Fault in Transmuta itself", &format!("{p}\n\nSTACK\n{}", std::backtrace::Backtrace::force_capture()));
        show(p);
    }));
    let file = std::env::args_os().nth(1).map(PathBuf::from).map(|p| std::path::absolute(&p).unwrap_or(p));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Transmuta")
            .with_app_id("transmuta")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/transmuta.png")).expect("embedded icon"))
            .with_inner_size([1320.0, 780.0])
            .with_min_inner_size([900.0, 560.0]),
        // The window library takes dropped files only through X11, which a Wayland desktop offers too.
        // shortcut: X11 for everybody, back to Wayland when winit 0.31 (it has drag and drop there) is in eframe.
        #[cfg(target_os = "linux")]
        event_loop_builder: std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()).then(|| {
            Box::new(|b: &mut _| _ = winit::platform::x11::EventLoopBuilderExtX11::with_x11(b)) as eframe::EventLoopBuilderHook
        }),
        ..Default::default()
    };
    let ended = eframe::run_native("transmuta", options, Box::new(|cc| Ok(Box::new(App::new(cc, file)))));
    update::after();
    ended
}

/// Pages of our own, opened from the "Tools" menu.
const SEARCH: &str = "Find a setting";
const SCRIPT: &str = "Script";
const ERRORS: &str = "Errors";

struct App {
    tx: Sender<Cmd>,
    rx: Receiver<Msg>,
    out: Out,
    /// Our own engine, not the original Hybrid.
    native: bool,
    version: Option<String>,
    fatal: Option<String>,
    busy: Option<String>,
    notice: Option<(bool, String)>,
    dialog: Option<Dialog>,
    /// Hybrid's tab bars, the main one first.
    tabs: Vec<Vec<String>>,
    tab: String,
    /// Open sub-tab per tab path.
    sub: HashMap<String, String>,
    help: Option<(String, String)>,
    show_help: bool,
    show_preview: bool,
    log: Vec<String>,
    problems: Vec<problems::Problem>,
    source: Option<Source>,
    models: HashMap<String, Vec<Field>>,
    requested: Vec<String>,
    filters: Vec<Filter>,
    /// Text being typed, per "model/field", until it is sent.
    edits: HashMap<String, String>,
    only_on: bool,
    /// Fields of FilteringModel that belong to a filter card.
    in_filter: Vec<bool>,
    search: String,
    /// The only kind of filter to search, or empty.
    kind: String,
    all_model: String,
    runs: Vec<Run>,
    progress: Option<(f32, f32, String, String)>,
    /// Frames per second of the result, and whether that is certain.
    rate: Option<(f64, bool)>,
    preview: Preview,
    /// When a setting that shows in the preview was last changed.
    changed: Option<Instant>,
    /// The sound is converted only because of a cut.
    sound_for_cut: bool,
    script: String,
    save_on_quit: bool,
    ask_close: bool,
    credits: bool,
    /// A newer version, and how far its download is once it was asked for.
    update: Option<(update::New, Option<u8>)>,
    simple: simple::State,
    quitting: bool,
    close_now: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext, file: Option<PathBuf>) -> Self {
        style(&cc.egui_ctx);
        let (tx, worker_rx) = channel();
        let (msg_tx, rx) = channel();
        let out = Out { tx: msg_tx, ctx: cc.egui_ctx.clone() };
        let worker_out = out.clone();
        let native = !cfg!(target_os = "linux") || !engine::original_flag().exists();
        let run = if native { native::run } else { engine::run };
        std::thread::spawn(move || run(worker_rx, worker_out));
        if let Some(f) = file {
            let _ = tx.send(Cmd::Load(f));
        }
        App {
            tx,
            rx,
            out,
            native,
            version: None,
            fatal: None,
            busy: None,
            notice: None,
            dialog: None,
            tabs: vec![],
            tab: "Base".into(),
            sub: HashMap::new(),
            help: None,
            show_help: true,
            show_preview: true,
            log: vec![],
            problems: problems::load(),
            source: None,
            models: HashMap::new(),
            requested: vec![],
            filters: vec![],
            edits: HashMap::new(),
            only_on: false,
            in_filter: vec![],
            search: String::new(),
            kind: String::new(),
            all_model: "MainTabModel".into(),
            runs: vec![],
            progress: None,
            rate: None,
            preview: Preview::new(),
            changed: None,
            sound_for_cut: false,
            script: String::new(),
            save_on_quit: false,
            ask_close: false,
            credits: false,
            update: None,
            simple: Default::default(),
            quitting: false,
            close_now: false,
        }
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    /// For commands that use the settings: the button is drawn before the field that was being typed in,
    /// so its text would only be sent after the command.
    fn send_with_edits(&mut self, c: Cmd) {
        for (key, value) in std::mem::take(&mut self.edits) {
            if let Some((model, field)) = key.split_once('/')
                && self.field(model, field).is_some_and(|f| f.value != value)
            {
                self.set(model, field, value);
            }
        }
        self.send(c);
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Ready { version } => self.version = Some(version),
                Msg::Fatal(e) => {
                    self.fatal = Some(e);
                    self.close_now |= self.quitting;
                }
                Msg::Busy(b) => self.busy = b,
                Msg::Notice { error, text } => {
                    if error {
                        self.preview.failed();
                        // Our own engine has written a fuller report by now.
                        if !self.native {
                            problems::save("Original engine", &text);
                        }
                        self.problems = problems::load();
                    }
                    self.notice = Some((error, text));
                }
                Msg::Source(s) => {
                    self.preview.open(s.frames, s.fps);
                    self.preview.begin();
                    self.source = Some(s);
                    self.notice = None;
                }
                Msg::Tabs(tabs) => {
                    // Only the codec tab changes its name; stay on it.
                    let main = &tabs[0];
                    if !main.contains(&self.tab) && ![SEARCH, SCRIPT, ERRORS].contains(&self.tab.as_str()) {
                        let codec = self.tabs.first().is_some_and(|old| old.get(1) == Some(&self.tab));
                        self.tab = main[codec as usize].clone();
                    }
                    self.tabs = tabs;
                    self.requested.clear();
                    self.models.retain(|m, _| engine::FIXED.contains(&m.as_str()));
                }
                Msg::Log(lines) => {
                    self.log.extend(lines);
                    let extra = self.log.len().saturating_sub(5000);
                    self.log.drain(..extra);
                }
                Msg::Model(name, fields) => {
                    if name == "FilteringModel" {
                        self.filters = group_filters(&fields);
                        self.in_filter = vec![false; fields.len()];
                        for f in &self.filters {
                            for &i in f.basic.iter().chain(&f.advanced).chain([&f.switch]) {
                                self.in_filter[i] = true;
                            }
                        }
                    }
                    self.models.insert(name, fields);
                }
                Msg::Jobs(r) => {
                    if !r.iter().any(Run::active) {
                        self.progress = None;
                    }
                    for new in &r {
                        let old = self.runs.iter().find(|o| o.id == new.id);
                        if old.is_some_and(|o| o.state != new.state) {
                            match new.state.as_str() {
                                "FINISHED" => self.notice = Some((false, format!("Done: {}", new.output))),
                                "CRASHED" => {
                                    let step = new.failed_step();
                                    let t = format!("The conversion failed at step \"{step}\": {}. Check that the container accepts this codec.", new.output);
                                    self.notice = Some((true, t));
                                }
                                _ => {}
                            }
                        }
                    }
                    self.runs = r;
                }
                Msg::Progress { percent, fps, rest, app } => self.progress = Some((percent, fps, rest, app)),
                Msg::Preview { frame, before, after, pars, times } => self.preview.received(ctx, frame, [before, after], pars, times),
                Msg::Buffer { ready, goal } => self.preview.buffer = (ready, goal),
                Msg::Rate { fps, sure } => self.rate = Some((fps, sure)),
                Msg::Script(s) => self.script = s,
                Msg::Update(u) => match (u, &mut self.update) {
                    (Update::Found(new), _) => self.update = Some((new, None)),
                    (Update::Percent(n), Some((_, percent))) => *percent = Some(n),
                    (Update::Ready, _) => self.quit(),
                    (Update::Failed(e), _) => {
                        self.update = None;
                        self.notice = Some((true, format!("Could not update: {e}")));
                    }
                    _ => {}
                },
                Msg::Dialog(d) => self.dialog = d,
                Msg::Picked { output: false, path } => self.send(Cmd::Load(path)),
                Msg::Picked { output: true, path } => self.set("MainTabModel", "output", path.to_string_lossy().into()),
                Msg::Closed => self.close_now = true,
            }
        }
    }

    fn field(&self, model: &str, name: &str) -> Option<&Field> {
        let list = self.models.get(model)?;
        list.binary_search_by(|f| f.name.as_str().cmp(name)).ok().map(|i| &list[i])
    }

    fn main_value(&self, name: &str) -> String {
        self.field("MainTabModel", name).map(|f| f.value.clone()).unwrap_or_default()
    }

    fn set(&mut self, model: &str, field: &str, value: String) {
        let Some(old) = self.field(model, field) else { return };
        let value = tidy(old, value);
        if value == old.value {
            return;
        }
        // Shown at once; the engine's answer replaces it.
        if let Some(f) = self.models.get_mut(model).and_then(|l| l.iter_mut().find(|f| f.name == field)) {
            f.value = value.clone();
        }
        self.send(Cmd::Set { model: model.into(), field: field.into(), value });
        if model == "FilteringModel" && !matches!(field, "ffmpegFilter" | "cuts") && self.in_use(field) {
            self.changed = Some(Instant::now());
        }
    }

    /// The switch for all filters. The original engine has none.
    fn filters_on(&self) -> bool {
        self.field("FilteringModel", "filtersOn").is_none_or(|f| f.value == "true")
    }

    /// False for the settings of a filter that is off.
    fn in_use(&self, field: &str) -> bool {
        let fields = &self.models["FilteringModel"];
        let i = fields.iter().position(|f| f.name == field);
        let owner = self.filters.iter().find(|f| f.basic.iter().chain(&f.advanced).any(|n| Some(*n) == i));
        owner.is_none_or(|f| fields[f.switch].value == "true" && self.filters_on())
    }

    /// The preview shows the cuts and has the buttons for them.
    fn follow_cuts(&mut self) {
        const M: &str = "MainTabModel";
        self.preview.can_cut = self.native;
        if let Some(cuts) = self.preview.new_cuts.take() {
            let sound = self.source.as_ref().is_some_and(|s| !s.audio.is_empty());
            if !cuts.is_empty() && sound && self.main_value("audioHandling") == "passthrough all" {
                self.sound_for_cut = true;
                self.set(M, "audioHandling", "convert all".into());
                self.notice = Some((false, "The sound will be converted too, because copied sound cannot be cut. Its codec is chosen with the audio settings.".into()));
            } else if cuts.is_empty() && std::mem::take(&mut self.sound_for_cut) && self.main_value("audioHandling") == "convert all" {
                self.set(M, "audioHandling", "passthrough all".into());
            }
            self.edits.remove("FilteringModel/cuts");
            self.set("FilteringModel", "cuts", cuts);
        }
        let text = self.field("FilteringModel", "cuts").map_or("", |f| &f.value);
        self.preview.kept = native::parse_cuts(text).unwrap_or_default();
    }

    /// Renders the preview again shortly after the last change, not at every step of a slider or key.
    fn follow_changes(&mut self, ctx: &egui::Context) {
        const REST: Duration = Duration::from_millis(250);
        let Some(at) = self.changed else { return };
        if ctx.input(|i| i.pointer.any_down()) || at.elapsed() < REST {
            return ctx.request_repaint_after(REST);
        }
        self.changed = None;
        if self.preview.auto {
            self.preview.refresh();
        }
    }

    fn need(&mut self, model: &str) {
        if !self.models.contains_key(model) && !self.requested.iter().any(|m| m == model) {
            self.requested.push(model.into());
            self.send(Cmd::Model(model.into()));
        }
    }

    /// One labelled row with the widget that fits the field.
    fn row(&mut self, ui: &mut Ui, model: &str, name: &str, label: Option<&str>) {
        ui.horizontal(|ui| self.cell(ui, model, name, label, true, true));
    }

    /// Fields that share a line in Hybrid share one here. `names` must be in Hybrid's order.
    fn rows(&mut self, ui: &mut Ui, model: &str, names: &[String]) {
        let fields: Vec<&Field> = names.iter().filter_map(|n| self.field(model, n)).filter(|f| f.shown()).collect();
        let cells: Vec<(Option<usize>, String, String, f32)> = fields
            .iter()
            .map(|f| {
                // Two "auto" next to each other say nothing; the names differ.
                let twin = f.named && fields.iter().filter(|o| o.label == f.label).count() > 1;
                let label = match f.name.as_str() {
                    // The engine reports the "to" between two numbers as the label of both.
                    "currentChapterStart" => "Chapter".into(),
                    "currentChapterEnd" => "to".into(),
                    "cropLeft" => "Crop Left".into(),
                    n if twin => humanize(n),
                    _ if f.named => f.label.clone(),
                    _ => String::new(),
                };
                // A cell is one block, which egui would squeeze into the rest of the line instead of wrapping it.
                let width = label.chars().count() as f32 * 7.5 + if f.kind == Kind::Bool { 32.0 } else { cell_width(f.kind) + 16.0 };
                (f.pos.as_ref().map(|p| p.row), f.name.clone(), label, width)
            })
            .collect();
        for line in cells.chunk_by(|a, b| a.0 == b.0) {
            ui.horizontal_wrapped(|ui| {
                for (i, (_, name, label, width)) in line.iter().enumerate() {
                    // A label moves to the next line together with the values that follow it.
                    let values = line[i + 1..].iter().take_while(|c| !label.is_empty() && c.2.is_empty());
                    let unit = width + values.map(|c| c.3).sum::<f32>();
                    if i > 0 && ui.available_size_before_wrap().x < unit {
                        ui.end_row();
                        ui.add_space(label_column(ui) + 8.0);
                    }
                    let label = if label.is_empty() && i == 0 { None } else { Some(label.as_str()) };
                    self.cell(ui, model, name, label, i == 0, line.len() == 1);
                }
            });
        }
    }

    /// `first`: starts a line, so its label gets the fixed column. `alone`: nothing follows on the line.
    fn cell(&mut self, ui: &mut Ui, model: &str, name: &str, label: Option<&str>, first: bool, alone: bool) {
        let Some(f) = self.field(model, name).cloned() else { return };
        let text = label.unwrap_or(&f.label).to_string();
        let column = label_column(ui);
        let mut width = cell_width(f.kind);
        let slider = alone && f.slider().is_some();
        if alone && (slider || matches!(f.kind, Kind::List | Kind::Text)) {
            width = (ui.max_rect().width() - column - 48.0).clamp(80.0, 300.0);
        }
        let mut new = None;
        let r = ui.horizontal(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            if f.kind == Kind::Bool {
                let mut on = f.value == "true";
                let left = ui.cursor().left();
                if ui.add_enabled(f.enabled, egui::Checkbox::new(&mut on, &text)).changed() {
                    new = Some(on.to_string());
                }
                if first && !alone {
                    ui.add_space((column - (ui.cursor().left() - left)).max(0.0));
                }
                return;
            }
            let color = if f.enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
            let shown = egui::Label::new(RichText::new(&text).color(color)).truncate();
            if first {
                let (rect, _) = ui.allocate_exact_size(vec2(column, 24.0), Sense::hover());
                ui.place(rect, |ui: &mut Ui| ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(shown)).inner);
            } else if !text.is_empty() {
                ui.label(RichText::new(&text).color(color));
            }
            ui.add_enabled_ui(f.enabled, |ui| {
                new = widget(ui, model, &f, &mut self.edits, width, slider);
                if let Some(d) = f.default.as_ref().filter(|d| alone && **d != f.value) {
                    let tip = format!("Back to: {}", if d.is_empty() { "auto" } else { d });
                    if ui.small_button("x").on_hover_text(tip).clicked() {
                        self.edits.remove(&format!("{model}/{}", f.name));
                        new = Some(d.clone());
                    }
                }
            });
        });
        if ui.rect_contains_pointer(r.response.rect) {
            let full = f.pos.as_ref().map_or("", |p| &p.tip);
            let tip = if full.is_empty() { f.tip.clone() } else { engine::plain(full) };
            let help = (format!("{}  ({})", f.label, f.name), tip);
            if self.help.as_ref() != Some(&help) {
                self.help = Some(help);
                ui.ctx().request_repaint();
            }
        }
        if let Some(v) = new {
            self.set(model, name, v);
        }
    }

    /// A framed group with Hybrid's title.
    fn group(&mut self, ui: &mut Ui, model: &str, group: &str, names: &[String]) {
        let title = group_title(group);
        let first = names.first().and_then(|n| self.field(model, n));
        // A group that can be switched off has its title on the check mark.
        let checkable = first.is_some_and(|f| f.kind == Kind::Bool && f.label == title);
        card(ui, if checkable { "" } else { &title }, |ui| self.rows(ui, model, names));
    }

    /// Fields that Hybrid shows directly on this tab: loose ones first, then the groups.
    fn groups(&mut self, ui: &mut Ui, model: &str, names: Vec<String>) {
        let mut groups: Vec<(String, Vec<String>)> = vec![(String::new(), vec![])];
        for n in names {
            let g = self.field(model, &n).and_then(|f| f.pos.as_ref()).map(|p| p.group.clone()).unwrap_or_default();
            match groups.iter_mut().find(|(name, _)| *name == g) {
                Some((_, list)) => list.push(n),
                None => groups.push((g, vec![n])),
            }
        }
        let loose = groups.remove(0).1;
        self.rows(ui, model, &loose);
        if groups.len() < 2 || ui.available_width() < 640.0 {
            for (g, names) in groups {
                self.group(ui, model, &g, &names);
            }
            return;
        }
        ui.columns(2, |cols| {
            let mut used = [0, 0];
            for (g, names) in groups {
                let c = (used[1] < used[0]) as usize;
                used[c] += names.len() + 2;
                self.group(&mut cols[c], model, &g, &names);
            }
        });
    }

    /// Any of Hybrid's tabs, built from the engine's description of it.
    fn page(&mut self, ui: &mut Ui, model: &str, path: Vec<String>, scrolled: bool) {
        self.need(model);
        if !self.models.contains_key(model) {
            ui.spinner();
            return;
        }
        let filtering = model == "FilteringModel";
        if (path == ["Filtering"] || path == ["Deinterlacing"]) && self.filter_search(ui) {
            return;
        }
        let Some(fields) = self.models.get(model) else { return };
        let mut names = vec![];
        let mut children: Vec<String> = vec![];
        let mut child = |tab: &[String]| {
            if tab.len() > path.len() && tab.starts_with(&path) && !children.contains(&tab[path.len()]) {
                children.push(tab[path.len()].clone());
            }
        };
        for (i, f) in fields.iter().enumerate() {
            if !f.shown() || filtering && self.in_filter[i] {
                continue;
            }
            if f.tab == path {
                names.push((f.order(), f.name.clone()));
            }
            child(&f.tab);
        }
        let mut cards = vec![];
        if filtering {
            for (i, f) in self.filters.iter().enumerate() {
                if f.tab == path {
                    cards.push(i);
                }
                child(&f.tab);
            }
        }
        names.sort();
        let names: Vec<String> = names.into_iter().map(|n| n.1).collect();
        // Hybrid has a tab set per filter engine (Vapoursynth, FFmpeg…). The fields of
        // those not in the window report shortened paths; the first best matching bar is the real one.
        let common = |bar: &Vec<String>| bar.iter().filter(|t| children.contains(t)).count();
        if let Some(bar) = self.tabs.iter().rev().max_by_key(|bar| (common(bar), usize::MAX - bar.len())) {
            children.sort_by_key(|c| bar.iter().position(|b| b == c));
            children.retain(|c| bar.contains(c));
        }
        if !scrolled && (children.is_empty() || !names.is_empty()) {
            return scroll(ui, |ui| self.page_body(ui, model, path, names, cards, children, true));
        }
        self.page_body(ui, model, path, names, cards, children, scrolled);
    }

    #[allow(clippy::too_many_arguments)]
    fn page_body(&mut self, ui: &mut Ui, model: &str, mut path: Vec<String>, names: Vec<String>, cards: Vec<usize>, children: Vec<String>, scrolled: bool) {
        if self.native && model == "FilteringModel" && path == ["Crop/Resize"] {
            self.sizes(ui);
        }
        self.groups(ui, model, names);
        for i in cards {
            self.filter(ui, i, false);
        }
        self.list_buttons(ui, model, &path);
        if path == ["Jobs", "Queue"] {
            self.queue(ui);
        }
        if children.is_empty() {
            return;
        }
        let key = path.join("/");
        let open = self.sub.get(&key).filter(|s| children.contains(s)).unwrap_or(&children[0]).clone();
        let picked = tab_bar(ui, &children, &open, 13.0);
        ui.add_space(4.0);
        path.push(open);
        self.page(ui, model, path, scrolled);
        if let Some(p) = picked {
            self.sub.insert(key, p);
        }
    }

    /// The lists of Hybrid (audio, subtitles, chapters, tags) with their buttons.
    fn list_buttons(&mut self, ui: &mut Ui, model: &str, path: &[String]) {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        let (list, buttons): (&str, &[(&str, &str)]) = match path[..] {
            ["Audio", "Base"] => ("audioQueue", &[("addAudioPushButton", "Add track"), ("removeAudioPushButton", "Remove")]),
            ["Subtitle"] => ("subtitleQueue", &[("addExternalSubPushButton", "Add subtitle"), ("removeExternalSubPushButton", "Remove")]),
            ["Chapter"] => (
                "Chapters",
                &[
                    ("addChaptersManuallyPushButton", "Add every X min"),
                    ("removeAllPushButton", "Remove all"),
                    ("importFromVideoPushButton", "Import from the video"),
                ],
            ),
            ["Tags", "Streams"] => (
                "taggingList",
                &[
                    ("addVideoTagPushButton", "Add to video"),
                    ("addAudioTagPushButton", "Add to audio"),
                    ("addSubtitleTagPushButton", "Add to subtitle"),
                    ("removeTagPushButton", "Remove"),
                ],
            ),
            ["Tags", "Container"] => ("taggingList", &[("addContainerTagPushButton", "Add"), ("removeTagPushButton", "Remove")]),
            _ => return,
        };
        let Some(value) = self.field(model, list).map(|f| f.value.replace(" :*: ", " · ")) else { return };
        card(ui, "List", |ui| {
            if list == "audioQueue" {
                self.row(ui, model, "audioInput", Some("Audio file"));
            }
            ui.horizontal_wrapped(|ui| {
                for (widget, text) in buttons {
                    if ui.button(*text).clicked() {
                        let (tab, sub) = (path[0].to_string(), path.get(1).filter(|_| path[0] == "Tags").map(|s| s.to_string()));
                        self.notice = None;
                        self.send_with_edits(Cmd::Click { tab, sub, widget, model: model.into() });
                    }
                }
            });
            let shown = if value.is_empty() { RichText::new("Empty").weak() } else { RichText::new(value).monospace().small() };
            ui.add(egui::Label::new(shown).wrap());
        });
    }

    fn pick(&self, output: bool) {
        let out = self.out.clone();
        let current = PathBuf::from(self.main_value("output"));
        std::thread::spawn(move || {
            let mut d = rfd::FileDialog::new();
            let picked = if output {
                if let Some(dir) = current.parent().filter(|p| p.is_dir()) {
                    d = d.set_directory(dir);
                }
                d.set_file_name(current.file_name().unwrap_or_default().to_string_lossy()).save_file()
            } else {
                d.set_title("Open video").pick_file()
            };
            if let Some(path) = picked {
                out.send(Msg::Picked { output, path });
            }
        });
    }

    fn menu(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Transmuta", |ui| {
                if ui.button("Open video…").clicked() {
                    self.pick(false);
                }
                if ui.button("Credits").clicked() {
                    self.credits = true;
                }
                if ui.button("Close").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Tools", |ui| {
                if ui.button(SEARCH).clicked() {
                    self.tab = SEARCH.into();
                }
                if ui.button("Vapoursynth script").clicked() {
                    self.tab = SCRIPT.into();
                    self.send_with_edits(Cmd::Script);
                }
                ui.separator();
                let other = if self.native { "Use the original engine (Hybrid)" } else { "Use Transmuta's own engine" };
                if cfg!(target_os = "linux") && ui.button(other).clicked() {
                    let flag = engine::original_flag();
                    let done = if self.native {
                        std::fs::create_dir_all(flag.parent().unwrap()).and_then(|_| std::fs::write(&flag, ""))
                    } else {
                        std::fs::remove_file(&flag)
                    };
                    self.notice = Some(match done {
                        Ok(()) => (false, "Takes effect the next time the program opens.".into()),
                        Err(e) => (true, e.to_string()),
                    });
                }
            });
            ui.menu_button("View", |ui| {
                ui.checkbox(&mut self.show_preview, "Preview");
                ui.checkbox(&mut self.preview.detached, "Preview in its own window");
                ui.checkbox(&mut self.show_help, "Help");
            });
            ui.menu_button("Defaults", |ui| {
                ui.checkbox(&mut self.save_on_quit, "Remember settings on exit")
                    .on_hover_text(if self.native {
                        "Saves the current settings as defaults in ~/.config/transmuta."
                    } else {
                        "Saves the current settings as defaults in ~/.hybrid. The original Hybrid will use them too."
                    });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{}{}", if self.native { "" } else { "Hybrid " }, self.version.as_deref().unwrap_or(""))).small().weak());
            });
        });
    }

    fn main_tabs(&mut self, ui: &mut Ui) {
        let mut tabs = self.tabs.first().cloned().unwrap_or_default();
        tabs.push(ERRORS.into());
        if !tabs.contains(&self.tab) {
            tabs.push(self.tab.clone());
        }
        if let Some(t) = tab_bar(ui, &tabs, &self.tab, 14.0) {
            if t == ERRORS {
                self.problems = problems::load();
            }
            self.tab = t;
        }
        ui.add_space(4.0);
    }

    fn active_filters(&self) -> Vec<usize> {
        let Some(f) = self.models.get("FilteringModel") else { return vec![] };
        (0..self.filters.len()).filter(|&i| f[self.filters[i].switch].value == "true").collect()
    }

    fn footer(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        if let Some((error, text)) = self.notice.clone() {
            ui.horizontal(|ui| {
                if ui.small_button("Close").clicked() {
                    self.notice = None;
                }
                let open = if self.classic() { self.tab == ERRORS } else { self.simple.page == ERRORS };
                if error && !open && ui.small_button("Show details").clicked() {
                    self.tab = ERRORS.into();
                    self.simple.page = ERRORS;
                }
                ui.add(egui::Label::new(RichText::new(text).color(if error { BAD } else { OK })).wrap());
            });
        }
        if let Some((percent, fps, rest, app)) = &self.progress {
            let mut t = format!("{app}  {percent:.0}%");
            if *fps > 0.0 {
                t += &format!("  ·  {fps:.1} fps");
            }
            if !rest.is_empty() {
                t += &format!("  ·  {rest} left");
            }
            ui.add(egui::ProgressBar::new(percent / 100.0).text(t).fill(ACCENT.gamma_multiply(0.55)));
        } else if let Some(b) = &self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(b);
            });
        }
        let ready = self.source.is_some() && self.busy.is_none();
        ui.spacing_mut().interact_size.y = 32.0;
        ui.horizontal(|ui| {
            self.container(ui);
            ui.label("Save to");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let go = egui::Button::new(RichText::new("Convert").strong().color(Color32::BLACK)).fill(ACCENT);
                if ui.add_enabled(ready, go.min_size(vec2(110.0, 32.0))).clicked() {
                    self.notice = None;
                    self.send_with_edits(Cmd::Add { start: true });
                }
                let queue = egui::Button::new("Add to queue").min_size(vec2(110.0, 32.0));
                if ui.add_enabled(ready, queue).clicked() {
                    self.notice = None;
                    self.send_with_edits(Cmd::Add { start: false });
                }
                if ui.add_enabled(self.version.is_some(), egui::Button::new("Browse…")).clicked() {
                    self.pick(true);
                }
                if let (Some(s), Some((fps, sure))) = (&self.source, self.rate) {
                    let changed = (fps / s.fps - 1.0).abs() > 0.0005;
                    let text = if changed { format!("{:.3} to {fps:.3} fps", s.fps) } else { format!("{fps:.3} fps") };
                    let text = RichText::new(if sure { text } else { format!("{text} ?") });
                    let tip = if sure { "Frame rate of the converted video." } else { "A filter that is on may change the frame rate. Press Update in the preview to know it for certain." };
                    ui.label(if changed { text.color(ACCENT) } else { text }).on_hover_text(tip);
                }
                if let Some(f) = self.field("MainTabModel", "output").cloned()
                    && let Some(v) = text_edit(ui, "MainTabModel", &f, &mut self.edits, ui.available_width())
                {
                    self.set("MainTabModel", "output", v);
                }
            });
        });
        ui.add_space(6.0);
    }

    fn base(&mut self, ui: &mut Ui) {
        const M: &str = "MainTabModel";
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Open video…").clicked() {
                    self.pick(false);
                }
                if let Some(f) = self.field(M, "input").cloned()
                    && let Some(v) = text_edit(ui, M, &f, &mut self.edits, ui.available_width())
                    && !v.is_empty()
                {
                    self.send(Cmd::Load(v.into()));
                }
            });
        });
        ui.add_space(4.0);
        let of = |group: &str| {
            let mut l: Vec<_> = self.models[M].iter().filter(|f| f.pos.as_ref().is_some_and(|p| p.group == group)).collect();
            l.sort_by_key(|f| f.order());
            l.into_iter().map(|f| f.name.clone()).collect::<Vec<_>>()
        };
        let (streams, processing) = (of("groupBox_2"), of("handlingGroupBox"));
        ui.columns(3, |cols| {
            card(&mut cols[0], "Stream Selection", |ui| self.rows(ui, M, &streams));
            card(&mut cols[1], "Processing", |ui| {
                self.rows(ui, M, &processing);
                let has_audio = self.source.as_ref().is_some_and(|s| !s.audio.is_empty());
                if has_audio && self.main_value("audioHandling") == "ignore" {
                    ui.label(RichText::new("The file has audio, but it will not be in the output.").color(ACCENT));
                    if ui.button("Copy all audio").clicked() {
                        self.set(M, "audioHandling", "passthrough all".into());
                    }
                }
            });
            if !self.native {
                card(&mut cols[1], "", |ui| {
                    for line in [&["taggingSupport", "subtitleSupport"][..], &["DVDSupport", "BluraySupport"], &["ImageSequence"]] {
                        ui.horizontal(|ui| line.iter().for_each(|f| self.cell(ui, M, f, None, false, false)));
                    }
                });
            }
            card(&mut cols[2], "Video", |ui| match &self.source {
                None => drop(ui.label(RichText::new("Open a video or drop a file on the window.").weak())),
                Some(s) => {
                    egui::Grid::new("source").spacing([16.0, 4.0]).show(ui, |ui| {
                        for (k, v) in &s.video {
                            ui.label(RichText::new(k).weak());
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                }
            });
            if let Some(s) = self.source.as_ref().filter(|s| !s.audio.is_empty()) {
                card(&mut cols[2], "Audio", |ui| s.audio.iter().for_each(|a| drop(ui.label(a))));
            }
        });
        ui.add_space(4.0);
        card(ui, "", |ui| self.log(ui));
    }

    fn log(&self, ui: &mut Ui) {
        let height = ui.text_style_height(&egui::TextStyle::Body);
        egui::ScrollArea::vertical().auto_shrink(false).min_scrolled_height(80.0).stick_to_bottom(true).show_rows(ui, height, self.log.len(), |ui, range| {
            for l in &self.log[range] {
                ui.add(egui::Label::new(l.replace('\n', " ")).truncate());
            }
        });
    }

    fn errors(&mut self, ui: &mut Ui) {
        if self.problems.is_empty() {
            ui.label(RichText::new("No errors recorded.").weak());
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} recorded, newest first", self.problems.len())).weak());
            if ui.button("Copy the newest").clicked() {
                ui.ctx().copy_text(self.problems[0].full.clone());
            }
            if ui.button("Clear the list").on_hover_text("Deletes the error reports. Does not touch your videos or the queue.").clicked() {
                problems::clear();
                self.problems.clear();
            }
        });
        scroll(ui, |ui| {
            for (i, p) in self.problems.iter().enumerate() {
                card(ui, "", |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Copy all").clicked() {
                                ui.ctx().copy_text(p.full.clone());
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(&p.title).strong()).truncate()));
                        });
                    });
                    ui.add(egui::Label::new(RichText::new(&p.cause).color(BAD)).wrap().selectable(true));
                    egui::CollapsingHeader::new("Details").id_salt((&p.title, i)).default_open(i == 0).show(ui, |ui| {
                        let detail = p.full.split_once("\n\n").map_or("", |d| d.1).trim_start();
                        ui.add(egui::Label::new(RichText::new(detail).monospace().small()).wrap().selectable(true));
                    });
                });
            }
        });
    }

    /// The container follows the extension of the output file.
    fn container(&mut self, ui: &mut Ui) {
        let output = PathBuf::from(self.main_value("output"));
        let Some(ext) = output.extension().map(|e| e.to_string_lossy().into_owned()) else { return };
        ui.label("Container");
        egui::ComboBox::from_id_salt("container").width(70.0).selected_text(&ext).show_ui(ui, |ui| {
            for e in ["mkv", "mp4", "mov", "webm", "avi", "m2ts", "ts"] {
                if ui.selectable_label(e == ext, e).clicked() {
                    self.set("MainTabModel", "output", output.with_extension(e).to_string_lossy().into());
                }
            }
        });
        if !self.native && self.main_value("videoHandling") == "ProRes" && ext != "mov" {
            ui.label(RichText::new("→ MOV").color(ACCENT))
                .on_hover_text("Hybrid fails to mux ProRes into other containers, so the output will be MOV.");
        }
    }

    /// Search across all filter tabs. True while its results replace the tabs.
    fn filter_search(&mut self, ui: &mut Ui) -> bool {
        let active = self.active_filters();
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search all filters").desired_width(220.0));
            let mut kinds: BTreeMap<&String, usize> = BTreeMap::new();
            self.filters.iter().filter_map(|f| f.tab.last()).for_each(|k| *kinds.entry(k).or_default() += 1);
            let shown = if self.kind.is_empty() { "All types" } else { &self.kind };
            let mut picked = None;
            egui::ComboBox::from_id_salt("kind").width(170.0).height(500.0).selected_text(shown).show_ui(ui, |ui| {
                if ui.selectable_label(self.kind.is_empty(), format!("All types ({})", self.filters.len())).clicked() {
                    picked = Some(String::new());
                }
                for (kind, n) in kinds {
                    if ui.selectable_label(self.kind == *kind, format!("{kind} ({n})")).clicked() {
                        picked = Some(kind.clone());
                    }
                }
            });
            if let Some(k) = picked {
                self.kind = k;
            }
            let favorites = (0..self.filters.len()).filter(|&i| self.favorite(i)).count();
            let mut only = self.kind == simple::FAVORITES;
            if ui.toggle_value(&mut only, format!("{} ({favorites})", simple::FAVORITES)).changed() {
                self.kind = if only { simple::FAVORITES.into() } else { String::new() };
            }
            ui.toggle_value(&mut self.only_on, format!("Only enabled ({})", active.len()));
        });
        if self.search.trim().is_empty() && self.kind.is_empty() && !self.only_on {
            return false;
        }
        let hits: Vec<usize> = (0..self.filters.len())
            .filter(|i| !self.only_on || active.contains(i))
            .filter(|&i| self.kind.is_empty() || self.filters[i].tab.last() == Some(&self.kind) || self.kind == simple::FAVORITES && self.favorite(i))
            .collect();
        let hits = self.searched(hits);
        if hits.is_empty() {
            ui.label(RichText::new(self.nothing()).weak());
        }
        scroll(ui, |ui| hits.into_iter().for_each(|i| self.filter(ui, i, true)));
        true
    }

    fn filter(&mut self, ui: &mut Ui, i: usize, searching: bool) {
        const M: &str = "FilteringModel";
        let f = &self.filters[i];
        let switch = self.models[M][f.switch].clone();
        let names = |list: &[usize]| list.iter().map(|&i| self.models[M][i].name.clone()).collect::<Vec<_>>();
        let (label, category, basic, advanced) = (f.label.clone(), f.tab.get(2..).unwrap_or(&f.tab).join(" › "), names(&f.basic), names(&f.advanced));
        let mut on = switch.value == "true";
        let id = ui.make_persistent_id(&switch.name);
        let mut opened = false;
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| {
                let r = ui.add_enabled(switch.enabled, egui::Checkbox::new(&mut on, RichText::new(&label).strong()));
                if r.hovered() {
                    self.help = Some((format!("{label}  ({})", switch.name.trim_start_matches("vsUse")), switch.pos.as_ref().map(|p| engine::plain(&p.tip)).unwrap_or(switch.tip.clone())));
                }
                if r.changed() {
                    opened = on;
                    self.set(M, &switch.name, on.to_string());
                }
                self.star(ui, i);
                if searching {
                    ui.label(RichText::new(category).small().weak());
                }
            })
            .body(|ui| {
                self.rows(ui, M, &basic);
                egui::CollapsingHeader::new("Advanced: position, range, region, merge").id_salt((&switch.name, "adv")).show(ui, |ui| {
                    let prefix = switch.name.replacen("Use", "", 1);
                    for n in advanced {
                        // Hybrid's own labels repeat here ("binarize" once per mask), the names do not.
                        let label = humanize(n.strip_prefix(&prefix).unwrap_or(&n));
                        self.row(ui, M, &n, Some(&label));
                    }
                });
            });
        if opened {
            let mut s = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
            s.set_open(true);
            s.store(ui.ctx());
        }
    }

    fn all(&mut self, ui: &mut Ui) {
        const LIMIT: usize = 150;
        const MODELS: [(&str, &str); 28] = [
            ("MainTabModel", "Main"),
            ("AudioModel", "Audio"),
            ("SubtitleModel", "Subtitles"),
            ("ChapterModel", "Chapters"),
            ("TagModel", "Tags"),
            ("MuxingModel", "Container"),
            ("FilteringModel", "Filters and picture"),
            ("JobManagerModel", "Queue"),
            ("GlobalDataModel", "General and tools"),
            ("x264Model", "x264"),
            ("x265Model", "x265"),
            ("SvtAv1Model", "SVT-AV1"),
            ("AomencModel", "aomenc"),
            ("Rav1eModel", "rav1e"),
            ("VPXModel", "VPX"),
            ("VVCEncModel", "VVenC"),
            ("NVEncModel", "NVEnc"),
            ("FFNVEncModel", "NVEnc (FFmpeg)"),
            ("ProResModel", "ProRes"),
            ("DNxHDModel", "DNxHD"),
            ("CFHDModel", "Cineform HD"),
            ("FFV1Model", "FFV1"),
            ("UTVideoModel", "UT Video"),
            ("FFvHuffModel", "FFvHuff"),
            ("KvazaarModel", "kvazaar"),
            ("DivX265Model", "DivX265"),
            ("xvidModel", "Xvid"),
            ("PNGModel", "PNG"),
        ];
        let before = self.all_model.clone();
        ui.horizontal(|ui| {
            let shown = MODELS.iter().find(|m| m.0 == before).map_or(before.as_str(), |m| m.1);
            egui::ComboBox::from_id_salt("model").width(200.0).height(500.0).selected_text(shown).show_ui(ui, |ui| {
                for (m, label) in MODELS {
                    ui.selectable_value(&mut self.all_model, m.into(), label);
                }
            });
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search by name or description").desired_width(300.0));
        });
        let model = self.all_model.clone();
        self.need(&model);
        let Some(fields) = self.models.get(&model) else {
            ui.spinner();
            return;
        };
        let needle = self.search.to_lowercase();
        // Fields without a tab have no widget in Hybrid either: internal state, shown only when searched for.
        let mut hits: Vec<(String, String)> = fields
            .iter()
            .filter(|f| {
                if needle.is_empty() {
                    return !f.tab.is_empty();
                }
                [&f.name, &f.label, &f.tip].iter().any(|t| t.to_lowercase().contains(&needle))
            })
            .map(|f| (f.tab.join(" › "), f.name.clone()))
            .collect();
        hits.sort();
        let total = hits.len();
        hits.truncate(LIMIT);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let mut tab = None;
            for (t, name) in hits {
                if tab.as_ref() != Some(&t) {
                    heading(ui, if t.is_empty() { "Internal" } else { &t });
                    tab = Some(t);
                }
                self.row(ui, &model, &name, None);
            }
            if total > LIMIT {
                ui.add_space(8.0);
                ui.label(RichText::new(format!("Showing {LIMIT} of {total}. Search to find the others.")).weak());
            }
        });
    }

    fn queue(&mut self, ui: &mut Ui) {
        if self.runs.is_empty() {
            ui.add_space(20.0);
            ui.label(RichText::new("The queue is empty.").weak());
            return;
        }
        let mut action = None;
        ui.vertical(|ui| {
            for r in &self.runs {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let done = r.jobs.iter().filter(|j| j.state == "FINISHED").count();
                        let (text, color) = match r.state.as_str() {
                            "FINISHED" => ("Done".to_string(), OK),
                            _ if r.active() => (format!("Step {} of {}", done + 1, r.jobs.len()), ACCENT),
                            "CRASHED" => (format!("Failed at step \"{}\"", r.failed_step()), BAD),
                            _ if r.stopped() => ("Stopped".into(), BAD),
                            "WAITING" => ("Queued".into(), ui.visuals().weak_text_color()),
                            s => (s.to_string(), BAD),
                        };
                        ui.label(RichText::new(text).color(color).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Remove").on_hover_text("Takes it off the queue. Does not delete the output file.").clicked() {
                                action = Some(("remove", r.id.clone()));
                            }
                            if r.active() {
                                if ui.button("Stop").clicked() {
                                    action = Some(("stop", r.id.clone()));
                                }
                            } else if r.state != "FINISHED" && !r.stopped() && ui.add_enabled(!r.broken(), egui::Button::new("Start")).clicked() {
                                action = Some(("start", r.id.clone()));
                            }
                            ui.add(egui::Label::new(&r.output).truncate());
                        });
                    });
                    if r.broken() && r.state != "FINISHED" {
                        let t = "This job has Hybrid's ProRes fault: its last step would fail. Remove it and convert again.";
                        ui.label(RichText::new(t).color(BAD));
                    }
                    egui::CollapsingHeader::new("Steps").id_salt(&r.id).show(ui, |ui| {
                        for j in &r.jobs {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&j.state).small().weak());
                                ui.label(&j.kind);
                            });
                            ui.add(egui::Label::new(RichText::new(&j.command).monospace().small()).wrap());
                        }
                    });
                });
            }
        });
        if let Some((action, id)) = action {
            self.send(Cmd::Job { action, id });
        }
    }

    fn dropped(&mut self, ctx: &egui::Context) {
        let (hovering, dropped) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.first().map(|f| f.path().to_path_buf())));
        if let Some(p) = dropped {
            self.tab = "Base".into();
            self.simple.page = simple::PICTURE;
            self.send(Cmd::Load(p));
        } else if hovering {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            let all = ctx.content_rect();
            p.rect_filled(all, 0.0, Color32::from_black_alpha(190));
            p.rect_stroke(all.shrink(12.0), 8.0, (2.0, ACCENT), egui::StrokeKind::Inside);
            p.text(all.center(), egui::Align2::CENTER_CENTER, "Drop to open", egui::FontId::proportional(24.0), ACCENT);
        }
    }

    /// The preview in a window of its own.
    fn detached(&mut self, ctx: &egui::Context) {
        let builder = egui::ViewportBuilder::default().with_title("Transmuta – Preview").with_app_id("transmuta").with_inner_size([960.0, 680.0]).with_min_inner_size([420.0, 320.0]);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("preview"), builder, |ui, _| {
            self.dropped(&ui.ctx().clone());
            egui::CentralPanel::default().show(ui, |ui| self.preview.ui(ui));
            if ui.input(|i| i.viewport().close_requested()) {
                self.preview.detached = false;
            }
        });
    }

    fn modals(&mut self, ctx: &egui::Context) {
        if let Some(d) = self.dialog.clone() {
            egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
                ui.set_max_width(460.0);
                ui.heading(if d.title.is_empty() { "Hybrid" } else { &d.title });
                ui.label(&d.text);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    for b in &d.buttons {
                        if ui.button(b).clicked() {
                            engine::answer_dialog(d.id, Some(b.clone()), self.out.clone());
                            self.dialog = None;
                        }
                    }
                    if d.buttons.is_empty() && ui.button("Cancel").clicked() {
                        engine::answer_dialog(d.id, None, self.out.clone());
                        self.dialog = None;
                    }
                });
            });
        }
        if self.credits {
            let marks = ["|---|---|---|---|---|\n", "**", "`", "## ", "# ", "| ", " |"];
            let text = marks.iter().fold(include_str!("../CREDITS.md").to_string(), |t, m| t.replace(m, if *m == "| " { "   " } else { "" }));
            let closed = egui::Modal::new(egui::Id::unique("credits")).show(ctx, |ui| {
                ui.set_width(760.0);
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                    ui.add(egui::Label::new(&text).selectable(true));
                });
                ui.button("Close").clicked()
            });
            self.credits = !(closed.inner || closed.should_close());
        }
        if let Some((new, percent)) = self.update.clone() {
            egui::Modal::new(egui::Id::unique("update")).show(ctx, |ui| {
                ui.set_max_width(460.0);
                ui.heading(format!("Transmuta {} is available", new.version));
                ui.label(format!("You have {}.", update::VERSION));
                ui.hyperlink_to("What is new", &new.page);
                ui.add_space(8.0);
                if let Some(n) = percent {
                    ui.add(egui::ProgressBar::new(n as f32 / 100.0).show_percentage());
                    ui.label(if cfg!(target_os = "macos") { "Then Transmuta closes and opens again. If macOS does not allow it, drag the new version to Applications." } else { "Then Transmuta closes and opens again." });
                    return;
                }
                // Its programs are replaced, and they are in use.
                let busy = self.runs.iter().any(Run::active);
                if busy {
                    ui.label(RichText::new("A conversion is running. Update when it is done.").color(ACCENT));
                }
                ui.horizontal(|ui| {
                    if new.file.is_none() {
                        if ui.button("Open the download page").clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(&new.page));
                            self.update = None;
                        }
                    } else if ui.add_enabled(!busy, egui::Button::new("Update now")).clicked() {
                        self.update = Some((new.clone(), Some(0)));
                        update::get(new, self.out.clone());
                    }
                    if ui.button("Later").clicked() {
                        self.update = None;
                    }
                });
            });
        }
        if self.ask_close {
            egui::Modal::new(egui::Id::unique("close")).show(ctx, |ui| {
                ui.set_max_width(460.0);
                ui.heading("A conversion is running");
                ui.label("It can go on without the window. Open Transmuta again to follow it.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Continue in the background").clicked() {
                        self.close_now = true;
                    }
                    if ui.button("Stop and close").clicked() {
                        for r in self.runs.iter().filter(|r| r.active()) {
                            self.send(Cmd::Job { action: "stop", id: r.id.clone() });
                        }
                        self.quit();
                    }
                    if ui.button("Cancel").clicked() {
                        self.ask_close = false;
                    }
                });
            });
        }
    }

    fn quit(&mut self) {
        self.ask_close = false;
        self.quitting = true;
        self.send(Cmd::Quit { save: self.save_on_quit });
    }

    fn closing(&mut self, ctx: &egui::Context) {
        if self.close_now {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if ctx.input(|i| i.viewport().close_requested()) && self.fatal.is_none() {
            // A second click on the close button while the engine is busy closes the window anyway.
            if self.quitting || self.ask_close {
                return;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.runs.iter().any(Run::active) {
                self.ask_close = true;
            } else {
                self.quit();
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        self.closing(&ctx);
        let waiting = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.38);
                    add(ui);
                });
            });
        };
        if let Some(e) = &self.fatal {
            return waiting(ui, &mut |ui| {
                ui.heading("The engine is not available");
                ui.label(e);
            });
        }
        if self.version.is_none() || self.quitting {
            let t = if self.quitting { "Closing the engine…" } else { "Starting the engine…" };
            return waiting(ui, &mut |ui| {
                ui.spinner();
                ui.label(t);
            });
        }
        self.dropped(&ctx);
        if self.preview.detached {
            self.detached(&ctx);
        }
        self.follow_changes(&ctx);
        self.follow_cuts();
        while let Some((frame, playing)) = self.preview.request(&ctx, std::time::Instant::now()) {
            let c = Cmd::Preview { frame, times: self.preview.times, ahead: self.preview.ahead() };
            // Played frames come all the time and must not send what is still being typed.
            if playing { self.send(c) } else { self.send_with_edits(c) }
        }
        if self.preview.filling(&ctx) {
            self.send(Cmd::Buffer);
        }
        if !self.classic() {
            self.simple(ui);
            return self.modals(&ctx);
        }
        egui::Panel::top("menu").show(ui, |ui| self.menu(ui));
        egui::Panel::bottom("footer").show(ui, |ui| self.footer(ui));
        let tab = self.tab.clone();
        let preview = self.show_preview && !self.preview.detached && !matches!(tab.as_str(), "Config" | "Jobs" | "Log" | SEARCH | SCRIPT | ERRORS);
        // Nobody would see it.
        self.preview.playing &= preview || self.preview.detached;
        if preview || self.show_help {
            egui::Panel::right("side").default_size(400.0).min_size(260.0).show(ui, |ui| {
                if self.show_help {
                    egui::Panel::bottom("help").resizable(true).default_size(if preview { 260.0 } else { 600.0 }).min_size(160.0).show(ui, |ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new("Help").strong());
                        match &self.help {
                            None => drop(ui.label(RichText::new("Point at a setting to see what it does.").weak())),
                            Some((title, text)) => {
                                ui.label(RichText::new(title).color(ACCENT));
                                scroll(ui, |ui| drop(ui.label(text)));
                            }
                        }
                    });
                }
                if preview {
                    self.preview.ui(ui);
                }
            });
        }
        egui::CentralPanel::default().show(ui, |ui| {
            self.main_tabs(ui);
            let model = match tab.as_str() {
                "Base" => return self.base(ui),
                "Log" => return self.log(ui),
                SEARCH => return self.all(ui),
                ERRORS => return self.errors(ui),
                SCRIPT => {
                    return scroll(ui, |ui| {
                        if ui.button("Copy").clicked() {
                            ui.ctx().copy_text(self.script.clone());
                        }
                        ui.add(egui::Label::new(RichText::new(&self.script).monospace()).selectable(true));
                    });
                }
                "Crop/Resize" | "Deinterlacing" | "Filtering" => "FilteringModel",
                "Audio" => "AudioModel",
                "Subtitle" => "SubtitleModel",
                "Tags" => "TagModel",
                "Chapter" => "ChapterModel",
                "Config" => "GlobalDataModel",
                "Jobs" => "JobManagerModel",
                _ => match encoder_model(&self.main_value("videoHandling")) {
                    Some(m) => m,
                    None => return,
                },
            };
            self.page(ui, model, vec![tab], false);
        });
        self.modals(&ctx);
    }
}

fn scroll(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, add);
}

/// Returns the tab that was clicked.
fn tab_bar(ui: &mut Ui, tabs: &[String], open: &str, size: f32) -> Option<String> {
    let mut new = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        ui.spacing_mut().button_padding.x = 7.0;
        for t in tabs {
            if ui.add(egui::Button::selectable(t == open, RichText::new(t).size(size))).clicked() {
                new = Some(t.clone());
            }
        }
    });
    new
}

fn card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style()).fill(Color32::from_gray(31)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // `Ui::columns` justifies: text would be stretched and buttons as wide as the column.
        ui.vertical(|ui| {
            if !title.is_empty() {
                ui.label(RichText::new(title).strong());
            }
            add(ui);
        });
    });
}

/// The engine does not tell the titles, only the internal names.
fn group_title(name: &str) -> String {
    let known = match name {
        "simpleGroupBox" => "General Settings",
        "restrictionGroupBox" => "Restriction Settings",
        "profilePresetFroupBox" => "Profile & Presets",
        "croppingGroupBox" => "Picture Crop",
        "resizeGroupBox" => "Picture Resize",
        "expandGroupBox" => "Letterbox",
        "parGroupBox" => "Pixel Aspect Ratio (PAR)",
        "audioInputGroupBox" => "Audio Source",
        "audioEncodingGroupBox" => "Audio Encoding Options",
        "chapterGroupBox" => "Chapter Editor",
        "matroskaPassthroughGroupBox" => "Matroska Settings",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_').trim_end_matches("GroupBox");
    if name == "groupBox" { String::new() } else { humanize(name) }
}

fn label_column(ui: &Ui) -> f32 {
    (ui.max_rect().width() * 0.42).min(150.0)
}

fn cell_width(kind: Kind) -> f32 {
    if matches!(kind, Kind::Int | Kind::Float) { 70.0 } else { 110.0 }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(text).size(16.0).strong());
    ui.add_space(2.0);
}

/// Whether every word is somewhere in the text.

/// Returns the new value once the person has finished changing it.
fn widget(ui: &mut Ui, model: &str, f: &Field, edits: &mut HashMap<String, String>, width: f32, slider: bool) -> Option<String> {
    /// The box for typing, beside a slider or a list.
    const BOX: f32 = 64.0;
    let key = format!("{model}/{}", f.name);
    let part = width - BOX - ui.spacing().item_spacing.x;
    match f.kind {
        Kind::Bool => None, // Drawn with its label by `cell`.
        Kind::List => combo(ui, &key, f, width),
        Kind::Text if !f.elements.is_empty() && part >= 80.0 => {
            let picked = combo(ui, &key, f, part);
            if picked.is_some() {
                edits.remove(&key);
            }
            picked.or(text_edit(ui, model, f, edits, BOX))
        }
        Kind::Text => {
            let slid = slider && slide(ui, &key, f, edits, part);
            let typed = text_edit(ui, model, f, edits, if slider { BOX } else { width });
            typed.filter(|_| !slid)
        }
        Kind::Int | Kind::Float => {
            if slider {
                let slid = slide(ui, &key, f, edits, part);
                return text_edit(ui, model, f, edits, BOX).filter(|_| !slid);
            }
            let mut n: f64 = edits.get(&key).unwrap_or(&f.value).parse().unwrap_or(0.0);
            let drag = egui::DragValue::new(&mut n).range(f.min..=f.max).speed(f.step.max(0.01)).max_decimals(if f.kind == Kind::Int { 0 } else { 2 });
            let r = ui.add_sized([width, 24.0], drag);
            if r.changed() {
                edits.insert(key.clone(), n.to_string());
            }
            if r.dragged() || r.has_focus() {
                return None;
            }
            edits.remove(&key).filter(|v| *v != f.value)
        }
    }
}

/// Elements of a text field are "value = meaning"; an empty value lets the filter decide.
fn combo(ui: &mut Ui, key: &str, f: &Field, width: f32) -> Option<String> {
    let value = |e: &str| if f.kind == Kind::Text { e.split(" = ").next().unwrap_or(e).to_string() } else { e.to_string() };
    let name = |e: &str| if e.is_empty() { "auto".to_string() } else { e.to_string() };
    let auto = (f.kind == Kind::Text && f.default.as_deref() == Some("")).then(String::new);
    let shown = f.elements.iter().find(|e| value(e) == f.value).unwrap_or(&f.value);
    let mut new = None;
    egui::ComboBox::from_id_salt((key, "list")).height(380.0).width(width).truncate().selected_text(name(shown)).show_ui(ui, |ui| {
        for e in auto.iter().chain(&f.elements) {
            if ui.selectable_label(value(e) == f.value, name(e)).clicked() && value(e) != f.value {
                new = Some(value(e));
            }
        }
    });
    new
}

/// Writes into the text beside it. True while it is held.
fn slide(ui: &mut Ui, key: &str, f: &Field, edits: &mut HashMap<String, String>, width: f32) -> bool {
    let Some((min, max)) = f.slider() else { return false };
    let now = edits.get(key).unwrap_or(&f.value).trim().parse::<f64>();
    // While it is held it follows the hand, not the rounded number.
    let raw = ui.make_persistent_id((key, "raw"));
    let held = ui.input(|i| i.pointer.primary_down());
    let exact = ui.data(|d| d.get_temp::<f64>(raw)).filter(|_| held);
    let mut n = exact.or(now.clone().ok()).unwrap_or(0.0).clamp(min, max);
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().slider_width = width;
            if now.is_err() {
                // Empty, or a list of numbers: it stands nowhere.
                ui.multiply_opacity(0.4);
            }
            // Steps of a wide range are too fine for a hand at its lower end.
            let wide = max - min > 5000.0 && min >= 0.0;
            let slider = egui::Slider::new(&mut n, min..=max).show_value(false).smart_aim(false).logarithmic(wide).trailing_fill(min >= 0.0 || max <= 0.0 || min == -1.0);
            // Steps only for the arrow keys.
            ui.add(if held { slider } else { slider.step_by(if f.kind == Kind::Int { 1.0 } else { f.step }) })
        })
        .inner;
    if min < -1.0 && max > 0.0 {
        // Goes both ways: shows where 0 is.
        let x = egui::remap(0.0, min as f32..=max as f32, r.rect.left() + 8.0..=r.rect.right() - 8.0);
        ui.painter().vline(x, r.rect.center().y + 7.0..=r.rect.center().y + 11.0, (1.0, Color32::from_gray(130)));
    }
    if r.dragged() {
        ui.data_mut(|d| d.insert_temp(raw, n));
    } else if exact.is_some() || !held {
        ui.data_mut(|d| d.remove::<f64>(raw));
    }
    if r.changed() {
        edits.insert(key.into(), number(n, f.decimals()));
    }
    r.dragged()
}

/// "0.50" and "3.0" as people write them: 0.5 and 3.
fn number(n: f64, decimals: usize) -> String {
    let s = format!("{n:.decimals$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').into() } else { s }
}

/// A typed number as the engine wants it: without the zeros that only hold a decimal place, and within its limits.
fn tidy(f: &Field, text: String) -> String {
    let fixed = matches!(f.kind, Kind::Int | Kind::Float);
    if !fixed && f.slider().is_none() {
        return text;
    }
    let plain = if fixed { text.trim().replace(',', ".") } else { text.trim().into() };
    match plain.parse::<f64>() {
        Ok(n) if n.is_finite() => {
            let digits = plain.split_once('.').map_or(0, |p| p.1.len());
            if fixed { number(n.clamp(f.min, f.max), if f.kind == Kind::Int { 0 } else { digits }) } else { number(n, digits) }
        }
        _ if fixed => f.value.clone(),
        _ => text,
    }
}

/// One up or down at the decimal place of the digit at `at`. Gives the new text and where that digit is now.
fn nudge(text: &str, at: usize, up: bool) -> Option<(String, usize)> {
    let text = if text.is_empty() { "0" } else { text };
    if !text.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') {
        return None;
    }
    let n: f64 = text.parse().ok()?;
    let digits: Vec<usize> = text.char_indices().filter(|c| c.1.is_ascii_digit()).map(|c| c.0).collect();
    let i = *digits.iter().find(|i| **i >= at).or(digits.last())?;
    let point = text.find('.').unwrap_or(text.len());
    let place = if i < point { (point - 1 - i) as i32 } else { point as i32 - i as i32 };
    let decimals = text.len().saturating_sub(point + 1);
    let new = n + if up { 1.0 } else { -1.0 } * 10f64.powi(place);
    let body = format!("{:.decimals$}", new.abs());
    let sign = if new < 0.0 && body.chars().any(|c| ('1'..='9').contains(&c)) { "-" } else { "" };
    let whole = body.find('.').unwrap_or(body.len());
    // 10 less ten is "00": the place stays where the cursor is.
    let zeros = "0".repeat((place.max(0) as usize + 1).saturating_sub(whole));
    let units = sign.len() + zeros.len() + whole;
    let at = if place >= 0 { units - 1 - place as usize } else { units + (-place) as usize };
    Some((format!("{sign}{zeros}{body}"), at))
}

/// Up and down change the digit at the cursor. After that, left and right pick another one, and right after the last adds a finer place.
fn digit_keys(ui: &Ui, id: egui::Id, f: &Field, text: &mut String) -> bool {
    use egui::{Key, Modifiers, text::{CCursor, CCursorRange}};
    if !ui.memory(|m| m.has_focus(id)) || !text.is_ascii() {
        return false;
    }
    let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) else { return false };
    let Some(range) = state.cursor.char_range() else { return false };
    let [at, end] = range.sorted_cursors().map(|c| c.index.0);
    let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let (up, down) = (pressed(Key::ArrowUp), pressed(Key::ArrowDown));
    let digit = |i: usize| text.as_bytes().get(i).is_some_and(u8::is_ascii_digit);
    let mut new = None;
    if up != down {
        new = nudge(text, at, up);
    } else if end == at + 1 && digit(at) {
        if pressed(Key::ArrowLeft) {
            new = Some((text.clone(), (0..at).rev().find(|i| digit(*i)).unwrap_or(at)));
        } else if pressed(Key::ArrowRight) {
            new = match (end..text.len()).find(|i| digit(*i)) {
                Some(i) => Some((text.clone(), i)),
                None if f.decimals() == 0 => None,
                None => Some((format!("{text}{}0", if text.contains('.') { "" } else { "." }), text.len() + !text.contains('.') as usize)),
            };
        }
    }
    let Some((changed, at)) = new else { return false };
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(at), CCursor::new(at + 1))));
    state.store(ui.ctx(), id);
    *text = changed;
    up != down
}

fn text_edit(ui: &mut Ui, model: &str, f: &Field, edits: &mut HashMap<String, String>, width: f32) -> Option<String> {
    let key = format!("{model}/{}", f.name);
    let mut s = edits.get(&key).unwrap_or(&f.value).clone();
    let hint = if f.slider().is_some() || !f.elements.is_empty() { "auto" } else { "" };
    let id = ui.make_persistent_id(&key);
    let number = f.slider().is_some();
    let stepped = number && {
        let before = s.clone();
        let stepped = digit_keys(ui, id, f, &mut s);
        if s != before {
            edits.insert(key.clone(), s.clone());
        }
        stepped
    };
    let r = ui.add(egui::TextEdit::singleline(&mut s).id(id).hint_text(hint).desired_width(width).align(egui::Align2::LEFT_CENTER));
    let r = if number { r.on_hover_text("Up and down arrows change the digit at the cursor.") } else { r };
    if r.changed() {
        edits.insert(key.clone(), s.clone());
    }
    if stepped {
        // Sent at every step, and kept as text: "0.50" still has its last place.
        return edits.get(&key).cloned();
    }
    if r.has_focus() { None } else { edits.remove(&key).filter(|v| *v != f.value) }
}

fn style(ctx: &egui::Context) {
    // Neutral greys: a tinted interface would bias how the preview's colours look.
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(11.5));
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
        s.spacing.interact_size.y = 24.0;
        s.visuals.panel_fill = Color32::from_gray(26);
        s.visuals.extreme_bg_color = Color32::from_gray(16);
        s.visuals.override_text_color = None;
        s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_gray(215);
        s.visuals.selection.bg_fill = Color32::from_rgb(110, 68, 34);
        s.visuals.hyperlink_color = ACCENT;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_decimals() {
        assert_eq!([number(0.5, 2), number(3.0, 1), number(100.0, 0), number(0.0, 2)], ["0.5", "3", "100", "0"]);
        let step = |step| Field { step, ..parse_fields(&serde_json::json!({"values": {"a": {}}}), &HashMap::new(), &HashMap::new()).remove(0) }.decimals();
        assert_eq!([1.0, 0.1, 0.25, 0.01].map(step), [0, 1, 2, 2]);
    }

    #[test]
    fn arrows_change_the_digit_at_the_cursor() {
        let up = |t, at| nudge(t, at, true).unwrap();
        let down = |t, at| nudge(t, at, false).unwrap();
        assert_eq!([up("1.25", 0), up("1.25", 2), up("1.25", 9), up("1.95", 2)], [("2.25".into(), 0), ("1.35".into(), 2), ("1.26".into(), 3), ("2.05".into(), 2)]);
        assert_eq!([up("99", 1), down("10", 0), down("0.0", 2), up("-0.1", 3)], [("100".into(), 2), ("00".into(), 0), ("-0.1".into(), 3), ("0.0".into(), 2)]);
        assert_eq!((up("", 0), nudge("(1, 2)", 1, true), nudge("abc", 0, true)), (("1".into(), 0), None, None));
        let mut f = parse_fields(&serde_json::json!({"values": {"a": {}}}), &HashMap::new(), &HashMap::new()).remove(0);
        (f.kind, f.min, f.max, f.step) = (Kind::Text, 0.0, 10.0, 0.1);
        assert_eq!(["00", "0.50", "24, 26", "12"].map(|t| tidy(&f, t.into())), ["0", "0.5", "24, 26", "12"]);
        f.kind = Kind::Int;
        assert_eq!(["99", "x"].map(|t| tidy(&f, t.into())), ["10".to_string(), f.value.clone()]);
    }

    /// The keys through the real text box.
    #[test]
    fn arrows_in_the_box() {
        let ctx = egui::Context::default();
        let mut f = parse_fields(&serde_json::json!({"values": {"a": {}}}), &HashMap::new(), &HashMap::new()).remove(0);
        (f.kind, f.min, f.max, f.step, f.value) = (Kind::Text, 0.0, 10.0, 0.1, "2".into());
        let (mut edits, mut sent) = (HashMap::new(), vec![]);
        use egui::Key::*;
        // The first pass only finds the box, the second gives it the focus.
        for keys in [&[][..], &[Tab], &[], &[ArrowUp], &[ArrowRight], &[ArrowUp], &[ArrowRight], &[ArrowDown], &[ArrowLeft], &[ArrowLeft], &[ArrowDown]] {
            let events = keys.iter().map(|key| egui::Event::Key { key: *key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }).collect();
            let mut out = ctx.run_ui(egui::RawInput { events, focused: true, ..Default::default() }, |ui| {
                if let Some(v) = text_edit(ui, "m", &f, &mut edits, 60.0) {
                    f.value = tidy(&f, v.clone());
                    sent.push(v);
                }
            });
            out.textures_delta.clear();
        }
        assert_eq!((sent, f.value), (["3", "3.1", "3.09", "2.09"].map(String::from).to_vec(), "2.09".into()));
    }
}
