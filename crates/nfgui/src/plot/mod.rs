// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Panel that shows signals over time.
//!
//! [`PlotPanel`] owns the samples with the view of them, since a pause holds both. The window
//! gives it the samples of a device or a record and the signals to show, and carries out the
//! [`Act`]s that [`PlotPanel::show`] returns.
//!
//! The lines are computed when the view, the signals, the width or the samples change. New
//! samples alone wait for a time in proportion to the last computation; until then, lines, gaps,
//! axis and values stay those of the samples at that time.

mod draw;
mod drawing;
mod format;
mod legend;
mod pace;
mod reading;
mod samples;
mod save;
mod signals;
mod view;

use std::time::Duration;

use eframe::egui::{
    Align, Button, Label, Rect, Response, RichText, Role, ScrollArea, TextStyle, TextWrapMode, Ui,
    WidgetInfo, WidgetText,
};
use nf_record::{Header, Name};
use nf_trace::{File, PushError, Run, Sample, Trace};

use crate::bars::{self, counted, keyed};
use draw::{Layout, RowView};
use drawing::Drawing;
use reading::{Moment, Reading};
use samples::nearest;
use view::{Part, Range, Source};

pub use pace::Clock;
pub use samples::{Behind, Files, Histories};
pub use save::{Excerpt, SaveError};
pub use signals::{Full, MAX_SIGNALS, PLACES, Row, Signal, Signals, Unit, Values};

/// Widths of the view to choose from, in seconds.
const SPANS: [u64; 5] = [1, 5, 10, 30, 60];
/// Points of the wheel that change the width by the factor e.
const WHEEL: f64 = 300.0;

/// What the window does for the panel.
#[derive(Debug)]
pub enum Act {
    /// The window asks for a path and saves the visible samples there.
    Save(Excerpt),
    /// The user has removed the signal from the plot, so a stream need not have it.
    Removed(Name),
}

/// Panel with the signals of a device or of records.
#[derive(Debug)]
pub struct PlotPanel {
    source: Source,
    signals: Signals,
    /// `None` until the panel is shown, and after a change of all samples.
    drawing: Option<Drawing>,
    clock: Clock,
}

/// Place of the pointer over a row.
struct Pointer {
    time: Duration,
    /// Reason why samples are missing there.
    gap: Option<String>,
}

impl PlotPanel {
    /// Returns a panel without signals.
    pub fn new(trace: Trace) -> Self {
        Self::with_clock(trace, Clock::default())
    }

    /// Returns a panel whose computations take the time of another clock.
    pub fn with_clock(trace: Trace, clock: Clock) -> Self {
        Self::of(Source::new(trace), clock)
    }

    /// Returns a panel without signals for records side by side.
    pub fn of_files(files: Files) -> Self {
        Self::of(Source::of_files(files), Clock::default())
    }

    fn of(source: Source, clock: Clock) -> Self {
        Self {
            source,
            signals: Signals::default(),
            drawing: None,
            clock,
        }
    }

    /// Shows other samples. The signals stay.
    pub fn open(&mut self, trace: Trace) {
        self.source = Source::new(trace);
        self.drawing = None;
    }

    /// Returns the records that the panel shows; `None` for samples of a device.
    pub fn into_files(self) -> Option<Files> {
        match self.source {
            Source::Live(_) => None,
            Source::Files { files, .. } => Some(files),
        }
    }

    /// Returns whether the lines of the run before are shown; `None` without such a run.
    pub fn shows_behind(&self) -> Option<bool> {
        self.source.behind().map(Behind::is_shown)
    }

    /// Places an earlier run behind records. Samples of a device take none.
    pub fn set_behind(&mut self, new: Option<Behind>) {
        if let Source::Files { behind, .. } = &mut self.source {
            *behind = new;
            self.drawing = None;
        }
    }

    pub fn show_behind(&mut self, is_shown: bool) {
        if let Source::Files {
            behind: Some(behind),
            ..
        } = &mut self.source
        {
            behind.show(is_shown);
            self.drawing = None;
        }
    }

