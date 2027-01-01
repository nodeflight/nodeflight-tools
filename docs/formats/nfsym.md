# Symbols, `.nfsym`

Shapes that tools draw for modules in a block diagram, as a circle with signs
for `sub_f`. `nodeflight-fw` defines the format in `docs/symbol_format.md`.
`arithmetic.nfsym` has the symbols of `arithmetic.nfmod` in the same directory,
which [names them](descriptions.md#symbol). A module without a symbol is a
rectangle with its name.

No netlist and no [manifest](nfman.md) depends on a symbol. An error in a
symbol file of a catalog is a [warning](#symbols-of-a-catalog), and the module
counts as one without a symbol.

`nfutil fmt` applies the layout-only form of the
[formats of nodeflight-fw](common.md#formats-of-nodeflight-fw).

## Nodes

| Node | Parent | Arguments | Count | Meaning |
| - | - | - | - | - |
| `nodeflight-symbols` | file | none | 1 | Format node |
| `symbol` | file | name | 1..n | One symbol |
| outline | `symbol` | as below | 1 | `circle`, `rectangle`, `polygon` or `path`; the first node |
| `line`, `curve` | `path` | as below | 2..64 | Parts of the path, each from the end of the one before |
| `bubble` | `symbol` | `<x>` | 0..1 | Circle that belongs to the outline, as at the output of an inverter. Its centre is `<x> 0` |
| `origin` | `symbol` | `<x> <y>` | 0..1 | Zero point of the drawing, relative to the centre of the block. Default: the centre |
| drawing | `symbol` | as below | 0..n | `circle`, `rectangle`, `polygon`, `line`, `curve`, `text` or `param-name` |
| `port` | `symbol` | name | 0..n | Link argument of the module, each once. The port of a [list](descriptions.md#lists-of-inputs) applies to all its inputs |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-symbols` | `version` | int | yes | `1` |
| `symbol` | `width`, `height` | int | yes | Size of the block that faces right: multiples of 20, from 20 to 200 |
| `symbol` | `stretch` | bool | default `#false` | The height [follows from the ports](#stretched-symbols). Not with a `circle` as the outline |
| `circle`, `bubble` | `radius` | number | yes | Radius, above 0 |
| `rectangle` | `radius` | number | default 0 | Radius of the corners, at most half of the shorter side |
| `circle`, `rectangle`, `polygon`, `line`, `curve` in the drawing | `turn` | bool | default `#false` | The shape [turns with the block](#rules) |
| `port` | `text` | text | one of the two | Sign at the port in place of its name, 1 to 16 characters |
| `port` | `side` | keyword | one of the two | `left`, `right`, `top` or `bottom`: side of the port of a new block that faces right |

| Shape | Arguments |
| - | - |
| `circle` | `<x> <y>` of the centre |
| `rectangle` | `<x1> <y1> <x2> <y2>`: upper left corner, lower right corner |
| `polygon` | `<x> <y>` of 3 to 64 corners. Closed |
| `path` | `<x> <y>` of the start. Closed; only as the outline |
| `line` | `<x> <y>` of 2 to 64 points. Open |
| `curve` | `<x> <y>` of the start, of two control points and of the end of a cubic Bézier curve |
| `line` in a `path` | `<x> <y>` of the end |
| `curve` in a `path` | `<x> <y>` of two control points and of the end of a cubic Bézier curve |
| `text` | `<x> <y> "<text>"`: 1 to 16 characters, centred on the point |
| `param-name` | `<x> <y>`: name of the param, centred on the point. At most one |

The order of the nodes in a `symbol` is the one of the table: outline, `bubble`,
`origin`, drawing, `port`. A symbol has at most 64 of them, without those in a `path`.

## Rules

- Coordinates are pixels at 100 % zoom, `x` to the right and `y` down.
- The outline is relative to the centre of the block. Together with the bubble, it
  touches all four sides of the box of `width` and `height`, compared without a
  tolerance.
- A `polygon` or a `path` as the outline crosses each horizontal line between its upper
  and its lower side exactly twice, and has the centre of the block inside. So a wire
  from the left or the right ends at one point of it, also at a concave back. A
  horizontal edge is on the upper or the lower side only, and consecutive points are
  different.
- The end of a `path` can be its start, which is no other point then.
- A `curve` of a `path` counts as 16 straight segments, between its points at t = i/16,
  in the checks and in the drawings. A curve touches a side at its start or its end.
- A bubble leaves no gap to the rest of the outline in `x`.
- `turn` is for a drawing that leads from the inputs to the output, as the contacts of a
  switch.
- The outline, the bubble, the origin and the shapes with `turn=#true` turn with the
  block, and the rest of the drawing stays upright:

  | Direction | Point `x y` | Box |
  | - | - | - |
  | right | `x y` | `width` x `height` |
  | left | `-x y` | `width` x `height` |
  | down | `y x` | `height` x `width` |
  | up | `y -x` | `height` x `width` |

- The drawing is inside the box in all four directions. For a shape with `turn=#true`,
  one direction is enough. The control points of a `curve` count, and of a `text` and a
  `param-name` the centre.
- The rules apply to the `height` of the file, also for a stretched symbol.
- A file has a `.nfmod` file of the same name beside it. A catalog leaves out
  one without.

### Stretched symbols

With `stretch=#true`, the height of a block that faces right is 20*(n+1), at least
`height`, where n is the larger number of ports of the left and the right side. It is the
height of a [block without a symbol](nfgraph.md#layout), and can be above 200. The width
stays.

The y of the outline and of the origin change in proportion. The radius of a bubble, the
radius of the corners of a `rectangle`, and the drawing do not.

## In a diagram

- A block has the symbol without `when`, or the one with `when=param` while exactly
  one of its inputs reads a param. See [descriptions](descriptions.md#symbol).
- The size of the block is the one of the symbol: `width` by `height` for `right` and
  `left`, `height` by `width` for `down` and `up`, with the height of a
  [stretched symbol](#stretched-symbols) from its ports. `at` is its upper left corner.
- The ports are on the box of the block, at the places of the
  [layout](nfgraph.md#layout). A short line continues the wire where the outline is
  not at the box. A port that has neither the outline nor the bubble in front of it, as a
  stretched symbol with a high bubble can have, has no such line.
- A port with `text` shows it in place of its name, on every side that the port moves
  to. The other ports show nothing.
- `side` of a `port` is the place of an input without a wire. The editor writes it as
  the `side` of the first wire to the input. A wire without `side` is on the left,
  whatever the symbol says, so a change of the catalog moves no wire.
- `side` turns with the block as the [`side` of an input](nfgraph.md#layout) does: the
  bottom of a block that faces right is the bottom of one that faces left, and the
  right side of one that faces up or down.
- `param-name` shows the name of the param. A name without room within the outline is
  below the block, as `<input> = <param>`.

## Errors

`nfutil check <file>.nfsym` and the language server report these errors, and
those of [every format](common.md#errors-of-every-format):

| Error | Severity | Condition |
| - | - | - |
| `[schema error]: Missing outline, expected circle, rectangle, polygon or path first` | E | The symbol starts with another node, or has none |
| `[schema error]: Invalid order of <node>, expected before <node>` | E | A node comes after one that it precedes |
| `[schema error]: Duplicate node bubble` | E | The outline has two bubbles |
| `[schema error]: Unexpected path in drawing, expected as outline only` | E | A `path` after the outline |
| `[schema error]: Unexpected stretch with circle as outline` | E | At the value of `stretch` |
| `[schema error]: Expected at most 64 nodes, found <n>` | E | Nodes of one symbol |
| `[schema error]: Expected 2 to 64 nodes, found <n>` | E | Nodes of a `path` |
| `[schema error]: Expected pairs of x and y, found <n> arguments` | E | A coordinate of a `polygon` or a `line` is missing |
| `[schema error]: Expected <min> to 64 points, found <n>` | E | `<min>` is 3 for a `polygon` and 2 for a `line` |
| `[schema error]: Invalid number <value>` | E | A coordinate or a radius is not a finite number |
| `[schema error]: Invalid text <text>, expected 1 to 16 characters` | E | A `text` is too long, empty or blank |
| `[schema error]: Missing text or side of port` | E | The port has neither |
| `[name error]: Duplicate port <name>` | E | Two ports of a symbol have the same argument |
| `[range error]: Invalid value <value> of <width or height>, expected multiple of 20 up to 200` | E | See [Nodes](#nodes) |
| `[range error]: Invalid value <value> of radius, expected above 0` | E | Radius of a `circle` or a `bubble` |
| `[range error]: Invalid value <value> of radius, range 0 to <max>` | E | Radius of the corners of a `rectangle` |
| `[range error]: Invalid rectangle, expected upper left corner first` | E | The second corner is not to the right of the first one and below it |
| `[range error]: Invalid outline, expected two crossings at every height and centre inside` | E | A `polygon` or a `path` as the outline breaks its [rule](#rules), or has the same point twice in a row |
| `[range error]: Invalid bubble, expected no gap to outline` | E | The bubble is to the left or to the right of the rest of the outline |
| `[range error]: Invalid outline, expected to touch all sides of <width> x <height> around 0 0` | E | The outline with its bubble is smaller or larger than the box, or not centred |
| `[range error]: Invalid point <x> <y> of <node>, outside <width> x <height> facing <direction>` | E | The first direction in which the drawing leaves the box; the point is relative to the origin |

### Symbols of a catalog

In a catalog, everything about symbols is a warning, and the check of a project,
the build and the exit code do not depend on it. Each error of the table above
has the code `[symbol warning]` in place of its own. A symbol with an error
counts as missing, and so does every symbol of a file that cannot be parsed or
read. The other symbols of the file stay.

| Error | Severity | Condition |
| - | - | - |
| `[symbol warning]: Unknown symbol <name>, expected in <path>` | W | The `.nfsym` file does not exist or does not have the symbol; at the name in the `.nfmod` file |
| `[symbol warning]: Unknown port <name>, no link argument of module <module>` | W | The module has no symbol then; another one can use it |
| `[symbol warning]: Invalid symbol <name> without when=param, has param-name` | W | No param gives the name. The module has no symbol then |
| `[symbol warning]: Unused symbol <name>` | W | No module of the `.nfmod` file names it |
| `[symbol warning]: Cannot read <path>` | W | The file exists and is unreadable |

The language server and `nfutil check` report them for a project. Descriptions
without a `catalog.nfcat`, such as those of a device or of the source tree of the
firmware, have no symbols and give no warning.

## Example

```kdl
nodeflight-symbols version=1

symbol difference width=40 height=40 {
    circle 0 0 radius=20
    port pos text="+"
    port neg text="−" side=bottom
}

symbol gain width=80 height=40 {
    polygon -40 -20 -40 20 40 0
    origin -12 0
    param-name 0 0
}

symbol or_gate width=60 height=40 stretch=#true {
    path -30 -20 {
        line -8 -20
        curve 8 -20 22 -12 30 0
        curve 22 12 8 20 -8 20
        line -30 20
        curve -20 7 -20 -7 -30 -20
    }
}

symbol not_gate width=60 height=40 {
    polygon -30 -20 20 0 -30 20
    bubble 25 radius=5
}
```
