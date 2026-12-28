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

//! Units of angular velocities in the inspector. The files stay in rad/s.

mod support;

use eframe::egui::{Key, Modifiers, Shape};
use nf_core::model::SourceFile;
use support::common::flat;
use support::common::projects::model_text;
use support::{Editor, Files, Place, changes};

const TOP: &str = "top.nfgraph";
const VALUES: &str = "b.nfvars";
const MODULE: &str = "catalog/modules/turn.nfmod";

const TURN: &str = r#"nodeflight-modules version=2
module turn {
    doc "Rotation."
    arg s kind=scheduler dir=in { doc "S."; }
    arg rate kind=link type=float quantity="angle/time" unit="Hz" min=0 max=6283.1855 { doc "Rate."; }
    arg top kind=const type=float quantity="angle/time" unit="rpm" min=0 max=1047.1975 default=10.471975 { doc "Top."; }
    arg low kind=const type=float quantity="angle/time" min=0 max=6283.1855 default=0 { doc "Low."; }
    arg gain kind=const type=float quantity="1" default=0 { doc "Gain."; }
    output out type=float quantity="angle/time" unit="Hz" { doc "Out."; }
}
module spin {
    doc "Rotation in another unit."
    arg s kind=scheduler dir=in { doc "S."; }
    arg top kind=const type=float quantity="angle/time" unit="Hz" { doc "Top."; }
    output out type=float quantity="angle/time" { doc "Out."; }
}
"#;

const GRAPH: &str = r#"nodeflight-graph version=1
schedule fast priority=4
param base type=float quantity="angle/time" default=1 min=0 max=6283.1855
param hertz type=float quantity="angle/time" unit="Hz" default=628.31854 min=6.283185307 max=6283.1855
param turns type=float quantity="angle/time" unit="rpm" default=628.31854
param plain type=float quantity="1" default=5
param count type=int quantity="1" default=5
block clock module=clock { at 0 0; arg s=fast f=1000.0; }
block one module=turn { at 300 0; arg s=fast top=628.31854 low=1; show top low; input rate param=hertz; }
block two module=turn { at 300 200; arg s=fast top=628.31854 low=1; input rate param=hertz; }
block three module=spin { at 300 400; arg s=fast top=628.31854; }
"#;

fn canonical(name: &str, text: &str) -> Vec<u8> {
    let file = SourceFile {
        name: name.to_owned(),
        bytes: text.as_bytes().to_vec(),
    };
    model_text(&file).expect("text is valid").into_bytes()
}

fn place() -> Place {
    let mut files: Files = flat::edited(&[]);
    files.insert(TOP.to_owned(), canonical(TOP, GRAPH));
    files.insert(MODULE.to_owned(), TURN.into());
    for name in ["a.nfvars", VALUES] {
        files.insert(name.to_owned(), b"nodeflight-vars version=1\n".to_vec());
    }
    Place::with(&files)
}

fn open(place: &Place) -> Editor {
    place.start(Some(&place.path(flat::NAME)))
}

/// Runs one action of the user and returns the lines that it changes. Checks that it is
/// one step whose undo gives the bytes of every file back.
#[track_caller]
fn changed(action: impl FnOnce(&mut Editor)) -> Vec<String> {
    let place = place();
    let mut editor = open(&place);
    let read = || [TOP, VALUES, "a.nfvars"].map(|path| place.read(path));
    let before = read();
    action(&mut editor);
    assert!(!editor.has_part(" error]"));
    editor.save();
    let after = read();
    editor.push("Undo");
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(read(), before);
    let files = before.iter().zip(&after);
    files.flat_map(|(old, new)| changes(old, new)).collect()
}

/// Enters a text in a field of a selected block.
fn argument<'a>(field: &'a str, text: &'a str) -> impl FnOnce(&mut Editor) + 'a {
    move |editor| {
        editor.select("one");
        editor.enter(field, text);
    }
}

/// Enters a text in a field of a param.
fn param<'a>(name: &'a str, field: &'a str, text: &'a str) -> impl FnOnce(&mut Editor) + 'a {
    move |editor| {
        editor.push(&format!("Param {name}"));
        editor.enter(field, text);
    }
}