    /// Shows the times that another panel shows, both with records. Times that the own records
    /// do not have are left out.
    pub fn view_as(&mut self, other: &Self) {
        let (Source::Files { files, part, .. }, Source::Files { part: own, .. }) =
            (&mut self.source, &other.source)
        else {
            return;
        };
        let has_times = match own {
            Part::Whole => true,
            Part::Range(shown) => files
                .histories()
                .range()
                .is_some_and(|whole| shown.start() < whole.end() && whole.start() < shown.end()),
        };
        if has_times {
            part.clone_from(own);
            self.drawing = None;
        }
    }

    /// Shows a part of a record.
    #[cfg(test)]
    pub fn zoom(&mut self, range: Range) {
        if let Source::Files { part, .. } = &mut self.source {
            *part = Part::Range(range);
            self.drawing = None;
        }
    }

    pub fn signals(&self) -> &Signals {
        &self.signals
    }

    /// Adds a signal. One that the plot has stays as it is.
    pub fn add(&mut self, signal: Signal) -> Result<(), Full> {
        self.signals.add(signal)
    }

    pub fn remove(&mut self, name: &Name) {
        self.signals.remove(name);
    }

    /// Begins a run of samples of a device, as [`nf_trace::Live::begin`] does. A record takes
    /// none.
    pub fn begin(&mut self, header: Header, start: Duration) {
        if let Source::Live(stream) = &mut self.source {
            stream.begin(header, start);
        }
    }

    /// Adds a sample of a device to the last run, also during a pause. A record has no run
    /// that takes one.
    pub fn push(&mut self, sample: &Sample) -> Result<(), PushError> {
        match &mut self.source {
            Source::Live(stream) => stream.push(sample),
            Source::Files { .. } => Err(PushError::Run),
        }
    }

