# Ferrite 1.2.15

> Focused follow-up release: fixes the flaky hard-mode zombie XP test that failed CI, and
> adds further tick-path and worldgen micro-optimizations. On same-host `release-dev`
> profile runs (not a matched A/B, no LTO), 800-bot view-10 average tick was 8.47 ms vs
> 8.86 ms in the previous profile run, p99 was 14.47 ms vs 16.41 ms, and terrain+surface was
> 2.32 ms/chunk vs 2.33 ms with the same bit-exact hash `7f1092f91dd440a0`. The full
> 13-scenario benchmark matrix remains the [v1.2.14 report](perf/v1.2.14/README.md);
> 1.2.15 has no new full release-binary benchmark run. See the
> [v1.2.15 perf note](perf/v1.2.15/README.md) for the release benchmark status and links.

## CI fix

`game::region::tests::a_mob_a_player_killed_drops_experience_and_others_do_not` failed on
Linux CI (`Zombie baby false: 7`, expected 5) and passed on other runs. The test creates a
zombie with `mob::new_mob` (Hard difficulty), and vanilla `Zombie.populateDefaultEquipmentSlots`
gives it a 5% chance of an iron main-hand weapon. `mob_reward_with_equipment` adds `1..=3` XP
for every equipped slot, so the spawned gear made the total 6–8 instead of 5. Game behavior
matches vanilla and was not changed; the test now clears the rolled main-hand stack (via
`mob::set_equipment_stack`) so it checks the base reward only. The test was run 5 times in a
row locally after the fix.

## Tick-path changes

- **Entity category scan:** the per-tick entity pass now resolves `data.mob` once and matches
  the mob kind in one place instead of five separate `Option<&MobState>` lookups per entity.
- **Command snapshot sync:** caches the mob reference per entity, adds a zero-gear fast path
  for the equipment change tag, and keeps the existing in-place steady-state update.
- **Random ticks:** reads section states with `PalettedContainer::get_in_bounds` (the sampled
  index is always inside the 16x16x16 section) instead of the bounds-checked `get`, and uses
  a range check instead of `u16::try_from`.
- **Gravity checks:** checks due in chunks outside the simulation distance are parked by
  chunk instead of being re-inserted at the front of the due queue and re-tested every tick.
  They move back to the due queue when their chunk becomes block-ticking (`split`/`merge`
  keep the parked entries with the correct region).

### Measured tick result (`release-dev`, 800 bots, fixture, view 10)

`ferrite-bench --cli 800` with the repo fixture settings, 30 s walk, shared 12-vCPU host.
Previous column is the earlier profile run of `bccc5393` on the same host; single runs,
shared-host drift applies.

| Metric | previous profile run | **v1.2.15 run** |
|---|---:|---:|
| Average tick (ms) | 8.856 | **8.474** |
| p50 / p90 / p99 (ms) | 8.486 / 10.817 / 16.414 | **8.283 / 10.343 / 14.467** |
| max tick (ms) | 59.333 | **37.307** |
| ticks over 50 ms | 1 | **0** |
| peak RSS (MiB) | 973.6 | **928.7** |
| CPU | 739.2% | 736.0% |
| scoped stage total (ms) | 6662.1 | **6480.0** |
| `region-tick` total (ms) | 4921.7 | **4745.3** |
| `region-tick/entities` (ms) | 1860.0 | **1712.2** |

Selected substage totals (same runs): `region-tick/region/refresh` 137.4 → 86.7 ms,
`gr/scan` 21.0 → 19.9 ms, `finish/command-sync` 181.5 → 179.3 ms, `region-random` 807.6 →
796.4 ms, `gr/gravity` 183.9 → 182.5 ms. Some substages moved up within run-to-run variance
(`track/core` 981.4 → 1046.4 ms, `region-fluids` 678.5 → 688.5 ms); the overall tick bench
and entity stage were lower in this run. These numbers are from the fast `release-dev`
profile (no LTO), not the shipped `release` binary.

## Worldgen changes

- **Feature block access:** `World::block_at` and `World::set_world_block` keep a small
  `#[inline(always)]` chunk-local fast path and outline the tile/overlay/neighbour path;
  `World::index` is always inlined.
- **Material surface:** the 8-corner biome distance selection in `Ctx::biome_slow` is
  unrolled with the same floating-point order and strict comparisons.
- **Vegetation patches:** reuse the ground/enclosed position vectors from `Scratch` instead
  of allocating them per patch, and hoist chunk origin/height invariant calculations out of
  the column loop.
- **Preserved output:** `terrain_bench` hash `7f1092f91dd440a0` and the pinned overworld
  full-generation checksum test (`1953490932214804893`) pass unchanged; `ore_features`
  39/39 and `ferrite-worldgen` 56/56 pass.

### Measured worldgen result (`release-dev`, shared host)

| Workload | previous single baseline | **v1.2.15 runs** |
|---|---:|---:|
| `terrain_bench` (64 chunks, best of 5) | 2334.4 µs/chunk | **2321.1, 2321.8, 2322.7 µs/chunk** |
| `worldgen_1t` 1 thread, 64 chunks, steady reps | 39.49–40.83 cps | **38.76–40.28 cps** |
| `terrain_bench` hash | `7f1092f91dd440a0` | **`7f1092f91dd440a0`** |

Terrain+surface measured about 0.5% faster than the earlier single baseline run; full
`worldgen_1t` throughput was within shared-host noise (no clear cps gain claimed). The
previous baseline was one run, so neither delta is a controlled A/B.

## Verification

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `a_mob_a_player_killed_drops_experience_and_others_do_not` passed 5 consecutive runs
- `ferrite-server --lib entity_index`: 9/9; `game::gravity::tests`: 9/9;
  `random_tick`: 30/30; `ore_features`: 39/39
- `ferrite-worldgen --lib`: 56/56
- `overworld_full_generation_checksum_is_stable`: passed (53.7 s)
- `terrain_bench` hash `7f1092f91dd440a0`

Not run in this session: full `cargo test --workspace` (the `ferrite-server` lib suite takes
about 5.5 minutes; the changed areas and the previously flaky test were run instead) and a
full `--release` LTO benchmark.
