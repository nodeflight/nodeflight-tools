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

//! Painting of the items of a graph, as the SVG drawings of `nf-layout` do.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

use egui_flowgraph::egui::epaint::{CircleShape, CubicBezierShape, RectShape, TextShape};
use egui_flowgraph::egui::{
    self, Align, Align2, Color32, CornerRadius, Label, Layout, Painter, Pos2, RichText, Sense,
    Shape, Stroke, StrokeKind, Ui, UiBuilder, Visuals, vec2,
};
use egui_flowgraph::geom::WireOf;
use egui_flowgraph::geom::{
    Anchor, Diagram, Point, PortRefOf, Rect, TextAlign, TextDirection, Vec2,
};
use egui_flowgraph::{
    Appearance, BlockPainter, ItemState, LabelPainter, LabelPosition, OpenPortStyle, Transform,
    WirePainter, WireStyle,
};
use nf_layout::{
    Area, ArmingWire, Background, DANGER, DANGER_INK, DangerSign, DotPart, Drawn, Figure, Flag,
    LegendEntry, MarkKind, Outline, ScheduleStyle, Text, place_marks,
};

use crate::canvas::GRID;
use crate::fill;
use crate::picture::{Block, ItemId, Picture, PortId, Schedules};
use crate::values::{self, Trace, WireValues};

/// Lengths of the dashes and gaps of the outline of an unknown block.
const DASH: [f32; 2] = [4.0, 3.0];

/// Texts of the symbol of a delay, with the offsets of their centres and their
/// sizes. The superscript is a text of its own, since fonts lack the characters.
const DELAY: [(&str, Vec2, f32); 2] = [
    ("z", Vec2::new(-3.5, 0.5), 10.0),
    ("-1", Vec2::new(3.5, -2.0), 7.0),
];

/// Height of the name of a stage above a block, and the distance of its centre.
const TAG: f32 = 9.0;
const TAG_DISTANCE: f32 = 12.0;
/// Width of the frame around the blocks of a stage.
const FRAME: f32 = 6.0;
/// Width of the line around the flags of the selected label.
const RELATION: f32 = 3.0;

/// Width of a wire with an error, the one of a permit.
const FAULTY_WIRE: f32 = ArmingWire::WIDTH;

/// Length of the dotted line at a port whose missing wire is an error.
const MISSING_WIRE: f32 = 2.0 * GRID;

/// Sample of the legend: its size, and the size of a stripe in it.
const SAMPLE: egui::Vec2 = vec2(36.0, 14.0);
const STRIPE: egui::Vec2 = vec2(36.0, 4.0);
/// Distance of the legend from the corner of the canvas, and of its texts from
/// its edge.
const LEGEND_MARGIN: f32 = 10.0;
const LEGEND_PADDING: f32 = 6.0;

/// Least height of the sign of a dangerous block on the screen, in points.
const MIN_SIGN: f32 = 11.0;

/// Returns the background that the colours of the schedules are for.
fn background(visuals: &Visuals) -> Background {
    if visuals.dark_mode {
        Background::Dark
    } else {
        Background::Light
    }
}

/// Look of a picture in one frame.
pub(crate) struct Look<'a> {
    pub(crate) picture: &'a Picture,
    /// Stage whose blocks have a frame.
    pub(crate) stage: Option<&'a str>,
    /// Labels whose flags all have a frame, because one of them is selected.
    pub(crate) labels: BTreeSet<Arc<str>>,
    /// Ports whose names the painted blocks have no room for. Their names are drawn with an
    /// ellipsis.
    pub(crate) shortened: RefCell<Vec<(ItemId, PortId)>>,
    pub(crate) values: &'a WireValues,
    /// `None` in a frame without values at the wires.
    pub(crate) trace: Option<Trace>,
}

