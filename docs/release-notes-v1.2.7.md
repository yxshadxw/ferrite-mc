# Ferrite 1.2.7

> Command fixes: `execute in` now writes in the named dimension, block tests follow it, and
> `/data` refuses to write player data like vanilla.

## Fixed

- **`execute in <dimension>` writes in the right world.** `/setblock`, `/fill`, `/clone` and
  `/place` after `execute in` now run in the named dimension instead of the sender's world.
  The target chunk is loaded first, so the command also works when nobody is in that dimension.
  The same-world path is unchanged.
- **Block tests follow `execute in`.** `if block`, `if blocks`, `if data block`, `if biome`,
  `if items`, `positioned over` and `/data get block` read the dimension the chain moved to.
  Before this, they always read the sender's world, which is why `execute if block` failed in
  the nether and the end.
- **`/data` no longer writes player data.** `/data merge`, `/data modify` and `/data remove`
  on a player fail with `Unable to modify player data`, as in vanilla. Reading a player's data
  with `/data get` still works.

## Command blocks

`execute in` inside a command block still reads the command block's own world. Command blocks
have no handle on the other dimensions, so this part is unchanged.

## Tests

- New: `execute_in_switches_the_world_block_conditions_read`,
  `execute_in_routes_block_writes_to_the_named_dimension`.
- Updated: the `/data` player test now expects the vanilla refusal.
- `cargo test --workspace`: 3255 passed, 1 failed
  (`shipped_ferrite_server_runs_typical_and_nms_fixtures_end_to_end`, the plugin fixture test
  that fails without the local NMS fixture; it failed before this change too).
- Verified on a running server with a wire client: nether `/setblock` reports
  `Changed the block at 0, 100, 0`, `if block` matches in the nether, does not match in the
  overworld, and `/data modify entity` reports `Unable to modify player data`.

## Performance

New baseline measured with `ferrite-bench --cli` (200 bots, superflat, 30 s):
average 3.490 ms per tick, p99 15.439 ms, tick budget 7.0 %. See
[`perf/2026-12-13/README.md`](perf/2026-12-13/README.md). The earlier benchmark documents were
removed because the baseline changed; their numbers are not carried over.
