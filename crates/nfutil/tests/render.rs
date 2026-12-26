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

//! `nfutil render`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{export_board, fixtures, run, scratch, text};

/// Copies an example project with its library and a catalog.
fn project(test: &str, example: &str) -> PathBuf {
    let root = scratch(test);
    let copy = |from: &str, to: &str| {
        let to = root.join(to);
        fs::create_dir_all(&to).expect("directory is writable");
        for entry in fs::read_dir(fixtures().join(from)).expect("directory is readable") {
            let entry = entry.expect("entry is readable");
            if entry.path().is_file() {
                fs::copy(entry.path(), to.join(entry.file_name())).expect("fixture is copied");
            }
        }
    };
    copy(&format!("examples/{example}"), "");
    copy("examples/nf-wave", "lib/nf-wave");
    let (deployment, target) = match example {
        "servo-wave" => ("nucleo-f722ze", "stm32f722xe"),
        _ => ("nucleo-f746zg", "stm32f746xg"),
    };
    export_board(&root.join("catalog"), deployment, target);
    root
}

/// Draws and expects success. Returns the document.
fn draw(arguments: &[&str]) -> String {
    let (code, out, err) = run(&[&["render"], arguments].concat(), "");
    assert_eq!((code, err.as_str()), (Some(0), ""), "{arguments:?}");
    assert!(
        out.starts_with("<svg ") && out.ends_with("</svg>\n"),
        "{out}"
    );
    out
}

fn count(svg: &str, title: &str) -> usize {
    svg.matches(&format!("<title>{title}</title>")).count()
}

/// Replaces text in a file of a project.
fn edit(path: &Path, from: &str, to: &str) {
    let old = fs::read_to_string(path).expect("file is readable");
    assert!(old.contains(from), "{from}");
    fs::write(path, old.replacen(from, to, 1)).expect("file is written");
}

#[test]
fn a_project_draws_its_top_graph_with_computed_marks() {
    let root = project("render-top", "bench");
    let svg = draw(&[text(&root.join("bench.nfproj"))]);
    for (title, expected) in [
        ("lp_err: module sub_f, schedule fast", 1),
        ("value of the previous run", 1),
        ("from slow at 100 Hz to fast at 1000 Hz", 1),
        ("from fast at 1000 Hz to slow at 100 Hz", 1),
    ] {
        assert_eq!(count(&svg, title), expected, "{title}\n{svg}");
    }
    assert!(svg.contains(">fast, 1000 Hz</text>") && svg.contains(">slow, 100 Hz</text>"));
    assert!(svg.contains(">in_2 = lp_gain</text>"));
    assert!(svg.contains(">Low-pass: lp = int(lp_gain * (gen - lp))."));
    assert!(
        svg.contains("points=\"1200,90 1200,150 680,150 680,100 "),
        "{svg}"
    );
    assert!(!svg.contains("stroke-dasharray"));
}

/// The golden file changes with the router and the look of the drawings.
#[test]
fn a_library_graph_has_the_marks_of_its_instances() {
    let root = project("render", "bench-lib");
    let (project, out) = (root.join("bench-lib.nfproj"), root.join("lowpass1.svg"));
    let arguments = [text(&project), "--graph", "wave/lowpass1"];
    let svg = draw(&arguments);
    assert_eq!(draw(&arguments), svg);
    assert_eq!(count(&svg, "lp: value of the previous run"), 1);
    assert_eq!(count(&svg, "lp: from slow at 100 Hz to fast at 1000 Hz"), 1);

    let (out, options) = (text(&out), ["--out", text(&out)]);
    let silent = (Some(0), String::new(), String::new());
    assert_eq!(
        run(&[&["render"], &arguments[..], &options].concat(), ""),
        silent
    );
    assert_eq!(fs::read_to_string(out).expect("drawing is written"), svg);
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/lowpass1.svg");
    assert_eq!(
        fs::read_to_string(golden).expect("golden file is readable"),
        svg
    );
}

#[test]
fn every_example_is_drawn_with_every_wire() {
    for (example, file, graph, wires) in [
        ("bench", "bench.nfproj", None, 11),
        ("bench-lib", "bench-lib.nfproj", None, 3),
        ("bench-lib", "bench-lib.nfproj", Some("wave/sine_gen"), 4),
        ("servo-wave", "servo-wave.nfproj", None, 3),
    ] {
        let root = project(&format!("render-{example}-{}", graph.is_some()), example);
        let path = root.join(file);
        let mut arguments = vec![text(&path)];
        arguments.extend(graph.iter().flat_map(|graph| ["--graph", graph]));
        let svg = draw(&arguments);
        // One arrowhead per wire.
        assert_eq!(
            svg.matches("<polygon").count(),
            wires,
            "{example} {graph:?}"
        );
    }
}