/// Returns the units behind the fields, from the top to the bottom.
fn units(editor: &Editor) -> Vec<String> {
    let shapes = editor.harness.output().shapes.iter();
    let texts = shapes.filter_map(|clipped| match &clipped.shape {
        Shape::Text(text) => Some(text.galley.text().to_owned()),
        _ => None,
    });
    let is_unit = |text: &String| ["Hz", "rpm", "rad/s"].contains(&text.as_str());
    texts.filter(is_unit).collect()
}

/// Checks that an entry is refused at its field, which keeps the text.
#[track_caller]
fn check_refused(field: &str, text: &str, reason: &str, action: impl FnOnce(&mut Editor)) {
    let place = place();
    let mut editor = open(&place);
    action(&mut editor);
    assert!(editor.has(reason), "{reason}");
    assert!(!editor.is_enabled("Undo"));
    assert_eq!(editor.value(field), text);
}

#[test]
fn a_field_shows_the_unit_of_its_item() {
    let place = place();
    let mut editor = open(&place);
    editor.select("one");
    assert_eq!(editor.value("Argument top"), "6000");
    assert_eq!(editor.value("Argument low"), "1");
    assert_eq!(units(&editor), ["rpm", "rad/s"]);
    editor.select("three");
    assert_eq!(editor.value("Argument top"), "100");
    assert_eq!(units(&editor), ["Hz"]);

    let place = self::place();
    let editor = &mut open(&place);
    editor.push("Param hertz");
    // One is the choice of the unit.
    assert_eq!(units(editor), ["Hz"; 4]);
    assert_eq!(editor.value("Unit of param hertz"), "Hz");
    assert_eq!(editor.value("Default of param hertz"), "100");
    assert_eq!(editor.value("Range of param hertz"), "1 to 1000");
    assert_eq!(editor.value("Value of hertz"), "100");
    editor.push("Param hertz");
    editor.push("Param base");
    assert_eq!(editor.value("Unit of param base"), "rad/s");
    assert_eq!(editor.value("Default of param base"), "1");
}

#[test]
fn an_argument_takes_every_unit() {
    let top = |new: &str| {
        let old = "-arg s=fast top=628.31854 low=1";
        [old.to_owned(), format!("+{new}")]
    };
    for (field, text, line) in [
        ("Argument top", "3000", "arg s=fast top=314.15927 low=1"),
        ("Argument top", "50 Hz", "arg s=fast top=314.15927 low=1"),
        ("Argument top", "5 rad/s", "arg s=fast top=5 low=1"),
        (
            "Argument low",
            "100 Hz",
            "arg s=fast top=628.31854 low=628.31854",
        ),
        (
            "Argument low",
            "60rpm",
            "arg s=fast top=628.31854 low=6.2831855",
        ),
        ("Argument low", "2.50", "arg s=fast top=628.31854 low=2.5"),
    ] {
        assert_eq!(changed(argument(field, text)), top(line), "{text}");
    }
}

#[test]
fn an_entry_of_the_present_value_changes_nothing() {
    let place = place();
    let mut editor = open(&place);
    editor.select("one");
    for (field, texts, shown) in [
        (
            "Argument top",
            ["100 Hz", "6000.0", "628.31854 rad/s"],
            "6000",
        ),
        ("Argument low", ["1.00", "1 rad/s", "1e0"], "1"),
    ] {
        for text in texts {
            editor.enter(field, text);
            assert!(!editor.is_enabled("Undo"), "{text}");
            assert_eq!(editor.value(field), shown);
        }
    }

    let place = self::place();
    let editor = &mut open(&place);
    editor.push("Param hertz");
    for (field, texts, shown) in [
        ("Default of param hertz", ["6000 rpm", "100.0"], "100"),
        (
            "Range of param hertz",
            ["60 rpm to 1000", "1 to 1000 Hz"],
            "1 to 1000",
        ),
        ("Value of hertz", ["6000 rpm", "100 Hz"], "100"),
    ] {
        for text in texts {
            editor.enter(field, text);
            assert!(!editor.is_enabled("Undo"), "{text}");
            assert_eq!(editor.value(field), shown);
        }
    }
}

