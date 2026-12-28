//! The preview: original against result, played or searched frame by frame, in the side panel or a window of its own.
use crate::ACCENT;
use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Pos2, Rect, RichText, Sense, TextureHandle, Ui, Vec2, pos2, vec2};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Original,
    Split,
    Side,
    Processed,
}

pub struct Preview {
    pub detached: bool,
    /// Follows every change of a setting by itself.
    pub auto: bool,
    pub can_cut: bool,
    /// Parts that stay, in frames of the source, both ends included. Empty: everything.
    pub kept: Vec<(u64, u64)>,
    /// What a button asks the cuts to be, in the notation of the setting.
    pub new_cuts: Option<String>,
    /// First and last frame marked, in frames of the source.
    marks: [Option<u64>; 2],
    /// All three count the frames of the result: `times` as many as the source has.
    frames: u32,
    fps: f64,
    frame: u32,
    pub times: u32,
    /// Frames made from this one on, and how many will be.
    pub buffer: (u32, u32),
    /// How many seconds to make ahead.
    seconds: u32,
    /// That was asked for without playing.
    process: bool,
    /// When the state of the buffer was last asked for.
    polled: Instant,
    pictures: Option<(TextureHandle, TextureHandle)>,
    /// Pixel aspect ratios of the two.
    pars: [f32; 2],
    /// The frame is wanted but was not asked for yet.
    wanted: bool,
    /// Asked for and not here yet, and since when.
    asked: VecDeque<(u32, Instant)>,
    /// Here, to be shown when their time comes.
    ready: VecDeque<(u32, (TextureHandle, TextureHandle))>,
    pub playing: bool,
    /// When the frames of the last second of playing came.
    shown: Vec<Instant>,
    /// When the next frame is to be shown.
    due: Instant,
    /// None was there when it was due.
    starved: bool,
    mode: Mode,
    /// The split line, as a part of the width.
    split: f32,
    moving_split: bool,
    view: View,
}

/// Zoom 1 fits the picture into its place; `pan` is how far its centre is from the centre of that place.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    zoom: f32,
    pan: Vec2,
}

const FIT: View = View { zoom: 1.0, pan: Vec2::ZERO };

impl View {
    /// What is under `at` (from the centre of the place) stays there.
    fn zoom_at(&mut self, at: Vec2, factor: f32) {
        let zoom = (self.zoom * factor).clamp(0.1, 64.0);
        self.pan = at - (at - self.pan) * (zoom / self.zoom);
        self.zoom = zoom;
    }

    fn rect(&self, place: Rect, picture: Vec2) -> Rect {
        let fit = (place.width() / picture.x).min(place.height() / picture.y);
        Rect::from_center_size(place.center() + self.pan, picture * fit * self.zoom)
    }
}

/// The parts without the frames from `a` to `b`.
fn without(parts: &[(u64, u64)], (a, b): (u64, u64)) -> Vec<(u64, u64)> {
    let pieces = |&(from, to): &(u64, u64)| [(a > from).then(|| (from, to.min(a.saturating_sub(1)))), (b < to).then(|| (from.max(b + 1), to))];
    parts.iter().flat_map(pieces).flatten().collect()
}

impl Preview {
    pub fn new() -> Self {
        Preview {
            detached: false,
            auto: true,
            can_cut: false,
            kept: vec![],
            new_cuts: None,
            marks: [None; 2],
            frames: 0,
            fps: 0.0,
            frame: 0,
            times: 1,
            buffer: (0, 0),
            seconds: 5,
            process: false,
            polled: Instant::now(),
            pictures: None,
            pars: [1.0; 2],
            wanted: false,
            asked: VecDeque::new(),
            ready: VecDeque::new(),
            playing: false,
            shown: vec![],
            due: Instant::now(),
            starved: false,
            mode: Mode::Split,
            split: 0.5,
            moving_split: false,
            view: FIT,
        }
    }

