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

//! Edit commands in words, for a user who decides about them.

use nf_app::command::Command;
use serde_json::{Map, Value};

/// Fields that come first, in this order. The others follow in that of the alphabet.
const FIRST: [&str; 13] = [
    "block", "label", "input", "output", "param", "instance", "module", "graph", "arg", "type",
    "from", "to", "value",
];

/// Returns what a command does as one line, with every field that it has. The line follows
/// from the JSON form, so a field that this program knows no word for is not left out.
pub fn describe(command: &Command) -> String {
    match serde_json::to_value(command) {
        Ok(Value::Object(fields)) => line(fields),
        _ => format!("{command:?}"),
    }
}

fn line(mut fields: Map<String, Value>) -> String {
    let op = fields.remove("op");
    let op = op.as_ref().and_then(Value::as_str).unwrap_or("command");
    let words: Vec<&str> = op.split('_').map(word).collect();
    let mut line = words.join(" ");
    if let Some(first) = line.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    if let Some(name) = fields.remove("name") {
        line = format!("{line} {}", value(&name));
    }
    if let Some(file) = fields.remove("in") {
        line = format!("{line} in {}", value(&file));
    }
    if fields.is_empty() {
        return line;
    }
    format!("{line}: {}", list(&fields))
}

/// Returns the fields of an object with their values.
fn list(fields: &Map<String, Value>) -> String {
    let first = FIRST.iter().filter_map(|key| fields.get_key_value(*key));
    let others = { fields }
        .iter()
        .filter(|(key, _)| !FIRST.contains(&key.as_str()));
    let fields = first.chain(others);
    let fields = fields.map(|(key, field)| format!("{} {}", text(word(key)), value(field)));
    fields.collect::<Vec<_>>().join(", ")
}

/// Returns the word for a part of the JSON form.
fn word(part: &str) -> &str {
    match part {
        "arg" => "argument",
        "doc" => "description",
        "via" => "bends",
        "orient" => "orientation",
        "expect" => "present text",
        _ => part,
    }
}

fn value(value: &Value) -> String {
    match value {
        Value::Null => "none".to_owned(),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::String(own) => text(own),
        Value::Array(values) => {
            let values: Vec<_> = values.iter().map(self::value).collect();
            format!("[{}]", values.join(", "))
        }
        Value::Object(fields) => format!("({})", list(fields)),
    }
}

/// Returns a text as it is when it is a plain name, path or number. Any other one gets
/// quotes and escapes, so that it does not look like a part of the line.
pub fn text(text: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "_-./".contains(c);
    if !text.is_empty() && text.chars().all(is_plain) {
        text.to_owned()
    } else {
        format!("{text:?}")
    }
}

#[cfg(test)]
mod tests {
    use nf_app::command::from_json;

    use super::*;

    #[track_caller]
    fn described(json: &str) -> String {
        let commands = from_json(&format!("[{json}]")).expect("command is valid");
        describe(&commands[0])
    }

    #[test]
    fn a_command_is_a_line_of_words() {
        for (json, expected) in [
            (
                r#"{"op": "add_block", "in": "top.nfgraph", "name": "n", "module": "arming_always", "at": [0, 20], "arg": {"schedule": "fast"}}"#,
                "Add block n in top.nfgraph: module arming_always, argument (schedule fast), at [0, 20]",
            ),
            (
                r#"{"op": "connect", "in": "top.nfgraph", "block": "lp", "input": "in", "from": "gen.out", "via": [[1, 2], [3, 4]]}"#,
                "Connect in top.nfgraph: block lp, input in, from gen.out, bends [[1, 2], [3, 4]]",
            ),
            (
                r#"{"op": "set_block_doc", "in": "top.nfgraph", "name": "lp", "doc": null}"#,
                "Set block description lp in top.nfgraph: description none",
            ),
            (
                r#"{"op": "remove_block", "in": "top.nfgraph", "name": "lp"}"#,
                "Remove block lp in top.nfgraph",
            ),
            (
                r#"{"op": "set_value", "name": "a/b", "value": 1.5}"#,
                "Set value a/b: value 1.5",
            ),
        ] {
            assert_eq!(described(json), expected);
        }
    }

    /// A text of a client cannot pass for another field or line, nor turn the direction.
    #[test]
    fn a_text_of_a_client_has_quotes() {
        let json = r#"{"op": "add_note", "in": "top.nfgraph", "text": "a\", at 1\nRemove \u202eb", "at": [0, 0]}"#;
        assert_eq!(
            described(json),
            r#"Add note in top.nfgraph: at [0, 0], text "a\", at 1\nRemove \u{202e}b""#
        );
        assert_eq!(text(""), "\"\"");
        assert_eq!(text("Add low-pass"), "\"Add low-pass\"");
    }
}
