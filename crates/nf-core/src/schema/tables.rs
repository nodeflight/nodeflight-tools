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

//! Tables of the project formats, as `docs/formats/` gives them.

use super::{Constraint, NodeRule, PropertyRule, Schema, Type};
use crate::format::Format;
use crate::model::simulation::{
    MAX_DURATION, MAX_PAUSE_TIME, MAX_SCHEDULE_RATE, MIN_DURATION, MIN_FREQUENCY, MIN_SCHEDULE_RATE,
};

const fn node(name: &'static str, arguments: &'static [Type]) -> NodeRule {
    NodeRule::new(name, arguments)
}

const fn required(key: &'static str, kind: Type) -> PropertyRule {
    PropertyRule::required(key, kind)
}

const fn optional(key: &'static str, kind: Type) -> PropertyRule {
    PropertyRule::optional(key, kind)
}

const fn or_zero(key: &'static str, kind: Type) -> PropertyRule {
    PropertyRule::or_zero(key, kind)
}

const DOC: NodeRule = node("doc", &[Type::Text]);
const NAME: NodeRule = node("name", &[Type::Name]).at_least(1);
const POINT: &[Type] = &[Type::Int, Type::Int];
const AT: NodeRule = node("at", POINT).at_least(1);
/// Place of a block, a label or a tag.
const ORIENTED_AT: NodeRule =
    AT.properties(&[PropertyRule::default("orient", Type::Orientation, "right")]);
const SIZE: Type = Type::IntWithin(1, i32::MAX);
const PRIORITY: Type = Type::IntWithin(0, 7);
const SHA256: PropertyRule = required("sha256", Type::Sha256);

pub(crate) static PROJECT: Schema = Schema {
    format: Format::Project,
    nodes: &[
        NAME,
        DOC,
        node("catalog", &[Type::ProjectPath]).at_least(1).group(1),
        node("top", &[Type::ProjectPath]).at_least(1).group(1),
        node("hardware", &[Type::ProjectPath]).group(1),
        node("variables", &[Type::ProjectPath]).repeated().group(1),
        node("library", &[Type::Name])
            .sorted()
            .unique()
            .group(2)
            .properties(&[
                required("path", Type::ProjectPath),
                required("version", Type::Requirement),
            ]),
        node("graph", &[Type::Name, Type::ProjectPath])
            .sorted()
            .unique()
            .group(2),
        node("output", &[])
            .at_least(1)
            .group(3)
            .properties(&[required("dir", Type::DevicePath)])
            .children(&[node("stage", &[Type::Name])
                .repeated()
                .unique()
                .children(&[NodeRule::set("include", Type::Name)])]),
        node("ai", &[])
            .group(4)
            .properties(&[required("default", Type::Access)])
            .children(&[
                node("level", &[Type::ProjectPath, Type::Access])
                    .sorted()
                    .unique(),
                node("lock", &[Type::ProjectPath])
                    .sorted()
                    .unique()
                    .properties(&[SHA256]),
            ]),
    ],
};

pub(crate) static LIBRARY: Schema = Schema {
    format: Format::Library,
    nodes: &[
        NAME,
        node("version", &[Type::Release]).at_least(1),
        DOC,
        node("library", &[Type::Name])
            .sorted()
            .unique()
            .group(1)
            .properties(&[required("version", Type::Requirement)]),
        node("graph", &[Type::Name, Type::InnerPath])
            .sorted()
            .unique()
            .group(1),
    ],
};

const PARAM_TYPE: PropertyRule = required("type", Type::ParamKeyword);
const PARAM_QUANTITY: PropertyRule = required("quantity", Type::Quantity);