impl Appearance<Picture> for Look<'_> {
    fn paint_block(&self, painter: &BlockPainter<'_, Picture>) {
        let Some(block) = self.picture.block(&painter.block.id) else {
            return painter.paint_default();
        };
        let names = painter.port_names.iter();
        let names = names.filter(|name| name.text != name.port.drawn_text());
        let ports = names.map(|name| (block.id.clone(), name.port.id.clone()));
        self.shortened.borrow_mut().extend(ports);
        if let Some(trace) = &self.trace {
            trace.covered.borrow_mut().extend(covered(painter, block));
        }
        if let Some(stage) = &block.stage {
            membership(painter, stage, self.stage == Some(stage));
        }
        if let Outline::Flag(flag) = &block.outline
            && block
                .id
                .label()
                .is_some_and(|label| self.labels.contains(label))
        {
            relation(painter, flag, block);
        }
        paint_body(painter, block);
        if let Some(mark) = &block.fault {
            let moved = painter.block.rect.min() - block.rect.min();
            let rect = mark.rect(painter.transform.scale(), moved);
            cover(painter, rect);
            mark.paint(painter.painter, &painter.transform, moved, painter.visuals);
        }
    }

    fn wire_style(&self, wire: &WireOf<'_, Picture>, visuals: &Visuals) -> WireStyle {
        let style = if self.picture.is_arming(&wire.id) {
            arming(visuals)
        } else {
            WireStyle::new(visuals)
        };
        if self.picture.wire_fault(&wire.id).is_none() {
            return style;
        }
        // The colour that the widget gives a drawn wire that does not fit. A permit keeps its
        // dashes.
        WireStyle {
            color: visuals.error_fg_color,
            width: style.width.max(FAULTY_WIRE),
            ..style
        }
    }

    /// The free input of a list has a mark under the pointer only, so that a finished block
    /// does not look like one without a wire.
    fn open_port_style(
        &self,
        port: &PortRefOf<'_, Picture>,
        block: ItemState,
        visuals: &Visuals,
    ) -> Option<OpenPortStyle> {
        let end = port.endpoint();
        if self.picture.lacks_source(&end) {
            return Some(OpenPortStyle {
                color: visuals.error_fg_color,
                stub: MISSING_WIRE,
            });
        }
        let is_shown = block.hovered || !self.picture.is_spare_input(&end);
        is_shown.then(|| OpenPortStyle::new(visuals))
    }

    fn decorate_wire(&self, wire: &WirePainter<'_, Picture>) {
        self.continue_wire(wire);
        if let Some(trace) = &self.trace {
            let own = (wire.wire.source.clone(), wire.path.clone());
            trace.wires.borrow_mut().push(own);
        }
        let marks = self.picture.marks(&wire.wire.id);
        if marks.is_empty() {
            return;
        }
        for mark in place_marks(wire.path.target(), marks) {
            if let Some(trace) = &self.trace {
                trace.covered.borrow_mut().push(mark.rect());
            }
            // Labels keep clear of texts only, so a text covers the symbol.
            let height = mark.rect().size().y;
            wire.text(
                mark.center,
                Align2::CENTER_CENTER,
                height,
                "mm",
                Color32::TRANSPARENT,
            );
            symbol(
                wire.painter,
                &wire.transform,
                mark.kind,
                mark.center,
                wire.visuals,
            );
        }
    }

    /// Leaves out the quantity where the unit of the value tells it. A value that is too old
    /// still has its unit, so its end moves nothing.
    fn paint_label(&self, label: &LabelPainter<'_, Picture>) {
        let value = self.values.get(&label.wire.source);
        if value.is_some_and(|value| !value.unit.is_empty())
            && values::is_legible(label.transform.scale())
        {
            return;
        }
        label.paint_default();
        if let Some(trace) = &self.trace {
            let area = label.place.rect();
            match label.position {
                LabelPosition::BesideWire => trace.covered.borrow_mut().push(area),
                LabelPosition::AtPointer => *trace.label.borrow_mut() = Some(area),
            }
        }
    }
}

/// Returns the areas of an item and of everything around it, where the widget shows it.
fn covered<'a>(
    painter: &'a BlockPainter<'_, Picture>,
    block: &'a Block,
) -> impl Iterator<Item = Rect> {
    let own = painter.block.rect;
    let moved = own.min() - block.rect.min();
    let names = painter.port_names.iter().map(|name| name.place.rect());
    let texts = painter.block.text_areas.iter().copied();
    let stage = block.stage.as_deref().map(|stage| stage_area(stage, own));
    // The size at the scale of the drawing keeps the values in place at every zoom.
    let fault = block.fault.as_ref().map(|fault| fault.rect(1.0, moved));
    let dot = match &block.schedules {
        Schedules::Dot { area, .. } => Some(area.translated(moved)),
        Schedules::Stripe(_) => None,
    };
    let around = [stage, fault, dot].into_iter().flatten();
    std::iter::once(own).chain(names).chain(texts).chain(around)
}

