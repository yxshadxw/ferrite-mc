# Ferrite 1.2.6

> Gameplay gaps and bug fixes, saved command state, and faster world generation.

## Added

| Area | What works now |
|---|---|
| Decorations | Hang paintings, place item frames and armor stands, tie leads to fences |
| Mobs | Name tags; water buckets pick up and release fish, axolotls and the other bucket mobs |
| Items | Brown and blue eggs, the recovery compass, consumable effects (suspicious stew, ominous bottle) |
| Console | The console and RCON get the answer of `/give`, `/xp`, `/clear` and `/enchant` |

## Fixed

**Saved across restarts**

- Scoreboards, teams, boss bars, command storage, scheduled functions, player tags and the world
  border.
- `/attribute` changes, `/random` sequences and stopwatches.

**Gameplay**

- A thrown item's metadata no longer disconnects the client.
- Command blocks that change blocks now wake redstone and fluids.
- `/tag` reaches entities that are not players, and player commands honour every selector option.
- End gateways and the dragon's boss bar.
- Respawning after a death in the Nether, and effects after a relog.
- Underwater breathing with conduit power.
- Foxes stay on high platforms when they flee.

## Performance

Overworld chunk generation on the development PC (i5-14600KF), release builds without LTO,
each compared before and after its own change:

| Change | Threads | Faster by |
|---|---:|---:|
| Ore placement | 1 | about 8.6% |
| Workers build missing terrain instead of queueing for a neighbour's | 8 / 16 | about 2% / 4% |
| Workers build the surrounding ring while they wait | 8 / 16 | about 1.5% / 3% |

The rows are separate measurements and do not add up. The last change can build terrain nobody
asks for at the edge of the requested area. The README charts still show 1.2.4.

## Verification

Checked on the Windows development PC.

| Check | Result |
|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| Workspace tests | 3241 passed, 1 failed (see below) |
| World generation parity, including fixed terrain checksums | Passed |
| Real client, earlier in this cycle | Death, piston, redstone lamp and lightning animations; summoning 161 entity types; 1286 blocks; 1658 items |

The failing test is the plugin acceptance test
`shipped_ferrite_server_runs_typical_and_nms_fixtures_end_to_end`. The 1.2.5 server fails it the
same way on this PC, and 1.2.5 passed CI.

### Known issues in 1.2.6

A real-client pass after the release found these. They are fixed on `main` and are not in any
release yet.

| Problem in 1.2.6 | Effect |
|---|---|
| The entity interaction packet was read in the wrong format | Right-clicking any entity did nothing: item frames, armor stands, name tags, leads, mob buckets and the rest |
| Hits on placed entities were ignored | Paintings, item frames, armor stands and lead knots could not be broken by hand |
| Flat worlds sent no sky light | New chunks of a `level-type=flat` world were black |
| Absorption was not sent to the client | No yellow hearts |
| `/effect clear` only knew effects from `/effect give` | Food and potion effects could not be cleared |

Flat-world chunks that an older build already saved are relit when a fixed build loads them.

### Real client, on the fixed build

With these fixes, `cargo clippy` is clean and the workspace tests give 3245 passed and the same
1 failure.

| Check | Result |
|---|---|
| Paintings: hang, size fits the wall, break and drop | Passed |
| Item frames and armor stands: place, use, break | Passed |
| Lead knots: tie, take back, punch, remove the fence | Passed |
| Name tags | Passed |
| Mob buckets | Passed (axolotl and cod) |
| Brown and blue eggs | Passed for hatching (brown: warm chick, blue: cold chick); a thrown brown egg was seen in flight as a brown dot, too small to judge its shape |
| Recovery compass | Passed |
| Golden apple, suspicious stew, ominous bottle | Passed |
| Command blocks wake redstone and water | Passed |
| Dragon boss bar; end gateway appears | Passed, including travel through the gateway |
| Nether death respawn, effects after a relog, conduit breathing | Passed |
| Fleeing fox stays on a high platform | Passed |
| After a restart: scoreboard, boss bar, `/attribute` maximum health, stopwatch | Passed |

### Differences from vanilla fixed afterwards

Also on `main` only. Every serverbound packet the server reads was compared with the 26.3 jar.

| Problem | Effect | Real client |
|---|---|---|
| Command block mode numbers were wrong | Saving an impulse block turned it into a repeating one | Passed |
| Command block switches read as three bytes, not one | The editor could not save | Passed |
| Impulse blocks set to "always active" did not run | Vanilla runs them once | Passed |
| Sign update fields were read in the wrong order | Typed sign text was lost | Passed with preset text; typing not checked |
| Hashed item stacks had the wrong layout | Clicking a damaged or enchanted item in a menu failed | Passed |
| Creative inventory item components were misread | Taking such an item from the creative inventory failed | Not checked (unit test only) |
| Signs did not open on placement, always edited the front, lost their colour, ignored wax | | Opening on placement and colour passed |
| `/data` on a block did not update clients | New sign text stayed invisible | Passed |
| A replaced or broken block left its block data behind | A chest inherited the command block's data, which kept running | Unit test only |
| Paintings and item frames stayed after their wall was removed | | Unit test only |
| No sound when placed entities were hit or broken | | Not checked |
| A lead could not be tied with a block in hand | | Not checked |
| Dark flat-world chunks saved by older builds stayed dark | | Unit test only |

Workspace tests after these: 3253 passed, the same 1 failure; `cargo clippy` clean.

Still different from vanilla: spectator actions, command block minecart and structure block
editors, the advancements tab and F3+I queries are not handled; `data get entity` on a player
omits effects and inventory; some command messages are untranslated.
## For contributors

- `cargo build --profile release-dev` rebuilds in seconds instead of minutes (no LTO, incremental).
