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

## Two ways of counting

The strict comparison above counts every tag that is written differently, even
when both spellings mean the same. The second count reads the converted
content the way a server does: each block and biome by position, and each
entity, block entity and item by its fields. It treats equivalent spellings
as equal, such as an absent field and its default value.

| | Compared | Different |
| --- | ---: | ---: |
| Blocks | 6,390,349,824 | 0 |
| Biome cells | 99,849,216 | 0 |
| Entities | 50 | 17 |
| Block entities | 50 | 0 |
| Items | 50 | 0 |

The 17 entities are the armor stands of the releases from 1.13 to 1.16.5. The
only field that differs is `Air`. It rose by about 100 because the official
server ran before saving. Slots that only the official result has are
the 350 chunks per 1.13 release that it generated while running. Four
unfinished chunks were left in the old format by the official server and
converted by Ferrite.

## Strict count

| Source versions | Paired records | Exactly equal | Differences |
| --- | ---: | ---: | ---: |
| 1.13 to 1.17.1 | 27,630 | 9,133 | 64,853 |
| 1.18 to 26.2 | 38,255 | 34,137 | 33,713 |
| Total | 65,885 | 43,270 | 98,566 |

The first version of the importer had 34,196 equal records and 906,585
differences. There remain 44,724 value differences, 17,483 length
differences, 16,415 type differences, 12,433 extra entries and 7,511 missing
entries. Counts describe comparison events. One record can contribute many.

* Most remaining differences are spelling. A block palette can hold plain
  names or compounds, unused palette entries can stay, and a section index
  can be an Int in a chunk that the official server did not load.
* Light, light flags and update times change while the official server runs.
* The importer reported 6,193 missing biome arrays with plains fallback, 59
  opaque files copied and 11 retired game rules retained.

See the [full counts by field and release](world-upgrade-differences.csv) for all 135 categories and paths.

## Record comparison

The fixtures hold few kinds of records. A second test gives the same single
records to the official converter and to Ferrite: every item, block, entity
and block entity id and many field combinations at each format change.
`tools/world_upgrade/FixRecords.java` asks the official 26.3 jar and
`examples/compare_records.rs` compares. 464 of the cases run with the unit
tests. The official converter is only used for these tests.

Ferrite intentionally keeps more than the official converter in these cases:

* The key of a locked container is stored without JSON quotes, so that the
  key still opens it.
* Items and riders stored in fields that the official converter does not
  visit are converted instead of being left in the old format.
* Trusted players of a fox and portal positions get the type that 26.3 reads.
* A chiseled bookshelf item keeps its id in its block entity data.
* Player files are converted at once. The official server waits for the login.

## Village fixture

A 1.17.1 world with villages, three dimensions, containers, trades,
passengers and a player has 1,430 paired chunks. 666 of 138,838,016 blocks
differ. 40 sampled positions all still have the block of the source world in
Ferrite. The official server changed them while it generated neighboring
chunks or ticked. The official server also generated 1,746 new chunks. The 18
entity differences are movement, timers and defaults of the running server.

## A world from a killed server

The 1.17 server hung on `save-all flush` and was killed. Six region files
ended before the padding of their last sector. The chunks in them are
complete, but the importer reported them as corrupt. They are now read, by the
importer and by the running server, and all 1,513 chunks are converted.

## Per-release results

Fixture checks decode the spawn chunk, chest, stacks, armor stand and
Ferrite entity companion. Content counts the differences of the second count,
including chunks that only the official server generated. Issues count
importer warnings.

