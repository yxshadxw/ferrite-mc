# Ferrite 1.3.0

A large release: protection against misbehaving clients, datapacks, upgrades of older worlds, closer vanilla behaviour, and less memory. Protocol (Minecraft Java 26.3, 777) and the `.fworld` format are the same as in 1.2.23.

**Update if your server is reachable from the internet.** 1.2.23 and older lack the limits below.

## Protection

- Limits per connection on packets, bytes, frame size before login and list lengths (`[rate-limits]` in `ferrite.toml`).
- Bounds on packets waiting for the world loop and on how many parts one command may chain.
- When a region fails, the server writes `crash-reports/`, saves everything else and stops. The failed region keeps its last save.
- Fuzz tests for 11 parsers run on every change.

## New

- Datapacks: loot, recipes, advancements, tags, registries, dimensions and world generation.
- `ferrite-server convert upgrade <world> <new-folder>` for Java 1.13 to 26.2 worlds. Keep a backup; see [world upgrade](https://github.com/yxshadxw/ferrite-mc/blob/v1.3.0/docs/world-upgrade.md).
- Plugins: many more events, recipes, inventories, item metas and world access. Tasks of Folia plugins run on the region that owns them.
- Statistics, and scoreboard criteria that count by themselves.
- `/mspt` and `/metrics` show region ticks (`ferrite_region_mspt_10s`, `ferrite_region_tps_5s`). `ferrite_mspt_10s` covers only the global tick.

## Closer to vanilla

- Redstone, pistons, fluids and falling blocks follow the official order: 9,810 of 10,000 random structures agree in every tick.
- Sculk vibrations, shields, damage by difficulty, fire, lightning, skeleton horse traps, portals, world borders, maps, villager offers and most commands.

## Faster and smaller

Shared 12-vCPU Xeon 8358, Linux. Both versions ran in turns with the same bot client.

| Metric | 1.2.23 | 1.3.0 |
|---|---:|---:|
| Peak memory, 800 bots, view 10 (bots included) | 954 MiB | **603 MiB** |
| Peak memory, 2,000 bots in one group | 2,046 MiB | **1,071 MiB** |
| Peak memory, 400 bots | 659 MiB | **496 MiB** |
| Fresh Overworld terrain, 12 threads (256 chunks) | 293 chunks/s | **321 chunks/s** |
| New server, join as the port opens, 25 nearest chunks | 0.70 s | **0.64 s** |
| Join p50, 100 bots | 9.2 ms | **7.9 ms** |

## Worse

| Metric | 1.2.23 | 1.3.0 |
|---|---:|---:|
| Average tick, 800 bots, view 10 | 9.1 ms | 11.7 ms |
| p99 tick, 800 bots, view 10 | 17.0 ms | 19.8 ms |
| Average tick, 800 bots standing still | 3.5 ms | 5.0 ms |
| Server CPU, 400 bots | 0.44 cores | 0.58 cores |
| Server CPU, 2,000 bots in one group | 1.27 cores | 1.61 cores |
| Join p99, 400 bots | 34 ms | 60 ms |

The average tick is 20–45% longer in all 13 bot scenarios. The budget is 50 ms. One part is work that 1.2.23 did outside its measured tick; the rest is spread over many small costs, mostly of vanilla behaviour that 1.2.23 lacked.

With 2,000 bots spreading out or fighting on 12 cores shared with the bots, 1.3.0 runs 18.3 and 19.1 ticks per second instead of 20.

## Before you update

- Building from source needs one new data extraction: `cargo run -p ferrite-fetch -- --force`.
- Linux: large pages are now off for the server, which saves memory and costs about 1 ms per tick. `MIMALLOC_ALLOW_THP=1` turns them back on.
- Release packages start on the extracted data of 1.2.23. Recipes and advancements in that data are older; `ferrite-server fetch --force` extracts it again.

Full report: [`perf/v1.3.0`](https://github.com/yxshadxw/ferrite-mc/blob/v1.3.0/docs/perf/v1.3.0/README.md).