/// Paints an item apart from the names and the marks of its ports, which the widget adds.
pub(crate) fn paint_body<D: Diagram>(painter: &BlockPainter<'_, D>, block: &Block) {
    // The block follows the pointer during a drag.
    let moved = painter.block.rect.min() - block.rect.min();
    outline(painter, block);
    let background = background(painter.visuals);
    let (canvas, transform) = (painter.painter, &painter.transform);
    match &block.schedules {
        Schedules::Stripe(parts) => {
            for part in parts {
                let rect = part.rect.translated(moved);
                stripe(canvas, transform, part.style, rect, background);
            }
        }
        Schedules::Dot { style, center, .. } => {
            dot(canvas, transform, *style, *center + moved, background);
        }
    }
    // During a resize, the texts beside the block follow its edge, and not the corner.
    let mut offsets = block.offsets_beside(&painter.block.text_areas);
    let of_texts = block.beside.first().and_then(|_| offsets.next());
    let of_texts = of_texts.unwrap_or(moved);
    let inside = block.inside.iter().map(|text| (text, moved));
    let beside = block.beside.iter().map(|text| (text, of_texts));
    for (text, offset) in inside.chain(beside) {
        let position = text.position + offset;
        let color = match text.ink.colour(background) {
            Some([red, green, blue]) => Color32::from_rgb(red, green, blue),
            None => painter.text_color(),
        };
        match text.direction {
            TextDirection::Level => {
                painter.colored_text(position, alignment(text), text.size, &text.text, color);
            }
            TextDirection::Upright => upright(canvas, transform, text, position, color),
        }
    }
    if let Some(sign) = &block.sign {
        let offset = offsets.next().unwrap_or(moved);
        let sign = shown_sign(sign, painter.transform.scale(), offset);
        cover(painter, sign.rect());
        danger(painter.painter, &painter.transform, &sign);
    }
}

impl Look<'_> {
    /// Paints the lines between the ports of a wire and the outlines of symbols in the
    /// style of a wire that looks different from the outlines. Another wire of the same
    /// output does not cover them.
    fn continue_wire(&self, wire: &WirePainter<'_, Picture>) {
        let id = &wire.wire.id;
        let is_marked = self.picture.is_arming(id) || self.picture.wire_fault(id).is_some();
        if !wire.state.selected && !wire.state.hovered && !is_marked {
            return;
        }
        let ends = [
            (&wire.wire.source, wire.path.source()),
            (&wire.wire.target, wire.path.target()),
        ];
        for (end, at) in ends {
            let block = self.picture.block(&end.block);
            if let Some(line) = block.and_then(|block| block.stub(&end.port, at)) {
                let width = wire.style.width * wire.transform.scale();
                let line = line.map(|point| wire.transform.to_screen(point));
                let stroke = Stroke::new(width, wire.style.color);
                wire.painter.line_segment(line, stroke);
            }
        }
    }
}

/// Returns the look of a wire that carries a permit.
fn arming(visuals: &Visuals) -> WireStyle {
    let [red, green, blue] = ArmingWire::colour(background(visuals));
    WireStyle {
        color: Color32::from_rgb(red, green, blue),
        width: ArmingWire::WIDTH,
        dash: ArmingWire::DASH.to_vec(),
    }
}

/// Returns the sign as the canvas has it at a scale: at a small zoom it is larger than in
/// the drawing.
pub(crate) fn shown_sign(sign: &DangerSign, scale: f32, moved: Vec2) -> DangerSign {
    let height = sign.rect().size().y * scale;
    sign.scaled((MIN_SIGN / height).max(1.0), moved)
}

/// Puts a text below the sign that is painted in an area next. The labels of the wires keep
/// clear of texts only.
fn cover<D: Diagram>(painter: &BlockPainter<'_, D>, area: Rect) {
    let height = area.size().y;
    let position = area.center() + Vec2::new(0.0, height * 0.2);
    painter.text(position, Align2::CENTER_CENTER, height * 0.45, "m");
}

/// Paints the sign of a dangerous block.
fn danger(painter: &Painter, transform: &Transform, sign: &DangerSign) {
    let [fill, ink] = [DANGER, DANGER_INK].map(|[r, g, b]| Color32::from_rgb(r, g, b));
    let corners = sign.triangle().map(|corner| transform.to_screen(corner));
    let height = transform.rect_to_screen(sign.rect()).height();
    let stroke = Stroke::new(height * 0.08, ink);
    painter.add(Shape::convex_polygon(corners.to_vec(), fill, stroke));
    for part in sign.exclamation() {
        painter.rect_filled(transform.rect_to_screen(part), CornerRadius::ZERO, ink);
    }
}