    /// Returns the samples that the panel shows.
    pub fn history(&self) -> Histories<'_> {
        self.source.history()
    }

    /// Returns the records that the panel shows; none for samples of a device.
    pub fn files(&self) -> &[File] {
        match &self.source {
            Source::Live(_) => &[],
            Source::Files { files, .. } => files.as_slice(),
        }
    }

    /// Returns whether the samples are held, by the user or as those of a record.
    pub fn is_held(&self) -> bool {
        self.source.received().is_none()
    }

    /// Returns the times that the panel shows. New samples do not move them before the lines.
    pub fn range(&self) -> Range {
        match &self.drawing {
            Some(drawing) => drawing.range.clone(),
            None => self.source.view().range(self.source.history()),
        }
    }

    /// Shows the panel. Returns what the window has to do.
    pub fn show(&mut self, ui: &mut Ui) -> Vec<Act> {
        self.show_with(ui, |_| {}, |_| {})
    }

    /// Shows the panel with widgets of its owner: `controls` behind those of the bar, and `notes`
    /// at the begin of the line above the rows, where a new text moves no button.
    pub fn show_with(
        &mut self,
        ui: &mut Ui,
        controls: impl FnOnce(&mut Ui),
        notes: impl FnOnce(&mut Ui),
    ) -> Vec<Act> {
        let mut acts = Vec::new();
        ui.horizontal_wrapped(|ui| {
            self.show_bar(ui, &mut acts);
            controls(ui);
        });
        if self.signals.is_empty() {
            ui.weak("No signals to plot");
            return acts;
        }
        // The rows are below the line, and know the pointer.
        let line = ui.text_style_height(&TextStyle::Body);
        let (_, line) = ui.allocate_space(eframe::egui::vec2(ui.available_width(), line));
        let scrolled = ScrollArea::vertical().auto_shrink(false);
        let status = scrolled.show(ui, |ui| self.show_rows(ui, &mut acts)).inner;
        let layout = eframe::egui::Layout::right_to_left(Align::Center);
        let line = eframe::egui::UiBuilder::new().max_rect(line).layout(layout);
        let mut line = ui.new_child(line);
        self.show_rate(&mut line);
        let layout = eframe::egui::Layout::left_to_right(Align::Center);
        line.with_layout(layout, |ui| {
            notes(ui);
            ui.add(Label::new(RichText::new(status).weak()).truncate());
        });
        acts
    }

    fn show_bar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let has_samples = !self.history().is_empty();
        let shown = self.range();
        if let Source::Live(stream) = &mut self.source {
            let is_paused = stream.is_paused();
            let name = if is_paused { "Resume" } else { "Pause" };
            // The buttons behind it keep their places.
            let width = ["Resume", "Pause"].map(|name| button_width(ui, name));
            let button = Button::new(name).min_size([width[0].max(width[1]), 0.0].into());
            let button = ui.add_enabled(has_samples, button);
            bars::name(&button, &format!("{name} plot"));
            let button = button.on_hover_text(if is_paused {
                "Follow the last samples again"
            } else {
                "Hold the view while samples arrive"
            });
            if button.clicked() {
                if is_paused {
                    stream.resume();
                    self.drawing = None;
                } else {
                    stream.pause(shown.clone());
                }
            }
            ui.separator();
        }
        let is_whole = self.source.view().is_whole();
        for seconds in SPANS {
            let span = Duration::from_secs(seconds);
            let own = shown.end().saturating_sub(*shown.start());
            let is_chosen = !is_whole && own.abs_diff(span) < Duration::from_micros(1);
            let button = Button::selectable(is_chosen, format!("{seconds} s"));
            let button = ui.add_enabled(has_samples, button);
            toggle(&button, is_chosen, &format!("Show {seconds} s"));
            if button.clicked() {
                self.source.choose(span, &shown);
            }
        }
        let button = ui.add_enabled(has_samples, Button::selectable(is_whole, "Fit"));
        toggle(&button, is_whole, "Fit whole history");
        let hint = "Show every sample. A double click on the plot does the same";
        if button.on_hover_text(hint).clicked() {
            self.source.fit();
        }
        ui.separator();
        self.show_save(ui, &shown, acts);
    }

    fn show_save(&self, ui: &mut Ui, shown: &Range, acts: &mut Vec<Act>) {
        let count = save::count(self.history(), shown);
        let button = ui.add_enabled(count > 0, Button::new("Save..."));
        bars::name(&button, "Save visible samples");
        let hint = "Save the visible samples of every channel as a record";
        let button = button.on_hover_text(hint);
        if button.clicked()
            && let Some(excerpt) = Excerpt::new(self.history(), shown.clone())
        {
            acts.push(Act::Save(excerpt));
        }
        if count > 1 {
            let files = counted(count, "file");
            let text = match self.history() {
                Histories::One(_) => format!("{} in {files}", counted(count, "run")),
                Histories::Files(_) => format!("in {files}"),
            };
            keyed(ui, "runs", |ui| {
                ui.weak(text);
            });
        }
    }

    /// Shows the rate of the samples.
    fn show_rate(&self, ui: &mut Ui) {
        let shown = self.range();
        let sources = self.history().shown(&self.signals);
        let runs = sources.into_iter().filter_map(|source| {
            source.runs().rev().find(|run| {
                let run = run.range();
                run.is_some_and(|run| run.start() <= shown.end() && shown.start() <= run.end())
            })
        });
        let Some(rate) = rates(&runs.collect::<Vec<_>>()) else {
            return;
        };
        ui.label(rate).on_hover_text(
            "Samples per second. The device takes them without a filter: a vibration faster than \
             half of the rate appears as a slower one",
        );
    }

    /// Shows the rows. Returns the text of the line above them.
    fn show_rows(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) -> String {
        let rows = self.signals.rows();
        let counts = rows.iter().map(|row| {
            let has_before = |signal: &Signal| {
                let behind = self.source.behind();
                behind.is_some_and(|behind| behind.of(&signal.name).is_some())
            };
            let lines = row
                .signals()
                .map(|(_, own)| 1 + usize::from(has_before(own)));
            lines.sum()
        });
        let list_height = legend::height(ui, counts.max().unwrap_or(0));
        let layout = Layout::new(ui, rows.len(), list_height);
        let columns = layout.columns(ui.ctx().pixels_per_point());
        let wait = Drawing::update(
            &mut self.drawing,
            &self.source,
            &self.signals,
            columns,
            &self.clock,
        );
        if let Some(wait) = wait {
            ui.ctx().request_repaint_after(wait);
        }
        let Some(drawing) = &self.drawing else {
            return String::new();
        };

        let history = self.source.history();
        let pointer = (0..rows.len()).find_map(|row| pointer(ui, layout.frame(row), drawing));
        let time = pointer.as_ref().map(|pointer| pointer.time);
        let sample = match time {
            Some(time) => nearest(&history.shown(&self.signals), time),
            None => drawing.latest,
        };
        let marked = time.map(|time| sample.unwrap_or(time));
        let moment = match (time, sample) {
            (Some(_), Some(sample)) => Moment::Sample(sample),
            (Some(time), None) => Moment::Empty(time),
            (None, _) => {
                let (start, end) = drawing.range.clone().into_inner();
                Moment::Last(start..=sample.unwrap_or(end))
            }
        };
        let reading = Reading {
            samples: history,
            behind: self.source.behind(),
            moment,
        };
        let unit_width = legend::unit_width(ui, &self.signals);
        let mut change = None;
        let mut removed = None;
        for (index, (row, lines)) in rows.iter().zip(&drawing.rows).enumerate() {
            let frame = layout.frame(index);
            let id = ui.scope_id().with(("plot row", index));
            let name = match row.symbol() {
                _ if row.is_bool() => format!("Row {}, bool", index + 1),
                symbol if symbol.is_empty() => format!("Row {}", index + 1),
                symbol => format!("Row {}, {symbol}", index + 1),
            };
            let response = draw::sense(ui, frame, id, &name);
            if !history.is_empty() {
                change = change.or(Change::of(ui, &response, frame));
            }
            if ui.is_rect_visible(frame.expand(40.0)) {
                let view = RowView {
                    drawing,
                    row: lines,
                    is_bool: row.is_bool(),
                    is_last: index + 1 == rows.len(),
                    marked,
                };
                view.show(ui, &layout, id.with("axes"), frame);
            }
            let list = layout.list(index);
            let gone = legend::show(ui, list, row, lines, &reading, unit_width);
            removed = removed.or(gone);
        }

        let text = status(history, drawing, pointer, sample);
        let shown = drawing.range.clone();
        if let Some(change) = change {
            change.apply(&mut self.source, &shown);
            // The rows show it in the next frame.
            ui.ctx().request_repaint();
        }
        if let Some(name) = removed {
            self.signals.remove(&name);
            acts.push(Act::Removed(name));
            ui.ctx().request_repaint();
        }
        text
    }
}

