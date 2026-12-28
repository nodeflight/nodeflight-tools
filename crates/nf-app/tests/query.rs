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

//! Answers to queries, for the user and for AI clients.

mod support;

use std::collections::BTreeSet;

use nf_app::query::Query;
use nf_app::{Access, Origin};
use serde::Serialize;
use serde_json::{Value, json};
use support::{Files, Memory, all, flat, labelled, levels, nested, open, open_for_ai, projects};

fn value(answer: &impl Serialize) -> Value {
    serde_json::to_value(answer).expect("answer has a JSON form")
}

/// Asks for one subject, given as the words of the command line.
fn answer(query: &Query<Files>, subject: &[&str]) -> Result<Value, String> {
    let result = match *subject {
        ["project"] => Ok(value(&query.project())),
        ["graph"] => query.graph(None).map(|a| value(&a)),
        ["graph", graph] => query.graph(Some(graph)).map(|a| value(&a)),
        ["block", graph, block] => query.block(graph, block).map(|a| value(&a)),
        ["params"] => Ok(value(&query.params())),
        ["peripherals"] => Ok(value(&query.peripherals())),
        ["catalog"] => query.catalog().map(|a| value(&a)),
        ["module", module] => query.module(module).map(|a| value(&a)),
        ["chip"] => query.chip_resources().map(|a| value(&a)),
        ["chip", instance] => query.chip(instance).map(|a| value(&a)),
        ["diagnostics"] => Ok(value(&query.diagnostics())),
        ["drawing"] => query.drawing(None).map(Value::String),
        ["drawing", graph] => query.drawing(Some(graph)).map(Value::String),
        _ => panic!("{subject:?} is no subject"),
    };
    result.map_err(|error| error.to_string())
}

fn ask(workspace: &Memory, origin: Origin, subject: &[&str]) -> Result<Value, String> {
    let view = workspace.view(origin);
    let query = view.query().map_err(|error| error.to_string())?;
    answer(&query, subject)
}

fn user(workspace: &Memory, subject: &[&str]) -> Value {
    ask(workspace, Origin::User, subject).unwrap_or_else(|error| panic!("{subject:?}: {error}"))
}

fn ai(workspace: &Memory, subject: &[&str]) -> Value {
    ask(workspace, Origin::Ai, subject).unwrap_or_else(|error| panic!("{subject:?}: {error}"))
}

/// Returns the items of a list; an answer leaves an empty one out.
fn list<'a>(answer: &'a Value, key: &str) -> &'a [Value] {
    answer[key].as_array().map_or(&[], Vec::as_slice)
}

fn text(value: &Value) -> String {
    value.as_str().expect("value is a string").to_owned()
}

/// Returns every question that has an answer for the user.
fn subjects(workspace: &Memory) -> Vec<Vec<String>> {
    let mut subjects: Vec<Vec<String>> = Vec::new();
    let mut add = |words: &[&str]| subjects.push(words.iter().map(|w| (*w).to_owned()).collect());
    for subject in [
        "project",
        "graph",
        "params",
        "peripherals",
        "catalog",
        "chip",
        "diagnostics",
        "drawing",
    ] {
        add(&[subject]);
    }
    let project = user(workspace, &["project"]);
    let mut graphs: Vec<String> = Vec::new();
    for path in project["file"].as_object().expect("files are a map").keys() {
        if path.ends_with(".nfgraph") {
            graphs.push(path.clone());
        }
    }
    let libraries = list(&project, "library")
        .iter()
        .flat_map(|l| list(l, "graph"));
    for graph in list(&project, "graph").iter().chain(libraries) {
        graphs.push(text(&graph["name"]));
    }
    for graph in &graphs {
        add(&["graph", graph]);
        add(&["drawing", graph]);
        // Each block has a computation of its own; a few cover each kind.
        let blocks = user(workspace, &["graph", graph]);
        let mut kinds = BTreeSet::new();
        for block in list(&blocks, "block") {
            if kinds.insert(block.get("module").is_some()) {
                add(&["block", graph, &text(&block["name"])]);
            }
        }
    }
    let catalog = user(workspace, &["catalog"]);
    for module in list(&catalog, "module") {
        add(&["module", &text(&module["name"])]);
    }
    for kind in list(&catalog, "peripheral") {
        // The first one stands for those of its type.
        add(&[
            "chip",
            kind["instance"][0].as_str().expect("type has an instance"),
        ]);
    }
    subjects
}

fn answers(workspace: &Memory, origin: Origin, subjects: &[Vec<String>]) -> Vec<String> {
    let view = workspace.view(origin);
    let query = view.query().expect("project is visible");
    let answers = subjects.iter().map(|subject| {
        let words: Vec<&str> = subject.iter().map(String::as_str).collect();
        let answer = match answer(&query, &words) {
            Ok(answer) => answer.to_string(),
            Err(error) => error,
        };
        format!("{}: {answer}", words.join(" "))
    });
    answers.collect()
}