#[test]
fn a_project_with_errors_is_drawn() {
    // The simulation modules are in no catalog.
    let root = project("render-errors", "loop-sim");
    let path = root.join("loop-sim.nfproj");
    // An unknown param is a warning, which is not printed.
    edit(
        &root.join("variables.nfvars"),
        "nodeflight-vars version=1\n",
        "nodeflight-vars version=1\nvalue none 1\n",
    );
    let (code, svg, err) = run(&["render", text(&path)], "");
    assert_eq!(code, Some(1));
    assert_eq!(
        err.lines().next(),
        Some("system.nfgraph:7:13: error: [reference error]: Unknown module sch_sim")
    );
    assert_eq!(err.lines().count(), 3, "{err}");
    assert_eq!(svg.matches("<polygon").count(), 6);
    assert_eq!(count(&svg, "setpoint: unknown module sim_in"), 1);
    assert_eq!(count(&svg, "ctrl: graph pi, schedule loop"), 1);

    // A file that cannot be parsed does not hide the others.
    fs::write(root.join("variables.nfvars"), "{").expect("file is written");
    let (code, partial, err) = run(&["render", text(&path)], "");
    assert_eq!((code, partial), (Some(1), svg));
    assert!(err.starts_with("variables.nfvars:1:"), "{err}");
    // A graph and a library that cannot be read are unknown.
    fs::write(root.join("pi.nfgraph"), "{").expect("file is written");
    fs::remove_dir_all(root.join("lib")).expect("directory is removed");
    let (_, svg, _) = run(&["render", text(&path)], "");
    assert_eq!(svg.matches("<polygon").count(), 6);
    assert_eq!(count(&svg, "ctrl: unknown graph pi"), 1);
    assert_eq!(count(&svg, "err: module sub_f, schedule loop"), 1);
    // The catalog as well.
    fs::remove_dir_all(root.join("catalog")).expect("directory is removed");
    let (_, svg, _) = run(&["render", text(&path)], "");
    assert_eq!(svg.matches("<polygon").count(), 6);
    assert_eq!(count(&svg, "err: unknown module sub_f"), 1);

    // Without the graph itself, there is nothing to draw.
    let out = root.join("pi.svg");
    let (code, svg, err) = run(
        &["render", text(&path), "--graph", "pi", "--out", text(&out)],
        "",
    );
    assert_eq!((code, svg.as_str()), (Some(1), ""));
    assert!(err.contains("pi.nfgraph:1:1: error: "), "{err}");
    assert!(!out.exists());
    fs::remove_file(&path).expect("file is removed");
    let (code, svg, err) = run(&["render", text(&path)], "");
    assert_eq!(
        (code, svg.as_str(), err.lines().count()),
        (Some(1), "", 1),
        "{err}"
    );
}

