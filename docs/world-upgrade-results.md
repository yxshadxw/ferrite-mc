# Offline world upgrade measurements

These tests cover one small world per Java release from 1.13 through 26.2.
They do not establish full DataFixerUpper compatibility. See the
[importer guide](world-upgrade.md) for safety limits and reproduction steps.

## Method

Each official source server generated a fixture with seed 1234, flat terrain
requested, and structures disabled. The fixture contains a chest at (1,70,1)
with three apples, a tagged armor stand and a score of five. Each server was
stopped before copying its world. The 26.3 reference ran with
`--forceUpgrade` on one copy, loaded the spawn area and saved. Ferrite
converted the original into a new directory. Independent SHA-256 digests
of the sorted source paths and file hashes matched before and after conversion
for all 50 fixtures.

The comparator pairs files by relative path and region records by slot.
It compares decoded tags before any server opens the converted copy.
A missing or extra file counts once. Compound lists compare by index and
record length separately. Other lists and arrays count as one value.
No volatile NBT fields are filtered. The comparison excludes JSON and
other non-NBT files. Missing means absent from Ferrite relative to the
official result. Extra means present only in Ferrite. Counts include
additional Ferrite save files and changes made by running the official server.

Both Ferrite and the official 26.3 server opened separate converted copies
for all 50 versions. Console queries returned the chest contents, armor
stand and score on both servers for each release. The final logs had no
ERROR entries. During retesting, early entity queries on 1.21.2 and 1.21.4
missed the armor stand while the chest was already available. Both passed
on fresh copies after waiting for entity activation. The repeatable harness
now probes the entity before querying the loaded world.

## Findings

| Source versions | Paired records | Exactly equal | Differences |
| --- | ---: | ---: | ---: |
| 1.13 to 1.17.1 | 26,303 | 75 | 872,370 |
| 1.18 to 26.2 | 38,255 | 34,121 | 34,215 |
| Total | 64,558 | 34,196 | 906,585 |

There were 569,255 type differences, 109,459 missing entries, 96,594 value
differences, 96,579 extra entries and 34,698 length differences. Counts
describe comparison events. One record can contribute many events.

* In older reference chunks outside the loaded area, new sections can be
  appended with an Int Y after existing sections. Ferrite sorts sections
  and requires Byte Y. Different list positions also change the palettes
  compared. In loaded chunks the official server can serialize a string
  palette where the offline importer writes compounds.
* Missing ticks, old carving masks, light data, generation settings and
  unfinished terrain need separate investigation. Differences in these
  fields can change gameplay. Passing the fixture does not validate them.
* The importer reported 6,193 missing biome arrays with plains fallback,
  59 opaque files copied, 11 legacy flat generator options retained and
  11 retired game rules retained. No unreadable chunk was reported.
* The first Java load exposed obsolete chunk statuses in 1.13 and invalid
  game rule keys in 13 releases. The follow-up runs used corrected status
  mappings and isolated retired rules. Two extra 1.21.8 oracle runs with
  remote fire ticks enabled gave radius -1 with fire on and 0 with fire off.
* A separate 1.18 fixture with synthetic player data was opened on both
  servers. A loopback protocol 777 login and console queries confirmed
  seven apples in slot zero. No other release had a live player inventory
  check. Active raids, complex inventories and modded saves need broader
  fixtures.

See the [full counts by field and release](world-upgrade-differences.csv) for all 155 categories and paths.

## Most frequent differences

| Category and field | Count |
| --- | ---: |
| type region.sections[].Y | 559381 |
| value region.sections[].Y | 46139 |
| value region.sections[].block_states.palette | 41012 |
| length region.sections[].block_states.palette | 34694 |
| extra region.yPos | 25230 |
| extra region.Entities | 24203 |
| missing region.entities | 23791 |
| missing region.sections[].block_states.data | 17355 |
| extra region.sections[].block_states.data | 17351 |
| missing region.CarvingMasks | 15787 |
| missing region.LiquidsToBeTicked | 13266 |
| missing region.ToBeTicked | 13266 |
| extra region.LiquidsToBeTicked | 9834 |
| extra region.ToBeTicked | 9834 |
| missing region.block_ticks | 9772 |
| missing region.fluid_ticks | 9772 |

## Per-release results

Fixture checks decode the spawn chunk, chest, stacks, armor stand and
Ferrite entity companion. Issues count importer warnings separately from
NBT differences.