/// Returns about the area of the name of a stage at a block.
pub(crate) fn stage_area(name: &str, block: Rect) -> Rect {
    let width = name.chars().count() as f32 * TAG * 0.6;
    let middle = block.min().y - TAG_DISTANCE;
    Rect::from_corners(
        Point::new(block.min().x, middle - TAG / 2.0),
        Point::new(block.min().x + width, middle + TAG / 2.0),
    )
}

/// Shows the stage of a block: its name above the block, and a frame around the blocks
/// of the stage that the user looks at. Both have the colour of the texts, since the
/// others tell the selection, errors and schedules.
fn membership(painter: &BlockPainter<'_, Picture>, stage: &str, is_marked: bool) {
    let rect = painter.block.rect;
    let ink = painter.visuals.text_color();
    let scale = painter.transform.scale();
    if is_marked {
        let frame = painter.rect().expand(FRAME * scale);
        let canvas = painter.painter;
        canvas.rect_filled(frame, FRAME * scale, ink.gamma_multiply(0.4));
    }
    let position = Point::new(rect.min().x, rect.min().y - TAG_DISTANCE);
    painter.text(position, Align2::LEFT_CENTER, TAG, stage);
}

/// Shows a flag of the label that is selected: a wide line around it in the colour of the
/// selection, weaker than the one of the selected flag itself.
fn relation(painter: &BlockPainter<'_, Picture>, flag: &Flag, block: &Block) {
    let moved = painter.block.rect.min() - block.rect.min();
    let corners = flag
        .corners()
        .map(|c| painter.transform.to_screen(c + moved));
    let width = 2.0 * RELATION * painter.transform.scale();
    let color = painter.visuals.hyperlink_color.gamma_multiply(0.4);
    let line = Stroke::new(width.max(4.0), color);
    painter
        .painter
        .add(Shape::closed_line(corners.to_vec(), line));
}

/// Paints a text that reads upwards, beside the texts of the widget, which are level.
fn upright(painter: &Painter, transform: &Transform, text: &Text, at: Point, color: Color32) {
    let size = text.size * transform.scale();
    // Smaller texts are not legible.
    if size < 3.0 {
        return;
    }
    let font = egui::FontId::proportional(size);
    let galley = painter.layout_no_wrap(text.text.clone(), font, color);
    let align = alignment(text);
    let corner = align
        .anchor_size(transform.to_screen(at), galley.size())
        .min;
    let shape = TextShape::new(corner, galley, color);
    painter.add(shape.with_angle_and_anchor(-FRAC_PI_2, align));
}

fn alignment(text: &Text) -> Align2 {
    match text.align {
        TextAlign::Start => Align2::LEFT_CENTER,
        TextAlign::Middle => Align2::CENTER_CENTER,
        TextAlign::End => Align2::RIGHT_CENTER,
    }
}

fn outline<D: Diagram>(painter: &BlockPainter<'_, D>, block: &Block) {
    let rect = painter.rect();
    let scale = painter.transform.scale();
    let radius = block.outline.radius() * scale;
    let mut stroke = painter.stroke();
    stroke.width *= block.outline.width() / Outline::Module.width();
    let (canvas, fill) = (painter.painter, painter.fill());
    match &block.outline {
        // A note shows only by a frame that it is selected or under the pointer.
        Outline::Note => {
            if painter.state.selected || painter.state.hovered {
                let stroke = Stroke::new(1.0, painter.stroke().color);
                canvas.rect_stroke(rect.expand(2.0 * scale), 0.0, stroke, StrokeKind::Middle);
            }
        }
        Outline::Interface => {
            let fill = fill.lerp_to_gamma(painter.text_color(), 0.08);
            canvas.rect(rect, radius, fill, stroke, StrokeKind::Middle);
        }
        Outline::Module | Outline::Graph => {
            canvas.rect(rect, radius, fill, stroke, StrokeKind::Middle);
        }
        Outline::Symbol(own) => figure(painter, own, block),
        Outline::Flag(flag) => {
            let moved = painter.block.rect.min() - block.rect.min();
            let place = |corner: Point| painter.transform.to_screen(corner + moved);
            let corners = flag.corners().map(place).to_vec();
            if flag.is_arming() {
                if !painter.state.selected && !painter.state.hovered {
                    stroke.color = arming(painter.visuals).color;
                }
                canvas.add(Shape::convex_polygon(corners, fill, Stroke::NONE));
                let dashes = flag.dashes().into_iter();
                canvas.extend(
                    dashes.map(|dash| Shape::line(dash.into_iter().map(place).collect(), stroke)),
                );
            } else {
                canvas.add(Shape::convex_polygon(corners, fill, stroke));
            }
        }
        Outline::Unknown => {
            canvas.rect_filled(rect, radius, fill);
            let corners = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
                rect.left_top(),
            ];
            // Shorter dashes look like a solid line and take many shapes.
            let [dash, gap] = DASH.map(|length| (length * scale).max(1.5));
            canvas.extend(Shape::dashed_line(&corners, stroke, dash, gap));
        }
    }
}

