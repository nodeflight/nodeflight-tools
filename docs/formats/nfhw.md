# Hardware, `.nfhw`

Peripheral instances with their pins and DMA streams, for the blocks of the
top graph. Types, paths and the canonical form: [Common rules](common.md).

## Nodes

| Node | Parent | Arguments | Count | Order | Meaning |
| - | - | - | - | - | - |
| `nodeflight-hw` | file | none | 1 | | Format node |
| `doc` | file | text | 0..1 | | Description |
| `peripheral` | file | name | 0..n | sorted | One peripheral; the name is its tag |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-hw` | `version` | int | yes | `1` |
| `peripheral` | `instance` | name | yes | Instance of the chip: `uart3`, `tim4_ch1` |
| `peripheral` | `<slot>` | name | no | Resource in the slot of that name: `pin_tx=pin_d08` |

Groups of the canonical form: `nodeflight-hw`, `doc`; `peripheral`.

## Rules

- The `.nfchip` file of the catalog gives the instances of the chip, their
  peripheral type and the resources that each slot accepts. The `.nfperiph`
  file of the type gives the slots, its `arg` nodes. Slots keep the order of
  the file; a tool that adds one inserts it at its place in the order of the
  type.
- A left-out slot has no resource: `pin_none` or `dma_none`, by the kind of
  the slot. These two values are the default of a slot, so the canonical form
  leaves them out.
- A block uses a peripheral by its tag. A tag that this file does not have is
  looked up in the `per` lines of `int/defaults.nfnet` of the catalog. A
  `peripheral` with the tag of such a line replaces it.
- One block argument uses a tag. Every instance and every resource is in use
  once, over the tags that blocks use and those that `mod` lines of the `/int`
  files of the load use.

## Compiled line

A tag of this file that a block uses gives one `per` line: the tag, the
instance, then one resource per slot in the order of the peripheral type.

```
#@ origin bench.nfhw peripheral=bench_tim
per bench_tim tim4_ch1 pin_none dma_none
```

The path of the annotation is the project path. A tag of `int/defaults.nfnet`
gives no line.

## Shared hardware

The channels of one timer have one rate and one mode, and pins can share an edge
interrupt. The compiler reports two blocks that ask for different things, which the
firmware would refuse at the load.

- It compares what the [descriptions](descriptions.md#shared-hardware) of the catalog
  tell. A catalog or a module that tells nothing gives no error.
- Equal rates are necessary, not sufficient. Whether the timer has a rate at all, and with
  the resolution that each module needs, only the firmware knows.
- Only peripherals in use count, with those of modules in the `/int` files of the catalog.
  For these, `<block>` is the tag.
- `nfutil check` compares the modules of a [netlist](../nfutil.md#catalog-of-a-netlist)
  in the same way.

## Errors

| Error | Severity | Condition |
| - | - | - |
| `[hardware error]: Unknown instance <instance>` | E | The target has no such instance |
| `[hardware error]: Unknown slot <slot> of <type>` | E | The peripheral type has no such slot, whatever its value |
| `[hardware error]: Invalid resource <resource> in slot <slot> of <instance>` | E | The slot does not accept the resource |
| `[hardware error]: Missing slot <slot> of <instance>` | E | The slot is left out and does not accept `pin_none` or `dma_none`. Not reported beside an unknown slot, which may be the missing one |
| `[hardware error]: Duplicate resource <resource>, also in <tag>` | E | Two tags in use have the resource; at the slot of the later one in this file, or at the `arg` when both tags are of `int/defaults.nfnet` |
| `[hardware error]: Duplicate instance <instance>, also in <tag>` | E | Two tags in use have the instance, whatever its type; at the `instance` of the later one in this file, or at the `arg` when the later tag is of `int/defaults.nfnet`. The resources that both have are not reported beside it |
| `[hardware error]: Duplicate use of <tag>, also in <block>` | E | Two block arguments use the tag; at the `arg` |
| `[hardware error]: Different rates on one timer, <rate> Hz of <block> on <instance>, <rate> Hz of <block> on <instance>` | E | See [Shared hardware](#shared-hardware); at the `instance` of the later tag in this file, or at the `arg` when it is of `int/defaults.nfnet` |
| `[hardware error]: Different modes on one timer, <mode> of <block> on <instance>, <mode> of <block> on <instance>` | E | One module captures the signal on its pin, the other only drives it; at the same place |
| `[hardware error]: Duplicate edge interrupt of <block> on <instance>, also of <block> on <instance>` | E | Two pins that share an edge interrupt wait for an edge; at the same place |
| `[hardware error]: Too many edge interrupts with <block> on <instance>, expected at most <n>` | E | More pins wait for an edge than the chip has interrupts for; at the same place |
| `[hardware info]: Unused peripheral <tag>` | I | No block uses the tag. Only for a project without errors |

## Example

`servo-wave.nfhw`:

```kdl
// Hardware assignment of the NUCLEO-F722ZE test bed
nodeflight-hw version=1
doc "MPU-6500 on SPI4, servos on TIM2 CH1 (PA0) and TIM3 CH3 (PB0)."

peripheral motion_cs instance=gpio_d04 pin=pin_d04
peripheral motion_int instance=gpio_c00 pin=pin_c00
peripheral motion_spi instance=spi4 pin_sck=pin_e02 pin_mosi=pin_e06 pin_miso=pin_e05 dma_tx=dma_2_4 dma_rx=dma_2_3
peripheral pwm1 instance=tim2_ch1 pin=pin_a00
peripheral pwm2 instance=tim3_ch3 pin=pin_b00
```