/// A reference without a library is one to the library of the graph.
#[test]
fn graphs_of_a_library_find_each_other() {
    let root = project("render-library", "bench-lib");
    let library = root.join("lib/nf-wave");
    let old = fs::read_to_string(library.join("wave.nflib")).expect("file is readable");
    fs::write(
        library.join("wave.nflib"),
        old + "graph pair \"pair.nfgraph\"\n",
    )
    .expect("file is written");
    let pair = "nodeflight-graph version=1
schedule loop
inport in { at 0 0; }
block lp graph=lowpass1 { at 100 0; arg loop=loop; input in from=\"in\"; }
";
    fs::write(library.join("pair.nfgraph"), pair).expect("file is written");
    let svg = draw(&[text(&root.join("bench-lib.nfproj")), "--graph", "wave/pair"]);
    assert_eq!(count(&svg, "lp: graph lowpass1, schedule loop"), 1, "{svg}");
}

/// The nodes of the drawn graph are checked also when another file has an
/// error of its text, which hides them in `check`.
#[test]
fn errors_of_the_drawn_graph_are_reported() {
    let root = project("render-nodes", "bench-lib");
    fs::write(root.join("variables.nfvars"), "{").expect("file is written");
    edit(&root.join("system.nfgraph"), "at 440 50", "at 440");
    let (code, svg, err) = run(&["render", text(&root.join("bench-lib.nfproj"))], "");
    assert_eq!((code, svg.as_str()), (Some(1), ""));
    assert!(
        err.contains("system.nfgraph:") && err.contains("variables.nfvars:"),
        "{err}"
    );
}

#[test]
fn a_graph_file_is_drawn_without_descriptions() {
    let path = fixtures().join("examples/bench/system.nfgraph");
    let svg = draw(&[text(&path)]);
    assert_eq!(svg.matches("<polygon").count(), 11);
    assert_eq!(count(&svg, "gen: unknown module add_f"), 1);
    let input = fs::read_to_string(&path).expect("fixture is readable");
    assert_eq!(run(&["render", "-"], &input), (Some(0), svg, String::new()));

    let faulty =
        "nodeflight-graph version=1\nblock b module=m { at 0 0; input a from=\"c.out\"; }\n";
    let (code, svg, err) = run(&["render", "-"], faulty);
    assert_eq!(code, Some(1));
    assert!(svg.contains(">b</text>"));
    assert_eq!(
        err,
        "-:2:36: error: [reference error]: Unknown source c.out\n"
    );
}

#[test]
fn text_of_a_note_is_escaped() {
    let graph = "nodeflight-graph version=1\nnote \"</text><script>&\" { at 0 0; }\n";
    let (code, svg, _) = run(&["render", "-"], graph);
    assert_eq!(code, Some(0));
    assert!(
        svg.contains(">&lt;/text&gt;&lt;script&gt;&amp;</text>"),
        "{svg}"
    );
}

#[test]
fn arguments_that_do_not_fit_are_errors() {
    let root = project("render-arguments", "bench-lib");
    let project = root.join("bench-lib.nfproj");
    let project = text(&project);
    let graph = root.join("system.nfgraph");
    let usage = |arguments: &[&str], headline: &str| {
        let (code, out, err) = run(&[&["render"], arguments].concat(), "");
        assert_eq!((code, out.as_str()), (Some(2), ""), "{arguments:?}");
        assert_eq!(err.lines().next(), Some(headline), "{arguments:?}");
    };
    for reference in [
        "none",
        "wave/none",
        "none/lowpass1",
        "lowpass1",
        "",
        "/",
        "a/b/c",
    ] {
        let shown = format!("[usage error]: Unknown graph {reference} of bench-lib.nfproj");
        usage(&[project, "--graph", reference], &shown);
    }
    usage(
        &[text(&graph), "--graph", "wave/lowpass1"],
        "[usage error]: Invalid argument `--graph` with graph file, expected project file",
    );
    usage(&[], "[usage error]: Missing argument `<FILE>`");
    usage(
        &[project, project],
        &format!("[usage error]: Unknown argument `{project}`"),
    );

    for (file, headline) in [
        ("bench.nfhw", "[format error]: Unsupported suffix .nfhw"),
        ("README.md", "[format error]: Unknown suffix .md"),
        ("none.nfgraph", "[io error]: Cannot read none.nfgraph"),
    ] {
        let expected = format!("{file}:1:1: error: {headline}\n");
        assert_eq!(
            run(&["render", file], ""),
            (Some(1), String::new(), expected)
        );
    }
}

#[test]
fn only_drawings_are_replaced() {
    let root = project("render-out", "bench-lib");
    let project = root.join("bench-lib.nfproj");
    let draw_to = |out: &Path| run(&["render", text(&project), "--out", text(out)], "");
    let silent = (Some(0), String::new(), String::new());
    let expected = draw(&[text(&project)]);
    let out = root.join("a.svg");
    for old in ["", "<svg xmlns=\"\"></svg>\n"] {
        fs::write(&out, old).expect("file is written");
        assert_eq!(draw_to(&out), silent);
        assert_eq!(fs::read_to_string(&out).expect("drawing exists"), expected);
    }
    let graph = root.join("system.nfgraph");
    let before = fs::read(&graph).expect("file is readable");
    for target in [&graph, &root.join("lib")] {
        let (code, out, err) = draw_to(target);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert_eq!(
            err,
            format!(
                "[output error]: Expected SVG file or no file at {}\n",
                text(target)
            )
        );
    }
    assert_eq!(fs::read(&graph).expect("file is readable"), before);
    let (code, _, err) = draw_to(&root.join("none/a.svg"));
    assert_eq!(code, Some(2));
    assert!(err.starts_with("[io error]: Cannot write "), "{err}");
    // No temporary file is left.
    let names = fs::read_dir(&root).expect("directory is readable");
    assert!(
        names
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with('.'))
    );
}
