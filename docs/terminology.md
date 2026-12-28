# Terminology

| Term | Meaning | Note |
| - | - | - |
| project | `.nfproj`: what one `nfbuild` run builds | |
| library | `.nflib`: graphs shared between projects | |
| graph | `.nfgraph`: one diagram of blocks, wires, ports, labels and notes | |
| hardware patch | The top graph of a project, with its `.nfhw` | |
| control loop | A graph below the top graph | Not a keyword in any file |
| block | An instance in a graph (`block` node) | A `begin`/`end` section of a netlist is a stage, not a block |
| stage | A `begin`/`end` section of a netlist; the compiler writes one per `stage` of `output` | |
| inport, outport | Interface of a graph | Simulink terms |
| label, tag | Name for the source of several wires of a graph, and a place where they start | A mark in the diagram, not a tag of a peripheral |
| param | Tunable parameter of a graph; `var` in a netlist | Two words for one thing |
| variables | `.nfvars` and the `variables` node of `.nfproj`: values of params | Unrelated to a quantity variable, such as `x` in `x*time` |
| hardware | `.nfhw` and the `hardware` node: peripheral assignment | |
| catalog | Copy of what the firmware provides | |
| scenario | `.nfscen`: a test bench | |
| netlist | The text format of `.nfnet` files and any file in it, compiled or hand-written (`boot.nfnet`) | "The netlist of a build" is the `.nfnet` files of one `nfbuild` run with their manifest |

"Netlist" is used in the sense of electronics: the flat list of instances and
connections that a schematic compiles to, component values and sources
included (in a netlist, `var` and `sch`).

"Deployment" is the build target of the firmware (`out/<deployment>/`).
