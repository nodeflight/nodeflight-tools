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

//! Rows of a plot on the screen.

use std::num::NonZeroU32;
use std::ops::RangeInclusive;
use std::time::Duration;

use eframe::egui::{
    Color32, FontId, Id, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, Ui, UiBuilder,
    Vec2, Visuals, WidgetInfo, pos2, vec2,
};
use egui_plot::{AxisHints, GridInput, GridMark, Plot};

use super::drawing::{Band, Drawing, RowDrawing};
use super::format;
use super::view::{Range, width};
use crate::theme;

/// Width of the numbers of an axis with their distance to the row. It is the same for every
/// row, so that their times are below each other.
const AXIS: f32 = 56.0;
/// Space between two rows. The marks near an edge have no number, so that those of two rows
/// do not touch.
const SPACE: f32 = 8.0;
/// Least height of a row.
const LEAST_HEIGHT: f32 = 84.0;
/// Least distance of two marks, by axis.
const MARKS: [f64; 2] = [90.0, 26.0];
/// Size of the numbers of the axes and of the words on gaps.
const NUMBERS: f32 = 10.5;
const LINE_WIDTH: f32 = 1.5;
/// Part of the colour of a signal that a line of the run before has, on a light and on a dark
/// ground. The same part is harder to see on a dark one.
const FAINT: [f32; 2] = [0.4, 0.55];
/// Radius of a sample without neighbors.
const DOT: f32 = 1.75;

/// Places of the rows.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    top_left: Pos2,
    /// Size of a row with its axis and its list.
    size: Vec2,
    list: f32,
    /// Height of the numbers of the time axis below the last row.
    times: f32,
}

impl Layout {
    /// Divides the height among `count` rows, unless a row needs more for a list of the height
    /// `list_height`. Takes the space for them.
    pub fn new(ui: &mut Ui, count: usize, list_height: f32) -> Self {
        let space = ui.available_size();
        let count = count as f32;
        let times = NUMBERS + 7.0;
        let height = (space.y - times + SPACE) / count - SPACE;
        let size = vec2(space.x, height.max(LEAST_HEIGHT).max(list_height).floor());
        let all = vec2(space.x, count * (size.y + SPACE) - SPACE + times);
        let (_, rect) = ui.allocate_space(all);
        Self {
            top_left: rect.min,
            size,
            list: (space.x * 0.38).clamp(200.0, 310.0),
            times,
        }
    }

    /// Returns the place of the samples of a row.
    pub fn frame(&self, row: usize) -> Rect {
        let all = self.row(row);
        let right = (all.right() - self.list - 12.0).max(all.left() + AXIS + 1.0);
        Rect::from_min_max(
            pos2(all.left() + AXIS, all.top()),
            pos2(right, all.bottom()),
        )
    }

    /// Returns the place of the list of a row.
    pub fn list(&self, row: usize) -> Rect {
        let all = self.row(row);
        Rect::from_min_max(pos2(all.right() - self.list, all.top()), all.max)
    }

    /// Returns the number of columns of a row, one per pixel of the screen.
    pub fn columns(&self, pixels_per_point: f32) -> NonZeroU32 {
        let pixels = (self.frame(0).width() * pixels_per_point).round();
        NonZeroU32::new(pixels as u32).unwrap_or(NonZeroU32::MIN)
    }

    fn row(&self, row: usize) -> Rect {
        let offset = row as f32 * (self.size.y + SPACE);
        Rect::from_min_size(self.top_left + vec2(0.0, offset), self.size)
    }
}

/// Returns the response of the samples of a row. The row takes no keyboard focus, since it has
/// no keys.
pub fn sense(ui: &Ui, frame: Rect, id: Id, name: &str) -> Response {
    let response = ui.interact(frame, id, Sense::CLICK | Sense::DRAG);
    response.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, name));
    response
}

/// Returns the position of a time in a frame, from 0 to 1.
fn part(time: f64, range: &Range) -> f64 {
    (time - range.start().as_secs_f64()) / width(range)
}

/// Returns the time at a position of the screen.
pub fn time_at(x: f32, frame: Rect, range: &Range) -> Duration {
    let part = f64::from((x - frame.left()) / frame.width()).clamp(0.0, 1.0);
    *range.start() + Duration::from_secs_f64(part * width(range))
}

/// Row to draw.
pub struct RowView<'a> {
    pub drawing: &'a Drawing,
    pub row: &'a RowDrawing,
    pub is_bool: bool,
    /// The last row has the numbers of the times.
    pub is_last: bool,
    /// Time of the value line.
    pub marked: Option<Duration>,
}

