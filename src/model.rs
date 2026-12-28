//! Data read from Hybrid's API, plus the rules that do not need a running engine.
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Bool,
    List,
    Int,
    Float,
    Text,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub tip: String,
    pub tab: Vec<String>,
    pub kind: Kind,
    pub value: String,
    pub enabled: bool,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// What can be picked. A text field offers them as "value = meaning", and any other text can be typed.
    pub elements: Vec<String>,
    /// The value to go back to, where known.
    pub default: Option<String>,
    /// False when Hybrid shows the field without a text of its own.
    pub named: bool,
    /// Where Hybrid's own window has it, if it has it at all.
    pub pos: Option<Pos>,
}

impl Field {
    /// How far a slider goes. A text field only has ends when they were given for this; other numbers can be typed there.
    pub fn slider(&self) -> Option<(f64, f64)> {
        // Encoders name no end for these; further numbers can still be typed.
        let (from, to) = match self.name.as_str() {
            "crf" | "crf_max" | "qp" | "cq" | "global_quality" => (-1.0, 63.0),
            "aq-strength" => (-1.0, 3.0),
            "rc-lookahead" => (-1.0, 250.0),
            "lag-in-frames" => (-1.0, 64.0),
            "chromaoffset" | "tf_level" | "arnr-type" => (-12.0, 12.0),
            "arnr-max-frames" | "arnr-maxframes" | "arnr-strength" | "dpb_size" | "tiles" | "tile-rows" | "tile-columns" => (-1.0, 16.0),
            "b-bias" | "sc_threshold" | "cplxblur" | "drop-threshold" | "denoise-noise-level" | "delay" => (-100.0, 100.0),
            "noise_reduction" | "static-thresh" => (0.0, 1000.0),
            _ => (f64::MIN, f64::MAX),
        };
        let (min, max) = if self.max > 1000.0 { (self.min.max(from), self.max.min(to)) } else { (self.min, self.max) };
        let sane = self.kind == Kind::Text && min > f64::MIN && max < f64::MAX || matches!(self.kind, Kind::Int | Kind::Float) && max - min <= 2000.0;
        (sane && min < max && self.elements.is_empty()).then_some((min, max))
    }

    /// Digits after the point that its steps need.
    pub fn decimals(&self) -> usize {
        if self.kind == Kind::Int { 0 } else { (0..6).find(|d| { let n = self.step * 10f64.powi(*d); (n - n.round()).abs() < 1e-6 && n > 0.5 }).unwrap_or(6) as usize }
    }

    pub fn shown(&self) -> bool {
        // Switches of the original's own preview and cut windows, which nobody would see.
        // The last four only prepare something for a button that is not here.
        const UNUSED: [&str; 10] = [
            "cropPreview", "filterView", "autorefreshPreview", "cutsDialog", "subtitleCountLabel", "interlaceButton",
            "resetDefaultValue", "reloadDefaultValue", "saveDefaultValue", "currentDescription",
        ];
        !UNUSED.contains(&self.name.as_str()) && self.pos.as_ref().is_some_and(|p| !p.hidden)
    }
    pub fn order(&self) -> usize {
        self.pos.as_ref().map_or(usize::MAX, |p| p.order)
    }
}

/// Place of a widget in Hybrid's window.
#[derive(Clone, Debug, PartialEq)]
pub struct Pos {
    pub order: usize,
    /// Widgets with the same number stand on the same line.
    pub row: usize,
    /// Name of the group box around it, or empty.
    pub group: String,
    pub hidden: bool,
    /// Full help text, as HTML.
    pub tip: String,
    /// Not an input itself: counts only for a field with a label.
    frame: bool,
}

impl Pos {
    /// A field on a line of its own.
    pub fn new(order: usize, group: &str) -> Self {
        Pos { order, row: order, group: group.into(), hidden: false, tip: String::new(), frame: false }
    }
}

