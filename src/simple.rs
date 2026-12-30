//! The simple window: recipes, filters as cards with presets, and every setting with its explanation beside it.
use crate::*;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

pub const PICTURE: &str = "Picture";
const FILTERS: &str = "FilteringModel";
const MAIN: &str = "MainTabModel";
const CONFIG: &str = "GlobalDataModel";
const PAGES: [&str; 5] = [PICTURE, "Size", "Format", "Sound", "Extras"];
/// Pages that need the whole window.
const WIDE: [&str; 4] = ["Queue", ERRORS, "Settings", SCRIPT];
const NONE: &str = "None";
/// Among the kinds of filter, those the person marked with a star.
pub const FAVORITES: &str = "Favorites";

/// Values by parameter; what is missing has its default.
type Values = BTreeMap<String, String>;

/// What presets.json tells about a filter that people often need.
struct About {
    key: String,
    about: String,
    /// The parameters worth seeing at once.
    main: Vec<String>,
    /// Left alone by presets.
    keep: Vec<String>,
    presets: Vec<(String, Values)>,
}

struct Recipe {
    name: String,
    about: String,
    steps: Vec<(String, String)>,
}

static KNOWN: LazyLock<(Vec<Recipe>, Vec<About>)> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(include_str!("presets.json")).expect("embedded presets");
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let recipes = list(&v["recipes"]).into_iter().map(|r| Recipe { name: text(&r[0]), about: text(&r[1]), steps: list(&r[2]).iter().map(|s| (text(&s[0]), text(&s[1]))).collect() });
    let filters = list(&v["filters"]).into_iter().map(|f| About {
        key: text(&f[0]),
        about: text(&f[1]["about"]),
        main: list(&f[1]["main"]).iter().map(text).collect(),
        keep: list(&f[1]["keep"]).iter().map(text).collect(),
        presets: list(&f[1]["presets"]).iter().map(|p| (text(&p[0]), serde_json::from_value(p[1].clone()).expect("embedded presets"))).collect(),
    });
    (recipes.collect(), filters.collect())
});

fn about(key: &str) -> Option<&'static About> {
    KNOWN.1.iter().find(|a| a.key == key)
}

/// Sizes with square pixels.
const SQUARE: [(&str, [(u32, u32); 5]); 2] = [("4:3", [(640, 480), (768, 576), (960, 720), (1440, 1080), (2880, 2160)]), ("16:9", [(854, 480), (1024, 576), (1280, 720), (1920, 1080), (3840, 2160)])];
/// Pixel shapes at four times the colour carrier, 4:3 and 16:9, as in tbc-video-export.
const NTSC: [&str; 2] = ["352:413", "25:22"];
const PAL: [&str; 2] = ["259:311", "865:779"];
/// The picture and the full frame with the borders of the signal. The full PAL line has 1135 samples; codecs need an even width.
const FSC: [[(u32, u32); 2]; 2] = [[(760, 488), (910, 526)], [(928, 576), (1136, 626)]];

type Shape = (&'static str, [(u32, u32, &'static str); 5]);

/// Sizes and pixel shapes for a source at 4fsc, its own kind of frame first. None for any other video, known by its pixels or its frame.
fn fsc((w, h): (i64, i64), pixel: f64, crop: (f64, f64)) -> Option<[Shape; 4]> {
    let value = |par: &str| par.split_once(':').map_or(1.0, |(a, b)| a.parse::<f64>().unwrap() / b.parse::<f64>().unwrap());
    let near = |par: &str| (value(par) / pixel - 1.0).abs() < 0.004;
    let pal = if NTSC.into_iter().any(near) || (matches!(w, 760 | 910) && (480..=528).contains(&h)) {
        false
    } else if PAL.into_iter().any(near) || (matches!(w, 928 | 1135 | 1136) && (576..=626).contains(&h)) {
        true
    } else {
        return None;
    };
    let shape = |name, (w, h): (u32, u32), par| {
        let square = |to: u32| ((to as f64 * w as f64 / h as f64 * value(par) / 2.0).round() as u32 * 2, to, "1:1");
        (name, [(w, h, par), square(h), square(720), square(1080), square(2160)])
    };
    let ([picture, full], [normal, wide]) = (FSC[pal as usize], if pal { PAL } else { NTSC });
    let mut all = [
        shape("4fsc full frame, normal", full, normal),
        shape("4fsc full frame, wide", full, wide),
        shape("4fsc picture only, normal", picture, normal),
        shape("4fsc picture only, wide", picture, wide),
    ];
    let far = |(w, h): (u32, u32)| (crop.0 / crop.1 - w as f64 / h as f64).abs();
    if far(picture) < far(full) {
        all.rotate_left(2);
    }
    Some(all)
}

/// Proportions on screen before and after, when a forced pixel shape changes them visibly.
fn stretch(crop: (f64, f64), pixel: f64, [w, h, par, square]: &[String; 4]) -> Option<(f64, f64)> {
    let (a, b) = par.split_once(':')?;
    let par = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
    let before = crop.0 / crop.1 * pixel;
    let frame = match (w.parse::<f64>(), h.parse::<f64>()) {
        (Ok(w), Ok(h)) => w / h,
        _ if square == "true" => before,
        _ => crop.0 / crop.1,
    };
    let after = frame * par;
    (before.is_finite() && before > 0.0 && (after / before - 1.0).abs() > 0.03).then_some((before, after))
}

