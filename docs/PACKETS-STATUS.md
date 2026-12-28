# Inbound packet coverage (26.3, protocol 777)

> **Snapshot: 2026-12-28.** Source of record: `vanilla/26.3/generated/reports/packets.json`.
> Every serverbound play id is compared against `decode_play_after_id` in
> `crates/ferrite-net/src/game.rs`. Re-run the table with
> `python tools/audit-packets.py` (it also lists ids handled but missing from the report).

## Play state

The report lists **69 serverbound play packets**. The play decoder handles **57**. The other 12 and their connection behavior are listed below. Keep-alive is handled at the transport layer.

| id | vanilla packet | what the client loses |
|---:|---|---|
| 16 | `minecraft:configuration_acknowledged` | Never arrives: Ferrite does not ask a playing client to re-enter configuration. |
| 23 | `minecraft:debug_subscription_request` | The debug HUD cannot subscribe to entity or game-event debug data. |
| 25 | `minecraft:entity_tag_query` | F3+I on an entity shows no NBT. |
| 27 | `minecraft:jigsaw_generate` | The jigsaw block editor's **Generate** button does nothing. |
| 28 | `minecraft:keep_alive` | The id must be the one last asked (`settings::PingProbe::answered`); any other ends the connection with `disconnect.timeout`. |
| 51 | `minecraft:seen_advancements` | Closing the advancement screen does not clear the "new" highlight server-side. |
| 56 | `minecraft:set_command_minecart` | The command-block minecart editor does not save. |
| 60 | `minecraft:set_structure_block` | The structure block editor does not save. |
| 61 | `minecraft:set_test_block` | The test block editor does not save. |
| 63 | `minecraft:spectator_action` | Spectator-menu actions are ignored. |
| 65 | `minecraft:test_instance_block_action` | Test instance block buttons are ignored. |
| 68 | `minecraft:custom_click_action` | Dialog click actions are ignored (dialogs are not implemented). |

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
| 1 | `minecraft:cookie_response` | Ferrite sends no cookie request. |
| 5 | `minecraft:pong` | No play/config ping beyond keep-alive is sent. |
| 6 | `minecraft:resource_pack` | Processed during login when `resource-pack` is configured. |
| 7 | `minecraft:select_known_packs` | The registry the client needs is sent right after the login-phase pack check. |
| 8 | `minecraft:custom_click_action` | Dialogs are not implemented. |
| 9 | `minecraft:accept_code_of_conduct` | No code of conduct is sent. |

## Login and status states

Both are complete: `hello (0)` plus `login_acknowledged (3)` drive login, and
`status_request (0)` plus `ping_request (1)` drive the status list. Cookie and custom-query
answers (1, 2, 4) are not used because the server never asks for them.

## If a row moves

Adding a decoder for one of the play ids: add the variant to `ServerboundPlay`, match the id in
`decode_play_after_id`, handle it in the play loop in `ferrite-net/src/lib.rs`, and extend the packet's
round-trip test in `ferrite-protocol/src/packets/play.rs`. Then run the audit script so this
table stays true.
