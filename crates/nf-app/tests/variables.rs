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

//! Table of the params of a project with their values.

mod support;

use std::collections::BTreeMap;

use nf_app::{
    Origin, ParamPlace, SortDirection, StrayReason, Variable, VariableColumn, VariableFilter,
    VariableOrder, VariableTable,
};
use nf_core::diagnostic::Severity;
use support::common::flat;
use support::common::projects::Files;
use support::{all, apply, levels, open};

const PARAMS: &str = r#"param p10 type=float quantity="1" default=3 min=-5 max=5 { doc "Gain of the loop."; }
param p2 type=float quantity="angle/time" unit="Hz" default=628.31854 min=0 max=6283.1855
param flag type=bool default=#true
param p1 type=int quantity="1" default=20 min=0 max=50
param turns type=float quantity="angle/time" default=200
"#;

fn table(files: &Files) -> VariableTable {
    let snapshot = open(files, flat::NAME).snapshot();
    snapshot.expect("project loads").variables()
}

/// Returns a project whose top graph has only params, with values.
fn flat_params(values: [&str; 2]) -> Files {
    let mut files = flat::with_graph(PARAMS);
    for (path, values) in ["a.nfvars", "b.nfvars"].into_iter().zip(values) {
        let text = format!("nodeflight-vars version=1\n{values}");
        files.insert(path.to_owned(), text.into_bytes());
    }
    files
}

fn names(table: &VariableTable, filter: &VariableFilter) -> Vec<String> {
    let rows = table.select(filter).into_iter();
    let rows = rows.map(|row| table.get(row).expect("row exists").name().to_string());
    rows.collect()
}

fn sorted(table: &VariableTable, column: VariableColumn, direction: SortDirection) -> Vec<String> {
    let filter = VariableFilter {
        order: VariableOrder::Column(column, direction),
        ..VariableFilter::default()
    };
    names(table, &filter)
}

#[test]
fn params_have_the_order_of_the_graph() {
    let table = table(&levels());
    let expected = [
        "level", "one/gain", "one/i/c", "one/j/k", "one/j/c", "solo/k", "solo/c", "two/i/c",
        "two/j/k", "two/j/c",
    ];
    // A bound param such as `two/gain` has no value of its own.
    assert_eq!(names(&table, &VariableFilter::default()), expected);
    let changed = VariableFilter {
        changed_only: true,
        ..VariableFilter::default()
    };
    let expected = ["one/gain", "one/i/c", "solo/k", "two/j/k"];
    assert_eq!(names(&table, &changed), expected);
}

/// The table has the params that the compiler writes, with their values and files.
#[test]
fn the_table_has_the_params_of_the_netlist() {
    for (name, files) in all() {
        let workspace = open(&files, name);
        let table = workspace.snapshot().expect("project loads").variables();
        let rows = table.select(&VariableFilter::default()).into_iter();
        let rows = rows.filter_map(|row| match table.get(row)? {
            Variable::Param(param) => {
                let file = param.given.as_ref().map(|given| given.file.clone());
                Some((param.name.to_string(), (param.value().to_string(), file)))
            }
            Variable::Stray(_) => None,
        });
        let rows: BTreeMap<_, _> = rows.collect();
        let query = workspace
            .view(Origin::User)
            .query()
            .expect("project is readable")
            .params();
        let query = serde_json::to_value(query).expect("params have a JSON form");
        let listed = query["param"].as_array().expect("top graph is known");
        assert_eq!(rows.len(), listed.len(), "{name}");
        for param in listed {
            let own = param["name"].as_str().expect("param has a name");
            let (value, file) = &rows[own];
            assert_eq!(file.as_deref(), param["in"].as_str(), "{name}: {own}");
            let given = param["value"].to_string();
            let same = match (value.parse::<f32>(), given.parse::<f32>()) {
                (Ok(value), Ok(given)) => value == given,
                _ => *value == given,
            };
            assert!(same, "{name}: {own} {value} {given}");
        }
    }
}

#[test]
fn a_column_sorts_by_what_the_user_sees() {
    let table = table(&flat_params(["value p10 4\n", "value turns 150\n"]));
    let up = |column| sorted(&table, column, SortDirection::Ascending);
    let down = |column| sorted(&table, column, SortDirection::Descending);
    assert_eq!(
        up(VariableColumn::Name),
        ["flag", "p1", "p2", "p10", "turns"]
    );
    assert_eq!(
        down(VariableColumn::Name),
        ["turns", "p10", "p2", "p1", "flag"]
    );
    // `p2` is 100 Hz.
    assert_eq!(
        up(VariableColumn::Value),
        ["p10", "p1", "p2", "turns", "flag"]
    );
    assert_eq!(
        up(VariableColumn::Default),
        ["p10", "p1", "p2", "turns", "flag"]
    );
    assert_eq!(
        up(VariableColumn::Type),
        ["turns", "p10", "p2", "p1", "flag"]
    );
    // Params without a file keep the order of the graph in both directions.
    assert_eq!(
        up(VariableColumn::File),
        ["p2", "flag", "p1", "p10", "turns"]
    );
    assert_eq!(
        down(VariableColumn::File),
        ["turns", "p10", "p2", "flag", "p1"]
    );
}