    /// Another file.
    pub fn open(&mut self, frames: u32, fps: f64) {
        *self = Preview { detached: self.detached, auto: self.auto, can_cut: self.can_cut, mode: self.mode, split: self.split, seconds: self.seconds, frames, fps, frame: frames / 2, ..Self::new() };
    }

    pub fn received(&mut self, ctx: &egui::Context, frame: u32, pictures: [ColorImage; 2], pars: [f32; 2], times: u32) {
        // Answers come in order. One that is no longer expected was asked for before an error or a new frame rate.
        let Some(i) = self.asked.iter().position(|a| a.0 == frame) else { return };
        self.asked.drain(..=i);
        self.pars = pars;
        let [before, after] = pictures.map(|p| ctx.load_texture("preview", p, egui::TextureOptions::NEAREST));
        let same = times == self.times;
        if !same {
            self.frames = self.frames / self.times * times;
            self.frame = self.frame * times / self.times;
            self.fps *= times as f64 / self.times as f64;
            self.times = times;
            self.shown.clear();
            self.ready.clear();
            self.asked.clear();
        }
        if same && self.playing && frame != self.frame {
            // Those from before a jump are of no use.
            if !self.wanted && frame > self.frame {
                self.ready.push_back((frame, (before, after)));
            }
        } else {
            self.pictures = Some((before, after));
        }
    }

    /// How many seconds to make from the frame asked for on.
    pub fn ahead(&mut self) -> u32 {
        if std::mem::take(&mut self.process) || self.playing { self.seconds } else { 0 }
    }

    /// Whether it is time to ask how far the buffer is. While playing, every picture brings that along.
    pub fn filling(&mut self, ctx: &egui::Context) -> bool {
        let pause = Duration::from_millis(200);
        if self.playing || !self.asked.is_empty() || self.buffer.0 >= self.buffer.1 {
            return false;
        }
        ctx.request_repaint_after(pause);
        let now = self.polled.elapsed() >= pause;
        if now {
            self.polled = Instant::now();
        }
        now
    }

    /// Shows the first picture of a new file without being asked.
    pub fn begin(&mut self) {
        self.wanted |= self.auto && self.frames > 0;
    }

    /// Renders the frame on screen again.
    pub fn refresh(&mut self) {
        self.wanted |= self.pictures.is_some();
    }

    pub fn failed(&mut self) {
        (self.playing, self.wanted) = (false, false);
        self.asked.clear();
        self.ready.clear();
    }

    /// Shows the frames whose time has come. The clock is not that of the engine: a picture that comes
    /// a moment after the screen was drawn would cost every second one.
    fn play(&mut self, now: Instant) {
        let fps = if self.fps > 0.0 { self.fps } else { 25.0 };
        let step = Duration::from_secs_f64(1.0 / fps);
        // With less than a second made ahead it plays slower: an even speed the engine can keep, instead of stops.
        let here = self.ready.len() as f64;
        let enough = fps.min(self.buffer.1 as f64 + here).max(1.0);
        let pace = step.div_f64(((self.buffer.0 as f64 + here) / enough).clamp(0.1, 1.0));
        // The screen is drawn at its own times: what is due before the middle of the next one belongs to this one.
        let early = (step / 2).min(Duration::from_millis(8));
        while self.due <= now + early {
            let Some((frame, pictures)) = self.ready.pop_front() else {
                // Too slow for real time: every frame is shown, and the lost time is not made up for.
                self.starved = true;
                self.playing &= self.frame + 1 < self.frames;
                return;
            };
            (self.frame, self.pictures) = (frame, Some(pictures));
            if std::mem::take(&mut self.starved) {
                self.due = now;
            }
            self.due += pace;
            self.shown.retain(|t| now - *t < Duration::from_secs(1));
            self.shown.push(now);
        }
    }

