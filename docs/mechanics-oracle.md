# Redstone and physics against the official server

`tools/mechanics_oracle` runs the official 26.3 server and Ferrite side by side, builds the same
small structures on both, and compares every tick. The official server is only watched from the
outside: its blocks as a client sees them, and its entities and containers as commands print them.

```sh
python3 tools/mechanics_oracle/oracle.py cases  --ferrite <server>
python3 tools/mechanics_oracle/oracle.py random --ferrite <server> --seed 0 --count 10000 --shrink 0
python3 tools/mechanics_oracle/oracle.py steps  --ferrite <server> --steps <file> --show 40
```

`cases` are contraptions picked by hand. `random` grows a structure by one block per tick from a
seed, then switches single blocks; `--shrink` makes the ones that differ smaller. `steps` replays
such a structure and prints what each server did. A report line reads `official / ferrite`.

## What counts as the same

A structure is the same when every block, entity and container agrees in every tick. The official
server runs twice. Where those two runs differ from each other, chance is at work (drops, the
spread of a dropper, the shape of an explosion), and that kind of thing is left out for that
structure from that tick on.

Three differences are not chance between two official runs, but are not a fault either:

- An item that lies on the ground moves only every fourth tick, and its entity id says which one.
  Ferrite runs four times with ids shifted by zero to three, and the best run counts.
- A server that the machine keeps waiting for more than a tick shows a whole batch shifted by one
  tick. Such a batch agrees when it runs again on an idle machine.
- Hoppers count their cooldown in different places, and Ferrite works out a comparator's output
  anew instead of saving it. Neither is compared.

## Results

Structures that agree in every tick, 2026-12-29. Structures that differed ran again, because a
busy machine shifts whole batches by a tick; the numbers count those that agreed in either run.

| Structures | At the start | Now |
|---|---:|---:|
| Random, seeds 0 to 399 | 154 | 397 |
| Random, seeds 1000 to 10999 | not measured | 9,810 of 10,000 |
| Random, seeds 20000 to 20999, not looked at while fixing | not measured | 985 of 1,000 |
| Picked by hand | not measured | 231 of 241 |

Seeds 0 to 399 last ran before the final round of fixes. The last fix, about a wire beside another
one that cannot stay, was checked with the structures that still differed and with seeds 20000 to
20999, not with all 10,000 again.

With 800 clocks running, a tick takes 6.9 to 7.5 ms of processor time, and took 6.8 ms before these
changes.

## What was wrong

- **Who hears of a change.** Torches, wires, diodes and observers notify cells two steps away, those
  right beside them hear last, and a block that a command sets does not notice what is around it.
- **Order.** A wire turns its sides at once and gets its power later. Observers see a change
  before the block that changed asks for a tick of its own. A block may ask for its next tick
  while the one of this moment has not run yet.
- **Rails** neither joined nor curved when they were placed.
- **Fluids** beside or two steps from a component that switches or goes now tick, in the same order.
  Water that washes away a torch wakes the water around the torch first.
- **Pistons** lose their base with their head and the reverse, and answer only when told.
- **Dispensers** look for power only when they are told of a change.
- **Diodes, wires and rails** without a block below stay until something beside them changes.
- **Components due in the same tick** run one after the other, and what one changes is heard before
  the next one runs. They all used to run first.
- **A piston that draws back** keeps holding a torch on its side, as an extended one does.
- **Observers** see note blocks and other neighbours that only take another shape.
- **Falling blocks** look once more whether something holds them when their time is up, and
  redstone hears that they left.

`crates/ferrite-server/src/game/redstone/orders.rs` holds a test for these rules that needs no
official server.

## Known differences

- A wall torch that a command sets without a wall, beside two wires: only one wire turns on the
  official server, both do on Ferrite.
- The order in which a sponge drinks from several waterlogged blocks beside it, and which of the
  cells that water flows into in the same tick stay wet beside a sponge.
- A torch without support that breaks because something is set beside it still powers that for a
  moment on one of the two servers.
- A torch clock that burns out, and a furnace that a hopper fills, can be one tick off.
- A few circuits of pistons, wires and lamps that switch several times within one tick.
- Mobs do not fall in the same order as on the official server, and boats and shulkers carry
  entities only when they move as vehicles.
- All commands of one function settle together on Ferrite, and one by one on the official server.

Not covered: structures that run while regions merge or split. The boxes lie across chunk borders,
but all of them are in one region.
