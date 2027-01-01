# Descriptions of nodeflight-fw

`nodeflight-fw` defines the formats `.nfmod`, `.nfunits`, `.nfperiph`,
`.nfchip` and `.nfboard`; the [index](README.md) names the documents. The
tools check the files by the rules of the firmware build, and report the
errors as [diagnostics](common.md#diagnostics) with the texts below.
[Symbols](nfsym.md) has the format `.nfsym`.

The tables of [Common rules](common.md#errors-of-every-format) hold for these
formats as well. A `name` in them is a C identifier, and a `<type>` can also
be `quantity`, `name template`, `unit`, `storage argument`, `address`, `size`
or `sectors`.

## Checks

- Every chip of an `.nfchip` file is checked, not only the target. The file is
  checked against the peripheral types of the `.nfperiph` files, once these
  have no errors. In an export, those are all of them. In a source tree, they
  are the types of its family, see
  [Catalog of a netlist](../nfutil.md#catalog-of-a-netlist).
- The names of quantities are checked when a `.nfunits` file is given.
- A variable in the quantity of an output is in an argument, or is the whole
  quantity of an output of the module; see [Free quantities](#free-quantities).
- An `int` limit or default is in the range of `int32_t`, and a `float` one
  rounds to a finite binary32 value. A `rate` rounds to one above 0.
- The comparison of `.nfboard` with the boot file and with the build of its
  deployment is left to the firmware build.

## Versions of `.nfmod`

A module file has `nodeflight-modules version=1` or `version=2`. Every other
format has version 1 only. Version 2 adds the types `arming` and `heartbeat`, the property
[`size`](#vectors), the property [`list`](#lists-of-inputs), the property
[`unit`](#units-of-angular-velocities), the property
[`any_stage`](#schedules-of-any-stage), the property
[`instance`](#names-of-blocks), `privileged` of a `module` and the nodes
`class`, `warning` and `symbol`; they are errors in a file of version 1. A catalog can
have files of both versions.

```kdl
nodeflight-modules version=2

module arming_from_bool {
    doc "Grants the permit while a bool is true."
    class dangerous
    warning "Permit in one step, without an arming sequence: a switch that is already on can start motors."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg in kind=link type=bool { doc "Permit."; }
    output out type=arming { doc "Permit."; }
}
```

The order of the nodes in a `module` is `doc`, `class`, `warning`, `symbol`,
`arg`, `output`.

`privileged=#true` on a `module` puts its storage into the kernel memory of the device. The
tools check the bool and do not use it.

### Type arming

`arming` is the type of a link that carries a permit to drive outputs. It is a
type of its own, not a `bool`:

- Only an `arg` with `kind=link` and an `output` have it. A constant, a param
  and a `var` line cannot, so a permit always comes from a module.
- It has no `quantity`, `min` or `max`. `optional=#true` is valid on a link.
- Both ends of a [wire](nfgraph.md#wires) have it, or neither.

### Type heartbeat

`heartbeat` is the type of a link that shows whether a schedule runs. An output of the
type is a source, a link argument a monitor: tools know the modules by the type, not by
their names. As for `arming`, only links and outputs have it, without `quantity`, `min`
and `max`, and both ends of a wire have it. The two types do not connect.

The compiler reports [schedules that read each other](nfgraph.md#heartbeats) without a monitor.

### Class and warning

| Node | Count | Argument | Meaning |
| - | - | - | - |
| `class` | 0..1 | keyword `dangerous` | Kind of modules that tools mark. Another word is an error, not left out |
| `warning` | 0..1 | string | Text that a user reads before using the module. One line, not empty, without control characters |

Each is valid without the other. Neither has properties or children. Every block of
a module with a `warning` gives a [diagnostic](nfgraph.md#errors) with the
text. A `class` alone gives none.

### Symbol

```kdl
module mul_f {
    doc "Multiplies two float links on each run of a schedule."
    symbol product
    symbol gain when=param
    // Arguments and outputs
}
```

`symbol <name>` names a symbol of the [`.nfsym` file](nfsym.md) with the name of
the description file, in the same directory.

| Node | Count | Applies |
| - | - | - |
| `symbol <name> when=param` | 0..1 | While exactly one input of the block reads a param |
| `symbol <name>` | 0..1 | Otherwise. Required beside one with `when=param` |

A symbol that is missing or has an error is a
[warning](nfsym.md#symbols-of-a-catalog), and the block is a rectangle. It does
not get the other symbol of the module.

## Rates

Two properties of an `arg` tell the tools how a module relates to the rate of a
schedule. They are valid in every version of the format.

```kdl
arg schedule kind=scheduler dir=out rate=8000 { doc "Triggered after each sample."; }
arg in kind=link type=float quantity="x" downsample=#true { doc "Value to log."; }
```

| Property | Valid on | Value | Meaning |
| - | - | - | - |
| `rate` | `kind=scheduler dir=out` | Integer or float above 0, in Hz | Nominal rate of the schedule, which the module fixes. Without it, a constant can give the [rate](nfgraph.md#schedules-and-rates) |
| `downsample` | `kind=link`, every type | `#true` or `#false`, default `#false` | The input is meant to read single samples of a faster source. A transition to a lower rate gives a `rate info` in place of the [`rate warning`](nfgraph.md#errors) |

- `optional=#true` is valid beside both.
- The input of a low-pass filter is no such input: on a slower schedule, it reads
  single samples before it filters.

## Schedules of any stage

`any_stage=#true` marks an argument that can name a schedule of an
[earlier stage](nfproj.md#schedules-of-earlier-stages). The module has no code of its own stage in
the run of that schedule.

```kdl
arg schedule_in kind=scheduler dir=in any_stage=#true { doc "Schedule whose runs are counted."; }
```

- The property is a bool, valid with `kind=scheduler dir=in` in version 2. The default is
  `#false`.
- A catalog in which no argument has the mark is one of an older firmware. The tools then accept a
  schedule of an earlier stage for each argument.

## Names of blocks

`instance=<module>` marks a string that is the name of a block of this module. A recorder and the
lines that name its values have this relation:

```kdl
module recorder {
    doc "Records samples on a disk."
    // Arguments
}

module rec_f {
    doc "Adds a float to the samples of a recorder."
    arg recorder kind=string instance=recorder { doc "Name of the recorder."; }
    arg value kind=link type=float quantity="x" { doc "Value."; }
}
```

- The value is the name of another module of the same file.
- The property is valid with `kind=string` in version 2, without `optional=#true`.
- No schedule runs a module with the property: it has no `kind=scheduler dir=in`. No other module
  names one of its blocks. The compiler can thus write its lines after all others of the stage.
- The device needs the `mod` line of the named block before the line with the argument, in the
  same stage.

## Shared hardware

The instances of a peripheral type can share hardware that has one setting. An `.nfperiph`
file tells what is shared, and an `arg` with `kind=peripheral` what the module asks of it.
The compiler [compares both](nfhw.md#shared-hardware).

```kdl
unit storage=1 first=1 shared=#true          // Type of the channels of a timer
edge shared=member                           // Type of the pins
arg pwm kind=peripheral type=pwm rate=rate factor=1000 mode=capture { doc "Output."; }
arg int kind=peripheral type=gpio edge=#true { doc "Interrupt pin."; }
```

| Property | Valid on | Value | Meaning |
| - | - | - | - |
| `shared` | `unit` of a type `pwm` | `#true` or `#false`, default `#false` | The instances of a unit have one rate and one mode |
| `shared` | `edge` of a type `gpio` | `member` | The pins with one member in different units, such as `pin_a04` and `pin_c04`, share an edge interrupt. Only for a type with a pin group |
| `max` | `edge` of a type `gpio` | Integer from 1 | Number of pins that can wait for an edge at a time |
| `rate` | `kind=peripheral type=pwm` | Number above 0, in Hz, or name of an argument | Rate that the module sets. The argument is a constant of type `int`, not optional |
| `factor` | Beside a `rate` that names an argument | Number above 0, default 1 | Multiplies the argument to give Hz |
| `mode` | `kind=peripheral type=pwm` | `capture` | The module also captures the signal on its pin. Without it, the module only drives the pin |
| `edge` | `kind=peripheral type=gpio` | `#true` or `#false`, default `#false` | The module waits for an edge on its pin |

- `edge` has either `shared` or `max`. The node comes after `unit`, at most once.
- The properties of an `arg` need version 2 of the file.

## Vectors

`size` makes a link of floats a vector: an output writes all its values in one run,
and an input reads them together. The coefficients of a filter are a vector.

```kdl
module notch_coef_f {
    // Documentation and other arguments
    output coef type=float size=4 quantity="notch_coef" { doc "Coefficients."; }
}
module notch_apply_f {
    // Documentation and other arguments
    arg coef kind=link type=float size=4 quantity="notch_coef" { doc "Coefficients."; }
}
```

| Property | Valid on | Value | Meaning |
| - | - | - | - |
| `size` | `kind=link` and `output`, with `type=float` | Integer from 2 to 16 | Number of values. Without it, the link has one value |

- `optional=#true` is valid beside `size`. `min`, `max` and `downsample=#true` are
  errors.
- The size is part of the type. Tools write the type as `float size 4`.
- Both ends of a [wire](nfgraph.md#wires) have the same size, and both blocks run on
  the same schedule. The firmware checks the size only.
- A constant, a param and a `var` line have one value, so a vector always comes from a
  module.
- The quantity belongs to the vector as a whole. Filters with the same size have
  coefficients of other meanings, so each kind has a quantity of its own in
  `units.nfunits`, with the symbol `1`. The check of the wires then keeps them apart.
- A netlist has no size: a `mod` line names the output, as for every other link.
- The [monitor](../nfcp.md) of a device, records and [scenarios](nfscen.md#signals)
  have no vectors.

## Lists of inputs

`list` makes the last argument of a module a list: a block has any number of inputs for
it, and the `mod` line has one word per input.

```kdl
module add_f {
    // Documentation and other arguments
    arg in kind=link type=float quantity="x" list=0 { doc "Terms."; }
}
```

| Property | Valid on | Value | Meaning |
| - | - | - | - |
| `list` | `kind=link` of the last `arg` | `0` or `1` | Least number of inputs. Without it, the argument is one input |

- Every input of the list has the type and the quantity of the argument. A variable of
  the quantity has one value for all of them.
- `optional=#true` is not valid beside it.
- The blocks of a graph name their inputs [themselves](nfgraph.md#wires).
- A netlist line has at most 32 words, which leaves 28 for the list of a module with a
  schedule. The compiler reports a longer [line](nfproj.md#errors) at the block.

## Units of angular velocities

Values with the quantity `angle/time` are in rad/s in every file, netlist and device.
`unit` chooses another unit in which tools show and read them:

```kdl
module osc_f {
    // Documentation and other arguments
    arg f_max kind=const type=float quantity="angle/time" unit="Hz" default=628.31854 { doc "Upper limit."; }
    output speed type=float quantity="angle/time" unit="rpm" { doc "Speed."; }
}
```

| Property | Valid on | Value | Meaning |
| - | - | - | - |
| `unit` | `kind=const`, `kind=link` and `output`, with `type=float` and `quantity="angle/time"` | `"Hz"` or `"rpm"` | Unit of the values for people. Without it, rad/s |

- 1 Hz is 2π rad/s, and 1 rpm is 2π/60 rad/s. `default`, `min` and `max` stay in rad/s:
  the default above is shown as `100 Hz`.
- Another spelling of the quantity, such as `1/time*angle`, is the same quantity. An
  expression with a variable is another one.
- `unit` is valid beside `size`, for all values of the vector.
- A converted number has the fewest digits that give the stored binary32 value back. A
  number with up to 6 digits comes back as the same number. A value that was not entered in
  the unit can need up to 9 digits: 10 rad/s is `1.5915494 Hz`.
- The unit has no effect on a netlist, on the check of the [wires](nfgraph.md#wires) or on
  the [compatibility](#compatibility-of-modules).

### Entries

An entry of a value is a number, or a number and a unit:

| Entry | Meaning |
| - | - |
| `100` | Unit of the field: the `unit` of the argument or the param, rad/s without one |
| `100 Hz`, `6000 rpm`, `628.3 rad/s` | The named unit. Valid for every value with the quantity `angle/time`, whatever its `unit` |

- Spaces between number and unit are optional. The letter case counts: `hz` and `RPM` are
  unknown.
- A value without a conversion keeps its digits. A converted one is written with the
  fewest digits: `100 Hz` is `628.31854`.
- The limits are compared in rad/s.

| Error | Condition |
| - | - |
| `[type error]: Expected float for <name>, found <entry>` | The entry has no valid number, or the value is beyond binary32 |
| `[quantity error]: Unknown unit <unit> of <name>, expected rad/s, Hz, rpm` | Another unit at a value with the quantity `angle/time` |
| `[quantity error]: Unexpected unit <unit> of <name>` | A unit at a value with another quantity |
| `[range error]: Invalid value <number> <unit> of <name>, range <min> to <max> <unit>` | The value is outside the range, which has the unit of the field |

## Optional properties of `.nfchip`

| Node | Property | Value | Without it |
| - | - | - | - |
| `flash` | `l1conf` | Size of the region `FLASH_L1CONF` of the disk `/int`, written like `size`. The region is the whole sectors at the end of the flash with this size in all. `FLASH_APP` keeps at least one sector | The last sector |
| `dma` | `channels` | Number of request channels of the DMA controllers, an integer from 1 to 256. The `channel` of a DMA option is 0 to `channels` - 1 | 16 |
| `with pin`, `with dma` | `members` | Number of members that the chip has of each unit that the node names, see [Limited units](#limited-units) | Every member of the family |

## Limited units

A chip in a package with fewer pins has only the first members of a unit:

```kdl
chip small family=fam {
    with pin a members=8        // pin_a00 to pin_a07
    with pin b                  // pin_b00 to pin_b15
    with gpio a b               // gpio_a00 to gpio_a07, gpio_b00 to gpio_b15
    with uart uart1
}
```

- `members=<n>` gives the chip the members 0 to n - 1. n is an integer from 1
  to `members` of the unit in the family, for several units the smallest of
  them. The node names at least one unit.
- `with` nodes of one kind can give different limits to different units.
- A pin group has an instance per pin of the chip. `with <type>` takes no
  `members`.
- An option on a member beyond the limit is left out, and the order of the
  others is kept. An option on a unit that the chip lacks is an error.
- Every slot of an instance keeps at least one option. `pin_none` and
  `dma_none` count where the slot lists them.
- The limit of claims counts the members of the family, since the firmware
  keeps their numbers and claim bits.

## Free quantities

An output whose quantity is one variable alone, `quantity="x"`, declares the
variable. No argument needs to have it. The variable is then free: its value is
the quantity of what the output feeds. A module that stands in for a sensor of
any kind uses it:

```kdl
module sim_in_f {
    doc "Input of a simulation."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg name kind=string { doc "Name of the channel."; }
    output out type=float quantity="x" { doc "Value."; }
}
```

- The order of the outputs does not matter. Outputs with `quantity="x"` and
  `quantity="x/time"` share the free variable `x`, so the second one is the rate
  of the first one.
- A variable that is in no argument, and in outputs only as a part of a larger
  expression, is an error: `quantity="x*y"` without another `y`.
- A free variable takes part in the check of the
  [wires](nfgraph.md#wires) like every other variable. A quantity that the wires
  leave open is valid.

## Errors

| Error | Severity | Condition |
| - | - | - |
| `[schema error]: Invalid order of <node>, expected before <node>` | E | A node comes after one that it precedes |
| `[schema error]: Missing text of <item>` | E | A `doc`, a `warning` or a `symbol` is empty or has only spaces |
| `[catalog error]: Expected one .nfunits file, found <n>` | E | More than one file, without a catalog directory |
| `[catalog error]: Duplicate <item> <name>, also <path>` | E | Another file describes the module, the peripheral or the chip |

### Modules and units

| Error | Severity | Condition |
| - | - | - |
| `[name error]: Invalid unit name <name>, one letter is a variable` | E | A quantity expression cannot name the unit |
| `[reference error]: Unknown quantity <name>` | E | The units file does not have it |
| `[quantity error]: Unbound variable <letter>` | E | A variable of an output is in no argument, and no output has it as its whole quantity |
| `[range error]: Invalid range <min> to <max> of <item>` | E | The minimum is above the maximum |
| `[range error]: Invalid value <value> of <name>, range <min> to <max>` | E | A default is outside the range. A missing limit is `-inf` or `inf` |
| `[schema error]: Unexpected <property> on bool <item>` | E | A bool has no quantity and no range |
| `[schema error]: Unexpected <property> on arming <item>` | E | A permit has no quantity and no range |
| `[schema error]: Unexpected <property> on heartbeat <item>` | E | As above |
| `[schema error]: Unknown link type <word>, expected <types> or newer tools` | E | The `type` of a link or an output is not known. A firmware that is newer than the tools can have it |
| `[range error]: Invalid size <n>, expected 2 to 16` | E | The `size` of a vector is out of range. The code is `[schema error]` for a value that is no integer |
| `[schema error]: Unexpected size on <type> <item>` | E | Only a `float` has a size |
| `[schema error]: Unexpected <property> beside size of <item>` | E | `min`, `max` or `downsample=#true` of a vector |
| `[range error]: Invalid list <n>, expected 0 or 1` | E | The least number of inputs of a list is out of range. The code is `[schema error]` for a value that is no integer |
| `[schema error]: Unexpected optional beside list of <item>` | E | A list has a least number of inputs in place of it |
| `[schema error]: Unexpected arg <name> after list <name>` | E | A list is the last argument |
| `[schema error]: Unexpected unit on <type> <item>` | E | Only a `float` has a [unit](#units-of-angular-velocities) |
| `[schema error]: Unexpected unit beside quantity <quantity> of <item>, expected angle/time` | E | The quantity has no choice of units, or has a variable |
| `[schema error]: Invalid keyword <word>, expected Hz, rpm` | E | The unit is not known |
| `[schema error]: Unexpected rate on dir=in <item>` | E | The schedule has its rate from its source |
| `[range error]: Invalid value <value> of <property>, expected above 0` | E | A `rate` or `factor` is 0 or negative |
| `[schema error]: Unexpected <property> on type <type> of <item>` | E | Another type of peripheral has the `rate`, `factor`, `mode` or `edge` |
| `[schema error]: Unexpected factor without rate from argument` | E | The rate is a number or missing |
| `[schema error]: Invalid keyword <word>, expected capture` | E | The `mode` is not known |
| `[reference error]: Invalid rate <name>, expected number or int constant` | E | The module has no such argument, or it is optional or of another kind |
| `[schema error]: Unexpected <item> in version 1, expected version 2` | E | `<item>` is `privileged`, `class`, `warning`, `symbol`, `size`, `list`, `unit`, `type arming`, `type heartbeat`, or `rate`, `factor`, `mode` or `edge` of a peripheral |
| `[schema error]: Invalid keyword <word>, expected dangerous` | E | The class is not known |
| `[schema error]: Invalid keyword <word>, expected param` | E | The `when` of a `symbol` is not known |
| `[schema error]: Duplicate symbol <case>` | E | `<case>` is `without when` or `with when=param` |
| `[schema error]: Missing symbol without when` | E | A module has only the symbol with `when=param` |
| `[schema error]: Invalid keyword <word>, expected float, bool, int` | E | A constant has another type, such as `arming` or `heartbeat` |
| `[schema error]: Unexpected control character in warning` | E | A line break, a tab or another control character |
| `[schema error]: Unexpected default on optional <item>` | E | `-` leaves out an optional constant |

### Families and chips

| Error | Severity | Condition |
| - | - | - |
| `[schema error]: Unexpected <item> on type <type>` | E | `shared` of a `unit` is for the type `pwm`, and `edge` for the type `gpio` |
| `[schema error]: Expected property shared or max of edge` | E | An `edge` has none of them, or both |
| `[reference error]: Unknown <item> <name>` | E | No family, peripheral type, resource kind or resource has the name |
| `[reference error]: Unknown <item> <name> of <owner>` | E | The kind, type or instance has no such unit, instance or variant |
| `[name error]: Duplicate <item> <name>` | E | An instance, variant, unit, pin group or memory region is given twice. An instance also has a name other than those of the pin groups |
| `[range error]: Invalid value <n> of <property>, range <min> to <max>` | E | An `af`, `channel`, `channels`, `members`, `storage`, `first` or `max` is out of range |
| `[range error]: Invalid members <n>, expected 1 to <max>` | E | `members` of a `with` node is out of range. The code is `[schema error]` for a value that is no integer |
| `[schema error]: Missing unit names after with <kind>` | E | A `with` node has `members` and names no unit |
| `[hardware error]: Invalid pin group of <type>, <reason>` | E | The type has other slots than one pin, or named instances |
| `[hardware error]: Invalid instance of <type>, type has pin group` | E | A pin group and a named instance have the same type |
| `[hardware error]: Invalid type <type> of <instance>, expected <type>` | E | The variants of an instance have different types |
| `[hardware error]: Unknown slot <slot> of <type>` | E | An option names no slot of the type |
| `[hardware error]: Invalid resource <resource> in slot <slot> of <instance>` | E | The resource is of another kind than the slot |
| `[hardware error]: Conflicting option <resource> of <slot>` | E | A slot has the resource twice, with different properties |
| `[hardware error]: Missing option of slot <slot> in <instance>` | E | No resource fits the slot |
| `[hardware error]: Invalid instance <instance>, <n> options, expected at most 255` | E | Limit of the firmware |
| `[hardware error]: Missing unit of <instance>, expected storage argument <n>` | E | The type numbers its instances by this argument |
| `[hardware error]: Invalid unit <value> of <instance>, expected int from <n>` | E | The argument is not such a number |
| `[hardware error]: Invalid units of <kind>, <reason>` | E | The units do not fit the name template, or have more than 65534 members in all |
| `[hardware error]: Invalid unit "" of <kind> for name with {unit}` | E | The name template needs the name of the unit |
| `[hardware error]: Missing variant of <instance>` | E | The chip does not select one of the variants |
| `[hardware error]: Missing variant of <instance> in one of its declarations` | E | Of several declarations each needs `variant` |
| `[hardware error]: Unexpected variant <variant> of <instance>` | E | The instance has no variants |
| `[hardware error]: Unknown resource <resource> of <instance> on chip <chip>` | E | The chip lacks the unit of an option; at the option, once per unit |
| `[hardware error]: Missing option of arg <slot> in <instance> on chip <chip>: every <kind> beyond members` | E | `members` leaves out every option of the slot; at the declaration of the instance |
| `[hardware error]: Unknown unit <unit> of <type> on chip <chip>` | E | A pin group uses a unit that the chip lacks |
| `[hardware error]: Invalid resource order of chip <chip>, <resource> before <resource>` | E | The numbers of the resources are not in the order of their names |
| `[hardware error]: Invalid resource name <resource>, expected at most 15 bytes` | E | Limit of the firmware |
| `[hardware error]: Invalid resources of chip <chip>, <n> claims, expected at most 65536` | E | Limit of the firmware |
| `[hardware error]: Unexpected <node> in chip <chip> with memory=host` | E | Such a chip has no `flash` and no `ram` |
| `[hardware error]: Invalid sectors, <n> bytes in all, expected <n>` | E | The sum of the sectors differs from `size` |
| `[hardware error]: Invalid l1conf, <n> bytes, expected whole sectors at end of flash` | E | No run of sectors at the end of the flash has this size in all |
| `[hardware error]: Invalid l1conf, <n> bytes, expected at least one sector left for program` | E | `l1conf` is the size of the whole flash |
| `[hardware error]: Invalid region <region>, end <address> above 0x100000000` | E | The region leaves the address space |
| `[hardware error]: Overlapping regions <region> and <region>` | E | Two memory regions share addresses |

### Boards

| Error | Severity | Condition |
| - | - | - |
| `[schema error]: Invalid kind <kind> of disk <disk>, expected <kind>` | E | `int` is the kind of the disk `int` only |
| `[reference error]: Unknown disk <disk>` | E | An `usb-msc` node names a disk without a `disk` node |

## Compatibility of modules

Two catalogs are compatible for a configuration when every module type that it
uses has the same arguments and outputs in both, in the same order: name,
kind, type with its [size](#vectors), direction of a schedule, whether the
argument is optional, and the least number of inputs of a [list](#lists-of-inputs).
Documentation, `class`, `warning`, `symbol`, quantities, units, ranges, defaults, `rate`
and `downsample` do not count, since the firmware does not contain them.

| Error | Severity | Condition |
| - | - | - |
| `[compatibility error]: Missing module <module>` | E | The other catalog does not have it |
| `[compatibility error]: Expected <item> as argument <n> of <module>, found <item>` | E | The first argument that differs. `<item>` is `nothing` past the last one |
| `[compatibility error]: Expected <item> as output <n> of <module>, found <item>` | E | The first output that differs |
