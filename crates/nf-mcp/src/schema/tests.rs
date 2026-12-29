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
//! Comparison of the schema with the parser of `nf-app` and its documentation.

use std::collections::BTreeSet;
use std::path::Path;

use nf_app::command::from_values;
use serde_json::{Map, Value, json};

use super::{COMMANDS, Command, Kind, Presence, Rule, batch, names, outline};

/// Returns whether a value fits a schema with the keywords that this module
/// uses. An unknown keyword is an error of the test.
fn is_valid(schema: &Value, value: &Value) -> bool {
    let list = |value: &Value| value.as_array().expect("keyword is a list").clone();
    let is_type = |word: &Value| match word.as_str().expect("type is a word") {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.is_i64(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        word => panic!("unknown type {word}"),
    };
    let has = |name: &Value| value.get(name.as_str().expect("name")).is_some();
    let keywords = schema.as_object().expect("schema is an object");
    keywords
        .iter()
        .all(|(keyword, rule)| match keyword.as_str() {
            "description" => true,
            "type" if rule.is_array() => list(rule).iter().any(is_type),
            "type" => is_type(rule),
            "const" => value == rule,
            "enum" => list(rule).contains(value),
            "anyOf" => list(rule).iter().any(|schema| is_valid(schema, value)),
            "not" => !is_valid(rule, value),
            "oneOf" => {
                let count = list(rule).iter().filter(|s| is_valid(s, value)).count();
                count == 1
            }
            "minimum" => value.as_i64() >= rule.as_i64(),
            "maximum" => value.as_i64() <= rule.as_i64(),
            "minItems" => value.as_array().map(Vec::len) >= rule.as_u64().map(|n| n as usize),
            "maxItems" => value.as_array().map(Vec::len) <= rule.as_u64().map(|n| n as usize),
            "items" => value
                .as_array()
                .is_none_or(|items| items.iter().all(|item| is_valid(rule, item))),
            "required" => list(rule).iter().all(has),
            "dependentRequired" => {
                let rules = rule.as_object().expect("rule is an object");
                let mut rules = rules.iter();
                rules
                    .all(|(name, others)| value.get(name).is_none() || list(others).iter().all(has))
            }
            "properties" => {
                let properties = rule.as_object().expect("properties are an object");
                let mut properties = properties.iter();
                properties.all(|(name, schema)| value.get(name).is_none_or(|v| is_valid(schema, v)))
            }
            "additionalProperties" => {
                let known = schema.get("properties").and_then(Value::as_object);
                let fields = value.as_object().into_iter().flatten();
                let mut others =
                    fields.filter(|(name, _)| known.is_none_or(|k| !k.contains_key(*name)));
                match rule {
                    Value::Bool(is_allowed) => *is_allowed || others.next().is_none(),
                    rule => others.all(|(_, value)| is_valid(rule, value)),
                }
            }
            keyword => panic!("unknown keyword {keyword}"),
        })
}

/// Returns values that a type accepts, and values that it refuses.
fn samples(kind: Kind) -> (Vec<Value>, Vec<Value>) {
    let text = || vec![json!(1), json!(true), json!(["a"]), json!({})];
    match kind {
        Kind::Text => (vec![json!("a")], text()),
        Kind::Quantity => (vec![json!("1")], text()),
        Kind::Name => (vec![json!("a")], text()),
        Kind::GraphReference => (vec![json!("a"), json!("a/b")], text()),
        Kind::Wire => (vec![json!("a"), json!("a.b")], text()),
        Kind::Names => (vec![json!(["a", "b"])], vec![json!("a"), json!([1])]),
        Kind::Point => (
            vec![json!([1, -2])],
            vec![
                json!([1]),
                json!([1, 2, 3]),
                json!([1.5, 2]),
                json!({"x": 1, "y": 2}),
            ],
        ),
        Kind::Points => (
            vec![json!([]), json!([[1, 2], [3, 4]])],
            vec![json!([1, 2]), json!([[1]])],
        ),
        Kind::Size => (
            vec![json!([1, 2])],
            vec![json!([0, 2]), json!([1]), json!("1 2")],
        ),
        Kind::Side => (
            vec![json!("left"), json!("right"), json!("top"), json!("bottom")],
            vec![json!("up"), json!(1)],
        ),
        Kind::Orientation => (
            vec![json!("left"), json!("right"), json!("up"), json!("down")],
            vec![json!("top"), json!(1)],
        ),
        Kind::ParamType => (
            vec![json!("float"), json!("int")],
            vec![json!("string"), json!(1)],
        ),
        Kind::DisplayUnit => (
            vec![json!("Hz"), json!("rpm")],
            vec![json!("hz"), json!("rad/s"), json!(1)],
        ),
        Kind::Number => (vec![json!(1), json!(1.5)], vec![json!("1"), json!(true)]),
        Kind::Constant => (vec![json!(1)], vec![json!("1"), json!([1])]),
        Kind::Argument => (
            vec![json!(1), json!(1.5), json!(true), json!("a")],
            vec![json!([1]), json!({})],
        ),
        Kind::Index => (
            vec![json!(0), json!(300)],
            vec![json!(-1), json!(1.5), json!("1")],
        ),
        Kind::Priority => (vec![json!(0), json!(255)], vec![json!(-1), json!(256)]),
        Kind::Arguments => (
            vec![json!({}), json!({"a": 1, "b": "c"})],
            vec![json!({"a": null}), json!([])],
        ),
        Kind::Inputs => (
            vec![
                json!({"a": {"from": "b.c", "side": "top", "via": [[1, 2]]}}),
                json!({"a": {"param": "b"}}),
                json!({"a": {}}),
            ],
            vec![
                json!({"a": "b.c"}),
                json!({"a": {"side": "top"}}),
                json!({"a": {"from": "b", "param": "b"}}),
                json!({"a": {"param": "b", "side": "top"}}),
                json!({"a": {"from": "b", "x": 1}}),
            ],
        ),
        Kind::Outputs => (
            vec![json!({"a": {"side": "top"}})],
            vec![
                json!({"a": {}}),
                json!({"a": "top"}),
                json!({"a": {"side": "top", "x": 1}}),
            ],
        ),
        Kind::Bindings => (
            vec![json!({"a": {"from": "b"}})],
            vec![
                json!({"a": {}}),
                json!({"a": "b"}),
                json!({"a": {"from": "b", "x": 1}}),
            ],
        ),
        Kind::Tags => (
            vec![
                json!({"a": {"at": [1, 2]}}),
                json!({"a": {"at": [1, 2], "orient": "up"}, "b": {"at": [3, 4]}}),
            ],
            vec![
                json!({"a": {}}),
                json!({"a": [1, 2]}),
                json!({"a": {"at": [1, 2], "orient": null}}),
                json!({"a": {"at": [1, 2], "x": 1}}),
            ],
        ),
        Kind::Flag => (
            vec![json!(true), json!(false)],
            vec![json!(1), json!("true")],
        ),
        Kind::Slots => (
            vec![json!({"a": "b"})],
            vec![json!({"a": null}), json!(["a"])],
        ),
        Kind::SlotChanges => (
            vec![json!({"a": "b"}), json!({"a": null})],
            vec![json!({"a": 1}), json!(["a"])],
        ),
    }
}

/// Returns a command with its required fields.
fn minimal(command: &Command) -> Map<String, Value> {
    let mut json = Map::from_iter([("op".to_owned(), json!(command.op))]);
    for field in command.fields {
        let is_chosen = match command.rule {
            Rule::OneOf(names) => names[0] == field.name,
            _ => false,
        };
        if is_chosen
            || matches!(
                field.presence,
                Presence::Required | Presence::RequiredOrNull
            )
        {
            let value = samples(field.kind).0.swap_remove(0);
            json.insert(field.name.to_owned(), value);
        }
    }
    // A number needs one, and a unit needs this one.
    if command.op == "add_param" {
        json.insert("quantity".to_owned(), json!("angle/time"));
    }
    json
}

/// Checks that the schema and the parser agree on a command.
#[track_caller]
fn assert_agree(schema: &Value, command: &Map<String, Value>, expected: bool) {
    let command = Value::Object(command.clone());
    let parsed = from_values(vec![command.clone()]);
    assert_eq!(parsed.is_ok(), expected, "{command} {parsed:?}");
    let is_valid = is_valid(schema, &json!([command]));
    assert_eq!(is_valid, expected, "{command}");
}

/// Returns the names in an error of the parser that lists what it expects.
fn expected_names(command: Value) -> BTreeSet<String> {
    let error = from_values(vec![command]).expect_err("command is wrong");
    let error = error.to_string();
    let (_, names) = error.split_once("expected").expect(&error);
    let names = names.split('`').skip(1).step_by(2);
    names.map(str::to_owned).collect()
}

#[test]
fn the_table_has_the_commands_and_fields_of_the_parser() {
    let listed: BTreeSet<String> = names().map(str::to_owned).collect();
    assert_eq!(listed.len(), COMMANDS.len());
    assert_eq!(listed, expected_names(json!({"op": "?"})));
    for command in COMMANDS {
        let listed: BTreeSet<String> = command.fields.iter().map(|f| f.name.to_owned()).collect();
        let parsed = expected_names(json!({"op": command.op, "?": 1}));
        assert_eq!(listed, parsed, "{}", command.op);
    }
}

#[test]
fn schema_and_parser_accept_the_same_commands() {
    for command in COMMANDS {
        let schema = batch(&[command.op.to_owned()]).expect("command exists");
        let minimal = minimal(command);
        assert_agree(&schema, &minimal, true);
        for field in command.fields {
            let mut json = minimal.clone();
            let is_there = json.remove(field.name).is_some();
            // A type decides on the other fields of a param.
            let is_conditional = command.op == "add_param" && field.name == "quantity";
            if is_there && !is_conditional {
                assert_agree(&schema, &json, false);
            }
            if let Rule::OneOf(names) = command.rule
                && names.contains(&field.name)
            {
                names.iter().for_each(|name| drop(json.remove(*name)));
            }
            if let Rule::Together(names) = command.rule
                && names.contains(&field.name)
            {
                json.insert(field.name.to_owned(), json!(1));
                assert_agree(&schema, &json, false);
                names
                    .iter()
                    .for_each(|name| drop(json.insert((*name).to_owned(), json!(1))));
            }
            if let Rule::NotBoth(first, second) = command.rule
                && field.name == first
            {
                let mut both = json.clone();
                for name in [first, second] {
                    let field = command.fields.iter().find(|field| field.name == name);
                    let kind = field.expect("rule names a field").kind;
                    both.insert(name.to_owned(), samples(kind).0.swap_remove(0));
                }
                assert_agree(&schema, &both, false);
            }
            if let Rule::Needs(first, second) = command.rule
                && field.name == first
            {
                let sample = |name: &str| {
                    let field = command.fields.iter().find(|field| field.name == name);
                    samples(field.expect("rule names a field").kind)
                        .0
                        .swap_remove(0)
                };
                json.insert(first.to_owned(), sample(first));
                assert_agree(&schema, &json, false);
                json.insert(second.to_owned(), sample(second));
            }
            // The number follows the type, which the schema does not say.
            if command.op == "add_param" && matches!(field.kind, Kind::Number) {
                continue;
            }
            // Params of an instance need a graph.
            if matches!(field.kind, Kind::Bindings) {
                json.remove("module");
                json.insert("graph".to_owned(), json!("a"));
            }
            let (right, wrong) = samples(field.kind);
            for (values, expected) in [(right, true), (wrong, false)] {
                for value in values {
                    json.insert(field.name.to_owned(), value);
                    assert_agree(&schema, &json, expected);
                }
            }
            json.insert(field.name.to_owned(), Value::Null);
            let is_nullable = matches!(
                field.presence,
                Presence::RequiredOrNull | Presence::OptionalOrNull
            );
            // `null` of an index is the same as none for the parser.
            if !matches!(field.kind, Kind::Index | Kind::Priority) || is_there {
                assert_agree(&schema, &json, is_nullable);
            }
        }
    }
}

#[test]
fn documented_examples_are_valid() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/commands.md");
    let text = std::fs::read_to_string(path).expect("file is readable");
    let whole = batch(&[]).expect("no name is unknown");
    let mut count = 0;
    for example in text.split("```json\n").skip(1) {
        let (json, _) = example.split_once("```").expect("example has an end");
        let mut json: Value = serde_json::from_str(json).expect("example is JSON");
        if !json.is_array() {
            json = json!([json]);
        }
        assert!(is_valid(&whole, &json), "{json}");
        assert!(is_valid(&outline(), &json), "{json}");
        count += 1;
    }
    assert!(count > 40, "{count} examples");
    assert!(!is_valid(&outline(), &json!([{"op": "none"}])));
    assert!(!is_valid(&outline(), &json!([])));
}

#[test]
fn an_unknown_command_is_named() {
    let ops = ["move_block".to_owned(), "none".to_owned()];
    assert_eq!(batch(&ops), Err("none"));
}