#[test]
fn params_and_values_are_those_of_the_compiler() {
    let mut projects = all();
    // Values with a type of their own, bindings and a value without a param.
    let mut other = levels();
    projects::edit(&mut other, "b.nfvars", "two/j/k\" 7", "two/none\" 7");
    projects.push((flat::NAME, other));
    for (name, files) in projects {
        let workspace = open(&files, name);
        let project = workspace.loaded().expect("project has no errors");
        let values = nf_core::compile::computed(project).values;
        let answer = user(&workspace, &["params"]);
        let found: Vec<_> = list(&answer, "param")
            .iter()
            .map(|p| (text(&p["name"]), p["value"].as_f64()))
            .collect();
        let number = |text: &String| text.parse().ok();
        let expected: Vec<(String, Option<f64>)> = values
            .iter()
            .map(|(name, value)| (name.to_string(), number(value)))
            .collect();
        assert_eq!(found.len(), expected.len(), "{name}");
        for ((name, found), (expected, value)) in found.iter().zip(&expected) {
            assert_eq!(name, expected);
            match (found, value) {
                (Some(found), Some(value)) => assert!((found - value).abs() < 1e-5, "{name}"),
                _ => assert_eq!(found, value, "{name}"),
            }
        }
        assert!(answer.get("unknown").is_none(), "{answer}");
    }
}