/// Paints a symbol: the lines from the ports to its outline, the border and the bubble, which
/// show selection and hover, and the drawing.
fn figure<D: Diagram>(painter: &BlockPainter<'_, D>, figure: &Figure, block: &Block) {
    let (canvas, transform) = (painter.painter, &painter.transform);
    let moved = painter.block.rect.min() - block.rect.min();
    let place = |point: &Point| transform.to_screen(*point + moved);
    let ink = Stroke::new(
        WireStyle::new(painter.visuals).width * transform.scale(),
        painter.text_color(),
    );
    for port in &block.ports {
        let at = painter.block.orientation.canvas_side(port.side);
        let port = Anchor {
            position: block.rect.point_on_side(at, port.offset),
            side: at,
        };
        if let Some(line) = figure.stub(port) {
            canvas.line_segment(line.map(|point| place(&point)), ink);
        }
    }
    let bubble = figure.bubble.map(|bubble| bubble.area());
    canvas.extend(std::iter::once(&figure.border).chain(&bubble).map(|own| {
        let (fill, stroke) = (painter.fill(), painter.stroke());
        area(own, place, transform.scale(), fill, stroke)
    }));
    canvas.extend(figure.drawing.iter().map(|shape| match shape {
        Drawn::Area(own) => area(own, place, transform.scale(), Color32::TRANSPARENT, ink),
        Drawn::Line(points) => Shape::line(points.iter().map(place).collect(), ink),
        Drawn::Curve(points) => {
            let points = points.each_ref().map(place);
            CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, ink).into()
        }
    }));
}

fn area(
    area: &Area,
    place: impl Fn(&Point) -> Pos2,
    scale: f32,
    fill: Color32,
    stroke: Stroke,
) -> Shape {
    match area {
        Area::Circle { center, radius } => CircleShape {
            center: place(center),
            radius: radius * scale,
            fill,
            stroke,
        }
        .into(),
        Area::Rectangle { rect, radius } => {
            let rect = egui::Rect::from_min_max(place(&rect.min()), place(&rect.max()));
            RectShape::new(rect, radius * scale, fill, stroke, StrokeKind::Middle).into()
        }
        Area::Polygon(corners) if fill == Color32::TRANSPARENT => {
            Shape::closed_line(corners.iter().map(place).collect(), stroke)
        }
        Area::Polygon(corners) => fill::polygon(corners.iter().map(place).collect(), fill, stroke),
    }
}

/// Paints the dot of a schedule around a point of the canvas.
fn dot(
    painter: &Painter,
    transform: &Transform,
    style: ScheduleStyle,
    center: Point,
    background: Background,
) {
    let [red, green, blue] = style.colour(background);
    let colour = Color32::from_rgb(red, green, blue);
    let scale = transform.scale();
    painter.extend(style.dot(center).into_iter().map(|part| match part {
        DotPart::Disc { center, radius } => {
            Shape::circle_filled(transform.to_screen(center), radius * scale, colour)
        }
        DotPart::Ring {
            center,
            radius,
            width,
        } => {
            let stroke = Stroke::new(width * scale, colour);
            Shape::circle_stroke(transform.to_screen(center), radius * scale, stroke)
        }
        DotPart::Half(corners) => {
            let corners = corners
                .into_iter()
                .map(|corner| transform.to_screen(corner));
            Shape::convex_polygon(corners.collect(), colour, Stroke::NONE)
        }
    }));
}

/// Paints the marks of one schedule in an area of the canvas.
fn stripe(
    painter: &Painter,
    transform: &Transform,
    style: ScheduleStyle,
    rect: Rect,
    background: Background,
) {
    let [red, green, blue] = style.colour(background);
    let colour = Color32::from_rgb(red, green, blue);
    for mark in style.pattern().marks(rect) {
        painter.rect_filled(transform.rect_to_screen(mark), CornerRadius::ZERO, colour);
    }
}