#[test]
fn the_numbers_of_a_param_are_entered_in_its_unit() {
    let hertz = "param hertz type=float quantity=\"angle/time\" unit=\"Hz\"";
    let line = |default: &str, range: &str| format!("{hertz} default={default} {range}");
    let old = format!("-{}", line("628.31854", "min=6.283185307 max=6283.1855"));
    let lines = |new: String| [old.clone(), format!("+{new}")];

    let entered = changed(param("hertz", "Default of param hertz", "50"));
    let limits = "min=6.283185307 max=6283.1855";
    assert_eq!(entered, lines(line("314.15927", limits)));
    let entered = changed(param("hertz", "Default of param hertz", "3000 rpm"));
    assert_eq!(entered, lines(line("314.15927", limits)));

    // A limit that stays keeps its spelling.
    let entered = changed(param("hertz", "Range of param hertz", "1 to 200"));
    let limits = "min=6.283185307 max=1256.6371";
    assert_eq!(entered, lines(line("628.31854", limits)));
    // The unit at the end belongs to both limits.
    let entered = changed(param("hertz", "Range of param hertz", "120 to 12000 rpm"));
    let limits = "min=12.566371 max=1256.6371";
    assert_eq!(entered, lines(line("628.31854", limits)));

    let entered = changed(param("hertz", "Value of hertz", "50"));
    assert_eq!(entered, ["+", "+value hertz 314.15927"]);
    let entered = changed(param("base", "Value of base", "50 Hz"));
    assert_eq!(entered, ["+", "+value base 314.15927"]);
}

#[test]
fn an_entry_is_refused_with_the_unit_of_the_field() {
    for (field, text, reason) in [
        (
            "Argument top",
            "200 Hz",
            "[range error]: Invalid value 200 Hz of top, range 0 to 10000 rpm",
        ),
        (
            "Argument top",
            "20000",
            "[range error]: Invalid value 20000 rpm of top, range 0 to 10000 rpm",
        ),
        (
            "Argument low",
            "2000 Hz",
            "[range error]: Invalid value 2000 Hz of low, range 0 to 6283.1855 rad/s",
        ),
        (
            "Argument top",
            "5 hz",
            "[quantity error]: Unknown unit hz of top, expected rad/s, Hz, rpm",
        ),
        (
            "Argument gain",
            "5 Hz",
            "[quantity error]: Unexpected unit Hz of gain",
        ),
        (
            "Argument top",
            "fast",
            "[type error]: Expected float for top, found fast",
        ),
    ] {
        check_refused(field, text, reason, argument(field, text));
    }
    let field = "Value of hertz";
    let reason = "[range error]: Invalid value 2000 Hz of hertz, range 1 to 1000 Hz";
    check_refused(field, "2000", reason, param("hertz", field, "2000"));
    let field = "Default of param turns";
    let reason = "[quantity error]: Unknown unit m of turns, expected rad/s, Hz, rpm";
    check_refused(field, "1 m", reason, param("turns", field, "1 m"));
    let field = "Range of param turns";
    let reason = "[range error]: Invalid range 2 Hz to 60, min above max";
    check_refused(
        field,
        "2 Hz to 60",
        reason,
        param("turns", field, "2 Hz to 60"),
    );
}

#[test]
fn the_unit_of_a_param_is_chosen() {
    let choose = |name: &'static str, unit: &'static str| {
        changed(move |editor: &mut Editor| {
            editor.push(&format!("Param {name}"));
            editor.pick(&format!("Unit of param {name}"), unit);
        })
    };
    let start = "param base type=float quantity=\"angle/time\"";
    let end = "default=1 min=0 max=6283.1855";
    for unit in ["Hz", "rpm"] {
        let new = format!("+{start} unit=\"{unit}\" {end}");
        assert_eq!(choose("base", unit), [format!("-{start} {end}"), new]);
    }
    let start = "param turns type=float quantity=\"angle/time\"";
    let old = format!("-{start} unit=\"rpm\" default=628.31854");
    assert_eq!(
        choose("turns", "rad/s"),
        [old, format!("+{start} default=628.31854")]
    );

    let place = place();
    let mut editor = open(&place);
    editor.push("Param plain");
    assert!(editor.has("Quantity of param plain") && !editor.has("Unit of param plain"));
    editor.push("Param plain");
    editor.push("Param count");
    assert!(editor.has("Quantity of param count") && !editor.has("Unit of param count"));
}