impl RowView<'_> {
    pub fn show(&self, ui: &mut Ui, layout: &Layout, id: Id, frame: Rect) {
        self.show_axes(ui, layout, id, frame);
        let painter = ui.painter().with_clip_rect(frame.intersect(ui.clip_rect()));
        let visuals = ui.visuals();
        let font = FontId::proportional(NUMBERS);
        for band in &self.drawing.bands {
            draw_band(
                &painter,
                visuals,
                &font,
                band,
                self.drawing.columns(),
                frame,
            );
        }
        let colors = theme::signals(visuals);
        let mut shapes = Vec::new();
        for line in &self.row.behind {
            let stroke = Stroke::new(LINE_WIDTH, faint(visuals, colors[line.place]));
            self.add_lines(&mut shapes, &line.pieces, stroke, frame);
        }
        for line in &self.row.lines {
            let stroke = Stroke::new(LINE_WIDTH, colors[line.place]);
            self.add_lines(&mut shapes, &line.pieces, stroke, frame);
        }
        painter.extend(shapes);
        if let Some(time) = self.marked {
            let part = part(time.as_secs_f64(), &self.drawing.range) as f32;
            let x = frame.left() + part * frame.width();
            let stroke = Stroke::new(1.0, visuals.text_color());
            painter.vline(x, frame.y_range(), stroke);
        }
    }

    fn add_lines(
        &self,
        shapes: &mut Vec<Shape>,
        pieces: &[Vec<[f64; 2]>],
        stroke: Stroke,
        frame: Rect,
    ) {
        let [low, high] = self.row.heights;
        let scale = f64::from(frame.height()) / (high - low);
        let position = |[time, number]: [f64; 2]| {
            let x = part(time, &self.drawing.range) * f64::from(frame.width());
            let y = (number - low) * scale;
            pos2(frame.left() + x as f32, frame.bottom() - y as f32)
        };
        shapes.extend(pieces.iter().map(|piece| match piece[..] {
            [point] => Shape::circle_filled(position(point), DOT, stroke.color),
            // Many short pieces need no memory of their own.
            [first, second] => Shape::line_segment([position(first), position(second)], stroke),
            _ => Shape::line(piece.iter().copied().map(position).collect(), stroke),
        }));
    }

    /// Shows ground, grid and numbers of the axes.
    fn show_axes(&self, ui: &mut Ui, layout: &Layout, id: Id, frame: Rect) {
        let mut all = frame;
        all.min.x -= AXIS;
        if self.is_last {
            all.max.y += layout.times;
        }
        let visuals = ui.visuals();
        let (color, grid) = (visuals.weak_text_color(), grid_color(visuals));
        let font = FontId::proportional(NUMBERS);
        let hints = |hints: AxisHints<'static>, thickness| {
            hints
                .min_thickness(thickness)
                // The spacers leave room for every number.
                .label_spacing(1.0..=2.0)
                .tick_label_color(color)
                .tick_label_font(font.clone())
        };
        let half = f64::from(font.size) * 0.6 / f64::from(frame.height());
        let is_bool = self.is_bool;
        let heights = hints(AxisHints::new_y(), AXIS).formatter(move |mark, range| {
            if is_bool {
                return (mark.value > 0.5).to_string();
            }
            match is_inside(mark.value, range, half) {
                true => format::mark(mark.value, mark.step_size),
                false => String::new(),
            }
        });
        let half = 26.0 / f64::from(frame.width());
        let times = hints(AxisHints::new_x(), layout.times).formatter(move |mark, range| {
            match is_inside(mark.value, range, half) {
                true => format!("{} s", format::mark(mark.value, mark.step_size)),
                false => String::new(),
            }
        });
        let [low, high] = self.row.heights;
        let (start, end) = (self.drawing.range.start(), self.drawing.range.end());
        let (start, end) = (start.as_secs_f64(), end.as_secs_f64());
        let height = f64::from(frame.height());
        let frame_width = f64::from(frame.width());
        let mut child = ui.new_child(UiBuilder::new().max_rect(all).id_salt(id));
        Plot::new(id)
            .width(all.width())
            .height(all.height())
            .min_size(Vec2::ZERO)
            .show_axes([self.is_last, true])
            .custom_x_axes(vec![times])
            .custom_y_axes(vec![heights])
            .grid_spacing(1.0..=2.0)
            .grid_color(grid)
            .x_grid_spacer(move |input| marks(&input, MARKS[0] / frame_width))
            .y_grid_spacer(move |input| {
                if is_bool {
                    let mark = |value| GridMark {
                        value,
                        step_size: 1.0,
                    };
                    return vec![mark(0.0), mark(1.0)];
                }
                marks(&input, MARKS[1] / height)
            })
            .sense(Sense::hover())
            .show_x(false)
            .show_y(false)
            .show_crosshair(false)
            .allow_zoom(false)
            .allow_scroll(false)
            .allow_drag(false)
            .allow_boxed_zoom(false)
            .allow_axis_zoom_drag(false)
            .allow_double_click_reset(false)
            .show(&mut child, |plot| {
                plot.set_plot_bounds_x(start..=end);
                plot.set_plot_bounds_y(low..=high);
            });
    }
}