/// Change of the view by the pointer over a row.
#[derive(Debug, Clone, Copy)]
enum Change {
    Fit,
    /// Part of the width.
    Pan(f64),
    Zoom {
        factor: f64,
        /// Place of the pointer, from 0 at the left edge to 1 at the right one.
        anchor: f64,
    },
}

impl Change {
    fn of(ui: &Ui, response: &Response, frame: Rect) -> Option<Self> {
        if response.double_clicked() {
            return Some(Self::Fit);
        }
        let moved = response.drag_delta().x;
        if response.dragged() && moved != 0.0 {
            return Some(Self::Pan(f64::from(-moved / frame.width())));
        }
        let at = ui.input(|input| input.pointer.hover_pos());
        let at = at.filter(|_| ui.rect_contains_pointer(frame))?;
        // The rows would scroll too with the wheel.
        let (wheel, pinch) = ui.input_mut(|input| {
            let wheel = std::mem::take(&mut input.smooth_scroll_delta.y);
            (f64::from(wheel), f64::from(input.zoom_delta()))
        });
        let factor = (-wheel / WHEEL).exp() / pinch;
        let is_changed = (factor - 1.0).abs() > 1e-9;
        is_changed.then(|| Self::Zoom {
            factor,
            anchor: f64::from((at.x - frame.left()) / frame.width()),
        })
    }

    fn apply(self, source: &mut Source, shown: &Range) {
        match self {
            Self::Fit => source.fit(),
            Self::Pan(part) => source.pan(part * view::width(shown), shown),
            Self::Zoom { factor, anchor } => source.zoom(factor, anchor, shown),
        }
    }
}