pub struct State {
    pub page: &'static str,
    /// The list of filters to add is open.
    adding: bool,
    /// Filter whose values are being saved, and the name typed for them.
    naming: Option<(String, String)>,
    /// The person's own presets, per filter.
    mine: BTreeMap<String, BTreeMap<String, Values>>,
    /// Filters marked with a star.
    pub favorites: BTreeSet<String>,
    /// Filters whose card stays while they are switched off.
    paused: BTreeSet<String>,
}

impl Default for State {
    fn default() -> Self {
        let read = |name| std::fs::read(own_file(name)).unwrap_or_default();
        State { page: PICTURE, adding: false, naming: None, mine: serde_json::from_slice(&read(PRESETS)).unwrap_or_default(), favorites: serde_json::from_slice(&read(STARRED)).unwrap_or_default(), paused: serde_json::from_slice(&read(PAUSED)).unwrap_or_default() }
    }
}

const PRESETS: &str = "presets.json";
const STARRED: &str = "favorites.json";
const PAUSED: &str = "paused.json";

fn own_file(name: &str) -> PathBuf {
    std::env::home_dir().unwrap_or_default().join(".config/transmuta").join(name)
}

/// What a click on a filter's card asks for.
enum Act {
    Add(usize),
    Remove(usize),
    /// Off and on again, with its card and settings in place.
    Switch(usize, bool),
    Preset(usize, Values),
    /// Asks for the name of a new preset.
    Name(String),
    Save(String, String, Values),
    Forget(String, String),
}

impl App {
    /// The original engine only has the window arranged like Hybrid.
    pub fn classic(&self) -> bool {
        !self.native || self.field(CONFIG, "classic").is_some_and(|f| f.value == "true")
    }

