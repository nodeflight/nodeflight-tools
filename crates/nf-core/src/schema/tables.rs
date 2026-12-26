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

const fn node(name: &'static str, arguments: &'static [Type]) -> NodeRule {
    NodeRule::new(name, arguments)
}

const fn required(key: &'static str, kind: Type) -> PropertyRule {
    PropertyRule::required(key, kind)
}

const fn optional(key: &'static str, kind: Type) -> PropertyRule {
    PropertyRule::optional(key, kind)
}

const DOC: NodeRule = node("doc", &[Type::Text]);
const NAME: NodeRule = node("name", &[Type::Name]).at_least(1);
const POINT: &[Type] = &[Type::Int, Type::Int];
const AT: NodeRule = node("at", POINT).at_least(1);
const SIZE: Type = Type::IntWithin(1, i32::MAX);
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
                .children(&[NodeRule::list("include", Type::Name)])]),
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
            .properties(&[required("priority", Type::IntWithin(0, 7))])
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
            .constraints(&[Constraint::Both("min", "max")])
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
            .properties(&[required("from", Type::WireReference)])
            .children(&[AT, DOC]),
        node("block", &[Type::Name])
            .sorted()
            .unique()
            .group(3)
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
                AT.properties(&[PropertyRule::default("orient", Type::Orientation, "right")]),
                node("size", &[SIZE, SIZE]),
                DOC,
                node("arg", &[]).open(&[], Type::ArgumentValue, &[]),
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
                        Constraint::OneOf(&["from", "param"]),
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
            .group(4)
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
            required("build-id", Type::BuildId),
        ]),
    ],
};