/// Paints the symbol of a mark around a point of the canvas.
fn symbol(
    painter: &Painter,
    transform: &Transform,
    kind: MarkKind,
    center: Point,
    visuals: &Visuals,
) {
    let rect = transform.rect_to_screen(kind.rect(center));
    let scale = transform.scale();
    let ink = visuals.widgets.inactive.text_color();
    match kind {
        MarkKind::Delay => {
            let (fill, stroke) = (visuals.extreme_bg_color, Stroke::new(1.5 * scale, ink));
            painter.rect(rect, 2.0 * scale, fill, stroke, StrokeKind::Middle);
            for (text, offset, size) in DELAY {
                let size = size * scale;
                // Smaller texts are not legible.
                if size >= 3.0 {
                    let position = transform.to_screen(center + offset);
                    let font = egui::FontId::proportional(size);
                    painter.text(position, Align2::CENTER_CENTER, text, font, ink);
                }
            }
        }
        MarkKind::Rate => {
            let corners = [
                rect.left_center(),
                rect.center_top(),
                rect.right_center(),
                rect.center_bottom(),
            ];
            let edge = Stroke::new(scale, visuals.panel_fill);
            painter.add(Shape::convex_polygon(corners.to_vec(), ink, edge));
        }
    }
}

/// Shows the legend at the bottom left of `canvas`, at the same size at every
/// zoom. Without entries, or without room for all, there is none. Returns its place.
pub(crate) fn legend(
    ui: &mut Ui,
    canvas: egui::Rect,
    entries: &[LegendEntry],
) -> Option<egui::Rect> {
    let row = SAMPLE.y + ui.spacing().item_spacing.y;
    let height = entries.len() as f32 * row + 2.0 * LEGEND_PADDING;
    if entries.is_empty() || height + 2.0 * LEGEND_MARGIN > canvas.height() / 2.0 {
        return None;
    }
    let min = canvas.left_bottom() + vec2(LEGEND_MARGIN, -LEGEND_MARGIN - height);
    let size = vec2(canvas.width() / 2.0, height);
    let mut ui = ui.new_child(
        UiBuilder::new()
            .id_salt("legend")
            .max_rect(egui::Rect::from_min_size(min, size).shrink(LEGEND_PADDING))
            .layout(Layout::top_down(Align::Min)),
    );
    // A row is as high as its sample, not as a button.
    ui.spacing_mut().interact_size.y = SAMPLE.y;
    let frame = ui.painter().add(Shape::Noop);
    for entry in entries {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(SAMPLE, Sense::hover());
            sample(ui, rect, entry);
            let text = RichText::new(entry.text()).small();
            // The canvas below keeps the pointer.
            ui.add(Label::new(text).selectable(false));
        });
    }
    let visuals = ui.visuals();
    let fill = visuals.panel_fill.gamma_multiply(0.9);
    let stroke = visuals.widgets.noninteractive.bg_stroke;
    let rect = ui.min_rect().expand(LEGEND_PADDING);
    let shape = egui::epaint::RectShape::new(rect, 3.0, fill, stroke, StrokeKind::Inside);
    ui.painter().set(frame, shape);
    Some(rect)
}

fn sample(ui: &Ui, rect: egui::Rect, entry: &LegendEntry) {
    // Transform with a scale of 1, for the functions that paint on the canvas.
    let center = Point::default();
    let transform = egui_flowgraph::View::new(center, 1.0).transform(rect);
    match entry {
        LegendEntry::Schedule { style, look, .. } => {
            let (area, dot_center) = look.sample(center, Vec2::new(STRIPE.x, STRIPE.y));
            let background = background(ui.visuals());
            if let Some(area) = area {
                stripe(ui.painter(), &transform, *style, area, background);
            }
            if let Some(center) = dot_center {
                dot(ui.painter(), &transform, *style, center, background);
            }
        }
        LegendEntry::Mark(kind) => {
            symbol(ui.painter(), &transform, *kind, center, ui.visuals());
        }
        LegendEntry::Arming => {
            let style = arming(ui.visuals());
            let line = [rect.left_center(), rect.right_center()];
            let stroke = Stroke::new(style.width, style.color);
            let [dash, gap] = ArmingWire::DASH;
            ui.painter()
                .extend(Shape::dashed_line(&line, stroke, dash, gap));
        }
        LegendEntry::Danger => danger(ui.painter(), &transform, &DangerSign::at(center)),
    }
}
