# Inbound packet coverage (26.3, protocol 777)

> **Snapshot: 2026-12-28.** Source of record: `vanilla/26.3/generated/reports/packets.json`.
> Every serverbound play id is compared against `decode_play_after_id` in
> `crates/ferrite-net/src/game.rs`. Re-run the table with
> `python tools/audit-packets.py` (it also lists ids handled but missing from the report).

## Play state

Of the **69 serverbound play packets**, the play decoder recognizes **68**.
Transport handles keep-alive (28). Recognition does not guarantee full gameplay support.

| ID | Packet | Behavior and limits |
|---:|---|---|
| 16 | `configuration_acknowledged` | Accepted during a requested transition. The same socket negotiates configuration again and gets a new play session. |
| 23 | `debug_subscription_request` | Validates the subscription list. Debug streams are still unavailable. |
| 25 | `entity_tag_query` | Permission level 2. Replies from the player or entity snapshot for the current world. The snapshot can omit private fields. |
| 27 | `jigsaw_generate` | Generates from the pool and target in the editor. The generator resolves child connectors to final states even with Keep Jigsaws. |
| 28 | `keep_alive` | A mismatched token ends the connection. |
| 51 | `seen_advancements` | Selects a displayed root tab. Closing the screen leaves the selection intact. |
| 56 | `set_command_minecart` | Creative operator, nearby cart, owner-side UUID and type checks. |
| 59 | `set_jigsaw_block` | Stores connection names, joint, final state and priorities. |
| 60 | `set_structure_block` | Mode, scan, save, load, transformations and block entity tags. No capture of living entities or strict placement semantics. |
| 61 | `set_test_block` | Stores mode and message. START, LOG, FAIL and ACCEPT operate in local block tests. |
| 63 | `spectator_action` | Nearby camera target in spectator mode. UUID menu teleport uses `teleport_to_entity`. |
| 65 | `test_instance_block_action` | Query, set, reset, save and local runs for block tests and always-pass. Export and arbitrary test functions are unavailable. |
| 68 | `custom_click_action` | Decodes the optional tag and logs the action ID. No arbitrary command execution or custom handler. |

Block editors require a creative operator and a reachable block of the expected type.
Edits across region boundaries can be rejected. The owner checks the session before writing.

Operators can query loaded block entities with F3+I. The owner region reads the saved contents and the game loop checks the requester’s session, world and permission before sending the result. Missing or oversized tags produce an empty reply.

Behaviour of an unknown id: `decode_play_after_id` returns `None`, `read_play_packet` hands it on, and
the play loop skips it. A malformed handled packet logs a warning with its id and is skipped
instead of closing the connection; only a broken frame closes it.

## Configuration state

`read_config_packet` consumes **client information (0)**, **custom payload (2)** (the `brand`
channel is recorded) and **keep alive (4)**. The caller then loops until
**acknowledge finish configuration (3)**. Other configuration packet handling is listed below:

| id | vanilla packet | reason |
|---:|---|---|
| 1 | `minecraft:cookie_response` | Optional CookieRoute requests one key and can store a response or transfer before play. |
| 5 | `minecraft:pong` | No play/config ping beyond keep-alive is sent. |
| 6 | `minecraft:resource_pack` | Processed during login when `resource-pack` is configured. |
| 7 | `minecraft:select_known_packs` | The registry the client needs is sent right after the login-phase pack check. |
| 8 | `minecraft:custom_click_action` | As in play, decodes and logs the action ID. |
| 9 | `minecraft:accept_code_of_conduct` | Required before continuing when enabled. The server chooses a localized file with en_us fallback. |

## Login and status states

In ordinary login and status, `hello (0)` plus `login_acknowledged (3)` drive login, and
`status_request (0)` plus `ping_request (1)` drive the status list. Cookie and custom-query
answers (1, 2, 4) are not used during login. Transfer handshakes require accepts-transfers.

## If a row moves

Adding a decoder for one of the play ids: add the variant to `ServerboundPlay`, match the id in
`decode_play_after_id`, handle it in the play loop in `ferrite-net/src/lib.rs`, and extend the packet's
round-trip test in `ferrite-protocol/src/packets/play.rs`. Then run the audit script so this
table stays true.