/// The declaration that a type or a quantity makes has no unit any more.
#[test]
fn a_param_loses_its_unit_with_its_quantity() {
    let old = "-param turns type=float quantity=\"angle/time\" unit=\"rpm\" default=628.31854";
    let quantity = "Quantity of param turns";
    let lines = changed(param("turns", quantity, "1"));
    let new = "+param turns type=float quantity=\"1\" default=628.31854";
    assert_eq!(lines, [old, new]);
    // Another spelling of the quantity has the unit.
    let lines = changed(param("turns", quantity, "1/time*angle"));
    let new = "+param turns type=float quantity=\"1/time*angle\" unit=\"rpm\" default=628.31854";
    assert_eq!(lines, [old, new]);
    let lines = changed(|editor| {
        editor.push("Param turns");
        editor.pick("Type of param turns", "bool");
    });
    assert_eq!(lines, [old, "+param turns type=bool default=#false"]);

    // The default is a whole number, as the new type needs it.
    let place = place();
    place.edit(
        TOP,
        "unit=\"rpm\" default=628.31854",
        "unit=\"rpm\" default=628",
    );
    let mut editor = open(&place);
    editor.push("Param turns");
    editor.pick("Type of param turns", "int");
    editor.save();
    let line = "param turns type=int quantity=\"angle/time\" default=628\n";
    assert!(place.read(TOP).contains(line));
    editor.push("Undo");
    assert_eq!(editor.value("Unit of param turns"), "rpm");
}

/// The number of an entry has the unit that the user saw when it began.
#[test]
fn an_entry_ends_with_a_change_of_its_unit() {
    let rate = r#"[{"op": "change_param", "in": "top.nfgraph", "name": "turns", "unit": "Hz"}]"#;
    for field in ["Default of param turns", "Value of turns"] {
        let place = place();
        let mut editor = open(&place);
        editor.push("Param turns");
        editor.type_into(field, "60");
        editor.apply(rate);
        editor.key(Modifiers::NONE, Key::Enter);
        editor.settle();
        assert!(editor.has("[conflict error]: Changed file top.nfgraph, read it again"));
        assert_eq!(editor.value(field), "60");
        editor.save();
        assert!(place.read(TOP).contains("unit=\"Hz\" default=628.31854\n"));
        assert!(!place.read(VALUES).contains("turns"));
    }
}

#[test]
fn texts_have_the_unit_of_the_fields() {
    let place = place();
    let mut editor = open(&place);
    let param = |name: &str, text: &str| format!("{name} {text}");
    for (name, text) in [
        ("hertz", "float, angle/time (Hz), 1 to 1000, default 100"),
        ("turns", "float, angle/time (rpm), default 6000"),
        ("base", "float, angle/time, 0 to 6283.1855, default 1"),
    ] {
        let row = editor.center(&param("Param", name));
        editor.pointer(row);
        editor.wait(1.0);
        assert!(editor.has_part(text), "{text}");
    }
    editor.select("one");
    assert!(editor.has("float, angle/time (rpm), 0 to 10000, default 100"));
    assert!(editor.has("float, angle/time, 0 to 6283.1855, default 0"));
    assert!(editor.has("float, angle/time (Hz), 0 to 1000"));
    assert_eq!(editor.value("Output out"), "float, angle/time (Hz)");

    // The stored value is the same in both modules, the unit is not.
    editor.select_all(&["one", "two"]);
    assert_eq!(editor.value("Common top"), "6000 rpm");
    assert_eq!(editor.value("Common low"), "1");
    editor.select_all(&["one", "three"]);
    assert_eq!(editor.value("Common top"), "628.31854 rad/s");
}