    /// The next frame to ask the engine for, and whether it is one of many.
    pub fn request(&mut self, ctx: &egui::Context, now: Instant) -> Option<(u32, bool)> {
        if self.playing && !self.wanted {
            self.play(now);
            ctx.request_repaint();
        }
        let frame = if self.wanted {
            // Never two at once: while dragging, only the newest place counts.
            if !self.asked.is_empty() {
                return None;
            }
            self.wanted = false;
            self.ready.clear();
            self.due = now;
            self.frame
        } else {
            // A few are on their way or waiting for their time, so that none is late.
            let next = self.asked.back().map(|a| a.0).or(self.ready.back().map(|r| r.0)).unwrap_or(self.frame) + 1;
            if !self.playing || next >= self.frames || self.asked.len() >= 4 || self.asked.len() + self.ready.len() >= 8 {
                return None;
            }
            next
        };
        self.asked.push_back((frame, now));
        Some((frame, self.playing))
    }

    /// Frames per second of the last second of playing.
    fn speed(&self) -> Option<f64> {
        let time = (*self.shown.last()? - self.shown[0]).as_secs_f64();
        (self.playing && time > 0.0).then(|| (self.shown.len() - 1) as f64 / time)
    }

    fn go(&mut self, frame: i64) {
        self.frame = frame.clamp(0, self.frames.saturating_sub(1) as i64) as u32;
        self.wanted = true;
    }