#[test]
fn a_click_on_a_header_goes_through_the_orders() {
    let mut order = VariableOrder::default();
    let mut click = |column| {
        order = order.clicked(column);
        order
    };
    let (name, file) = (VariableColumn::Name, VariableColumn::File);
    let by = VariableOrder::Column;
    assert_eq!(click(name), by(name, SortDirection::Ascending));
    assert_eq!(click(name), by(name, SortDirection::Descending));
    assert_eq!(click(file), by(file, SortDirection::Ascending));
    assert_eq!(click(file), by(file, SortDirection::Descending));
    assert_eq!(click(file), VariableOrder::Graph);
}

#[test]
fn a_search_looks_for_every_word_in_names_and_descriptions() {
    let table = table(&flat_params(["", ""]));
    let search = |search: &str| {
        let filter = VariableFilter {
            search: search.to_owned(),
            ..VariableFilter::default()
        };
        names(&table, &filter)
    };
    assert_eq!(search("P1"), ["p10", "p1"]);
    assert_eq!(search("loop p1"), ["p10"]);
    assert_eq!(search("loop turns"), [""; 0]);
    assert_eq!(search(" "), ["p10", "p2", "flag", "p1", "turns"]);
}

/// The project loads with values that no param takes, and the compiler warns about them.
#[test]
fn values_without_a_param_come_first() {
    let mut files = levels();
    let values = "nodeflight-vars version=1\nvalue level 1\nvalue \"none/k\" 1\n\
                  value old 2.50\nvalue \"two/gain\" 3\nvalue \"two/j\" #true\n";
    files.insert("b.nfvars".to_owned(), values.into());
    let mut workspace = open(&files, flat::NAME);
    let warnings = || {
        let found = workspace.diagnostics().into_iter();
        let found = found.filter(|found| found.code == "variables warning");
        let found = found.map(|found| {
            assert_eq!(found.severity, Severity::Warning);
            found.headline.replace("Unknown parameter ", "")
        });
        let mut found: Vec<String> = found.collect();
        found.sort();
        found
    };
    let strays = |table: &VariableTable| {
        let rows = table.select(&VariableFilter::default()).into_iter();
        let rows = rows.map_while(|row| match table.get(row)? {
            Variable::Stray(stray) => Some((
                stray.name.to_string(),
                stray.given.file.clone(),
                stray.reason.clone(),
            )),
            Variable::Param(_) => None,
        });
        rows.collect::<Vec<_>>()
    };
    let table = workspace.snapshot().expect("project loads").variables();
    let found = strays(&table);
    let listed: Vec<&str> = found.iter().map(|(name, ..)| name.as_str()).collect();
    assert_eq!(listed, ["none/k", "old", "two/gain", "two/j"]);
    assert_eq!(listed, warnings());
    assert!(found.iter().all(|(_, file, _)| file == "b.nfvars"));
    let reasons = found.iter().map(|(.., reason)| match reason {
        StrayReason::Bound(param) => param.as_str(),
        StrayReason::Missing => "missing",
        StrayReason::Unknown => "unknown",
    });
    assert_eq!(
        reasons.collect::<Vec<_>>(),
        ["missing", "missing", "level", "missing"]
    );
    // They stay in front in every order.
    let down = sorted(&table, VariableColumn::Name, SortDirection::Descending);
    assert_eq!(down[..5], ["two/j", "two/gain", "old", "none/k", "two/j/k"]);

    let remove = r#"{"op": "remove_value", "in": "b.nfvars", "name": "two/gain"}"#;
    apply(&mut workspace, Origin::User, remove).expect("value goes");
    let table = workspace.snapshot().expect("project loads").variables();
    assert_eq!(strays(&table).len(), 3);
}

/// The compiler does not warn about a value whose param can exist.
#[test]
fn a_value_below_an_unknown_graph_is_not_superfluous() {
    let mut files = levels();
    let top = files.get_mut("top.nfgraph").expect("file exists");
    let text = String::from_utf8(top.clone()).expect("file is UTF-8");
    *top = text
        .replace("block solo graph=\"inner\"", "block solo graph=\"none\"")
        .into_bytes();
    let table = table(&files);
    let first = table.get(0).expect("table has rows");
    let Variable::Stray(stray) = first else {
        panic!("value has no param");
    };
    assert_eq!(stray.name.as_str(), "solo/k");
    assert_eq!(stray.reason, StrayReason::Unknown);
}

/// The last file with a value applies, as for the compiler.
#[test]
fn the_last_file_with_a_value_applies() {
    let table = table(&flat_params(["value p10 1\nvalue p1 7\n", "value p10 2\n"]));
    let rows = table.select(&VariableFilter {
        changed_only: true,
        ..VariableFilter::default()
    });
    let rows = rows.into_iter().map(|row| {
        let given = table.get(row).and_then(Variable::given);
        let given = given.expect("row has a value");
        (given.value.to_string(), given.file.as_str())
    });
    let expected = [("2".to_owned(), "b.nfvars"), ("7".to_owned(), "a.nfvars")];
    assert_eq!(rows.collect::<Vec<_>>(), expected);
}

#[test]
fn a_param_has_a_place() {
    let workspace = open(&levels(), flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    let top = Some(ParamPlace::Top { param: "level" });
    assert_eq!(project.param_place("level"), top);
    let inner = ParamPlace::Instance {
        outer: vec![("two", "outer.nfgraph")],
        block: "j",
        param: "k",
    };
    assert_eq!(project.param_place("two/j/k"), Some(inner));
    for name in ["none", "two/none", "none/k", "sum/k", "two"] {
        assert_eq!(project.param_place(name), None, "{name}");
    }
}