/// Returns the colour of the run before for that of a signal.
pub fn faint(visuals: &Visuals, color: Color32) -> Color32 {
    let [light, dark] = FAINT;
    color.gamma_multiply(if visuals.dark_mode { dark } else { light })
}

fn grid_color(visuals: &Visuals) -> Color32 {
    visuals.text_color().gamma_multiply(0.13)
}

/// Returns whether a mark is at least `margin` away from the ends of an axis, in parts of it.
fn is_inside(value: f64, range: &RangeInclusive<f64>, margin: f64) -> bool {
    let part = (value - range.start()) / (range.end() - range.start());
    (margin..=1.0 - margin).contains(&part)
}

/// Returns marks at multiples of 1, 2 or 5 of a power of ten, at least the part `least` of the
/// axis apart.
fn marks(input: &GridInput, least: f64) -> Vec<GridMark> {
    let (low, high) = input.bounds;
    let least = (high - low) * least;
    if !(least.is_finite() && least > 0.0) {
        return Vec::new();
    }
    let power = 10_f64.powf(least.log10().floor());
    let factors = [1.0, 2.0, 5.0, 10.0].into_iter();
    let mut steps = factors.map(|factor| factor * power);
    let step = steps.find(|step| *step >= least).unwrap_or(10.0 * power);
    let first = (low / step).ceil();
    let values = (0_u16..)
        .map(|index| (first + f64::from(index)) * step)
        .take_while(|value| *value <= high);
    let marks = values.map(|value| GridMark {
        value,
        step_size: step,
    });
    marks.collect()
}

fn draw_band(
    painter: &Painter,
    visuals: &Visuals,
    font: &FontId,
    band: &Band,
    columns: NonZeroU32,
    frame: Rect,
) {
    let [first, last] = band.columns;
    let column = frame.width() / columns.get() as f32;
    let x = |column_number: u32| frame.left() + column_number as f32 * column;
    let (left, mut right) = (x(first), x(last + 1));
    let is_narrow = first == last;
    if is_narrow {
        right = right.max(left + 1.0 / painter.pixels_per_point());
    }
    // A narrow band is as clear as a wide one with a stronger shade.
    let strength = if is_narrow { 0.45 } else { 0.13 };
    let color = visuals.text_color().gamma_multiply(strength);
    let rect = Rect::from_x_y_ranges(left..=right, frame.y_range());
    painter.rect_filled(rect, 0.0, color);
    if is_narrow {
        // The head tells it from a line of the grid.
        let head = pos2(rect.center().x, rect.top());
        let head = Rect::from_center_size(head, vec2(5.0, 10.0));
        painter.rect_filled(head, 0.0, visuals.weak_text_color());
        return;
    }
    let color = visuals.weak_text_color();
    let text = painter.layout_no_wrap(band.kind.word().to_owned(), font.clone(), color);
    if text.size().x + 8.0 <= rect.width() {
        painter.galley(rect.left_top() + vec2(4.0, 3.0), text, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_have_round_steps() {
        let marks = |low, high, least| {
            let input = GridInput {
                bounds: (low, high),
                base_step_size: 1.0,
            };
            let marks = marks(&input, least);
            marks.iter().map(|mark| mark.value).collect::<Vec<_>>()
        };
        assert_eq!(marks(-0.9, 0.9, 0.2), [-0.5, 0.0, 0.5]);
        assert_eq!(marks(17.0, 27.0, 0.15), [18.0, 20.0, 22.0, 24.0, 26.0]);
        assert_eq!(marks(0.0, 100.0, 0.6), [0.0, 100.0]);
        assert!(marks(1.0, 1.0, 0.2).is_empty());
    }
}