#[test]
fn a_value_names_the_file_that_gives_it() {
    let mut files = levels();
    projects::edit(
        &mut files,
        "b.nfvars",
        "value \"two/j/k\"",
        "value \"solo/k\" 3\nvalue \"two/j/k\"",
    );
    let params = user(&open(&files, flat::NAME), &["params"]);
    let find = |name: &str| {
        let params = list(&params, "param").iter();
        params
            .clone()
            .find(|p| p["name"] == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(
        find("one/i/c"),
        &json!({"name": "one/i/c", "type": "float", "quantity": "1", "default": 5.0, "value": 1.5, "in": "a.nfvars"})
    );
    // The last file counts.
    assert_eq!(
        (&find("solo/k")["value"], &find("solo/k")["in"]),
        (&json!(3), &json!("b.nfvars"))
    );
    let level = find("level");
    assert_eq!((&level["value"], level.get("in")), (&json!(2.0), None));
}

/// Adds the fields that make an item of an answer a command.
fn command(item: &Value, op: &str, graph: &str) -> Value {
    let mut command = item.clone();
    let fields = command.as_object_mut().expect("item is an object");
    fields.insert("op".to_owned(), op.into());
    fields.insert("in".to_owned(), graph.into());
    command
}

/// The items of an answer rebuild the graph as they are.
#[test]
fn answers_are_input_of_commands() {
    for (name, mut files) in all().into_iter().chain(labelled()) {
        let project = String::from_utf8_lossy(&files[name]).into_owned();
        let end = project.find("\nai ").map_or(project.len(), |at| at + 1);
        let project = format!(
            "{}\ngraph copy \"copy.nfgraph\"\n{}",
            &project[..end],
            &project[end..]
        );
        files.insert(name.to_owned(), project.into_bytes());
        files.insert(
            "copy.nfgraph".to_owned(),
            b"nodeflight-graph version=1\n".to_vec(),
        );
        let own = user(&open(&files, name), &["project"]);
        let paths = own["file"].as_object().expect("files are a map").keys();
        for path in paths.filter(|path| path.ends_with(".nfgraph") && !path.starts_with("lib/")) {
            let mut workspace = open(&files, name);
            let graph = user(&workspace, &["graph", path]);
            let mut batch = Vec::new();
            for kind in [
                "schedule", "param", "inport", "outport", "label", "block", "note",
            ] {
                let items = list(&graph, kind).iter();
                batch.extend(items.map(|item| command(item, &format!("add_{kind}"), "copy")));
            }
            if batch.is_empty() {
                continue;
            }
            let commands = support::commands(&Value::from(batch).to_string());
            let applied = workspace.apply(Origin::User, "Copy", &commands);
            applied.unwrap_or_else(|error| panic!("{name} {path}: {error}"));
            let copy = user(&workspace, &["graph", "copy"]);
            for kind in [
                "schedule",
                "param",
                "inport",
                "outport",
                "label",
                "reader",
                "block",
                "note",
                "interface",
                "default_size",
            ] {
                assert_eq!(copy.get(kind), graph.get(kind), "{name} {path} {kind}");
            }
        }
    }
}

#[test]
fn peripherals_and_values_are_input_of_commands() {
    let mut workspace = open(&projects::servo_wave(), "servo-wave.nfproj");
    let before = user(&workspace, &["peripherals"]);
    let peripherals = list(&before, "peripheral");
    assert!(
        peripherals.iter().any(|p| p["slot"].is_object()),
        "{before}"
    );
    let mut batch = Vec::new();
    for peripheral in peripherals {
        let name = text(&peripheral["name"]);
        let blocks = list(peripheral, "block");
        assert!(
            !blocks.is_empty() && peripheral["type"].is_string(),
            "{peripheral}"
        );
        batch.push(json!({"op": "rename_peripheral", "name": name, "to": format!("{name}_old")}));
        batch.push(json!({
            "op": "add_peripheral",
            "name": name,
            "instance": peripheral["instance"],
            "slot": peripheral.get("slot").cloned().unwrap_or_else(|| json!({})),
        }));
    }
    let commands = support::commands(&Value::from(batch).to_string());
    workspace
        .apply(Origin::User, "Copy", &commands)
        .expect("answer fits");
    let after = user(&workspace, &["peripherals"]);
    for peripheral in peripherals {
        let mut copies = list(&after, "peripheral").iter();
        let copy = copies
            .find(|p| p["name"] == peripheral["name"])
            .expect("peripheral exists");
        assert_eq!(
            (&copy["instance"], copy.get("slot")),
            (&peripheral["instance"], peripheral.get("slot"))
        );
        // The blocks follow the rename.
        assert_eq!(copy.get("block"), None);
    }

    let mut workspace = open(&levels(), flat::NAME);
    let params = user(&workspace, &["params"]);
    let commands: Vec<_> = list(&params, "param")
        .iter()
        .filter(|param| param.get("in").is_some())
        .map(|p| json!({"op": "set_value", "name": p["name"], "value": p["value"], "in": p["in"]}))
        .collect();
    assert_eq!(commands.len(), 4);
    let commands = support::commands(&Value::from(commands).to_string());
    workspace
        .apply(Origin::User, "Same", &commands)
        .expect("answer fits");
    // The files change in the spelling of the numbers.
    assert_eq!(user(&workspace, &["params"])["param"], params["param"]);
}

#[test]
fn every_instance_has_its_computed_values() {
    let workspace = open(&levels(), flat::NAME);
    let inner = user(&workspace, &["graph", "inner"]);
    assert_eq!(inner["in"], "sub/inner.nfgraph");
    let computed = list(&inner, "computed");
    let names: Vec<_> = computed.iter().map(|i| text(&i["name"])).collect();
    assert_eq!(names, ["one/i", "one/j", "solo", "two/i", "two/j"]);
    assert_eq!(computed[0]["schedule"], json!({"run": "fast"}));
    assert_eq!(
        computed[0]["param"],
        json!({"c": "one/i/c", "k": "one/gain"})
    );
    assert_eq!(computed[0]["rate"], json!({"fast": 1000}));
    assert_eq!(computed[1]["rate"], json!({"slow": 100}));
    // The same places as in the order of the compiler.
    let project = workspace.loaded().expect("project has no errors");
    let places = nf_core::compile::computed(project).places;
    let mut count = 0;
    for path in ["top.nfgraph", "outer", "inner"] {
        for instance in list(&user(&workspace, &["graph", path]), "computed") {
            let schedules = instance["place"].as_object().expect("order is known");
            for (schedule, blocks) in schedules {
                for (block, place) in blocks.as_object().expect("blocks are a map") {
                    let name = match instance.get("name") {
                        Some(name) => format!("{}/{block}", text(name)),
                        None => block.clone(),
                    };
                    let expected = &places[name.as_str()];
                    assert_eq!(expected.schedule.as_str(), schedule);
                    assert_eq!(json!(expected.place), *place);
                    count += 1;
                }
            }
        }
    }
    assert_eq!(count, places.len());
    // One block has its part.
    let block = user(&workspace, &["block", "inner", "s"]);
    assert_eq!(block["reader"], json!({"out": ["g.in", "z"]}));
    let first = &block["computed"][0];
    assert_eq!(
        first["place"]["fast"].as_object().map(serde_json::Map::len),
        Some(1)
    );
    assert_eq!(
        first["place"]["fast"]["s"],
        computed[0]["place"]["fast"]["s"]
    );
    assert_eq!(
        first["quantity"],
        json!({"s.a": "1", "s.b": "1", "s.c": "1"})
    );
    assert_eq!(
        first["transition"],
        json!({"s.a": {"from": "slow", "to": "fast"}})
    );
    // The delay is in the other block of the loop.
    assert_eq!(
        (first.get("delay"), &computed[0]["delay"]),
        (None, &json!(["g.in"]))
    );
}

#[test]
fn a_graph_without_instances_has_an_empty_list() {
    let mut files = levels();
    projects::edit(
        &mut files,
        flat::NAME,
        "graph outer",
        "graph spare \"spare.nfgraph\"\ngraph outer",
    );
    files.insert(
        "spare.nfgraph".to_owned(),
        b"nodeflight-graph version=1\n".to_vec(),
    );
    let spare = user(&open(&files, flat::NAME), &["graph", "spare"]);
    assert_eq!(
        spare,
        json!({
            "in": "spare.nfgraph",
            "interface": {},
            "computed": [],
            "revision": spare["revision"],
        })
    );
}

#[test]
fn unknown_names_are_errors() {
    let workspace = open(&projects::project("bench"), "bench.nfproj");
    for (subject, expected) in [
        (&["graph", "none"][..], "Unknown graph none"),
        (&["graph", "a/b/c"], "Unknown graph a/b/c"),
        (
            &["graph", "variables.nfvars"],
            "Unknown graph variables.nfvars",
        ),
        (&["block", "none", "lp"], "Unknown graph none"),
        (&["block", "system.nfgraph", "none"], "Unknown block none"),
        (&["module", "none"], "Unknown module none"),
        (&["chip", "uart99"], "Unknown instance uart99"),
    ] {
        let error = ask(&workspace, Origin::User, subject);
        assert_eq!(error, Err(format!("[query error]: {expected}")));
    }
}

/// Both answers are the same relation, by resource and by instance.
#[test]
fn the_resources_of_a_chip_have_the_slots_that_accept_them() {
    for (name, files) in all() {
        let workspace = open(&files, name);
        let chip = user(&workspace, &["chip"]);
        let project = user(&workspace, &["project"]);
        assert_eq!(chip["target"], project["catalog"]["target"]);
        let mut found = BTreeSet::new();
        for kind in ["pin", "dma"] {
            for resource in list(&chip, kind) {
                let resource_name = text(&resource["name"]);
                assert!(resource_name.starts_with(kind), "{resource_name}");
                for (instance, slots) in resource["slot"].as_object().expect("slots are a map") {
                    for slot in slots.as_array().expect("slots are a list") {
                        let is_new =
                            found.insert((instance.clone(), text(slot), resource_name.clone()));
                        assert!(is_new, "{instance} {slot} {resource_name}");
                    }
                }
            }
        }
        let mut expected = BTreeSet::new();
        for kind in list(&user(&workspace, &["catalog"]), "peripheral") {
            for instance in list(kind, "instance") {
                let instance = text(instance);
                for slot in list(&user(&workspace, &["chip", &instance]), "slot") {
                    let resources = list(slot, "resource").iter().map(text);
                    let claimed = resources.filter(|resource| !resource.ends_with("_none"));
                    let slot = &slot["name"];
                    expected.extend(claimed.map(|r| (instance.clone(), text(slot), r)));
                }
            }
        }
        assert!(!expected.is_empty());
        assert_eq!(found, expected, "{name}");
    }

    let workspace = open(&projects::project("bench"), "bench.nfproj");
    let chip = user(&workspace, &["chip"]);
    let names: Vec<String> = list(&chip, "pin")
        .iter()
        .map(|p| text(&p["name"]))
        .collect();
    assert_eq!(names[..3], ["pin_a00", "pin_a01", "pin_a02"]);
    let mut pins = list(&chip, "pin").iter();
    let pin = pins.find(|pin| pin["name"] == "pin_a00");
    let slots =
        json!({"gpio_a00": ["pin"], "tim2_ch1": ["pin"], "tim5_ch1": ["pin"], "uart4": ["pin_tx"]});
    assert_eq!(pin.expect("chip has the pin")["slot"], slots);
}

/// The family has the pins, the chip does not.
#[test]
fn a_chip_offers_its_own_members() {
    let mut files = levels();
    let chips = "catalog/hw/fam.nfchip";
    let pins = "with pin a members=2\n    with pin b c";
    projects::edit(&mut files, chips, "with pin a b c", pins);
    let workspace = open(&files, flat::NAME);
    let uart = user(&workspace, &["chip", "uart2"]);
    assert_eq!(uart["slot"][0]["resource"], json!(["pin_none"]));
    assert!(ask(&workspace, Origin::User, &["chip", "gpio_a01"]).is_ok());
    assert_eq!(
        ask(&workspace, Origin::User, &["chip", "gpio_a02"]),
        Err("[query error]: Unknown instance gpio_a02".to_owned())
    );
    let catalog = user(&workspace, &["catalog"]);
    assert!(!catalog.to_string().contains("gpio_a02"));
}

/// A file with an error leaves the others as they are.
#[test]
fn a_project_that_does_not_load_is_answered() {
    let mut files = levels();
    let whole = open(&files, flat::NAME);
    projects::edit(
        &mut files,
        "sub/inner.nfgraph",
        "schedule run",
        "schedul run",
    );
    let workspace = open(&files, flat::NAME);
    assert!(workspace.loaded().is_none());
    assert_eq!(
        ask(&workspace, Origin::User, &["graph", "inner"]),
        Err("[project error]: Cannot read sub/inner.nfgraph, file with errors".to_owned())
    );
    let (outer, expected) = (
        user(&workspace, &["graph", "outer"]),
        user(&whole, &["graph", "outer"]),
    );
    for key in ["schedule", "param", "inport", "outport", "block"] {
        assert_eq!(outer[key], expected[key], "{key}");
    }
    assert_eq!(
        outer["interface"],
        json!({"module": {"show": expected["interface"]["module"]["show"]}})
    );
    assert_eq!(outer.get("computed"), None);
    let params = user(&workspace, &["params"]);
    let names: Vec<_> = list(&params, "param")
        .iter()
        .map(|p| text(&p["name"]))
        .collect();
    assert_eq!(names, ["level", "one/gain"]);
    assert_eq!(
        params["unknown"],
        json!(["one/i", "one/j", "solo", "two/i", "two/j"])
    );
    assert_eq!(user(&workspace, &["catalog"]), user(&whole, &["catalog"]));
    // A batch cannot name a file of the catalog now.
    let mut module = user(&whole, &["module", "clock"]);
    let revision = module.as_object_mut().and_then(|m| m.remove("revision"));
    assert!(revision.is_some_and(|r| r.get("catalog/modules/m.nfmod").is_some()));
    assert_eq!(user(&workspace, &["module", "clock"]), module);
    assert_eq!(
        list(&user(&workspace, &["diagnostics"]), "diagnostic").len(),
        1
    );

    // Files of the libraries and the catalog as well.
    let mut files = projects::project("bench-lib");
    files.remove("catalog/units.nfunits");
    let workspace = open(&files, "bench-lib.nfproj");
    assert!(workspace.loaded().is_none());
    let unknown = Err("[project error]: Unknown catalog".to_owned());
    assert_eq!(ask(&workspace, Origin::User, &["catalog"]), unknown);
    assert_eq!(ask(&workspace, Origin::User, &["module", "add_f"]), unknown);
    let gen_block = user(&workspace, &["block", "system.nfgraph", "gen"]);
    assert_eq!(gen_block["interface"]["in"], "lib/nf-wave/sine_gen.nfgraph");
    assert_eq!(list(&user(&workspace, &["params"]), "param").len(), 4);

    // Without a project file, nothing has a role.
    let mut files = projects::project("bench");
    projects::edit(&mut files, "bench.nfproj", "name bench", "name");
    let workspace = open(&files, "bench.nfproj");
    assert_eq!(
        user(&workspace, &["project"])["file"],
        json!({"bench.nfproj": "edit"})
    );
    assert_eq!(user(&workspace, &["params"]), json!({}));
    assert_eq!(user(&workspace, &["peripherals"]), json!({}));
    assert_eq!(
        ask(&workspace, Origin::User, &["graph"]),
        Err("[project error]: Unknown top graph".to_owned())
    );
}

/// The compiler refuses both, and the walk through the instances ends.
#[test]
fn recursive_and_huge_graphs_have_an_answer() {
    let twice = |next: &str| {
        format!(
            "param p type=bool default=#true\nblock a graph=\"{next}\" {{ at 0 0; }}\nblock b graph=\"{next}\" {{ at 0 0; }}\n"
        )
    };
    let loops = nested::project(&twice("one"), &[("one", &twice("one"))]);
    let answer = user(&open(&loops, flat::NAME), &["params"]);
    assert_eq!(list(&answer, "param").len(), 3);
    assert_eq!(answer["unknown"], json!(["a/a", "a/b", "b/a", "b/b"]));

    let names: Vec<String> = (0..25).map(|index| format!("g{index}")).collect();
    let texts: Vec<String> = (1..25).map(|next| twice(&names[next])).collect();
    let mut graphs: Vec<(&str, &str)> = names
        .iter()
        .map(String::as_str)
        .zip(texts.iter().map(String::as_str))
        .collect();
    graphs.push(("g24", "param p type=bool default=#true\n"));
    let answer = user(
        &open(&nested::project(&twice("g0"), &graphs), flat::NAME),
        &["params"],
    );
    let count = list(&answer, "param").len();
    assert!((1000..10_000).contains(&count), "{count}");
    assert!(!list(&answer, "unknown").is_empty());
}

#[test]
fn a_library_and_a_lock_only_allow_reading() {
    let mut files = projects::project("bench-lib");
    let digest = nf_core::digest::Digest::of(&files["variables.nfvars"]);
    let node = format!(
        "ai default=edit {{ level \"bench.nfhw\" read; lock \"variables.nfvars\" sha256=\"{digest}\"; }}"
    );
    let access = |workspace: &Memory, origin| {
        let project = ask(workspace, origin, &["project"]).expect("project is visible");
        let files = project["file"]
            .as_object()
            .expect("files are a map")
            .clone();
        let editable = files.into_iter().filter(|(_, access)| access == "edit");
        editable.map(|(path, _)| path).collect::<Vec<_>>()
    };
    let mut workspace = open_for_ai(&files, "bench-lib.nfproj", &node);
    assert_eq!(
        access(&workspace, Origin::Ai),
        ["bench-lib.nfproj", "system.nfgraph"]
    );
    let own = [
        "bench-lib.nfproj",
        "bench.nfhw",
        "system.nfgraph",
        "variables.nfvars",
    ];
    assert_eq!(access(&workspace, Origin::User), own);
    workspace.set_ai_consent(Access::Read);
    assert_eq!(access(&workspace, Origin::Ai), Vec::<String>::new());

    // A graph of the library that the project lists itself stays one.
    projects::edit(
        &mut files,
        "bench-lib.nfproj",
        "\nlibrary wave",
        "\ngraph own \"lib/nf-wave/sine_gen.nfgraph\"\nlibrary wave",
    );
    assert_eq!(access(&open(&files, "bench-lib.nfproj"), Origin::User), own);
}

#[test]
fn a_project_shows_the_access_of_ai_clients() {
    let name = "bench-lib.nfproj";
    let mut files = projects::project("bench-lib");
    let digest = nf_core::digest::Digest::of(&files["variables.nfvars"]).to_string();
    let node = format!(
        "ai default=edit {{ level \"bench.nfhw\" off; level \"lib\" edit; lock \"variables.nfvars\" sha256=\"{digest}\"; }}"
    );
    files.insert(name.to_owned(), {
        let workspace = open_for_ai(&files, name, "");
        let project = support::text(&workspace, name);
        format!("{project}{node}\n").into_bytes()
    });
    // `variables.nfvars` has an invalid lock beside the level `edit`, and is still locked.
    let mut workspace = open(&files, name);
    let ai = json!({
        "default": "edit",
        "level": [{"path": "bench.nfhw", "access": "off"}, {"path": "lib", "access": "edit"}],
        "lock": [{"path": "variables.nfvars", "sha256": digest}],
        "file": {
            "bench-lib.nfproj": "edit",
            "bench.nfhw": "off",
            "lib/nf-wave/lowpass1.nfgraph": "read",
            "lib/nf-wave/sine_gen.nfgraph": "read",
            "lib/nf-wave/wave.nflib": "read",
            "system.nfgraph": "edit",
            "variables.nfvars": "read",
        },
    });
    assert_eq!(user(&workspace, &["project"])["ai"], ai);
    // The consent limits `file` of the answer, and is no part of the project.
    workspace.set_ai_consent(Access::Read);
    let answer = self::ai(&workspace, &["project"]);
    assert_eq!(answer["file"]["system.nfgraph"], "read");
    let mut expected = ai;
    let files = expected["file"].as_object_mut();
    files.expect("files are a map").remove("bench.nfhw");
    assert_eq!(answer["ai"], expected);

    let without = open(&projects::project("bench"), "bench.nfproj");
    assert_eq!(user(&without, &["project"]).get("ai"), None);
}

#[test]
fn a_project_shows_the_firmware_build_of_the_catalog() {
    let files = projects::project("bench");
    let index = String::from_utf8_lossy(&files["catalog/catalog.nfcat"]).into_owned();
    let value = |key: &str| {
        let (_, rest) = index
            .split_once(&format!("{key}=\""))
            .expect("index has the key");
        rest.split('"').next().expect("value has an end").to_owned()
    };
    let project = user(&open(&files, "bench.nfproj"), &["project"]);
    let build = json!({"commit": value("commit"), "build-id": value("build-id")});
    assert_eq!(project["catalog"]["firmware"], build);
}

#[test]
fn an_ai_client_needs_access() {
    let off = "[access error]: Cannot access project, access off";
    let mut workspace = open(&levels(), flat::NAME);
    workspace.set_ai_consent(Access::Edit);
    assert_eq!(
        ask(&workspace, Origin::Ai, &["project"]),
        Err(off.to_owned())
    );
    let mut workspace = open_for_ai(&levels(), flat::NAME, "ai default=read");
    assert!(ask(&workspace, Origin::Ai, &["project"]).is_ok());
    workspace.set_ai_consent(Access::Off);
    assert_eq!(
        ask(&workspace, Origin::Ai, &["diagnostics"]),
        Err(off.to_owned())
    );
}

/// Without a hidden file, an AI client gets what the user gets.
#[test]
fn an_ai_client_that_may_read_everything_gets_everything() {
    for (name, files) in all() {
        let workspace = open_for_ai(&files, name, "ai default=edit");
        let subjects = subjects(&workspace);
        assert_eq!(
            answers(&workspace, Origin::Ai, &subjects),
            answers(&workspace, Origin::User, &subjects)
        );
    }
}

#[test]
fn a_hidden_graph_is_unknown() {
    let workspace = open_for_ai(
        &levels(),
        flat::NAME,
        "ai default=edit { level \"sub\" off; }",
    );
    for graph in ["inner", "sub/inner.nfgraph"] {
        let error = ask(&workspace, Origin::Ai, &["graph", graph]);
        assert_eq!(error, Err(format!("[query error]: Unknown graph {graph}")));
    }
    let outer = ai(&workspace, &["graph", "outer"]);
    assert_eq!(
        outer["block"],
        user(&workspace, &["graph", "outer"])["block"]
    );
    assert_eq!(outer["interface"].get("graph"), None);
    assert_eq!(outer.get("computed"), None);
    let block = ai(&workspace, &["block", "outer", "i"]);
    assert_eq!(
        (block.get("interface"), block.get("computed")),
        (None, None)
    );
    let drawing = text(&ai(&workspace, &["drawing", "outer"]));
    assert!(drawing.contains("unknown graph inner"), "{drawing}");
    let drawn = text(&user(&workspace, &["drawing", "outer"]));
    assert!(drawn.contains("graph inner, schedule a"), "{drawn}");
    // The marks of the top graph depend on every graph below it.
    let mark = "to slow at";
    let top = |origin| text(&ask(&workspace, origin, &["drawing"]).expect("graph is drawn"));
    assert!(top(Origin::User).contains(mark), "{}", top(Origin::User));
    assert!(!top(Origin::Ai).contains(mark), "{}", top(Origin::Ai));
    let params = ai(&workspace, &["params"]);
    assert_eq!(list(&params, "param").len(), 2);
    assert_eq!(
        params["unknown"],
        json!(["one/i", "one/j", "solo", "two/i", "two/j"])
    );
    assert_eq!(ai(&workspace, &["diagnostics"])["complete"], json!(false));
    let project = ai(&workspace, &["project"]);
    assert_eq!(project["file"].get("sub/inner.nfgraph"), None);
    // The project file, which is visible, names it.
    assert_eq!(
        project["graph"][0],
        json!({"name": "inner", "path": "sub/inner.nfgraph"})
    );
}

#[test]
fn a_hidden_variables_file_hides_the_values_that_it_can_change() {
    let value = |level: &str| {
        let ai_node = format!("ai default=edit {{ level \"{level}\" off; }}");
        let workspace = open_for_ai(&levels(), flat::NAME, &ai_node);
        let graph = ai(&workspace, &["graph"]);
        assert_eq!(graph["computed"], user(&workspace, &["graph"])["computed"]);
        let params = ai(&workspace, &["params"]);
        let params = list(&params, "param").iter();
        let known = params.filter(|param| param.get("value").is_some());
        known.map(|param| text(&param["name"])).collect::<Vec<_>>()
    };
    // The last file can replace every value.
    assert_eq!(value("b.nfvars"), Vec::<String>::new());
    // The values of the last file apply, whatever the first one has.
    assert_eq!(value("a.nfvars"), ["two/j/k"]);
}

#[test]
fn a_hidden_project_file_leaves_the_paths() {
    let workspace = open_for_ai(
        &levels(),
        flat::NAME,
        &format!("ai default=edit {{ level \"{}\" off; }}", flat::NAME),
    );
    let project = ai(&workspace, &["project"]);
    assert_eq!(
        project.as_object().map(serde_json::Map::len),
        Some(1),
        "{project}"
    );
    assert_eq!(project["file"]["outer.nfgraph"], "edit");
    let outer = ai(&workspace, &["graph", "outer.nfgraph"]);
    // The project file tells what a name stands for, and where the catalog is.
    assert_eq!(outer["interface"], json!({}));
    assert_eq!(
        ask(&workspace, Origin::Ai, &["graph", "outer"]),
        Err("[query error]: Unknown graph outer".to_owned())
    );
    assert_eq!(ai(&workspace, &["params"]), json!({}));
}

/// Returns another valid content of a file, which changes what the user sees.
fn variant(path: &str, text: &str) -> Option<String> {
    let suffix = path.rsplit('.').next()?;
    let header = text.lines().find(|line| line.starts_with("nodeflight-"));
    Some(match suffix {
        "nfgraph" => format!(
            "{}\ndoc \"secret\"\nparam secret type=bool default=#true\n",
            header?
        ),
        "nfvars" => format!("{}\nvalue secret 1\n", header?),
        "nfhw" => format!("{}\nperipheral secret instance=tim2_ch1\n", header?),
        "nfproj" => text.replacen("\nname ", "\nname secret_", 1),
        "nflib" => text.replacen("version \"0.1.0\"", "version \"0.1.7\"", 1),
        "nfmod" => text.replacen("\nmodule ", "\nmodule secret_", 1),
        "nfunits" => text.replacen("symbol=\"", "symbol=\"secret", 1),
        "nfperiph" => text.replacen("doc \"", "doc \"Secret. ", 1),
        "nfcat" => text.replacen("deployment ", "deployment secret-", 1),
        _ if path.ends_with("int/defaults.nfnet") => text.replacen(
            "end defaults",
            "per secret tim3_ch1 pin_none dma_none\nend defaults",
            1,
        ),
        _ => return None,
    })
}

/// Hides each file in turn. Neither another content nor, where the project
/// does not load, its absence changes an answer for an AI client.
#[test]
fn answers_do_not_depend_on_hidden_files() {
    let mut suffixes = BTreeSet::new();
    for (name, files) in all() {
        let subjects = subjects(&open(&files, name));
        for (path, bytes) in &files {
            let Ok(content) = std::str::from_utf8(bytes) else {
                continue;
            };
            let node = format!("ai default=edit {{ level \"{path}\" off; }}");
            let open_with = |content: Option<&str>| {
                let mut files: Files = files.clone();
                match content {
                    Some(content) => files.insert(path.clone(), content.into()),
                    None => files.remove(path),
                };
                open_for_ai(&files, name, &node)
            };
            let ai = |workspace: &Memory| answers(workspace, Origin::Ai, &subjects);
            let user = |workspace: &Memory| answers(workspace, Origin::User, &subjects);
            let compare = |found: &[String], expected: &[String], reason: &str| {
                for (found, expected) in found.iter().zip(expected) {
                    assert_eq!(found, expected, "{name}: {path} {reason}");
                }
            };
            // The project file has the access itself.
            if path != name {
                let broken = open_with(Some("nodeflight-secret version=1\n"));
                let missing = open_with(None);
                // Some files of a catalog are optional.
                if missing.loaded().is_none() {
                    compare(&ai(&broken), &ai(&missing), "missing");
                }
            }
            if let Some(other) = variant(path, content) {
                let before = open_with(Some(content));
                let after = open_with(Some(&other));
                let is_loaded = before.loaded().is_some() && after.loaded().is_some();
                assert!(is_loaded, "{name}: {path}\n{other}");
                let found = ai(&after);
                compare(&found, &ai(&before), "changed");
                assert!(
                    !found
                        .iter()
                        .any(|answer| answer.to_lowercase().contains("secret"))
                );
                assert_ne!(user(&before), user(&after), "{name}: {path}");
                suffixes.extend(path.rsplit('.').next().map(str::to_owned));
            }
        }
    }
    let expected = [
        "nfcat", "nfgraph", "nfhw", "nflib", "nfmod", "nfnet", "nfperiph", "nfproj", "nfunits",
        "nfvars",
    ];
    assert!(suffixes.iter().eq(expected), "{suffixes:?}");
}

/// The directories of a library and of the modules are read as a whole.
#[test]
fn a_hidden_file_does_not_show_in_a_listing() {
    let files = projects::project("bench-lib");
    let name = "bench-lib.nfproj";
    for (path, subject) in [
        ("lib/nf-wave/other.nflib", ["project"]),
        ("catalog/modules/other.nfmod", ["catalog"]),
    ] {
        let node = format!("ai default=edit {{ level \"{path}\" off; }}");
        let mut with = files.clone();
        with.insert(path.to_owned(), b"none\n".to_vec());
        let (with, without) = (
            open_for_ai(&with, name, &node),
            open_for_ai(&files, name, &node),
        );
        assert_eq!(ai(&with, &subject), ai(&without, &subject), "{path}");
        assert_ne!(
            ask(&with, Origin::User, &subject),
            ask(&without, Origin::User, &subject)
        );
    }
}

/// The project has the library, so the reference alone does not tell.
#[test]
fn a_library_uses_the_libraries_that_it_lists() {
    let mut files = projects::project("bench-lib");
    let own = "library wave path=";
    projects::edit(
        &mut files,
        "bench-lib.nfproj",
        own,
        &format!("library extra path=\"lib/extra\" version=\"0.1\"\n{own}"),
    );
    let library = "nodeflight-library version=1\nname extra\nversion \"0.1.0\"\nlibrary wave version=\"0.1\"\ngraph g \"g.nfgraph\"\n";
    let graph = "nodeflight-graph version=1\nschedule loop\nblock a graph=\"wave/sine_gen\" { at 0 0; arg loop=loop; }\n";
    files.insert("lib/extra/extra.nflib".to_owned(), library.into());
    files.insert("lib/extra/g.nfgraph".to_owned(), graph.into());
    let interface = |files: &Files| {
        let answer = user(&open(files, "bench-lib.nfproj"), &["graph", "extra/g"]);
        answer["interface"]
            .get("graph")
            .map(|graphs| graphs["wave/sine_gen"]["output"].clone())
    };
    assert_eq!(interface(&files), Some(json!(["out"])));
    projects::edit(
        &mut files,
        "lib/extra/extra.nflib",
        "library wave version=\"0.1\"\n",
        "",
    );
    assert_eq!(interface(&files), None);
}

#[test]
fn the_hardware_file_replaces_peripherals_of_the_board() {
    let mut files = projects::project("bench");
    let defaults = "catalog/int/defaults.nfnet";
    projects::edit(
        &mut files,
        defaults,
        "end defaults",
        "per bench_tim tim3_ch1 pin_none dma_none\nper led gpio_b00\nend defaults",
    );
    let found = user(&open(&files, "bench.nfproj"), &["peripherals"]);
    assert_eq!(
        found["board"],
        json!([{"name": "led", "instance": "gpio_b00", "type": "gpio"}])
    );
    let own = json!([{"name": "bench_tim", "instance": "tim4_ch1", "type": "pwm", "block": ["fast_src"]}]);
    assert_eq!(found["peripheral"], own);
}

#[test]
fn resources_in_use_have_their_blocks() {
    let mut files = projects::servo_wave();
    let found = user(&open(&files, "servo-wave.nfproj"), &["peripherals"]);
    let find = |found: &Value, name: &str| {
        let resources = list(&found["computed"], "resource").iter();
        resources
            .filter(|r| r["name"] == name)
            .cloned()
            .collect::<Vec<_>>()
    };
    let device = json!({"name": "pin_d02", "peripheral": "sdcard_cs", "slot": "pin"});
    assert_eq!(find(&found, "pin_d02"), [device]);
    let own = find(&found, "pin_a00");
    assert_eq!((&own[0]["peripheral"], own.len()), (&json!("pwm1"), 1));
    assert!(own[0]["block"].is_array());

    projects::edit(
        &mut files,
        "servo-wave.nfhw",
        "tim3_ch3 pin=pin_b00",
        "tim2_ch1 pin=pin_a00",
    );
    let found = user(&open(&files, "servo-wave.nfproj"), &["peripherals"]);
    assert_eq!(find(&found, "pin_a00").len(), 2);
}

/// The size of a symbol counts, whatever the file has.
#[test]
fn a_block_with_a_symbol_has_the_size_of_the_symbol() {
    let mut files = projects::project("bench");
    let graph = String::from_utf8_lossy(&files["system.nfgraph"]).into_owned();
    let sized = graph
        .replace("module=sub_f {\n", "module=sub_f {\n    size 120 60\n")
        .replace(
            "module=time_diff_f {\n",
            "module=time_diff_f {\n    size 90 60\n",
        );
    files.insert("system.nfgraph".to_owned(), sized.into_bytes());
    let answer = user(&open(&files, "bench.nfproj"), &["graph", "system.nfgraph"]);
    let sizes = &answer["default_size"];
    assert_eq!(sizes["lp_err"], json!([40, 40]));
    // One of its inputs reads a param.
    assert_eq!(sizes["gen_amp_m"], json!([80, 40]));
    assert_eq!(sizes.get("tf"), None);
    let mut blocks = list(&answer, "block").iter();
    let block = blocks.find(|block| block["name"] == "lp_err");
    assert_eq!(
        block.expect("graph has the block")["size"],
        json!([120, 60])
    );
}