| Source | DataVersion | Paired | Equal | Missing | Extra | Type | Value | Length | Issues | Fixture |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 1.13 | 1519 | 979 | 3 | 3996 | 3684 | 19895 | 5977 | 1690 | 5 | pass |
| 1.13.1 | 1628 | 980 | 4 | 3998 | 3672 | 19920 | 5953 | 1692 | 5 | pass |
| 1.13.2 | 1631 | 980 | 4 | 3998 | 3672 | 19920 | 5953 | 1692 | 5 | pass |
| 1.14 | 1952 | 1039 | 4 | 3757 | 3082 | 20937 | 4992 | 1994 | 2 | pass |
| 1.14.1 | 1957 | 905 | 4 | 4439 | 2630 | 18123 | 3239 | 1726 | 2 | pass |
| 1.14.2 | 1963 | 1530 | 4 | 6374 | 5192 | 34253 | 3358 | 1850 | 2 | pass |
| 1.14.3 | 1968 | 1530 | 4 | 6372 | 5204 | 34227 | 3359 | 1850 | 2 | pass |
| 1.14.4 | 1976 | 1530 | 4 | 6374 | 5192 | 34253 | 3358 | 1850 | 2 | pass |
| 1.15 | 2225 | 1530 | 4 | 6374 | 5192 | 34253 | 3359 | 1850 | 565 | pass |
| 1.15.1 | 2227 | 1530 | 4 | 6372 | 5204 | 34227 | 3360 | 1850 | 565 | pass |
| 1.15.2 | 2230 | 1530 | 4 | 6372 | 5192 | 34253 | 3359 | 1850 | 565 | pass |
| 1.16 | 2566 | 1530 | 4 | 6369 | 5205 | 33104 | 3348 | 1850 | 564 | pass |
| 1.16.1 | 2567 | 1530 | 4 | 6371 | 5193 | 33128 | 3347 | 1850 | 564 | pass |
| 1.16.2 | 2578 | 1530 | 4 | 6370 | 5193 | 33127 | 3350 | 1850 | 564 | pass |
| 1.16.3 | 2580 | 1530 | 4 | 6370 | 5193 | 33127 | 3350 | 1850 | 564 | pass |
| 1.16.4 | 2584 | 1530 | 4 | 6370 | 5193 | 33127 | 3348 | 1850 | 564 | pass |
| 1.16.5 | 2586 | 1530 | 4 | 6370 | 5193 | 33127 | 3350 | 1850 | 564 | pass |
| 1.17 | 2724 | 1530 | 4 | 5510 | 4306 | 33127 | 3349 | 1850 | 564 | pass |
| 1.17.1 | 2730 | 1530 | 4 | 5510 | 4306 | 33127 | 3348 | 1850 | 564 | pass |
| 1.18 | 2860 | 546 | 508 | 121 | 17 | 0 | 638 | 0 | 1 | pass |
| 1.18.1 | 2865 | 546 | 508 | 121 | 17 | 0 | 620 | 0 | 1 | pass |
| 1.18.2 | 2975 | 2042 | 2004 | 121 | 16 | 0 | 614 | 0 | 1 | pass |
| 1.19 | 3105 | 2042 | 2005 | 121 | 13 | 0 | 614 | 0 | 1 | pass |
| 1.19.1 | 3117 | 2042 | 2005 | 121 | 13 | 0 | 614 | 0 | 1 | pass |
| 1.19.2 | 3120 | 2042 | 2004 | 145 | 37 | 0 | 621 | 0 | 1 | pass |
| 1.19.3 | 3218 | 2042 | 2005 | 121 | 13 | 0 | 614 | 0 | 1 | pass |
| 1.19.4 | 3337 | 2042 | 2005 | 121 | 13 | 0 | 638 | 0 | 1 | pass |
| 1.20 | 3463 | 2042 | 1501 | 46 | 1525 | 0 | 614 | 0 | 1 | pass |
| 1.20.1 | 3465 | 2042 | 1501 | 25 | 1525 | 0 | 614 | 0 | 1 | pass |
| 1.20.2 | 3578 | 2042 | 1500 | 70 | 1549 | 0 | 639 | 0 | 1 | pass |
| 1.20.3 | 3698 | 2042 | 1501 | 19 | 1525 | 0 | 615 | 0 | 1 | pass |
| 1.20.4 | 3700 | 2042 | 1501 | 46 | 1525 | 0 | 614 | 0 | 1 | pass |
| 1.20.5 | 3837 | 858 | 797 | 19 | 86 | 0 | 614 | 0 | 2 | pass |
| 1.20.6 | 3839 | 858 | 796 | 70 | 110 | 0 | 633 | 0 | 2 | pass |
| 1.21 | 3953 | 858 | 797 | 19 | 86 | 0 | 614 | 0 | 2 | pass |
| 1.21.1 | 3955 | 858 | 797 | 46 | 86 | 0 | 623 | 0 | 2 | pass |
| 1.21.2 | 4080 | 859 | 797 | 49 | 86 | 0 | 639 | 0 | 2 | pass |
| 1.21.3 | 4082 | 859 | 796 | 73 | 110 | 0 | 616 | 0 | 2 | pass |
| 1.21.4 | 4189 | 859 | 797 | 49 | 86 | 0 | 638 | 0 | 2 | pass |
| 1.21.5 | 4325 | 861 | 798 | 62 | 101 | 0 | 638 | 0 | 2 | pass |
| 1.21.6 | 4435 | 861 | 799 | 38 | 77 | 0 | 613 | 0 | 2 | pass |
| 1.21.7 | 4438 | 861 | 798 | 35 | 101 | 0 | 614 | 0 | 2 | pass |
| 1.21.8 | 4440 | 861 | 799 | 11 | 77 | 0 | 613 | 0 | 2 | pass |
| 1.21.9 | 4554 | 749 | 683 | 39 | 32 | 0 | 1242 | 1 | 1 | pass |
| 1.21.10 | 4556 | 749 | 684 | 15 | 8 | 0 | 1241 | 1 | 1 | pass |
| 1.21.11 | 4671 | 750 | 687 | 10 | 4 | 0 | 1215 | 0 | 1 | pass |
| 26.1 | 4786 | 750 | 686 | 35 | 31 | 0 | 1242 | 1 | 1 | pass |
| 26.1.1 | 4788 | 750 | 687 | 11 | 7 | 0 | 1241 | 1 | 1 | pass |
| 26.1.2 | 4790 | 750 | 687 | 7 | 3 | 0 | 1216 | 0 | 1 | pass |
| 26.2 | 4903 | 750 | 688 | 7 | 2 | 0 | 1216 | 0 | 1 | pass |