pub(crate) static GRAPH: Schema = Schema {
    format: Format::Graph,
    nodes: &[
        DOC,
        node("schedule", &[Type::Name])
            .with("priority")
            .repeated()
            .unique()
            .group(1)
            .properties(&[required("priority", PRIORITY)])
            .children(&[DOC]),
        // Schedule port.
        node("schedule", &[Type::Name])
            .repeated()
            .unique()
            .group(2)
            .children(&[DOC]),
        node("param", &[Type::Name])
            .repeated()
            .unique()
            .group(2)
            .by_keyword(
                "type",
                "parameter",
                &[
                    (
                        "float",
                        &[
                            PARAM_TYPE,
                            PARAM_QUANTITY,
                            optional("unit", Type::DisplayUnit),
                            required("default", Type::Float),
                            optional("min", Type::Float),
                            optional("max", Type::Float),
                        ],
                    ),
                    (
                        "int",
                        &[
                            PARAM_TYPE,
                            PARAM_QUANTITY,
                            required("default", Type::Int),
                            optional("min", Type::Int),
                            optional("max", Type::Int),
                        ],
                    ),
                    ("bool", &[PARAM_TYPE, required("default", Type::Bool)]),
                ],
            )
            .constraints(&[Constraint::Both("min", "max"), Constraint::UnitFits])
            .children(&[DOC]),
        node("inport", &[Type::Name])
            .repeated()
            .unique()
            .group(2)
            .properties(&[optional("quantity", Type::Quantity)])
            .children(&[AT, DOC]),
        node("outport", &[Type::Name])
            .repeated()
            .unique()
            .group(2)
            .properties(&[optional("from", Type::WireReference)])
            .children(&[AT, DOC]),
        node("label", &[Type::Name])
            .sorted()
            .unique()
            .group(3)
            .properties(&[optional("from", Type::WireReference)])
            .constraints(&[Constraint::ChildNeeds {
                child: "via",
                property: "from",
            }])
            .children(&[
                ORIENTED_AT,
                DOC,
                node("via", POINT).repeated(),
                node("tag", &[Type::Name])
                    .repeated()
                    .unique()
                    .children(&[ORIENTED_AT]),
            ]),
        node("block", &[Type::Name])
            .sorted()
            .unique()
            .group(4)
            .properties(&[
                optional("module", Type::Name),
                optional("graph", Type::GraphReference),
            ])
            .constraints(&[
                Constraint::OneOf(&["module", "graph"]),
                Constraint::ChildNeeds {
                    child: "param",
                    property: "graph",
                },
            ])
            .children(&[
                ORIENTED_AT,
                node("size", &[SIZE, SIZE]),
                DOC,
                node("arg", &[]).open(&[], Type::ArgumentValue, &[]),
                NodeRule::list("show", Type::Name),
                node("param", &[Type::Name])
                    .repeated()
                    .unique()
                    .properties(&[required("from", Type::Name)]),
                node("input", &[Type::Name])
                    .repeated()
                    .unique()
                    .properties(&[
                        optional("from", Type::WireReference),
                        optional("param", Type::Name),
                        PropertyRule::default("side", Type::Side, "left"),
                    ])
                    .constraints(&[
                        Constraint::AtMostOneOf(&["from", "param"]),
                        Constraint::PropertyNeeds("side", "from"),
                        Constraint::ChildNeeds {
                            child: "via",
                            property: "from",
                        },
                    ])
                    .children(&[node("via", POINT).repeated()]),
                node("output", &[Type::Name])
                    .repeated()
                    .unique()
                    .omittable()
                    .properties(&[PropertyRule::default("side", Type::Side, "right")]),
            ]),
        node("note", &[Type::Text])
            .repeated()
            .group(5)
            .children(&[AT]),
    ],
};

/// Values of a slot without a resource.
pub(crate) const NO_RESOURCE: [&str; 2] = ["pin_none", "dma_none"];

pub(crate) static HARDWARE: Schema = Schema {
    format: Format::Hardware,
    nodes: &[
        DOC,
        node("peripheral", &[Type::Name])
            .sorted()
            .unique()
            .group(1)
            .open(
                &[required("instance", Type::Name)],
                Type::Name,
                &NO_RESOURCE,
            ),
    ],
};

pub(crate) static VARIABLES: Schema = Schema {
    format: Format::Variables,
    nodes: &[node("value", &[Type::HierarchicalName, Type::ParamValue])
        .sorted()
        .unique()
        .group(1)],
};

pub(crate) static MANIFEST: Schema = Schema {
    format: Format::Manifest,
    nodes: &[
        node("project", &[Type::Name]).at_least(1),
        node("tool", &[Type::Word])
            .at_least(1)
            .properties(&[required("version", Type::Release)]),
        node("catalog", &[]).at_least(1).properties(&[
            required("deployment", Type::Word),
            required("firmware-commit", Type::Commit),
            required("build-id", Type::BuildId),
        ]),
        node("config-digest", &[Type::Digest]).at_least(1).group(1),
        node("param-digest", &[Type::Digest]).at_least(1).group(1),
        node("file", &[Type::DevicePath])
            .at_least(3)
            .repeated()
            .group(2)
            .properties(&[SHA256]),
        node("source", &[Type::ProjectPath])
            .at_least(1)
            .sorted()
            .group(3)
            .properties(&[SHA256]),
    ],
};

pub(crate) static CATALOG: Schema = Schema {
    format: Format::Catalog,
    nodes: &[
        node("deployment", &[Type::Word]).at_least(1),
        node("target", &[Type::Word]).at_least(1),
        node("format", &[Type::Version]).at_least(1),
        node("firmware", &[]).at_least(1).properties(&[
            required("commit", Type::Commit),
            optional("date", Type::CommitTime),
            required("build-id", Type::BuildId),
        ]),
    ],
};

