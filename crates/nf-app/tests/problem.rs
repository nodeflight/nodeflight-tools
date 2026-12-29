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

//! Items that the findings of the compiler are about.

mod support;

use std::collections::BTreeSet;

use nf_app::{GraphItem, Problem, Site};
use nf_core::diagnostic::{Detail, Severity};
use nf_kdl::{LineIndex, Node};
use support::common::arming;
use support::{Files, flat, nested, projects};

const TOP: &str = "top.nfgraph";

fn problems(files: &Files) -> Vec<Problem> {
    let workspace = support::open(files, flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    project.analyse().problems
}

/// Returns the headline and the item of each finding.
fn sites(problems: &[Problem]) -> Vec<(String, String)> {
    let sites = problems.iter().map(|problem| {
        let site = match &problem.site {
            Ok(Site::Graph { graph, item }) => format!("{graph} {}", described(item)),
            Ok(Site::Peripheral(tag)) => format!("peripheral {tag}"),
            Ok(Site::Value(param)) => format!("value {param}"),
            Err(reason) => format!("{reason:?}"),
        };
        (problem.diagnostic.headline.clone(), site)
    });
    sites.collect()
}

fn described(item: &GraphItem) -> String {
    match item {
        GraphItem::Graph => "graph".to_owned(),
        GraphItem::Schedule(name) => format!("schedule {name}"),
        GraphItem::Param(name) => format!("param {name}"),
        GraphItem::Inport(name) => format!("inport {name}"),
        GraphItem::Outport(name) => format!("outport {name}"),
        GraphItem::Label(name) => format!("label {name}"),
        GraphItem::Tag { label, tag } => format!("tag {tag} of {label}"),
        GraphItem::Block(name) => format!("block {name}"),
        GraphItem::Input { block, input } => format!("input {input} of {block}"),
        GraphItem::Note { text, .. } => format!("note {text}"),
    }
}

#[track_caller]
fn assert_sites(files: &Files, expected: &[(&str, &str)]) {
    let found = sites(&problems(files));
    let found: Vec<(&str, &str)> = found.iter().map(|(a, b)| (&**a, &**b)).collect();
    assert_eq!(found, expected);
}

fn argument(node: &Node) -> String {
    let first = node.args().next().expect("node has a name");
    let name = first.value.as_text().expect("name is a text");
    name.into_owned()
}

/// Returns the item of a graph file at an offset by the tree of its text: the node of the
/// graph that contains it, and the input in a block.
fn item_at(text: &str, offset: usize) -> String {
    fn around(nodes: &[Node], offset: usize) -> Option<&Node> {
        let mut nodes = nodes.iter();
        nodes.find(|node| {
            let span = node.span().expect("node has a place");
            (span.start..span.end).contains(&offset)
        })
    }
    let document = nf_kdl::parse(text).into_result().expect("text is valid");
    let node = around(document.nodes(), offset).expect("a node is there");
    let kind = node.name().value.as_str();
    if kind.starts_with("nodeflight-") {
        return "graph".to_owned();
    }
    let name = argument(node);
    let child = around(node.children(), offset);
    match child.map(|child| (child.name().value.as_str(), child)) {
        Some((inner @ ("input" | "tag"), child)) => {
            format!("{inner} {} of {name}", argument(child))
        }
        _ => format!("{kind} {name}"),
    }
}

/// Every name and value of the graphs is replaced in turn. Each finding leads to the item
/// whose node has its position.
#[test]
fn a_finding_leads_to_the_node_at_its_position() {
    // The catalogs of the examples take most of the time.
    let mut projects = support::all();
    projects.extend(support::labelled());
    projects.retain(|(name, _)| *name == flat::NAME);
    let mut kinds = BTreeSet::new();
    let mut count = 0;
    for (name, files) in projects {
        let graphs = files.keys().filter(|path| path.ends_with(".nfgraph"));
        for path in graphs {
            let text = String::from_utf8(files[path].clone()).expect("file is UTF-8");
            let is_word = |c: char| c.is_ascii_alphanumeric() || "_./".contains(c);
            let mut start = 0;
            for word in text.split_inclusive(|c| !is_word(c)) {
                let at = start;
                start += word.len();
                let word = word.trim_end_matches(|c| !is_word(c));
                if word.is_empty() || !text[..at].ends_with(['=', ' ', '"']) {
                    continue;
                }
                let new = if word.starts_with(|c: char| c.is_ascii_digit()) {
                    "77"
                } else {
                    "zz"
                };
                let changed = format!("{}{new}{}", &text[..at], &text[at + word.len()..]);
                let mut files = files.clone();
                files.insert(path.clone(), changed.clone().into_bytes());
                let workspace = support::open(&files, name);
                let Some(project) = workspace.snapshot() else {
                    continue;
                };
                for problem in project.analyse().problems {
                    let found = &problem.diagnostic;
                    let Some(bytes) = files
                        .get(&found.path)
                        .filter(|_| found.path.ends_with(".nfgraph"))
                    else {
                        continue;
                    };
                    let text = std::str::from_utf8(bytes).expect("file is UTF-8");
                    let offset = LineIndex::new(bytes).offset(found.position);
                    let expected = item_at(text, offset);
                    let Ok(Site::Graph { graph, item }) = &problem.site else {
                        panic!("{found}: {:?}, expected {expected}", problem.site);
                    };
                    assert_eq!((graph, described(item)), (&found.path, expected), "{found}");
                    kinds.insert(described(item).split(' ').next().map(str::to_owned));
                    count += 1;
                }
            }
        }
    }
    let kinds: Vec<String> = kinds.into_iter().flatten().collect();
    for kind in ["block", "input", "label", "outport", "param"] {
        assert!(
            kinds.iter().any(|found| found == kind),
            "{kind} in {kinds:?}"
        );
    }
    assert!(count > 1000, "{count} findings");
}

/// An error about both ends of a wire counts for each outport that the value comes through.
#[test]
fn an_error_marks_the_ends_of_wires() {
    let inner = "outport x from=\"l.a\" { at 0 0; }\noutport y from=\"e.high\" { at 0 0; }
label l from=\"e.high\" { at 0 0; tag a { at 0 0; }; }
block e module=every { at 0 0; arg count=3; }
";
    let outer = "outport x from=\"i.x\" { at 0 0; }\nblock i graph=inner { at 0 0; }\n";
    let top = "block o graph=outer { at 0 0; }
block w module=wait { at 0 0; arg s=fast; input t from=\"o.x\"; }
block v module=wait { at 0 0; arg s=fast; input t from=\"o.none\"; }
";
    let files = nested::project(top, &[("inner", inner), ("outer", outer)]);
    let workspace = support::open(&files, flat::NAME);
    let faults = workspace
        .snapshot()
        .expect("project loads")
        .analyse()
        .faults;
    let ends = |path: &str| {
        let ends = faults.ends(path).iter();
        let ends = ends.map(|(item, fault)| (described(item), fault.text()));
        ends.collect::<Vec<_>>()
    };
    let error = "error: Expected float for t, found bool of o.x";
    let own = |item: &str, text: &str| (item.to_owned(), text.to_owned());
    let found = ends(TOP);
    assert_eq!(found[0], own("input t of w", error));
    assert_eq!((found.len(), &*found[1].0), (2, "input t of v"));
    let error = format!("{error}, in {TOP}");
    assert_eq!(ends("outer.nfgraph"), [own("outport x", &error)]);
    assert_eq!(ends("inner.nfgraph"), [own("outport x", &error)]);
}

#[test]
fn findings_of_the_other_files_have_items() {
    let files = flat::edited(&[
        ("flat.nfhw", "uart2", "uart99"),
        (
            "a.nfvars",
            "version=1",
            "version=1\nvalue level 99\nvalue none 1",
        ),
        (
            flat::NAME,
            "variables \"b",
            "library x path=\"y\" version=\"1\"\nvariables \"b",
        ),
    ]);
    // The library is missing, so the project does not load.
    let workspace = support::open(&files, flat::NAME);
    let found = sites(&workspace.load_problems(None));
    assert!(
        !found.is_empty() && found.iter().all(|(_, site)| site == "Text"),
        "{found:?}"
    );

    let files = flat::edited(&[
        ("flat.nfhw", "uart2", "uart99"),
        (
            "a.nfvars",
            "version=1",
            "version=1\nvalue level 99\nvalue none 1",
        ),
        (
            flat::NAME,
            "dir=\"/ext/nf\"",
            "dir=\"/ext/nf\" { stage one; stage two { include none; }; }",
        ),
    ]);
    assert_sites(
        &files,
        &[
            ("Invalid value 99 of level, range 0 to 10", "value level"),
            ("Unknown instance uart99", "peripheral ser"),
            ("Unknown block none", "Item"),
            ("Unknown parameter none", "Param"),
        ],
    );
}

#[test]
fn the_errors_come_first() {
    let files = nested::project(
        "block a module=show { at 0 0; arg s=fast; input in from=\"b.out\"; }
block b module=sum { at 0 0; arg s=fast; input a from=\"none.x\"; show zz; }\n",
        &[],
    );
    let found = problems(&files);
    let severities: Vec<Severity> = found.iter().map(|p| p.diagnostic.severity).collect();
    assert!(severities.is_sorted(), "{found:?}");
    assert_eq!(severities.first(), Some(&Severity::Error));
    assert_eq!(severities.last(), Some(&Severity::Info));
}

#[test]
fn a_read_of_a_later_stage_has_a_detail() {
    let nested = nested::Nested {
        lists: "",
        stages: "stage one; stage two { include b; }",
        top: "schedule fast priority=2
block clock module=clock { at 0 0; arg s=fast f=1000; }
block a module=show { at 0 0; arg s=fast; input in from=\"b.t\"; }
block b module=elapsed { at 0 0; arg s=fast; }\n",
        files: &[],
    };
    let found = problems(&nested.files());
    let headline = "Invalid read of b.t in stage one, defined in later stage two";
    assert_eq!(
        sites(&found),
        [(headline.to_owned(), "top.nfgraph input in of a".to_owned())]
    );
    assert_eq!(found[0].diagnostic.detail, Detail::LaterStage);
}

#[test]
fn a_schedule_and_a_graph_have_findings() {
    let files = nested::project(
        "schedule idle priority=3\nblock a graph=\"loop\" { at 0 0; }\n",
        &[("loop", "block b graph=\"loop\" { at 0 0; }\n")],
    );
    let found = sites(&problems(&files));
    let missing = "Missing source of schedule idle".to_owned();
    assert!(
        found.contains(&(missing, "top.nfgraph schedule idle".to_owned())),
        "{found:?}"
    );
    let is_inner = |site: &str| site == "loop.nfgraph block b";
    assert!(found.iter().any(|(_, site)| is_inner(site)), "{found:?}");
}

/// The graph `inner` has an error in one block. Every instance on the way there has it too.
#[test]
fn a_fault_shows_in_every_instance() {
    let mut files = support::levels();
    projects::edit(
        &mut files,
        "sub/inner.nfgraph",
        "from=\"s.out\"; input k",
        "from=\"s.no\"; input k",
    );
    projects::edit(
        &mut files,
        TOP,
        "block view module=show",
        "block view module=no",
    );
    projects::edit(&mut files, "a.nfvars", "\"solo/k\" 1", "\"solo/k\" 99");
    let workspace = support::open(&files, flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    let analysis = project.analyse();
    let faults = |graph: &str| {
        let (_, content) = project.graph(graph).expect("graph exists");
        let names = content.blocks.iter().map(|block| block.name.value.as_str());
        let faults = names.filter_map(|name| Some((name, analysis.faults.of(graph, name)?)));
        let faults = faults.map(|(name, fault)| (name, fault.text()));
        faults.collect::<Vec<_>>()
    };
    let inner = "Unknown source s.no";
    let own = format!("error: {inner}");
    let inside = format!("error: {inner}, in sub/inner.nfgraph");
    assert_eq!(faults("sub/inner.nfgraph"), [("g", own)]);
    assert_eq!(
        faults("outer.nfgraph"),
        [("i", inside.clone()), ("j", inside.clone())]
    );
    assert_eq!(
        faults(TOP),
        [
            ("one", inside.clone()),
            (
                "solo",
                format!("error: Invalid value 99 of solo/k, range 0 to 10\n{inside}")
            ),
            ("two", inside),
            ("view", "error: Unknown module no".to_owned()),
        ]
    );
    // An instance of the graph is no block of the file, so the value is not of all.
    let site = |problem: &&Problem| matches!(&problem.site, Ok(Site::Value(_)));
    assert_eq!(analysis.problems.iter().filter(site).count(), 1);
}

#[test]
fn an_info_is_no_fault() {
    let mut files = flat::files();
    projects::edit(&mut files, TOP, "arg count=3;", "arg count=3; show zz;");
    let workspace = support::open(&files, flat::NAME);
    let analysis = workspace.snapshot().expect("project loads").analyse();
    let [problem] = analysis.problems.as_slice() else {
        panic!("{:?}", analysis.problems);
    };
    assert_eq!(problem.diagnostic.severity, Severity::Info);
    assert!(problem.site.is_ok() && analysis.faults.of(TOP, "const").is_none());
}

#[test]
fn a_block_has_the_faults_of_its_peripheral() {
    let files = flat::edited(&[("flat.nfhw", "pin_a02", "pin_a99")]);
    let workspace = support::open(&files, flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    let analysis = project.analyse();
    let fault = analysis.faults.of(TOP, "port").expect("block has a fault");
    assert_eq!(fault.severity(), Severity::Error);
    assert_eq!(project.peripheral_users("ser"), ["port"]);
}

#[test]
fn a_long_list_of_faults_ends_with_a_number() {
    let shown: Vec<String> = (0..12).map(|i| format!("input i{i} param=no")).collect();
    let block = format!(
        "block a module=show {{ at 0 0; arg s=fast; {}; }}\n",
        shown.join("; ")
    );
    let workspace = support::open(&nested::project(&block, &[]), flat::NAME);
    let analysis = workspace.snapshot().expect("project loads").analyse();
    let text = analysis
        .faults
        .of(TOP, "a")
        .expect("block has a fault")
        .text();
    assert_eq!(text.lines().count(), 9, "{text}");
    assert!(
        text.lines()
            .last()
            .is_some_and(|line| line.starts_with("and ") && line.ends_with(" more"))
    );
}

/// The sign of a dangerous block tells the warning of its module, also at an instance.
#[test]
fn a_warning_of_a_module_is_no_fault() {
    for (argument, has_fault) in [("", false), (" zz=1", true)] {
        let inner =
            format!("block p module=arming_always {{ at 0 0; arg schedule=fast{argument}; }}\n");
        let mut files = nested::project(
            &format!("{inner}block i graph=\"part\" {{ at 0 0; arg fast=fast; }}\n"),
            &[("part", &format!("schedule fast\n{inner}"))],
        );
        files.insert(arming::PATH.to_owned(), arming::MODULES.into());
        let workspace = support::open(&files, flat::NAME);
        let analysis = workspace.snapshot().expect("project loads").analyse();
        let is_warning = |p: &&Problem| p.diagnostic.detail == Detail::ModuleWarning;
        let mut warnings = analysis.problems.iter().filter(is_warning);
        assert!(warnings.clone().count() == 2 && warnings.all(|p| p.site.is_ok()));
        for (graph, block) in [(TOP, "p"), (TOP, "i"), ("part.nfgraph", "p")] {
            let fault = analysis.faults.of(graph, block);
            let text = fault.map(nf_app::Fault::text).unwrap_or_default();
            assert_eq!(text.contains("Unknown argument zz"), has_fault, "{text}");
            assert_eq!(fault.is_some(), has_fault, "{text}");
            assert!(!text.contains("warning: "), "{text}");
        }
    }
}