    pub fn simple(&mut self, ui: &mut Ui) {
        self.need(CONFIG);
        if !self.models.contains_key(CONFIG) {
            // Until it is known which window is wanted.
            return;
        }
        let wide = WIDE.contains(&self.simple.page);
        egui::Panel::top("bar").show(ui, |ui| self.bar(ui));
        egui::Panel::bottom("footer").show(ui, |ui| self.footer(ui));
        let show = self.source.is_some() && !wide;
        self.preview.playing &= show || self.preview.detached;
        if show {
            egui::Panel::right("steps").default_size(430.0).min_size(360.0).max_size(700.0).show(ui, |ui| self.steps(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| match self.simple.page {
            "Queue" => scroll(ui, |ui| {
                self.queue(ui);
                ui.add_space(12.0);
                self.settings(ui, "JobManagerModel", &["Jobs"]);
            }),
            ERRORS => self.errors(ui),
            "Settings" => scroll(ui, |ui| self.preferences(ui)),
            SCRIPT => scroll(ui, |ui| {
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(self.script.clone());
                }
                ui.add(egui::Label::new(RichText::new(&self.script).monospace()).selectable(true));
            }),
            _ if self.source.is_none() => {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.34);
                    ui.label(RichText::new("Drop a video here").size(26.0).strong());
                    ui.label(RichText::new("or").weak());
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new(RichText::new("Open video…").size(16.0).strong().color(Color32::BLACK)).fill(ACCENT).min_size(vec2(170.0, 40.0))).clicked() {
                        self.pick(false);
                    }
                });
            }
            _ if self.preview.detached => {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.4);
                    ui.label(RichText::new("The preview is in its own window.").weak());
                    if ui.button("Bring it back").clicked() {
                        self.preview.detached = false;
                    }
                });
            }
            _ => self.preview.ui(ui),
        });
    }

    fn bar(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Open video…").clicked() {
                self.pick(false);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let waiting = self.runs.iter().filter(|r| r.state != "FINISHED").count();
                let count = |name: &str, n: usize| if n > 0 { format!("{name} ({n})") } else { name.to_string() };
                for (page, text) in [("Settings", "Settings".to_string()), (ERRORS, count(ERRORS, self.problems.len())), ("Queue", count("Queue", waiting))] {
                    let open = self.simple.page == page;
                    if ui.add(egui::Button::new(text).selected(open)).clicked() {
                        self.simple.page = if open { PICTURE } else { page };
                    }
                }
                if WIDE.contains(&self.simple.page) && ui.button("Back to the video").clicked() {
                    self.simple.page = PICTURE;
                }
                let name = PathBuf::from(self.main_value("input")).file_name().unwrap_or_default().to_string_lossy().into_owned();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let facts = self.source.as_ref().map(|s| s.video.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                    ui.add(egui::Label::new(RichText::new(name).strong()).truncate()).on_hover_text(facts);
                });
            });
        });
        ui.add_space(4.0);
    }

    fn steps(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        if let Some(t) = tab_bar(ui, &PAGES.map(String::from), self.simple.page, 15.0) {
            self.simple.page = PAGES.into_iter().find(|p| *p == t).unwrap_or(PICTURE);
        }
        ui.add_space(4.0);
        let id = (self.simple.page, self.simple.adding);
        egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| match self.simple.page {
            "Size" => self.size(ui),
            "Format" => self.format(ui),
            "Sound" => {
                card(ui, "What to do with the sound", |ui| {
                    let now = self.main_value("audioHandling");
                    for (value, text, about) in [
                        ("passthrough all", "Keep it as it is", "Copies every track without loss."),
                        ("convert all", "Convert it", "Every track gets the codec chosen below."),
                        ("custom", "Set each track", "Each track follows its own settings below."),
                        ("ignore", "No sound", "The result is silent."),
                    ] {
                        if ui.radio(now == value, text).clicked() {
                            self.set(MAIN, "audioHandling", value.into());
                        }
                        ui.label(RichText::new(about).small().weak());
                    }
                });
                self.settings(ui, "AudioModel", &["Audio"]);
            }
            "Extras" => self.extras(ui),
            _ if self.simple.adding => self.choose(ui),
            _ => self.picture(ui),
        });
    }

    fn filter_key(&self, i: usize) -> String {
        self.models[FILTERS][self.filters[i].switch].name.trim_start_matches("vsUse").to_string()
    }

    /// Values that differ from the defaults, except those that presets leave alone.
    fn values(&self, i: usize) -> Values {
        let prefix = format!("vs{}:", self.filter_key(i));
        let keep = about(&self.filter_key(i)).map(|a| a.keep.as_slice()).unwrap_or_default();
        let fields = self.filters[i].basic.iter().map(|&n| &self.models[FILTERS][n]);
        fields
            .filter(|f| f.default.as_ref().is_some_and(|d| *d != f.value))
            .map(|f| (f.name.trim_start_matches(&prefix).to_string(), f.value.clone()))
            .filter(|(n, _)| !keep.contains(n))
            .collect()
    }

    /// Whether the filter is set exactly like this. A preset may name a value that is the default anyway.
    fn is_set(&self, i: usize, preset: &Values, now: &Values) -> bool {
        let key = self.filter_key(i);
        let default = |n: &str| self.field(FILTERS, &format!("vs{key}:{n}")).and_then(|f| f.default.as_ref());
        preset.iter().filter(|(n, v)| default(n) != Some(*v)).eq(now)
    }

    fn use_values(&mut self, i: usize, new: &Values) {
        let prefix = format!("vs{}:", self.filter_key(i));
        let now = self.values(i);
        let mut set = vec![];
        for &n in &self.filters[i].basic {
            let f = &self.models[FILTERS][n];
            let name = f.name.trim_start_matches(&prefix);
            let want = new.get(name).or(f.default.as_ref().filter(|_| now.contains_key(name)));
            set.extend(want.map(|v| (f.name.clone(), v.clone())));
        }
        for (name, v) in set {
            self.edits.remove(&format!("{FILTERS}/{name}"));
            self.set(FILTERS, &name, v);
        }
    }

    fn switch(&mut self, i: usize, on: bool) {
        let name = self.models[FILTERS][self.filters[i].switch].name.clone();
        self.set(FILTERS, &name, on.to_string());
    }

    fn pause(&mut self, i: usize, on: bool) {
        let key = self.filter_key(i);
        if if on { self.simple.paused.insert(key) } else { self.simple.paused.remove(&key) } {
            self.keep(PAUSED, serde_json::to_string_pretty(&self.simple.paused));
        }
    }

    /// The filters with a card: those in use and those only switched off.
    fn listed(&self) -> Vec<usize> {
        let on = self.active_filters();
        (0..self.filters.len()).filter(|i| on.contains(i) || self.simple.paused.contains(&self.filter_key(*i))).collect()
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Remove(i) => {
                self.pause(i, false);
                self.switch(i, false);
            }
            Act::Switch(i, on) => {
                self.pause(i, !on);
                self.switch(i, on);
            }
            Act::Name(key) => self.simple.naming = Some((key, String::new())),
            Act::Preset(i, v) => self.use_values(i, &v),
            Act::Add(i) => {
                self.set(FILTERS, "filtersOn", "true".into());
                // A preset shows best what the filter does. What was set before stays.
                let middle = about(&self.filter_key(i)).and_then(|a| a.presets.iter().find(|p| p.0 == "Medium"));
                if let Some((_, v)) = middle.filter(|_| self.values(i).is_empty()) {
                    self.use_values(i, v);
                }
                self.switch(i, true);
            }
            Act::Save(key, name, v) => {
                self.simple.mine.entry(key).or_default().insert(name, v);
                self.keep(PRESETS, serde_json::to_string_pretty(&self.simple.mine));
            }
            Act::Forget(key, name) => {
                self.simple.mine.entry(key).or_default().remove(&name);
                self.keep(PRESETS, serde_json::to_string_pretty(&self.simple.mine));
            }
        }
    }

    /// The star that makes a filter a favorite.
    pub fn star(&mut self, ui: &mut Ui, i: usize) {
        let key = self.filter_key(i);
        let on = self.simple.favorites.contains(&key);
        let (space, r) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
        // Drawn, because the font has no star.
        let color = if on { ACCENT } else if r.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
        let point = |n: usize| space.center() + Vec2::angled(n as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2) * if n % 2 == 0 { 7.0 } else { 3.0 };
        let points: Vec<_> = (0..10).map(point).collect();
        if on {
            for n in 0..10 {
                ui.painter().add(egui::Shape::convex_polygon(vec![space.center(), points[n], points[(n + 1) % 10]], color, egui::Stroke::NONE));
            }
        }
        ui.painter().add(egui::Shape::closed_line(points, egui::Stroke::new(1.0, color)));
        let label = if on { "Remove from the favorites" } else { "Add to the favorites" };
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, "Favorite"));
        if r.on_hover_text(label).clicked() {
            if !self.simple.favorites.remove(&key) {
                self.simple.favorites.insert(key);
            }
            self.keep(STARRED, serde_json::to_string_pretty(&self.simple.favorites));
        }
    }

    /// Those of these filters that answer the search, best first.
    pub fn searched(&self, among: Vec<usize>) -> Vec<usize> {
        let text = |i: usize| format!("{} {}", self.filters[i].tab.last().map_or("", String::as_str), self.what(i));
        search::search(&self.search, among.into_iter().map(|i| (i, self.filter_key(i), self.filters[i].label.clone(), text(i))).collect())
    }

    /// What an empty list of filters says.
    pub fn nothing(&self) -> &'static str {
        if self.kind == FAVORITES && self.simple.favorites.is_empty() { "No favorites yet. Click the star of a filter to keep it here." } else { "No filters." }
    }

    pub fn favorite(&self, i: usize) -> bool {
        self.simple.favorites.contains(&self.filter_key(i))
    }

    fn keep(&mut self, name: &str, text: serde_json::Result<String>) {
        let file = own_file(name);
        let text = text.unwrap_or_default();
        if let Err(e) = std::fs::create_dir_all(file.parent().unwrap()).and_then(|_| std::fs::write(&file, text)) {
            self.notice = Some((true, format!("Could not save {}: {e}", file.display())));
        }
    }

    fn deinterlacer(&self, i: usize) -> bool {
        self.filters[i].tab.first().is_some_and(|t| t == "Deinterlacing")
    }

    /// A recipe only decides about cleaning; interlacing depends on the file.
    fn cook(&mut self, steps: &[(String, String)]) {
        for i in self.listed() {
            if !self.deinterlacer(i) && !steps.iter().any(|s| s.0 == self.filter_key(i)) {
                self.act(Act::Remove(i));
            }
        }
        for (key, preset) in steps {
            let Some(i) = (0..self.filters.len()).find(|&i| self.filter_key(i) == *key) else { continue };
            if let Some((_, v)) = about(key).and_then(|a| a.presets.iter().find(|p| p.0 == *preset)) {
                self.use_values(i, v);
            }
            self.switch(i, true);
        }
    }

    /// Whether exactly this recipe is in use.
    fn cooked(&self, steps: &[(String, String)]) -> bool {
        let on: Vec<usize> = self.active_filters().into_iter().filter(|&i| !self.deinterlacer(i)).collect();
        on.len() == steps.len()
            && on.iter().all(|&i| {
                let key = self.filter_key(i);
                steps.iter().any(|(k, p)| *k == key && about(k).is_some_and(|a| a.presets.iter().any(|(n, v)| n == p && self.is_set(i, v, &self.values(i)))))
            })
    }

    fn picture(&mut self, ui: &mut Ui) {
        let mut chosen = None;
        card(ui, "What kind of video is it?", |ui| {
            ui.label(RichText::new("Picks filters for it. Everything can be changed below.").small().weak());
            ui.horizontal_wrapped(|ui| {
                let none = (NONE, "Takes all cleaning filters off.", &[][..]);
                for (name, about, steps) in KNOWN.0.iter().map(|r| (r.name.as_str(), r.about.as_str(), &r.steps[..])).chain([none]) {
                    if ui.add(egui::Button::new(name).selected(self.cooked(steps))).on_hover_text(about).clicked() {
                        chosen = Some(steps);
                    }
                }
            });
            if let Some(r) = KNOWN.0.iter().find(|r| self.cooked(&r.steps)) {
                ui.label(RichText::new(&r.about).small().weak());
            }
        });
        if let Some(steps) = chosen {
            self.set(FILTERS, "filtersOn", "true".into());
            self.cook(steps);
        }
        ui.add_space(4.0);
        let mut all = self.filters_on();
        ui.horizontal(|ui| {
            let r = ui.checkbox(&mut all, RichText::new("Filters in use").size(16.0).strong());
            if r.on_hover_text("Turns all filters off and on again. Their settings stay.").changed() {
                self.set(FILTERS, "filtersOn", all.to_string());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new(RichText::new("+ Add a filter").strong().color(Color32::BLACK)).fill(ACCENT)).clicked() {
                    self.simple.adding = true;
                }
            });
        });
        let mut on = self.listed();
        let place = |i: &usize| self.field(FILTERS, &format!("vs{}GimmickPosition", self.filter_key(*i))).and_then(|f| f.value.parse::<i32>().ok()).unwrap_or(50);
        on.sort_by_key(place);
        if on.is_empty() {
            ui.label(RichText::new("None yet. Pick a kind of video above, or add a filter.").weak());
        }
        if !all {
            ui.label(RichText::new("All filters are off: the preview and the conversion do not use them.").color(ACCENT));
        }
        ui.scope(|ui| {
            if !all {
                ui.multiply_opacity(0.45);
            }
            on.into_iter().for_each(|i| self.filter_card(ui, i));
        });
    }

    fn filter_card(&mut self, ui: &mut Ui, i: usize) {
        let key = self.filter_key(i);
        let known = about(&key);
        let label = self.name(i).to_string();
        let names = |list: &[usize]| list.iter().map(|&n| self.models[FILTERS][n].name.clone()).collect::<Vec<_>>();
        let (basic, advanced) = (names(&self.filters[i].basic), names(&self.filters[i].advanced));
        let now = self.values(i);
        let mut on = self.active_filters().contains(&i);
        let mut act = None;
        ui.push_id(&key, |ui| {
            card(ui, "", |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Remove").clicked() {
                            act = Some(Act::Remove(i));
                        }
                        self.star(ui, i);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let title = RichText::new(&label).strong();
                            if ui.checkbox(&mut on, "").on_hover_text("Turns only this filter off and on again. Its settings stay.").changed() {
                                act = Some(Act::Switch(i, on));
                            }
                            ui.add(egui::Label::new(if on { title.color(ACCENT) } else { title.weak() }).truncate());
                        });
                    });
                });
                if !on {
                    ui.label(RichText::new("Off: the preview and the conversion do not use it.").small().weak());
                    return;
                }
                ui.label(RichText::new(self.what(i)).small().weak());
                self.presets(ui, i, &key, now, &mut act);
                // Without a hint, the first ones: plugins put what matters in front.
                let prefix = format!("vs{key}:");
                let (first, more): (Vec<String>, Vec<String>) = match known {
                    Some(k) => {
                        let first: Vec<String> = k.main.iter().map(|m| format!("{prefix}{m}")).collect();
                        let more = basic.into_iter().filter(|n| !first.contains(n)).collect();
                        (first, more)
                    }
                    None => {
                        let mut first = basic;
                        let more = if first.len() > 6 { first.split_off(4) } else { vec![] };
                        (first, more)
                    }
                };
                first.iter().for_each(|n| self.knob(ui, FILTERS, n, None));
                if !more.is_empty() {
                    egui::CollapsingHeader::new(format!("More options ({})", more.len())).id_salt("more").show(ui, |ui| more.iter().for_each(|n| self.knob(ui, FILTERS, n, None)));
                }
                egui::CollapsingHeader::new("Where, when and how much").id_salt("where").show(ui, |ui| advanced.iter().for_each(|n| self.knob(ui, FILTERS, n, None)));
            });
        });
        if let Some(a) = act {
            self.act(a);
        }
    }

    /// For the common ones it does not matter which plugin does it.
    fn name(&self, i: usize) -> &str {
        let label = &self.filters[i].label;
        if about(&self.filter_key(i)).is_some() { label.split(" · ").next().unwrap_or(label) } else { label }
    }

    /// One sentence about a filter.
    fn what(&self, i: usize) -> String {
        if let Some(a) = about(&self.filter_key(i)) {
            return a.about.clone();
        }
        // Plugins tell nothing but their own name there.
        let tip = &self.models[FILTERS][self.filters[i].switch].tip;
        let own = tip.lines().next().unwrap_or("");
        if own.ends_with('.') { own.into() } else { format!("Kind: {}.", self.filters[i].tab.last().map_or("Others", String::as_str)) }
    }

    fn presets(&mut self, ui: &mut Ui, i: usize, key: &str, now: Values, act: &mut Option<Act>) {
        let built = about(key).map(|a| a.presets.as_slice()).unwrap_or_default();
        let chosen = |v: &Values| self.is_set(i, v, &now);
        let mine: Vec<(String, Values)> = self.simple.mine.get(key).into_iter().flatten().map(|(n, v)| (n.clone(), v.clone())).collect();
        ui.horizontal_wrapped(|ui| {
            for (name, v) in built.iter().chain(&mine) {
                if ui.add(egui::Button::new(name).selected(chosen(v))).clicked() {
                    *act = Some(Act::Preset(i, v.clone()));
                }
            }
            if !now.is_empty() && !built.iter().any(|p| p.1.is_empty()) && ui.small_button("Reset").on_hover_text("Back to the filter's own values.").clicked() {
                *act = Some(Act::Preset(i, Values::new()));
            }
            if let Some((name, _)) = mine.iter().find(|p| chosen(&p.1)) {
                if ui.small_button("Delete preset").on_hover_text(format!("Deletes your preset \"{name}\".")).clicked() {
                    *act = Some(Act::Forget(key.into(), name.clone()));
                }
            } else if !built.iter().any(|p| chosen(&p.1)) && !now.is_empty() && self.simple.naming.is_none() && ui.small_button("Save as preset…").clicked() {
                *act = Some(Act::Name(key.into()));
            }
        });
        if let Some((_, name)) = self.simple.naming.as_mut().filter(|n| n.0 == key) {
            let (mut save, mut cancel) = (false, false);
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(name).hint_text("Name of the preset").desired_width(180.0));
                let taken = built.iter().any(|p| p.0 == name.trim());
                let ready = !name.trim().is_empty() && !taken;
                save = ui.add_enabled(ready, egui::Button::new("Save")).clicked() || ready && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                cancel = ui.button("Cancel").clicked();
            });
            if save {
                *act = Some(Act::Save(key.into(), name.trim().into(), now));
            }
            if save || cancel {
                self.simple.naming = None;
            }
        }
    }

    /// The list of all filters, the common ones first.
    fn choose(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button("< Back").clicked() {
                self.simple.adding = false;
            }
            ui.label(RichText::new("Add a filter").size(16.0).strong());
        });
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("What do you want to fix? For example: noise, blocks, halo").desired_width(f32::INFINITY));
        let mut kinds: Vec<String> = self.filters.iter().filter_map(|f| f.tab.last().cloned()).collect();
        kinds.sort();
        kinds.dedup();
        ui.horizontal_wrapped(|ui| {
            for (kind, text) in [(String::new(), "Suggested".to_string()), (FAVORITES.into(), format!("{FAVORITES} ({})", (0..self.filters.len()).filter(|&i| self.favorite(i)).count()))].into_iter().chain(kinds.into_iter().map(|k| (k.clone(), k))) {
                if ui.add(egui::Button::new(RichText::new(text).small()).selected(self.kind == kind)).clicked() {
                    self.kind = kind;
                }
            }
        });
        let searching = !self.search.trim().is_empty();
        let order = |i: usize| KNOWN.1.iter().position(|a| a.key == self.filter_key(i)).unwrap_or(usize::MAX);
        let mut hits: Vec<usize> = (0..self.filters.len())
            .filter(|&i| {
                let f = &self.filters[i];
                let kind = f.tab.last().map_or("", String::as_str);
                if self.kind.is_empty() { searching || about(&self.filter_key(i)).is_some() } else { self.kind == kind || self.kind == FAVORITES && self.favorite(i) }
            })
            .collect();
        hits.sort_by_key(|&i| order(i));
        let hits = self.searched(hits);
        if hits.is_empty() {
            ui.label(RichText::new(self.nothing()).weak());
        }
        let mut act = None;
        for i in hits {
            let on = self.models[FILTERS][self.filters[i].switch].value == "true";
            card(ui, "", |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(if on { "Remove" } else { "Add" }).clicked() {
                            act = Some(if on { Act::Remove(i) } else { Act::Add(i) });
                        }
                        self.star(ui, i);
                        let title = RichText::new(self.name(i)).strong();
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(if on { title.color(ACCENT) } else { title }).truncate()));
                    });
                });
                ui.label(RichText::new(self.what(i)).small().weak());
            });
        }
        if let Some(a) = act {
            // Back to the card, where it is set.
            self.simple.adding = matches!(a, Act::Remove(_));
            self.act(a);
        }
    }

    /// One setting: name, widget over the whole width, and what it does.
    fn knob(&mut self, ui: &mut Ui, model: &str, name: &str, label: Option<&str>) {
        let Some(f) = self.field(model, name).cloned().filter(Field::shown) else { return };
        let label = label.unwrap_or(&f.label);
        let mut new = None;
        ui.add_space(3.0);
        let r = ui.add_enabled_ui(f.enabled, |ui| {
            ui.horizontal(|ui| {
                if f.kind == Kind::Bool {
                    let mut on = f.value == "true";
                    if ui.checkbox(&mut on, label).changed() {
                        new = Some(on.to_string());
                    }
                } else {
                    ui.label(label);
                }
                if let Some(d) = f.default.as_ref().filter(|d| **d != f.value && f.kind != Kind::Bool) {
                    let shown = if d.is_empty() { "auto" } else { d };
                    if ui.small_button("x").on_hover_text(format!("Back to: {shown}")).clicked() {
                        self.edits.remove(&format!("{model}/{name}"));
                        new = Some(d.clone());
                    }
                }
            });
            if f.kind != Kind::Bool {
                let width = (ui.available_width() - 28.0).clamp(80.0, 460.0);
                let slider = f.slider().is_some();
                new = ui.horizontal(|ui| widget(ui, model, &f, &mut self.edits, width, slider)).inner.or(new.take());
            }
            // Filters have the short explanation in the first line, and all of it when pointed at.
            let short = if name.starts_with("vs") { f.tip.lines().next().unwrap_or("") } else { &f.tip };
            if !short.is_empty() {
                ui.add(egui::Label::new(RichText::new(short).small().weak()).wrap());
            }
        });
        if f.tip.contains('\n') && name.starts_with("vs") {
            r.response.on_hover_text(format!("{}\n\nName in scripts: {}", f.tip, name.rsplit(':').next().unwrap_or(name)));
        }
        if let Some(v) = new {
            self.set(model, name, v);
        }
    }

    /// The settings of a tab of the classic window, with their groups as cards.
    fn settings(&mut self, ui: &mut Ui, model: &str, tab: &[&str]) {
        self.need(model);
        let Some(fields) = self.models.get(model) else { return drop(ui.spinner()) };
        let mut list: Vec<(usize, String, String)> = fields
            .iter()
            .enumerate()
            .filter(|(i, f)| f.shown() && !(model == FILTERS && self.in_filter[*i]) && f.tab.iter().map(String::as_str).take(tab.len()).eq(tab.iter().copied()))
            .map(|(_, f)| (f.order(), f.pos.as_ref().map(|p| p.group.clone()).unwrap_or_default(), f.name.clone()))
            .collect();
        list.sort();
        // Two groups with one title are one card.
        let mut groups: Vec<(String, Vec<String>)> = vec![];
        for (_, group, name) in list {
            match groups.iter_mut().find(|g| g.0 == group) {
                Some(g) => g.1.push(name),
                None => groups.push((group, vec![name])),
            }
        }
        for (group, names) in groups {
            let title = if group.is_empty() { String::new() } else { group_title(&group) };
            card(ui, &title, |ui| {
                for n in &names {
                    // A number without a slider needs no line of its own.
                    let small = self.field(model, n).is_some_and(|f| f.kind == Kind::Int && f.slider().is_none());
                    if small { self.row(ui, model, n, None) } else { self.knob(ui, model, n, None) }
                }
            });
        }
    }

    fn size(&mut self, ui: &mut Ui) {
        self.sizes(ui);
        self.settings(ui, FILTERS, &["Crop/Resize"]);
    }

    /// Ready sizes for the result, in both windows.
    pub fn sizes(&mut self, ui: &mut Ui) {
        let get = |n: &str| self.field(FILTERS, n).map(|f| f.value.clone()).unwrap_or_default();
        let number = |n: &str| get(n).parse::<f64>().unwrap_or(0.0);
        let now = [get("resizeWidth"), get("resizeHeight"), get("outputPar"), get("squarePixels")];
        let size = self.source.as_ref().map_or((0, 0), |s| s.size);
        let pixel = number("inputParW") / number("inputParH").max(1.0);
        let crop = (size.0 as f64 - number("cropLeft") - number("cropRight"), size.1 as f64 - number("cropTop") - number("cropBottom"));
        let kernel = get("resizeKernel");
        let (mut new, mut way): (Option<[String; 4]>, Option<&str>) = (None, None);
        card(ui, "Size of the result", |ui| {
            ui.label("Enlarge with").on_hover_text("NNEDI3 is a neural network that keeps lines sharp and free of steps. It is slow without a graphics card.\nMore methods are under \"Method\" below.");
            ui.horizontal_wrapped(|ui| {
                for (name, text) in [("Spline36", "Spline36 (fast)"), ("NNEDI3", "NNEDI3 (sharper lines)")] {
                    if ui.add(egui::Button::new(text).selected(kernel == name)).clicked() {
                        way = Some(name);
                    }
                }
            });
            ui.add_space(4.0);
            ui.label("Same shape as the source");
            ui.horizontal_wrapped(|ui| {
                for (text, height) in [("As it is", ""), ("480", "480"), ("720 (HD)", "720"), ("1080 (Full HD)", "1080"), ("2160 (4K)", "2160")] {
                    // Enlarged or reduced, the pixels become square and the width makes up for it.
                    let to = ["", height, "", if !self.native { &now[3] } else if height.is_empty() { "false" } else { "true" }].map(String::from);
                    if ui.add(egui::Button::new(text).selected(now == to)).clicked() {
                        new = Some(to);
                    }
                }
            });
            if !self.native {
                return;
            }
            for (shape, sizes) in SQUARE {
                ui.add_space(4.0);
                ui.label(shape);
                ui.horizontal_wrapped(|ui| {
                    for (w, h) in sizes {
                        let to = [w.to_string(), h.to_string(), "1:1".into(), "false".into()];
                        if ui.add(egui::Button::new(format!("{w} x {h}")).selected(now == to)).clicked() {
                            new = Some(to);
                        }
                    }
                });
            }
            ui.add_space(4.0);
            for (name, sizes) in fsc(size, pixel, crop).into_iter().flatten() {
                ui.add_space(4.0);
                ui.label(name).on_hover_text("For tapes captured with vhs-decode. The first size keeps their pixel shape (PAR).\nThe others have square pixels, PAR 1:1, and exactly the same proportions.");
                ui.horizontal_wrapped(|ui| {
                    for (w, h, par) in sizes {
                        let to = [w.to_string(), h.to_string(), par.into(), "false".into()];
                        let text = if par == "1:1" { format!("{w} x {h}") } else { format!("{w} x {h} (PAR {par})") };
                        if ui.add(egui::Button::new(text).selected(now == to)).clicked() {
                            new = Some(to);
                        }
                    }
                });
            }
            if let Some((before, after)) = stretch(crop, pixel, &now) {
                ui.label(RichText::new(format!("This changes the proportions from {before:.2}:1 to {after:.2}:1. Right if the source is marked wrong, as with widescreen tapes. Otherwise it stretches the picture: crop it first or choose another shape.")).color(ACCENT));
            }
        });
        if let Some(name) = way {
            self.set(FILTERS, "resizeKernel", name.into());
        }
        if let Some(to) = new {
            for (field, v) in ["resizeWidth", "resizeHeight", "outputPar", "squarePixels"].into_iter().zip(to) {
                self.edits.remove(&format!("{FILTERS}/{field}"));
                self.set(FILTERS, field, v);
            }
        }
    }

    fn format(&mut self, ui: &mut Ui) {
        let codecs = self.field(MAIN, "videoHandling").map(|f| f.elements.clone()).unwrap_or_default();
        let (codec, output) = (self.main_value("videoHandling"), PathBuf::from(self.main_value("output")));
        let ext = output.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        card(ui, "What is it for?", |ui| {
            for (name, about, to, container, sound) in [
                ("Phones, web and TV", "H.264 and AAC in an MP4 file. Plays everywhere.", "x264", "mp4", "convert all"),
                ("Watching at home", "H.264 in high quality, with the original sound, in an MKV file.", "x264", "mkv", "passthrough all"),
                ("Small file", "H.265: about half the size at the same quality. Takes longer.", "x265", "mkv", "passthrough all"),
                ("Editing", "ProRes in a MOV file. Large, and easy for editing programs.", "ProRes", "mov", "passthrough all"),
                ("Archive", "FFV1: nothing is lost. Very large.", "FFV1", "mkv", "passthrough all"),
            ] {
                if !codecs.iter().any(|c| c == to) {
                    continue;
                }
                let on = codec == to && ext == container && self.main_value("audioHandling") == sound;
                if ui.add(egui::Button::new(RichText::new(name).strong()).selected(on)).clicked() {
                    for (field, v) in [("videoHandling", to.to_string()), ("audioHandling", sound.into()), ("output", output.with_extension(container).to_string_lossy().into())] {
                        self.edits.remove(&format!("{MAIN}/{field}"));
                        self.set(MAIN, field, v);
                    }
                }
                ui.label(RichText::new(about).small().weak());
            }
        });
        let Some(model) = encoder_model(&codec) else { return card(ui, "Video", |ui| self.knob(ui, MAIN, "videoHandling", None)) };
        self.need(model);
        card(ui, "Video", |ui| {
            self.knob(ui, MAIN, "videoHandling", Some("Codec"));
            // FFmpeg's own names and words are for people who know them.
            for (name, label, about) in [
                ("crf", "Quality", "Lower is better and larger. For H.264 and H.265, 18 looks like the original and 23 is clearly smaller."),
                ("cq", "Quality", "Lower is better and larger. 19 is high; 0 lets the bit rate decide."),
                ("preset", "Speed", "Slower ones make a smaller file of the same quality."),
                ("tune", "Kind of picture", "Adapts the codec to film, drawings or grain."),
            ] {
                if let Some(f) = self.models.get_mut(model).and_then(|l| l.iter_mut().find(|f| f.name == name)) {
                    f.tip = about.into();
                    self.knob(ui, model, name, Some(label));
                }
            }
        });
        egui::CollapsingHeader::new("All options of the codec").show(ui, |ui| self.settings(ui, model, &[]));
    }

    fn extras(&mut self, ui: &mut Ui) {
        card(ui, "What to keep", |ui| {
            for (name, keep, text) in [("subtitleHandling", "custom", "Subtitles"), ("chapterHandling", "custom", "Chapters"), ("tagHandling", "passthrough", "Title and other information")] {
                let mut on = self.main_value(name) == keep;
                if ui.checkbox(&mut on, text).changed() {
                    self.set(MAIN, name, if on { keep } else { "ignore" }.into());
                }
            }
            self.knob(ui, MAIN, "attachments", None);
        });
        egui::CollapsingHeader::new("Cut and speed").show(ui, |ui| self.settings(ui, FILTERS, &["Filtering", "Time"]));
        egui::CollapsingHeader::new("Subtitles").show(ui, |ui| self.settings(ui, "SubtitleModel", &["Subtitle"]));
        egui::CollapsingHeader::new("Chapters").show(ui, |ui| self.settings(ui, "ChapterModel", &["Chapter"]));
        egui::CollapsingHeader::new("Title and other information").show(ui, |ui| self.settings(ui, "TagModel", &["Tags"]));
        egui::CollapsingHeader::new("About the source").show(ui, |ui| {
            card(ui, "", |ui| {
                self.knob(ui, MAIN, "videoStream", Some("Video track"));
                self.knob(ui, FILTERS, "scan", None);
            })
        });
        egui::CollapsingHeader::new("FFmpeg filters").show(ui, |ui| self.settings(ui, FILTERS, &["Filtering", "FFmpeg"]));
    }

    fn preferences(&mut self, ui: &mut Ui) {
        ui.set_max_width(640.0);
        self.settings(ui, CONFIG, &["Config"]);
        card(ui, "Settings of the filters and codecs", |ui| {
            ui.checkbox(&mut self.save_on_quit, "Remember settings on exit");
            ui.label(RichText::new("The next video starts with the filters and the format of this one.").small().weak());
        });
        ui.horizontal(|ui| {
            if ui.button("Vapoursynth script").clicked() {
                self.simple.page = SCRIPT;
                self.send_with_edits(Cmd::Script);
            }
            if ui.button("Credits").clicked() {
                self.credits = true;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_use_presets_that_exist() {
        for r in &KNOWN.0 {
            assert!(r.steps.iter().all(|(k, p)| about(k).unwrap().presets.iter().any(|q| q.0 == *p)), "{}", r.name);
        }
        assert!(KNOWN.1.iter().all(|a| !a.about.is_empty() && !a.main.is_empty()));
    }

    #[test]
    fn a_new_shape_is_noticed() {
        let to = |w: u32, h: u32, p: &str| [w.to_string(), h.to_string(), p.into(), "false".into()];
        let (tape, full, ntsc) = ((760.0, 488.0), (910.0, 526.0), 352.0 / 413.0);
        assert_eq!(stretch(tape, ntsc, &["", "1080", "", "true"].map(String::from)), None);
        assert_eq!(stretch(tape, ntsc, &to(1440, 1080, "1:1")), None);
        assert!(stretch(tape, ntsc, &to(1920, 1080, "1:1")).is_some());
        // The full frame is wider than 4:3.
        assert!(stretch(full, ntsc, &to(1440, 1080, "1:1")).is_some());
        let sizes = |all: [Shape; 4]| all.map(|s| s.1);
        let [normal, wide, whole, _] = sizes(fsc((760, 488), 0.852, tape).unwrap());
        assert_eq!(normal, [(760, 488, "352:413"), (648, 488, "1:1"), (956, 720, "1:1"), (1434, 1080, "1:1"), (2868, 2160, "1:1")]);
        assert_eq!((wide[0], wide[3], whole[0]), ((760, 488, "25:22"), (1912, 1080, "1:1"), (910, 526, "352:413")));
        let [normal, wide, ..] = sizes(fsc((910, 526), ntsc, full).unwrap());
        assert_eq!(normal, [(910, 526, "352:413"), (776, 526, "1:1"), (1062, 720, "1:1"), (1592, 1080, "1:1"), (3184, 2160, "1:1")]);
        assert_eq!((wide[1], wide[3]), ((1034, 526, "1:1"), (2124, 1080, "1:1")));
        for (w, h, par) in normal {
            assert_eq!(stretch(full, ntsc, &to(w, h, par)), None);
        }
        assert_eq!(sizes(fsc((910, 526), ntsc, tape).unwrap())[0][0], (760, 488, "352:413"));
        assert_eq!(sizes(fsc((1135, 626), 1.0, (1135.0, 626.0)).unwrap())[0][0], (1136, 626, "259:311"));
        for (size, par) in [((720, 480), 8.0 / 9.0), ((720, 576), 16.0 / 15.0), ((720, 576), 12.0 / 11.0), ((1920, 1080), 1.0), ((640, 480), 1.0)] {
            assert_eq!(fsc(size, par, (size.0 as f64, size.1 as f64)), None);
        }
    }
}
