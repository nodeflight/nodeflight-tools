# Descriptions of nodeflight-fw

`nodeflight-fw` defines the formats `.nfmod`, `.nfunits`, `.nfperiph`,
`.nfchip` and `.nfboard`; the [index](README.md) names the documents. The
tools check the files by the rules of the firmware build, and report the
errors as [diagnostics](common.md#diagnostics) with the texts below.

The tables of [Common rules](common.md#errors-of-every-format) hold for these
formats as well. A `name` in them is a C identifier, and a `<type>` can also
be `quantity`, `name template`, `unit`, `storage argument`, `address`, `size`
or `sectors`.

## Checks

- Every chip of an `.nfchip` file is checked, not only the target. The file is
  checked against the peripheral types of all `.nfperiph` files, once these
  have no errors.
- The names of quantities are checked when a `.nfunits` file is given.
- A variable in the quantity of an output is in an argument, or is the whole
  quantity of an output of the module; see [Free quantities](#free-quantities).
- An `int` limit or default is in the range of `int32_t`, and a `float` one
  rounds to a finite binary32 value.
- The comparison of `.nfboard` with the boot file and with the build of its
  deployment is left to the firmware build.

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
module sim_in {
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
| `[schema error]: Missing text of <item>` | E | A `doc` or a `symbol` is empty or has only spaces |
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
| `[schema error]: Unexpected default on optional <item>` | E | `-` leaves out an optional constant |

### Families and chips

| Error | Severity | Condition |
| - | - | - |
| `[reference error]: Unknown <item> <name>` | E | No family, peripheral type, resource kind or resource has the name |
| `[reference error]: Unknown <item> <name> of <owner>` | E | The kind, type or instance has no such unit, instance or variant |
| `[name error]: Duplicate <item> <name>` | E | An instance, variant, unit, pin group or memory region is given twice. An instance also has a name other than those of the pin groups |
| `[range error]: Invalid value <n> of <property>, range <min> to <max>` | E | An `af`, `channel`, `channels`, `members`, `storage` or `first` is out of range |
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
kind, type, direction of a schedule, and whether the argument is optional.
Documentation, quantities, ranges and defaults do not count, since the
firmware does not contain them.

| Error | Severity | Condition |
| - | - | - |
| `[compatibility error]: Missing module <module>` | E | The other catalog does not have it |
| `[compatibility error]: Expected <item> as argument <n> of <module>, found <item>` | E | The first argument that differs. `<item>` is `nothing` past the last one |
| `[compatibility error]: Expected <item> as output <n> of <module>, found <item>` | E | The first output that differs |