/// Reads the reading order, lines and group boxes from a `/sizes` answer.
pub fn parse_layout(sizes: &Value, out: &mut HashMap<String, Pos>) {
    let list = sizes["widgets"].as_array().map(Vec::as_slice).unwrap_or_default();
    let id = |w: &Value, k: &str| w[k].as_str().unwrap_or("").to_string();
    let by_id = list.iter().map(|w| (id(w, "id"), w)).collect();
    let mut tree = Tree { by_id, kids: HashMap::new(), seen: HashSet::new(), root: String::new(), row: 0, order: out.len(), out };
    for w in list {
        tree.kids.entry(id(w, "parent")).or_default().push(id(w, "id"));
    }
    if let Some(root) = list.first() {
        tree.root = id(root, "id");
        tree.widget(&tree.root.clone(), "", false);
    }
}

struct Tree<'a> {
    by_id: HashMap<String, &'a Value>,
    kids: HashMap<String, Vec<String>>,
    seen: HashSet<String>,
    root: String,
    row: usize,
    order: usize,
    out: &'a mut HashMap<String, Pos>,
}

impl Tree<'_> {
    fn class(&self, id: &str) -> &str {
        self.by_id.get(id).and_then(|w| w["class"].as_str()).unwrap_or("")
    }

    fn widget(&mut self, id: &str, group: &str, hidden: bool) {
        const INPUTS: [&str; 11] = ["CheckBox", "ComboBox", "SpinBox", "LineEdit", "RadioButton", "TimeEdit", "HTextEdit", "QSlider", "GroupBox", "QTextEdit", "QPlainTextEdit"];
        let Some(w) = self.by_id.get(id).copied() else { return };
        if !self.seen.insert(id.into()) {
            return;
        }
        let parent = w["parent"].as_str().unwrap_or("");
        let grandparent = self.by_id.get(parent).and_then(|p| p["parent"].as_str()).unwrap_or("");
        // Every tab page but the open one counts as hidden in Qt; for us it is just another tab.
        let page = self.class(parent) == "QStackedWidget" && self.class(grandparent) == "QTabWidget";
        let group_hidden = hidden;
        let hidden = hidden || (w["hidden"] == true && !page && id != self.root);
        let (class, name) = (w["class"].as_str().unwrap_or(""), w["name"].as_str().unwrap_or(""));
        let is_group = class == "QGroupBox";
        let group = if is_group { name } else { group };
        self.row += is_group as usize;
        // For some fields the engine names the button beside them ("reset", "browse"); that one may be hidden.
        let button = class == "QPushButton";
        let hidden = if button { group_hidden } else { hidden };
        let input = button || INPUTS.iter().any(|c| class.ends_with(c));
        if input && !name.is_empty() {
            let pos = Pos { order: self.order, row: self.row, group: group.into(), hidden, tip: text(&w["toolTip"]), frame: is_group || button };
            self.order += 1;
            self.out.entry(name.into()).or_insert(pos);
        }
        if !input || is_group {
            self.layout(&w["layout"], group, hidden);
            for kid in self.kids.get(id).cloned().unwrap_or_default() {
                self.widget(&kid, group, hidden);
            }
        }
        self.row += is_group as usize;
    }

    fn layout(&mut self, l: &Value, group: &str, hidden: bool) {
        let class = l["class"].as_str().or(l["layout"].as_str()).unwrap_or("");
        let mut items: Vec<&Value> = l["items"].as_array().into_iter().flatten().collect();
        let grid = items.iter().any(|i| i["r"].is_u64());
        items.sort_by_key(|i| (i["r"].as_u64(), i["c"].as_u64()));
        let mut last = None;
        for i in items {
            let r = i["r"].as_u64();
            // Grids inside a grid come without positions: one line per widget then.
            if class.contains("VBox") || (grid && r != last) || (!grid && class.contains("Grid")) {
                self.row += 1;
            }
            last = r;
            if i["items"].is_array() {
                self.layout(i, group, hidden);
            } else if let Some(id) = i["id"].as_str() {
                self.widget(id, group, hidden);
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct Meta {
    pub label: String,
    pub tip: String,
    pub tab: Vec<String>,
    pub widget: String,
}

pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default()
}

/// Fields of a `/dump?full=1` answer, sorted by name.
pub fn parse_fields(dump: &Value, meta: &HashMap<String, Meta>, layout: &HashMap<String, Pos>) -> Vec<Field> {
    let Some(values) = dump["values"].as_object() else { return vec![] };
    let mut out: Vec<Field> = values
        .iter()
        .map(|(name, v)| {
            let m = meta.get(name).cloned().unwrap_or_default();
            Field {
                named: !m.label.is_empty(),
                // A group box without a check mark is only a frame, a button without a text only a button.
                pos: layout.get(&format!("{name}CheckBox")).or(layout.get(&m.widget)).filter(|p| !p.frame || !m.label.is_empty()).cloned(),
                label: if m.label.is_empty() { humanize(name) } else { m.label },
                tip: m.tip,
                tab: m.tab,
                kind: match v["typ"].as_str() {
                    Some("BoolField") => Kind::Bool,
                    Some("ListField") => Kind::List,
                    Some("RangeField") => Kind::Int,
                    Some("DoubleRangeField") => Kind::Float,
                    _ => Kind::Text,
                },
                value: text(&v["value"]),
                enabled: v["enabled"].as_bool().unwrap_or(true),
                min: v["minimum"].as_f64().unwrap_or(f64::MIN),
                max: v["maximum"].as_f64().unwrap_or(f64::MAX),
                step: v["stepping"].as_f64().unwrap_or(1.0),
                elements: strings(&v["elements"]),
                default: None,
                name: name.clone(),
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn parse_meta(find: &Value, into: &mut HashMap<String, Meta>) {
    for m in find["matches"].as_array().into_iter().flatten() {
        into.insert(
            text(&m["field"]["name"]),
            Meta { label: text(&m["label"]), tip: text(&m["toolTip"]), tab: strings(&m["tabPath"]), widget: text(&m["widget"]) },
        );
    }
}

/// "vsDeblockQuant" -> "Deblock Quant"
pub fn humanize(name: &str) -> String {
    let name = name.strip_prefix("vs").filter(|r| r.starts_with(char::is_uppercase)).unwrap_or(name);
    let mut out = String::new();
    let mut lower = false;
    for c in name.chars() {
        if c.is_uppercase() && lower {
            out.push(' ');
        }
        lower = c.is_lowercase();
        out.push(if out.is_empty() { c.to_ascii_uppercase() } else { c });
    }
    out
}

pub struct Filter {
    pub label: String,
    pub tab: Vec<String>,
    /// Index of the `vsUse<key>` switch.
    pub switch: usize,
    pub basic: Vec<usize>,
    pub advanced: Vec<usize>,
}

/// A filter is a `vsUse<key>` switch that also has `vs<key>Gimmick`; its parameters start with `vs<key>`.
pub fn group_filters(fields: &[Field]) -> Vec<Filter> {
    const ADVANCED: [&str; 9] =
        ["Gimmick", "Range", "ApplyOnly", "Mask", "Merge", "CustomStack", "Frame", "Region", "Edges"];
    let names: HashSet<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    let mut index = HashMap::new();
    let mut filters = vec![];
    for (i, f) in fields.iter().enumerate() {
        let Some(key) = f.name.strip_prefix("vsUse") else { continue };
        if f.kind != Kind::Bool || !["Gimmick", "GimmickPosition"].iter().any(|g| names.contains(format!("vs{key}{g}").as_str())) {
            continue;
        }
        index.insert(key, filters.len());
        filters.push(Filter {
            // Our own engine has a readable name, Hybrid only the key.
            label: if names.contains(format!("vs{key}Gimmick").as_str()) { key.into() } else { f.label.clone() },
            tab: f.tab.clone(),
            switch: i,
            basic: vec![],
            advanced: vec![],
        });
    }
    for (i, f) in fields.iter().enumerate() {
        let Some(rest) = f.name.strip_prefix("vs") else { continue };
        // The longest key wins: vsDeblockQEDx belongs to DeblockQED, not to Deblock.
        let Some(len) = (1..rest.len()).rev().find(|&n| rest.is_char_boundary(n) && index.contains_key(&rest[..n])) else {
            continue;
        };
        let filter = &mut filters[index[&rest[..len]]];
        if filter.tab.is_empty() {
            filter.tab = f.tab.clone();
        }
        if f.tab.is_empty() || ADVANCED.iter().any(|a| rest[len..].contains(a)) {
            filter.advanced.push(i);
        } else {
            filter.basic.push(i);
        }
    }
    for f in &mut filters {
        f.basic.sort_by_key(|&i| fields[i].order());
    }
    filters.sort_by_key(|f| fields[f.switch].order());
    filters
}

#[derive(Clone, Default)]
pub struct Source {
    pub video: Vec<(String, String)>,
    pub audio: Vec<String>,
    pub frames: u32,
    pub fps: f64,
    /// Width and height. Only the own engine tells.
    pub size: (i64, i64),
}

pub fn parse_source(analysis: &Value) -> Source {
    let mut s = Source::default();
    walk(analysis, &mut s);
    s
}

fn walk(v: &Value, s: &mut Source) {
    match v {
        Value::Array(a) => a.iter().for_each(|v| walk(v, s)),
        Value::Object(o) => {
            let typ = o.get("Typ").and_then(Value::as_str);
            if let Some(typ @ ("Video" | "Audio")) = typ {
                let mut p = HashMap::new();
                props(v, &mut p);
                let get = |k: &str| p.get(k).cloned().unwrap_or_default();
                if typ == "Audio" {
                    let lang = o.get("Language").map(text).unwrap_or_default();
                    s.audio.push(format!("{} · {} channels · {} Hz · {lang}", get("Format"), get("Channels"), get("Sample rate")));
                } else if s.video.is_empty() {
                    s.frames = get("Frame count").parse().unwrap_or(0);
                    s.fps = get("Frame rate").split_whitespace().next().and_then(|f| f.parse().ok()).unwrap_or(0.0);
                    s.video = vec![
                        ("Format".into(), get("Format")),
                        ("Resolution".into(), format!("{} × {}", get("width"), get("height"))),
                        ("Frame rate".into(), get("Frame rate")),
                        ("Scan".into(), get("Interlacing")),
                        ("Colour".into(), format!("{} {} bits", get("Color"), get("Bit depth"))),
                        ("Duration".into(), format!("{} s", get("Length"))),
                    ];
                }
            } else {
                o.values().for_each(|v| walk(v, s));
            }
        }
        _ => {}
    }
}

fn props(v: &Value, out: &mut HashMap<String, String>) {
    match v {
        Value::Array(a) => a.iter().for_each(|v| props(v, out)),
        Value::Object(o) => {
            if let (Some(n), Some(val)) = (o.get("name").and_then(Value::as_str), o.get("value")) {
                out.entry(n.into()).or_insert_with(|| text(val));
            }
            o.values().filter(|v| v.is_array()).for_each(|v| props(v, out));
        }
        _ => {}
    }
}

#[derive(Clone)]
pub struct Job {
    pub kind: String,
    pub state: String,
    pub command: String,
}

#[derive(Clone)]
pub struct Run {
    pub id: String,
    pub state: String,
    pub output: String,
    pub jobs: Vec<Job>,
}

impl Run {
    /// Hybrid 2026.12.02.1 writes the ffmpeg arguments where the file name belongs (ProRes without audio, not .mov).
    pub fn broken(&self) -> bool {
        self.jobs.iter().any(|j| matches!(j.kind.as_str(), "muxing" | "rename") && j.command.contains("-vcodec prores"))
    }
    pub fn failed_step(&self) -> &str {
        self.jobs.iter().find(|j| j.state == "CRASHED").map_or("?", |j| &j.kind)
    }
    /// Hybrid accepts a start of a stopped or failed run but does nothing.
    pub fn stopped(&self) -> bool {
        self.jobs.iter().any(|j| matches!(j.state.as_str(), "STOPPED" | "ABORTED" | "CRASHED"))
    }
    pub fn active(&self) -> bool {
        self.jobs.iter().any(|j| j.state == "STARTED")
    }
}

pub fn parse_runs(v: &Value) -> Vec<Run> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    list(&v["parents"])
        .iter()
        .map(|p| {
            let jobs = list(&p["jobs"]);
            Run {
                id: text(&p["parentID"]),
                state: text(&p["state"]),
                output: jobs.first().map(|j| text(&j["output"])).unwrap_or_default(),
                jobs: jobs
                    .iter()
                    .map(|j| Job {
                        kind: text(&j["name"]).rsplit('_').next().unwrap_or("").into(),
                        state: text(&j["state"]),
                        command: text(&j["command"]),
                    })
                    .collect(),
            }
        })
        .collect()
}

pub fn encoder_model(encoder: &str) -> Option<&'static str> {
    Some(match encoder {
        "x264" => "x264Model",
        "Xvid" => "xvidModel",
        "VPX" => "VPXModel",
        "aomenc" => "AomencModel",
        "rav1e" => "Rav1eModel",
        "x265" => "x265Model",
        "kvazaar" => "KvazaarModel",
        "ProRes" => "ProResModel",
        "FFV1" => "FFV1Model",
        "DNxHD" => "DNxHDModel",
        "UT Video" => "UTVideoModel",
        "FFvHuff" => "FFvHuffModel",
        "SVT-AV1" => "SvtAv1Model",
        "NVEnc (FFmpeg)" => "FFNVEncModel",
        "Cineform HD" => "CFHDModel",
        "PNG" => "PNGModel",
        "DivX265" => "DivX265Model",
        "VVenC" => "VVCEncModel",
        "NVEnc" => "NVEncModel",
        "NVEnc H.264" => "NvencH264Model",
        "NVEnc H.265" => "NvencHevcModel",
        "NVEnc AV1" => "NvencAv1Model",
        _ => return None,
    })
}

/// The path a job may write to: works around the ProRes bug (see `Run::broken`) and never names an existing or queued file.
pub fn safe_output(output: &str, encoder: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let mut path = PathBuf::from(output);
    if encoder == "ProRes" {
        path.set_extension("mov");
    }
    let mut stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    // Count on from "a (2)", but leave a year as in "Film (1999)" alone.
    if let Some((base, n)) = stem.strip_suffix(')').and_then(|s| s.rsplit_once(" ("))
        && matches!(n.len(), 1 | 2)
        && n.bytes().all(|b| b.is_ascii_digit())
    {
        stem = base.into();
    }
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut n = 2;
    while taken(&path) {
        path.set_file_name(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    path
}

/// Hybrid 2026.12.02.1 turns a pixel aspect ratio of n:1000 (n < 1000) around, both on loading a file and
/// again in the encoder's command line. The same ratio with another denominator goes through unchanged.
pub fn safe_par(n: u32) -> (u32, u32) {
    let (mut a, mut b) = (n, 1000);
    while b > 0 {
        (a, b) = (b, a % b);
    }
    if a > 1 { (n / a, 1000 / a) } else { (n * 2, 2000) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn output_avoids_bug_and_existing_files() {
        let none = |_: &Path| false;
        for ext in ["mkv", "mp4", "webm", "ts", "mov"] {
            assert_eq!(safe_output(&format!("/a/b.{ext}"), "ProRes", none), Path::new("/a/b.mov"));
        }
        assert_eq!(safe_output("/a/b.mkv", "x265", none), Path::new("/a/b.mkv"));
        let taken = |p: &Path| p == Path::new("/a/b.mkv") || p == Path::new("/a/b (2).mkv");
        assert_eq!(safe_output("/a/b.mkv", "x265", taken), Path::new("/a/b (3).mkv"));
        assert_eq!(safe_output("/a/b (2).mkv", "x265", taken), Path::new("/a/b (3).mkv"));
        let film = |p: &Path| p == Path::new("/a/Film (1999).mkv");
        assert_eq!(safe_output("/a/Film (1999).mkv", "x265", film), Path::new("/a/Film (1999) (2).mkv"));
    }

    #[test]
    fn parameters_go_to_the_longest_filter_name() {
        let b = |v: &str| json!({"typ": "BoolField", "value": v});
        let dump = json!({"values": {
            "vsUseDeblock": b("true"), "vsDeblockGimmick": b("false"), "vsDeblockQuant": b("false"),
            "vsUseDeblockQED": b("false"), "vsDeblockQEDGimmick": b("false"), "vsDeblockQEDAlpha": b("false"),
            "vsUseBestSourceForFileInput": b("false")}});
        let tab = vec!["Filtering".to_string(), "Vapoursynth".into(), "DeBlock".into()];
        let meta = ["vsDeblockQuant", "vsDeblockQEDAlpha"]
            .map(|n| (n.to_string(), Meta { tab: tab.clone(), ..Default::default() }))
            .into();
        let fields = parse_fields(&dump, &meta, &HashMap::new());
        let filters = group_filters(&fields);
        let got: Vec<_> = filters
            .iter()
            .map(|f| (f.tab[2].as_str(), f.basic.iter().map(|&i| fields[i].name.as_str()).collect::<Vec<_>>()))
            .collect();
        assert_eq!(got, [("DeBlock", vec!["vsDeblockQuant"]), ("DeBlock", vec!["vsDeblockQEDAlpha"])]);
    }

    #[test]
    fn aspect_ratio_avoids_the_denominator_hybrid_inverts() {
        for n in 1..1000 {
            let (w, h) = safe_par(n);
            assert!(w * 1000 == n * h && h != 1000);
        }
        assert_eq!(safe_par(852), (213, 250));
        assert_eq!(safe_par(853), (1706, 2000));
    }

    #[test]
    fn layout_gives_lines_groups_and_visibility() {
        let w = |id: &str, parent: &str, class: &str, hidden: bool, layout: Value| {
            json!({"id": id, "name": id, "parent": parent, "class": class, "hidden": hidden, "layout": layout})
        };
        let sizes = json!({"widgets": [
            w("root", "", "QWidget", true, json!({"class": "QVBoxLayout", "items": [{"id": "tabs"}]})),
            w("tabs", "root", "QTabWidget", false, json!(null)),
            w("stack", "tabs", "QStackedWidget", false, json!(null)),
            w("page", "stack", "QWidget", true, json!({"class": "QVBoxLayout", "items": [{"id": "box"}]})),
            w("box", "page", "QGroupBox", false, json!({"class": "QGridLayout", "items": [
                {"id": "crf", "r": 1, "c": 0}, {"id": "value", "r": 0, "c": 1}, {"id": "mode", "r": 0, "c": 0}]})),
            w("mode", "box", "QComboBox", false, json!(null)),
            w("value", "box", "QSpinBox", false, json!(null)),
            w("crf", "box", "QDoubleSpinBox", true, json!(null)),
        ]});
        let mut out = HashMap::new();
        parse_layout(&sizes, &mut out);
        let (mode, value, crf) = (&out["mode"], &out["value"], &out["crf"]);
        assert!(mode.order < value.order && value.order < crf.order);
        assert!(mode.row == value.row && value.row < crf.row);
        assert_eq!((mode.group.as_str(), mode.hidden, crf.hidden), ("box", false, true));
    }

    #[test]
    fn broken_prores_jobs_are_recognised() {
        let run = |cmd: &str| {
            parse_runs(&json!({"parents": [{"parentID": "1", "state": "WAITING", "jobs": [
                {"name": "x_01_video", "state": "WAITING", "command": "ffmpeg -vcodec prores_ks a.mkv", "output": "/o.mkv"},
                {"name": "x_02_rename", "state": "WAITING", "command": cmd}]}]}))
            .remove(0)
        };
        assert!(run("-y -vcodec prores_ks \"/a.mkv ### /o.mkv").broken());
        assert!(!run("/a.mov ### /o.mov").broken());
        let mut r = run("/a.mov ### /o.mov");
        assert!(!r.stopped());
        r.jobs[0].state = "STOPPED".into();
        assert!(r.stopped());
    }
}