| Source | DataVersion | Paired | Equal | Missing | Extra | Type | Value | Length | Content | Issues | Fixture |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 1.13 | 1519 | 979 | 3 | 1151 | 484 | 2806 | 3215 | 846 | 351 | 4 | pass |
| 1.13.1 | 1628 | 980 | 3 | 1151 | 501 | 2806 | 3195 | 845 | 352 | 4 | pass |
| 1.13.2 | 1631 | 980 | 3 | 1150 | 485 | 2806 | 3194 | 846 | 351 | 4 | pass |
| 1.14 | 1952 | 1741 | 635 | 168 | 140 | 499 | 727 | 1067 | 1 | 1 | pass |
| 1.14.1 | 1957 | 1530 | 565 | 169 | 155 | 499 | 727 | 925 | 2 | 1 | pass |
| 1.14.2 | 1963 | 1530 | 566 | 168 | 140 | 499 | 727 | 925 | 1 | 1 | pass |
| 1.14.3 | 1968 | 1530 | 566 | 168 | 140 | 499 | 723 | 925 | 1 | 1 | pass |
| 1.14.4 | 1976 | 1530 | 566 | 168 | 140 | 499 | 723 | 925 | 1 | 1 | pass |
| 1.15 | 2225 | 1530 | 566 | 168 | 140 | 499 | 723 | 925 | 1 | 564 | pass |
| 1.15.1 | 2227 | 1530 | 566 | 168 | 140 | 499 | 727 | 925 | 1 | 564 | pass |
| 1.15.2 | 2230 | 1530 | 565 | 167 | 155 | 499 | 724 | 925 | 2 | 564 | pass |
| 1.16 | 2566 | 1530 | 566 | 168 | 138 | 500 | 716 | 925 | 1 | 564 | pass |
| 1.16.1 | 2567 | 1530 | 566 | 168 | 138 | 500 | 716 | 925 | 1 | 564 | pass |
| 1.16.2 | 2578 | 1530 | 566 | 167 | 138 | 499 | 717 | 925 | 1 | 564 | pass |
| 1.16.3 | 2580 | 1530 | 565 | 168 | 153 | 499 | 718 | 925 | 2 | 564 | pass |
| 1.16.4 | 2584 | 1530 | 566 | 167 | 138 | 499 | 717 | 925 | 1 | 564 | pass |
| 1.16.5 | 2586 | 1530 | 566 | 167 | 138 | 499 | 717 | 925 | 1 | 564 | pass |
| 1.17 | 2724 | 1530 | 567 | 170 | 114 | 499 | 716 | 925 | 0 | 564 | pass |
| 1.17.1 | 2730 | 1530 | 567 | 170 | 114 | 499 | 716 | 925 | 0 | 564 | pass |
| 1.18 | 2860 | 546 | 508 | 120 | 14 | 1 | 638 | 0 | 0 | 1 | pass |
| 1.18.1 | 2865 | 546 | 508 | 120 | 14 | 1 | 638 | 0 | 0 | 1 | pass |
| 1.18.2 | 2975 | 2042 | 2005 | 120 | 13 | 1 | 613 | 0 | 0 | 1 | pass |
| 1.19 | 3105 | 2042 | 2005 | 120 | 13 | 1 | 613 | 0 | 0 | 1 | pass |
| 1.19.1 | 3117 | 2042 | 2005 | 120 | 13 | 1 | 613 | 0 | 0 | 1 | pass |
| 1.19.2 | 3120 | 2042 | 2005 | 120 | 13 | 1 | 613 | 0 | 0 | 1 | pass |
| 1.19.3 | 3218 | 2042 | 2004 | 144 | 37 | 1 | 615 | 0 | 0 | 1 | pass |
| 1.19.4 | 3337 | 2042 | 2005 | 120 | 13 | 1 | 613 | 0 | 0 | 1 | pass |
| 1.20 | 3463 | 2042 | 1501 | 18 | 1525 | 1 | 613 | 0 | 0 | 1 | pass |
| 1.20.1 | 3465 | 2042 | 1501 | 18 | 1525 | 1 | 613 | 0 | 0 | 1 | pass |
| 1.20.2 | 3578 | 2042 | 1500 | 42 | 1549 | 1 | 614 | 0 | 0 | 1 | pass |
| 1.20.3 | 3698 | 2042 | 1501 | 18 | 1525 | 0 | 627 | 0 | 0 | 1 | pass |
| 1.20.4 | 3700 | 2042 | 1501 | 18 | 1525 | 0 | 614 | 0 | 0 | 1 | pass |
| 1.20.5 | 3837 | 858 | 797 | 18 | 86 | 0 | 639 | 0 | 0 | 2 | pass |
| 1.20.6 | 3839 | 858 | 796 | 42 | 110 | 0 | 615 | 0 | 0 | 2 | pass |
| 1.21 | 3953 | 858 | 797 | 18 | 86 | 0 | 614 | 0 | 0 | 2 | pass |
| 1.21.1 | 3955 | 858 | 797 | 18 | 86 | 0 | 614 | 0 | 0 | 2 | pass |
| 1.21.2 | 4080 | 859 | 797 | 21 | 86 | 0 | 615 | 0 | 0 | 2 | pass |
| 1.21.3 | 4082 | 859 | 797 | 21 | 86 | 0 | 615 | 0 | 0 | 2 | pass |
| 1.21.4 | 4189 | 859 | 797 | 21 | 86 | 0 | 614 | 0 | 0 | 2 | pass |
| 1.21.5 | 4325 | 861 | 800 | 10 | 76 | 0 | 618 | 0 | 0 | 2 | pass |
| 1.21.6 | 4435 | 861 | 800 | 10 | 76 | 0 | 613 | 0 | 0 | 2 | pass |
| 1.21.7 | 4438 | 861 | 800 | 10 | 76 | 0 | 613 | 0 | 0 | 2 | pass |
| 1.21.8 | 4440 | 861 | 800 | 10 | 76 | 0 | 618 | 0 | 0 | 2 | pass |
| 1.21.9 | 4554 | 749 | 685 | 10 | 3 | 0 | 1216 | 0 | 0 | 1 | pass |
| 1.21.10 | 4556 | 749 | 685 | 10 | 3 | 0 | 1241 | 0 | 0 | 1 | pass |
| 1.21.11 | 4671 | 750 | 688 | 9 | 3 | 0 | 1240 | 0 | 0 | 1 | pass |
| 26.1 | 4786 | 750 | 688 | 11 | 6 | 0 | 1266 | 1 | 0 | 1 | pass |
| 26.1.1 | 4788 | 750 | 688 | 11 | 6 | 0 | 1266 | 1 | 0 | 1 | pass |
| 26.1.2 | 4790 | 750 | 688 | 11 | 6 | 0 | 1266 | 1 | 0 | 1 | pass |
| 26.2 | 4903 | 750 | 688 | 11 | 6 | 0 | 1266 | 1 | 0 | 1 | pass |
