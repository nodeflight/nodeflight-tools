# Variables, `.nfvars`

Values of params that replace the defaults of their declarations. Types,
paths and the canonical form: [Common rules](common.md).

## Nodes

| Node | Parent | Arguments | Count | Order | Meaning |
| - | - | - | - | - | - |
| `nodeflight-vars` | file | none | 1 | | Format node |
| `value` | file | hierarchical name; int, float or bool | 0..n | sorted | Value of one param |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-vars` | `version` | int | yes | `1` |

Groups of the canonical form: `nodeflight-vars`; `value`.

## Rules

- The name is the name of the `var` line: the param of the top graph, or
  `<instance>/<param>` for a param of an instance.
- A name has one value per file. The project gives the order in which several
  files apply, see [`.nfproj`](nfproj.md#rules).
- The value is of the type of the param and within its range, as the
  `default` of the [declaration](nfgraph.md#params).
- A param that an instance [binds](nfgraph.md#params) has no value of its own;
  its name is unknown here.
- The file does not repeat type, range or quantity.
- A value is in the unit of the quantity, and has no unit in the file. A value with the
  quantity `angle/time` is always in rad/s, also when the param has the
  [`unit`](descriptions.md#units-of-angular-velocities) `Hz` or `rpm`.

## Errors

| Error | Severity | Condition |
| - | - | - |
| `[type error]: Expected <type> for <name>, found <value>` | E | The value is not of the type of the param |
| `[range error]: Invalid value <value> of <name>, range <min> to <max>` | E | The value is outside the range, or `-2147483648` |
| `[variables warning]: Unknown parameter <name>` | W | The project has no such param. The value is ignored |

## Example

`variables.nfvars` of `bench-lib`:

```kdl
// Variables of bench_lib, by hierarchical name: <instance>/<parameter>
nodeflight-vars version=1

value "gen/amp" 1.0
value "gen/omega" 6.2831855
value "lp/gain" 10.0
```