/// Returns the place of the pointer when it is over a row.
fn pointer(ui: &Ui, frame: Rect, drawing: &Drawing) -> Option<Pointer> {
    let at = ui.input(|input| input.pointer.hover_pos())?;
    if !ui.rect_contains_pointer(frame) {
        return None;
    }
    let columns = f64::from(drawing.columns().get());
    let column = f64::from((at.x - frame.left()) / frame.width()) * columns;
    // A band of one column is hard to hit.
    let near = 2.0 * f64::from(ui.ctx().pixels_per_point());
    let distance = |[first, last]: [u32; 2]| {
        let (first, last) = (f64::from(first), f64::from(last) + 1.0);
        (first - column).max(column - last).max(0.0)
    };
    let bands = drawing.bands.iter();
    let band = bands.min_by(|a, b| distance(a.columns).total_cmp(&distance(b.columns)));
    let band = band.filter(|band| distance(band.columns) <= near);
    Some(Pointer {
        time: draw::time_at(at.x, frame, &drawing.range),
        gap: band.map(drawing::Band::text),
    })
}

/// Returns the text of the line above the rows: the time of the values, and the gap at the
/// pointer. `sample` is the time of the sample that they are of.
fn status(
    history: Histories<'_>,
    drawing: &Drawing,
    pointer: Option<Pointer>,
    sample: Option<Duration>,
) -> String {
    if history.is_empty() {
        return "No samples yet".to_owned();
    }
    let width = drawing.range.end().saturating_sub(*drawing.range.start());
    let text = |time| format::time(time, width);
    match (pointer, sample) {
        (None, None) => "No samples in view".to_owned(),
        (None, Some(sample)) => format!("Values at {}, last in view", text(sample)),
        (Some(Pointer { time, gap }), sample) => {
            let time = text(sample.unwrap_or(time));
            match (gap, sample) {
                (Some(gap), Some(_)) => format!("Values at {time}, near it {gap}"),
                (Some(gap), None) => format!("No values at {time}: {gap}"),
                (None, Some(_)) => format!("Values at {time}"),
                (None, None) => format!("No values at {time}"),
            }
        }
    }
}

/// Returns the rates of the samples of runs at the same time, each once; `None` when no period is
/// known.
fn rates(runs: &[&Run]) -> Option<String> {
    if let [run] = runs {
        return rate(run);
    }
    let own = |run: &&Run| {
        let header = run.header();
        Some(1.0 / f64::from(header.period?.seconds()) / f64::from(header.decimation.get()))
    };
    let mut rates: Vec<_> = runs.iter().filter_map(own).collect();
    rates.sort_by(f64::total_cmp);
    let mut rates: Vec<_> = rates.into_iter().map(format::rate).collect();
    rates.dedup();
    (!rates.is_empty()).then(|| format!("{} Hz", rates.join(", ")))
}

/// Returns the rate of the samples of a run with that of its schedule; `None` when the period
/// is not known.
fn rate(run: &Run) -> Option<String> {
    let header = run.header();
    let schedule = 1.0 / f64::from(header.period?.seconds());
    let decimation = header.decimation.get();
    let full = format::rate(schedule);
    Some(if decimation > 1 {
        let own = format::rate(schedule / f64::from(decimation));
        format!("{own} of {full} Hz")
    } else {
        format!("{full} Hz")
    })
}

/// Gives a button that stays pressed its accessible name.
fn toggle(button: &Response, is_chosen: bool, name: &str) {
    button.widget_info(|| WidgetInfo::selected(Role::Button, button.enabled(), is_chosen, name));
}

