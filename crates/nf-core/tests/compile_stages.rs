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

//! Projects of several stages.

mod common;

use common::flat::{output, report};
use common::nested::{Nested, SOURCES, lines};
use common::projects::{Files, edit};

/// Instance with a source of a schedule in it is not possible, so the top
/// graph has the sources: `fast` in stage `base`, `slow` in stage `middle`
/// and `ext` in stage `last`.
const TOP: &str = "schedule fast priority=2
schedule slow priority=1
schedule ext priority=7
block clock module=clock { at 0 0; arg s=fast f=1000; }
block divide module=divide { at 0 0; arg in=fast out=slow f=100; }
block pins module=trigger { at 0 0; arg p=ser s=ext; }
block a graph=pair { at 0 0; arg one=fast two=fast; input in from=\"a.out\"; }
block b graph=pair { at 0 0; arg one=slow two=fast; input in from=\"a.out\"; }
block c graph=pair { at 0 0; arg one=slow two=ext; input in from=\"b.out\"; }
block z module=sum { at 0 0; arg s=fast; input a from=\"a.out\"; input b from=\"b.out\"; }
block port module=send { at 0 0; arg port=spare; }
";

const PAIR: &str = "schedule one
schedule two
inport in { at 0 0; }
outport out from=\"second.out\" { at 0 0; }
block first module=sum { at 0 0; arg s=one; input a from=\"in\"; }
block second module=sum { at 0 0; arg s=two; input a from=\"first.out\"; }
";

const STAGES: &str = "stage base
stage middle { include b divide port; }
stage last { include z c pins; }";

fn staged(stages: &str, top: &str, pair: &str) -> Files {
    let nested = Nested {
        lists: "graph pair \"pair.nfgraph\"",
        stages,
        top,
        files: &[
            ("pair.nfgraph", pair),
            (
                "flat.nfhw",
                "peripheral ser instance=uart2 pin_tx=pin_a02\nperipheral spare instance=uart4 pin_tx=pin_a00 dma_tx=dma_1_2\n",
            ),
        ],
    };
    let mut files = nested.files();
    edit(
        &mut files,
        "flat.nfproj",
        "variables \"a.nfvars\"\n",
        "variables \"a.nfvars\"\nhardware \"flat.nfhw\"\n",
    );
    files
}

fn errors(files: &Files) -> Vec<String> {
    let (compiles, found) = report(files);
    assert!(!compiles, "{found:#?}");
    let is_error = |line: &&String| line.contains(" error: ");
    found.iter().filter(is_error).cloned().collect()
}

/// Returns the lines of a stage without origins and blank lines.
fn stage(files: &Files, name: &str) -> Vec<String> {
    let text = output(files, &format!("{name}.nfnet"));
    let lines = text.lines().skip(1);
    let lines = lines.filter(|line| !line.is_empty() && !line.starts_with("#@ origin"));
    lines.map(str::to_owned).collect()
}

#[test]
fn stages_divide_the_blocks_of_the_top_graph() {
    let files = staged(STAGES, TOP, PAIR);
    assert_eq!(
        lines(&files, "main.nfnet", &["inc"]),
        [
            "inc /int/defaults.nfnet",
            "inc /ext/nf/vars.nfnet",
            "inc /ext/nf/base.nfnet",
            "inc /ext/nf/middle.nfnet",
            "inc /ext/nf/last.nfnet",
        ]
    );
    assert_eq!(
        stage(&files, "base"),
        [
            "begin base 0.1",
            "sch fast 2",
            "mod clock clock fast 1000",
            "# Schedule fast, 1000 Hz, in execution order",
            "#@ feedback a a/second.out",
            "mod a/first sum fast a/second.out - -",
            "mod a/second sum fast a/first.out - -",
            "end base",
        ]
    );
    assert_eq!(
        stage(&files, "middle"),
        [
            "# Joins the schedule fast of stage base",
            "begin middle 0.1",
            "sch slow 1",
            "per spare uart4 pin_a00 dma_1_2",
            "mod port send spare -",
            "# Schedule slow, 100 Hz, in execution order",
            "#@ rate a a/second.out fast 1000 slow 100",
            "mod b/first sum slow a/second.out - -",
            "# Schedule fast, 1000 Hz, in execution order",
            "#@ rate a b/first.out slow 100 fast 1000",
            "mod b/second sum fast b/first.out - -",
            "mod divide divide fast slow 100",
            "end middle",
        ]
    );
    assert_eq!(
        stage(&files, "last"),
        [
            "# Joins the schedule fast of stage base",
            "# Joins the schedule slow of stage middle",
            "begin last 0.1",
            "sch ext 7",
            "per ser uart2 pin_a02 dma_none",
            "mod pins trigger ser ext",
            "# Schedule fast, 1000 Hz, in execution order",
            "mod z sum fast a/second.out b/second.out -",
            "# Schedule slow, 100 Hz, in execution order",
            "#@ rate a b/second.out fast 1000 slow 100",
            "mod c/first sum slow b/second.out - -",
            "# Schedule ext, in execution order",
            "#@ rate a c/first.out slow 100 ext -",
            "mod c/second sum ext c/first.out - -",
            "end last",
        ]
    );
}

#[test]
fn a_stage_joins_schedules_in_the_order_of_the_graph() {
    let top = "schedule z priority=1
schedule y priority=2
schedule x priority=3
schedule w priority=4
block cz module=clock { at 0 0; arg s=z f=10; }
block cy module=clock { at 0 0; arg s=y f=10; }
block cx module=clock { at 0 0; arg s=x f=10; }
block cw module=clock { at 0 0; arg s=w f=10; }
block a graph=pair { at 0 0; arg one=x two=z; input in from=\"a.out\"; }
block b graph=pair { at 0 0; arg one=z two=x; input in from=\"b.out\"; }
block c module=sum { at 0 0; arg s=y; }
";
    let stages = "stage base\nstage two { include a; }\nstage three { include b c; }";
    let files = staged(stages, top, PAIR);
    assert_eq!(
        stage(&files, "two")[0],
        "# Joins the schedules z and x of stage base"
    );
    assert_eq!(
        stage(&files, "three")[0],
        "# Joins the schedules z, y and x of stage base"
    );
}

#[test]
fn stages_read_from_earlier_stages() {
    let through = "schedule s
inport in { at 0 0; }
outport out from=\"in\" { at 0 0; }
";
    let base = "block src module=elapsed { at 0 0; arg s=fast; }\nblock v module=show { at 0 0; arg s=fast; input in from=\"v2.out\"; }\n";
    let v2 = "block v2 graph=pair { at 0 0; arg s=fast; input in from=\"src.t\"; }\n";
    let top = format!("{SOURCES}{base}{v2}");
    // The wire passes `v2`, which has no module: stages of drivers count.
    for (included, expected) in [
        ("v", vec![]),
        ("v2", vec![]),
        (
            "src",
            vec![
                "top.nfgraph:7:43: error: [stage error]: Invalid read of v2.out in stage one, defined in later stage two",
            ],
        ),
        ("src v v2", vec![]),
    ] {
        let stages = format!("stage one\nstage two {{ include {included}; }}");
        let (_, mut found) = report(&staged(&stages, &top, through));
        found.retain(|line| !line.contains("Unused peripheral"));
        assert_eq!(found, expected, "{included}");
    }

    // Both reads of an instance are one input of the top graph.
    let reader = "schedule one
schedule two
inport in { at 0 0; }
outport out from=\"second.out\" { at 0 0; }
block first module=sum { at 0 0; arg s=one; input a from=\"in\"; }
block second module=sum { at 0 0; arg s=two; input a from=\"in\"; }
";
    let top = format!(
        "{SOURCES}block a graph=pair {{ at 0 0; arg one=fast two=slow; input in from=\"b.out\"; }}\nblock b graph=pair {{ at 0 0; arg one=fast two=slow; input in from=\"a.out\"; }}\n"
    );
    let stages = "stage one\nstage two { include b; }";
    assert_eq!(
        errors(&staged(stages, &top, reader)),
        [
            "top.nfgraph:6:53: error: [stage error]: Invalid read of b.out in stage one, defined in later stage two"
        ]
    );
    let stages = "stage one\nstage two { include divide; }";
    assert_eq!(
        errors(&staged(stages, &top, reader)),
        [
            "top.nfgraph:6:43: error: [stage error]: Invalid use of schedule slow in stage one, defined in later stage two",
            "top.nfgraph:7:43: error: [stage error]: Invalid use of schedule slow in stage one, defined in later stage two",
        ]
    );
    let top = format!("{SOURCES}block a module=elapsed {{ at 0 0; arg s=slow; }}\n");
    assert_eq!(
        errors(&staged(stages, &top, "")),
        [
            "top.nfgraph:6:38: error: [stage error]: Invalid use of schedule slow in stage one, defined in later stage two"
        ]
    );
}

#[test]
fn names_of_stages_are_checked() {
    let stages = "stage one\nstage boot { include c nothing; }\nstage boots { include port; }";
    let (compiles, found) = report(&staged(stages, TOP, PAIR));
    assert!(!compiles);
    assert_eq!(
        found,
        [
            "flat.nfproj:7:7: error: [stage error]: Duplicate stage boot",
            "flat.nfproj:7:24: error: [stage error]: Unknown block nothing",
        ]
    );
}