    fn time(&self, frame: u32) -> String {
        let s = if self.fps > 0.0 { frame as f64 / self.fps } else { 0.0 };
        format!("{}:{:02}:{:05.2}", s as u32 / 3600, s as u32 / 60 % 60, s % 60.0)
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (mode, text) in [(Mode::Original, "Original"), (Mode::Split, "Split"), (Mode::Side, "Side by side"), (Mode::Processed, "Processed")] {
                ui.selectable_value(&mut self.mode, mode, text);
            }
            let (text, tip) = if self.detached { ("Attach", "Puts the preview back into the main window.") } else { ("Detach", "Opens the preview with its controls in a window of its own.") };
            if ui.button(text).on_hover_text(tip).clicked() {
                self.detached = !self.detached;
            }
        });
        egui::Panel::bottom("player").show_separator_line(false).show(ui, |ui| ui.add_enabled_ui(self.frames > 0, |ui| self.controls(ui)));
        self.picture(ui);
    }

    /// Frames of the source.
    fn length(&self) -> u64 {
        (self.frames / self.times.max(1)) as u64
    }

    fn marked(&self) -> Option<(u64, u64)> {
        let (a, b) = (self.marks[0].unwrap_or(0), self.marks[1].unwrap_or(self.length().saturating_sub(1)));
        (self.marks != [None; 2] && a <= b).then_some((a, b))
    }

    /// Under the timeline: orange is what stays, white what is marked.
    fn cut_strip(&self, ui: &mut Ui, bar: Rect) {
        let (left, right) = (bar.left() + 8.0, bar.right() - 8.0);
        let (rect, _) = ui.allocate_exact_size(vec2(bar.width(), 5.0), Sense::hover());
        if self.kept.is_empty() && self.marks == [None; 2] {
            return;
        }
        let part = |(a, b): (u64, u64), top: f32, height: f32, color: Color32| {
            let x = |n: u64| left + (right - left) * (n as f32 / self.length().max(1) as f32).min(1.0);
            ui.painter().rect_filled(Rect::from_min_max(pos2(x(a), rect.top() + top), pos2(x(b + 1).max(x(a) + 2.0), rect.top() + top + height)), 0.0, color);
        };
        let all = [(0, self.length().saturating_sub(1))];
        part(all[0], 0.0, 2.0, Color32::from_gray(70));
        (if self.kept.is_empty() { &all[..] } else { &self.kept }).iter().for_each(|p| part(*p, 0.0, 2.0, ACCENT));
        if let Some(m) = self.marked() {
            part(m, 3.0, 2.0, Color32::WHITE);
        }
    }

    fn cut_buttons(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label("Cut");
            let here = (self.frame / self.times.max(1)) as u64;
            for (i, text, tip) in [(0, "Start here", "Marks this frame as the first of a part."), (1, "End here", "Marks this frame as the last of a part.")] {
                if ui.button(text).on_hover_text(tip).clicked() {
                    self.marks[i] = Some(here);
                    // The other end lies on the wrong side: it was for another part.
                    if self.marked().is_none() {
                        self.marks[1 - i] = None;
                    }
                }
            }
            let time = |n: u64| self.time((n * self.times as u64) as u32);
            if let Some((a, b)) = self.marked() {
                ui.label(format!("{} to {}", time(a), time(b + 1)));
                let mut new = None;
                if ui.button("Keep only this").on_hover_text("The result has only the marked part.").clicked() {
                    new = Some(vec![(a, b)]);
                }
                let all = [(0, self.length().saturating_sub(1))];
                let left = without(if self.kept.is_empty() { &all } else { &self.kept }, (a, b));
                if ui.add_enabled(!left.is_empty(), egui::Button::new("Remove this")).on_hover_text("Takes the marked part out and joins the rest.").clicked() {
                    new = Some(left);
                }
                if let Some(parts) = new {
                    self.new_cuts = Some(parts.iter().map(|(a, b)| format!("{a}-{b}")).collect::<Vec<_>>().join("; "));
                    self.marks = [None; 2];
                } else if ui.button("Cancel").clicked() {
                    self.marks = [None; 2];
                }
            } else if !self.kept.is_empty() {
                let end = self.length();
                let total = self.kept.iter().map(|(a, b)| (b + 1).min(end).saturating_sub(*a)).sum();
                ui.label(RichText::new(format!("Result: {}", time(total))).color(ACCENT)).on_hover_text("The preview still plays the whole video. The strip under the timeline shows in orange what stays.");
                if ui.button("Undo cuts").on_hover_text("Keeps the whole video again.").clicked() {
                    self.new_cuts = Some(String::new());
                }
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui) {
        let mut frame = self.frame;
        let last = self.frames.saturating_sub(1);
        ui.spacing_mut().slider_width = ui.available_width() - 8.0;
        let bar = ui.add(egui::Slider::new(&mut frame, 0..=last).show_value(false));
        if bar.changed() {
            self.go(frame as i64);
        }
        if self.can_cut {
            self.cut_strip(ui, bar.rect);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let ten = (self.fps * 10.0).round() as i64;
            let play = if self.playing { ("Pause", 0, "Stops on this frame") } else { ("Play", 0, "Plays from here, without sound") };
            for (text, step, tip) in [("-10 s", -ten, "Back 10 seconds"), ("<", -1, "Previous frame"), play, (">", 1, "Next frame"), ("+10 s", ten, "Forward 10 seconds")] {
                if ui.button(text).on_hover_text(tip).clicked() {
                    if step != 0 {
                        self.go(self.frame as i64 + step);
                    } else {
                        self.playing = !self.playing;
                        self.due = Instant::now();
                        self.shown.clear();
                        self.ready.clear();
                    }
                }
            }
            ui.add_space(4.0);
            let mut frame = self.frame;
            if ui.add(egui::DragValue::new(&mut frame).range(0..=last).prefix("frame ")).changed() {
                self.go(frame as i64);
            }
        });
        if self.can_cut {
            self.cut_buttons(ui);
        }
        ui.horizontal(|ui| {
            if ui.button("Update").on_hover_text("Renders this frame again with the current settings.").clicked() {
                self.wanted = true;
            }
            ui.checkbox(&mut self.auto, "Auto").on_hover_text("Updates by itself after every change. Turn it off if the filters are slow.");
            if ui.button("Fit").on_hover_text("Shows the whole picture. Zoom with the mouse wheel, move by dragging.").clicked() {
                self.view = FIT;
            }
            ui.label(RichText::new(format!("{:.0}%", self.view.zoom * 100.0)).small().weak());
            ui.label(format!("{} / {}", self.time(self.frame), self.time(last)));
            if let Some(fps) = self.speed() {
                let text = RichText::new(format!("{fps:.1} fps"));
                ui.label(if fps < self.fps * 0.95 { text.color(ACCENT) } else { text }).on_hover_text("Speed of the preview now. Orange: slower than the video's own frame rate.");
            }
        });
        ui.horizontal(|ui| {
            let tip = "Processes this many seconds from here on, so that they play without stops. While playing, as many are kept ready.\nMemory limits how much fits; the bar shows it. Changing a filter empties the buffer.";
            if ui.button("Process").on_hover_text(tip).clicked() {
                (self.process, self.wanted) = (true, true);
            }
            ui.add(egui::DragValue::new(&mut self.seconds).range(1..=60).suffix(" s")).on_hover_text(tip);
            let (ready, goal) = self.buffer;
            let seconds = |n: u32| n as f64 / if self.fps > 0.0 { self.fps } else { 25.0 };
            // One frame is the one on screen.
            let (part, text) = if goal > 1 { (ready as f32 / goal as f32, format!("buffer {:.1} of {:.1} s", seconds(ready), seconds(goal))) } else { (0.0, "buffer empty".into()) };
            ui.add(egui::ProgressBar::new(part).text(text).corner_radius(4.0).fill(if part > 0.0 { ACCENT.gamma_multiply(0.55) } else { Color32::TRANSPARENT }));
        });
    }

    fn picture(&mut self, ui: &mut Ui) {
        let (area, r) = ui.allocate_exact_size(ui.available_size().max(vec2(60.0, 60.0)), Sense::click_and_drag());
        let p = ui.painter_at(area);
        p.rect_filled(area, 4.0, Color32::from_gray(14));
        let half = vec2(area.width() / 2.0 - 1.0, area.height());
        let places = [Rect::from_min_size(area.min, half), Rect::from_min_size(pos2(area.max.x - half.x, area.min.y), half)];
        let line = area.left() + area.width() * self.split;

        if let Some(at) = r.hover_pos() {
            let factor = ui.input(|i| i.zoom_delta() * (i.smooth_scroll_delta.y / 200.0).exp());
            if factor != 1.0 {
                let place = if self.mode != Mode::Side { area } else { places[(at.x > area.center().x) as usize] };
                self.view.zoom_at(at - place.center(), factor);
            }
        }
        if r.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin());
            self.moving_split = self.mode == Mode::Split && from.is_some_and(|f| (f.x - line).abs() < 18.0);
        }
        if r.dragged() {
            if self.moving_split {
                self.split = (self.split + r.drag_delta().x / area.width()).clamp(0.0, 1.0);
            } else {
                self.view.pan += r.drag_delta();
            }
        }
        if r.double_clicked() {
            self.view = FIT;
        }

        let chip = |right: bool, at: Pos2, text: &str| {
            let align = if right { Align2::RIGHT_TOP } else { Align2::LEFT_TOP };
            let text = p.layout_no_wrap(text.into(), FontId::proportional(12.0), Color32::WHITE);
            let rect = align.anchor_size(at + vec2(if right { -8.0 } else { 8.0 }, 8.0), text.size() + vec2(12.0, 6.0));
            p.rect_filled(rect, 4.0, Color32::from_black_alpha(170));
            p.galley(rect.min + vec2(6.0, 3.0), text, Color32::WHITE);
        };
        if let Some((before, after)) = &self.pictures {
            let draw = |t: &TextureHandle, clip: Rect, rect: Rect| {
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                p.with_clip_rect(clip.intersect(area)).image(t.id(), rect, all, Color32::WHITE);
            };
            let of = |t: &TextureHandle, par: f32, place: Rect| self.view.rect(place, t.resolution_vec2() * vec2(par, 1.0));
            let [par, new_par] = self.pars;
            match self.mode {
                Mode::Original => draw(before, area, of(before, par, area)),
                Mode::Processed => draw(after, area, of(after, new_par, area)),
                Mode::Side => {
                    draw(before, places[0], of(before, par, places[0]));
                    draw(after, places[1], of(after, new_par, places[1]));
                }
                Mode::Split => {
                    // Both in the same place, also when the result has another size.
                    let rect = of(after, new_par, area);
                    draw(before, area.with_max_x(line), rect);
                    draw(after, area.with_min_x(line), rect);
                }
            }
        } else {
            let text = if self.frames == 0 { "Open a video or drop a file on the window." } else { "No preview yet.\nPress play, move the timeline or press Update." };
            p.text(area.center() + vec2(0.0, 40.0), Align2::CENTER_CENTER, text, FontId::proportional(13.0), Color32::from_gray(140));
        }
        if self.mode != Mode::Processed {
            chip(false, area.min, "Original");
        }
        match self.mode {
            Mode::Processed => chip(false, area.min, "Processed"),
            Mode::Split => chip(true, area.right_top(), "Processed"),
            Mode::Side => chip(false, places[1].min, "Processed"),
            Mode::Original => {}
        }
        if self.mode == Mode::Split {
            let knob = pos2(line, area.center().y);
            p.line_segment([pos2(line, area.top()), pos2(line, area.bottom())], (2.0, Color32::WHITE));
            p.circle_filled(knob, 15.0, Color32::WHITE);
            for y in [-2.5, 2.5] {
                p.line_segment([knob + vec2(-5.0, y), knob + vec2(5.0, y)], (1.5, Color32::from_gray(70)));
            }
            if r.hover_pos().is_some_and(|h| (h.x - line).abs() < 18.0) {
                ui.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
        }
        if let Some(&(_, since)) = self.asked.front() {
            // Not for every frame that is played.
            let shown = Duration::from_millis(400);
            if since.elapsed() < shown {
                ui.ctx().request_repaint_after(shown - since.elapsed());
            } else {
                let text = p.layout_no_wrap("Processing…".into(), FontId::proportional(12.0), Color32::WHITE);
                let rect = Align2::RIGHT_BOTTOM.anchor_size(area.max - vec2(8.0, 8.0), text.size() + vec2(34.0, 10.0));
                p.rect_filled(rect, 4.0, Color32::from_black_alpha(170));
                p.galley(rect.min + vec2(28.0, 5.0), text, Color32::WHITE);
                egui::Spinner::new().color(ACCENT).paint_at(ui, Rect::from_center_size(rect.left_center() + vec2(15.0, 0.0), vec2(14.0, 14.0)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_place_under_the_pointer() {
        let place = Rect::from_min_size(pos2(10.0, 20.0), vec2(400.0, 300.0));
        let at = pos2(90.0, 200.0);
        let mut v = View { zoom: 1.5, pan: vec2(30.0, -12.0) };
        let part = |v: &View| (at - v.rect(place, vec2(720.0, 480.0)).min) / v.rect(place, vec2(720.0, 480.0)).size();
        let before = part(&v);
        v.zoom_at(at - place.center(), 3.0);
        assert!((part(&v) - before).length() < 1e-4 && v.zoom == 4.5);
    }

    fn answer(p: &mut Preview, frame: u32, times: u32) {
        let picture = || ColorImage::filled([2, 2], Color32::RED);
        p.received(&egui::Context::default(), frame, [picture(), picture()], [1.0; 2], times);
    }

    #[test]
    fn dragging_asks_for_one_frame_at_a_time() {
        let (ctx, now) = (egui::Context::default(), Instant::now());
        let mut p = Preview::new();
        p.open(12, 25.0);
        p.refresh();
        assert_eq!(p.request(&ctx, now), None);
        p.go(3);
        assert_eq!(p.request(&ctx, now), Some((3, false)));
        // Dragged on while the engine works: only the last place is asked for.
        p.go(5);
        p.go(10);
        assert_eq!(p.request(&ctx, now), None);
        answer(&mut p, 3, 1);
        assert_eq!(p.request(&ctx, now), Some((10, false)));
        // The last one asked for has twice the frame rate: the same place in the video, with twice the number.
        answer(&mut p, 10, 2);
        assert_eq!((p.frame, p.frames, p.fps), (20, 24, 50.0));
        p.refresh();
        assert_eq!(p.request(&ctx, now), Some((20, false)));
        answer(&mut p, 20, 1);
        assert_eq!((p.frame, p.frames, p.fps), (10, 12, 25.0));
        // Playing always makes ahead; standing still only when told to, once.
        (p.process, p.seconds) = (true, 2);
        assert_eq!((p.ahead(), p.ahead()), (2, 0));
        p.playing = true;
        assert_eq!(p.ahead(), 2);
    }

    #[test]
    fn plays_every_frame_on_a_screen_of_nearly_the_same_rate() {
        let ctx = egui::Context::default();
        let start = Instant::now();
        // The engine answers in time, or needs longer than a frame lasts.
        for (delay, least) in [(1, 590), (2, 590), (3, 590), (9, 180)] {
            let mut p = Preview::new();
            p.open(4000, 60000.0 / 1001.0);
            (p.frame, p.playing, p.due) = (100, true, start);
            let mut coming: VecDeque<(u32, u32)> = VecDeque::new();
            let mut seen = vec![];
            // Ten seconds at 59.96 Hz, with a wobble of 2 ms.
            for i in 0..600u32 {
                while coming.front().is_some_and(|c| c.1 <= i) {
                    let (frame, _) = coming.pop_front().unwrap();
                    answer(&mut p, frame, 1);
                }
                let now = start + Duration::from_secs_f64(i as f64 / 59.96 + [0.0, 0.002, 0.001][i as usize % 3]);
                while let Some((frame, _)) = p.request(&ctx, now) {
                    coming.push_back((frame, i + delay));
                }
                if seen.last() != Some(&p.frame) {
                    seen.push(p.frame);
                }
            }
            let skipped = seen.windows(2).filter(|w| w[1] != w[0] + 1).count();
            assert!(seen.len() >= least && skipped <= 3, "{delay}: {} shown, {skipped} skipped", seen.len());
        }
        // An engine with 40 of 60 frames per second that stops for a third of a second every two seconds: no stop is seen.
        let mut p = Preview::new();
        p.open(4000, 60.0);
        (p.frame, p.playing, p.due) = (100, true, start);
        let (mut made, mut asked, mut last, mut longest) = (100.0, VecDeque::new(), (100, 0), 0);
        for i in 0..1200u32 {
            made += if i % 120 < 20 { 0.0 } else { 0.8 };
            while asked.front().is_some_and(|f| *f as f64 <= made) {
                let frame = asked.pop_front().unwrap();
                p.buffer = (made as u32 - frame + 1, 300);
                answer(&mut p, frame, 1);
            }
            while let Some((frame, _)) = p.request(&ctx, start + Duration::from_secs_f64(i as f64 / 60.0)) {
                asked.push_back(frame);
            }
            if p.frame != last.0 {
                // The first seconds fill the buffer.
                longest = longest.max(if i > 240 { i - last.1 } else { 0 });
                last = (p.frame, i);
            }
        }
        assert!(longest <= 6 && last.0 > 800, "{longest} screens without a new frame, up to {}", last.0);
        // It stops at the end.
        let mut p = Preview::new();
        p.open(2, 25.0);
        (p.frame, p.playing) = (1, true);
        assert_eq!((p.request(&ctx, Instant::now()), p.playing), (None, false));
    }

    #[test]
    fn removing_a_part_leaves_the_rest() {
        assert_eq!(without(&[(0, 99)], (10, 19)), [(0, 9), (20, 99)]);
        assert_eq!(without(&[(0, 99)], (0, 9)), [(10, 99)]);
        assert_eq!(without(&[(0, 99)], (0, 99)), []);
        assert_eq!(without(&[(0, 9), (20, 99)], (5, 29)), [(0, 4), (30, 99)]);
        assert_eq!(without(&[(0, 9), (20, 99)], (12, 15)), [(0, 9), (20, 99)]);
    }
}