/// Time, tolerance or part.
const FROM_ZERO: Type = Type::FloatWithin(0.0, f64::INFINITY);
const FREQUENCY: Type = Type::FloatWithin(MIN_FREQUENCY, f64::INFINITY);
const SCHEDULE_RATE: Type = Type::IntWithin(MIN_SCHEDULE_RATE, MAX_SCHEDULE_RATE);
const DURATION: Type = Type::FloatWithin(MIN_DURATION, MAX_DURATION);
const PAUSE_TIME: Type = Type::FloatWithin(0.0, MAX_PAUSE_TIME);

pub(crate) static SCENARIO: Schema = Schema {
    format: Format::Scenario,
    nodes: &[
        DOC,
        node("project", &[Type::ProjectPath]).at_least(1).group(1),
        node("catalog", &[Type::ProjectPath]).at_least(1).group(1),
        node("graph", &[Type::Name, Type::ProjectPath])
            .sorted()
            .unique()
            .group(1),
        node("test", &[Type::GraphReference]).group(1),
        NodeRule::set("cut", Type::Name).group(1),
        node("duration", &[DURATION]).at_least(1).group(1),
        node("schedule", &[Type::Name])
            .repeated()
            .unique()
            .group(2)
            .properties(&[
                optional("frequency", SCHEDULE_RATE),
                optional("priority", PRIORITY),
                PropertyRule::or_false("override"),
            ])
            .constraints(&[Constraint::AnyOfOrChild(
                &["frequency", "priority"],
                "pause",
            )])
            .children(&[node("pause", &[])
                .sorted_by_number("after")
                .properties(&[required("after", PAUSE_TIME), required("until", PAUSE_TIME)])]),
        node("param", &[Type::HierarchicalName, Type::ParamValue])
            .sorted()
            .unique()
            .group(2),
        node("stimulus", &[Type::SignalReference])
            .repeated()
            .unique()
            .group(3)
            .constraints(&[Constraint::OneChild(&[
                "constant", "step", "ramp", "sine", "chirp", "switch", "playback",
            ])])
            .children(&[
                node("constant", &[Type::FloatOrBool]),
                node("step", &[]).properties(&[
                    required("at", FROM_ZERO),
                    or_zero("from", Type::Float),
                    required("to", Type::Float),
                ]),
                node("ramp", &[]).properties(&[
                    required("at", FROM_ZERO),
                    required("until", FROM_ZERO),
                    or_zero("from", Type::Float),
                    required("to", Type::Float),
                ]),
                node("sine", &[]).properties(&[
                    required("frequency", FREQUENCY),
                    required("amplitude", Type::Float),
                    or_zero("offset", Type::Float),
                ]),
                node("chirp", &[]).properties(&[
                    required("from", FREQUENCY),
                    required("to", FREQUENCY),
                    required("amplitude", Type::Float),
                    or_zero("offset", Type::Float),
                ]),
                NodeRule::list("switch", FROM_ZERO).properties(&[required("from", Type::Bool)]),
                node("playback", &[Type::ProjectPath]).properties(&[
                    required("channel", Type::ChannelName),
                    or_zero("start", FROM_ZERO),
                ]),
            ]),
        NodeRule::list("record", Type::SignalReference)
            .repeated()
            .group(3),
        node("check", &[Type::SignalReference])
            .repeated()
            .unique()
            .group(4)
            .constraints(&[Constraint::AnyChild(&[
                "range",
                "settle",
                "overshoot",
                "holds",
                "changes",
            ])])
            .children(&[
                node("range", &[])
                    .repeated()
                    .properties(&[
                        optional("min", Type::Float),
                        optional("max", Type::Float),
                        or_zero("after", FROM_ZERO),
                        optional("until", FROM_ZERO),
                    ])
                    .constraints(&[Constraint::AnyOf(&["min", "max"])]),
                node("settle", &[]).repeated().properties(&[
                    required("to", Type::Float),
                    required("tolerance", FROM_ZERO),
                    required("after", FROM_ZERO),
                ]),
                node("overshoot", &[]).repeated().properties(&[
                    required("from", Type::Float),
                    required("to", Type::Float),
                    required("max", FROM_ZERO),
                    required("after", FROM_ZERO),
                ]),
                node("holds", &[Type::Bool])
                    .repeated()
                    .properties(&[or_zero("after", FROM_ZERO), optional("until", FROM_ZERO)]),
                NodeRule::list("changes", FROM_ZERO)
                    .repeated()
                    .properties(&[required("from", Type::Bool), required("within", FROM_ZERO)]),
            ]),
    ],
};