fn button_width(ui: &Ui, text: &str) -> f32 {
    let extend = Some(TextWrapMode::Extend);
    let text = WidgetText::from(text).into_galley(ui, extend, f32::INFINITY, TextStyle::Button);
    text.size().x + 2.0 * ui.spacing().button_padding.x
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroUsize};

    use nf_record::{Channel, Channels, Period, Type, Value, Writer};
    use nf_trace::Live;

    use super::*;

    pub fn seconds(seconds: f64) -> Duration {
        Duration::from_secs_f64(seconds)
    }

    pub fn name(name: &str) -> Name {
        Name::new(name).expect("name is valid")
    }

    /// Returns a header with the channel `a`.
    pub fn header() -> Header {
        let channel = Channel {
            name: name("a"),
            value_type: Type::Float,
        };
        Header::new(Channels::new(vec![channel]).expect("channels are valid"))
    }

    pub fn sample(time: f64) -> Sample {
        Sample {
            time: seconds(time),
            values: vec![Value::Float(1.0)],
            gap: None,
        }
    }

    /// Returns samples of one run, each 10 ms from 0 to `end` seconds.
    pub fn live(end: f64) -> Live {
        let mut live = Live::new(NonZeroUsize::new(100_000).expect("limit is above 0"));
        live.begin(header(), Duration::ZERO);
        let times = (0_u32..).map(|number| f64::from(number) / 100.0);
        for time in times.take_while(|time| *time <= end) {
            live.push(&sample(time)).expect("sample fits");
        }
        live
    }

    /// Returns a record of the channel `name` with the numbers of its samples. Run `number` is due
    /// at `first_us` + `number` * `step_us`, and `value` gives its value for that time in seconds.
    pub fn file(
        channel: &str,
        [first_us, step_us]: [u32; 2],
        numbers: &[u32],
        value: impl Fn(f64) -> f64,
    ) -> File {
        let mut header = header();
        header.channels = Channels::new(vec![Channel {
            name: name(channel),
            value_type: Type::Float,
        }])
        .expect("channels are valid");
        header.period = Period::from_seconds(step_us as f32 / 1e6);
        let mut writer = Writer::new(Vec::new(), &header).expect("header is written");
        let mut last = numbers[0];
        for number in numbers {
            let time = f64::from(first_us + number * step_us) / 1e6;
            let sample = nf_record::Sample {
                number: *number,
                time_us: (number - last) * step_us,
                values: vec![Value::Float(value(time) as f32)],
            };
            writer.write(&sample).expect("sample is written");
            last = *number;
        }
        let bytes = writer.finish().expect("record is flushed");
        let limit = NonZeroUsize::new(100_000).expect("limit is above 0");
        let file = File::read(channel, &bytes[..], limit).expect("record is valid");
        file.begin_at(Duration::from_micros(first_us.into()))
    }

    /// Returns records of 1 s at 250, 2000 and 8000 Hz. Each value is the time of its sample, and
    /// the slow schedule has its first run at the end of its period.
    pub fn three_rates() -> Files {
        let all = |count: u32| (0..count).collect::<Vec<_>>();
        let files = vec![
            file("slow", [3875, 4000], &all(250), |time| time),
            file("middle", [375, 500], &all(2000), |time| time),
            file("fast", [0, 125], &all(8000), |time| time),
        ];
        Files::new(files).expect("there are files")
    }

    pub fn signals(names: &[&str]) -> Signals {
        let mut signals = Signals::default();
        for own in names {
            let values = Values::Float(Unit::Stored("s".to_owned()));
            let signal = Signal {
                name: name(own),
                values,
            };
            signals.add(signal).expect("there is room");
        }
        signals
    }

    #[test]
    fn several_rates_are_sorted() {
        let files = three_rates();
        let text = |names: &[&str]| {
            let sources = files.histories().shown(&signals(names));
            let runs = sources.iter().flat_map(|own| own.runs());
            rates(&runs.collect::<Vec<_>>())
        };
        let all = text(&["fast", "slow", "middle"]);
        assert_eq!(all.as_deref(), Some("250, 2000, 8000 Hz"));
        assert_eq!(text(&["middle"]).as_deref(), Some("2000 Hz"));
    }

    #[test]
    fn a_rate_has_that_of_the_schedule() {
        let text = |period: Option<f32>, decimation| {
            let mut live = Live::new(NonZeroUsize::MIN);
            let mut header = header();
            header.period = period.and_then(Period::from_seconds);
            header.decimation = NonZeroU32::new(decimation).expect("count is above 0");
            live.begin(header, Duration::ZERO);
            rate(live.history().runs().next().expect("run has begun"))
        };
        assert_eq!(
            text(Some(1.0 / 8000.0), 16).as_deref(),
            Some("500 of 8000 Hz")
        );
        assert_eq!(text(Some(1.0 / 8000.0), 1).as_deref(), Some("8000 Hz"));
        assert_eq!(text(None, 16), None);
    }
}
