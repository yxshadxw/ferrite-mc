//! Resolve public snapshots on the game loop. Mutations are queued to their owner.
use super::*;
use ferrite_nbt::{Compound, Tag};
use ferrite_protocol::packets::play::{SetCamera, SetCommandMinecart, TagQueryResponse};

pub(super) struct Actions<'a> {
    pub worlds: &'a Worlds,
    pub dimensions: &'a DimensionRegistry,
    pub catalog: &'a RuntimeWorldCatalog,
    pub online: &'a HashMap<Uuid, commands::OnlinePlayer>,
    pub locations: &'a HashMap<Uuid, WorldId>,
    pub state: &'a Mutex<commands::GameState>,
    pub index: &'a Mutex<entity_index::EntityIndex>,
}

fn query_allowed(permission: u8) -> bool {
    permission >= 2
}
fn spectating(mode: Option<i32>) -> bool {
    mode == Some(3)
}
fn camera_reach(from: [f64; 3], to: [f64; 3]) -> bool {
    (0..3).map(|i| (from[i] - to[i]).powi(2)).sum::<f64>() <= 36.0
}

fn editable(permission: u8, mode: i32) -> bool {
    permission >= 2 && mode == 1
}

fn edit_cart(store: &mut ferrite_entity::EntityStore, expected: Uuid, edit: &SetCommandMinecart) {
    let Some(key) = store.key_of(edit.entity.0) else {
        return;
    };
    let Some(data) = store.data_mut(key) else {
        return;
    };
    if data.uuid != expected
        || ferrite_data::entity_props::get(data.kind).key != "minecraft:command_block_minecart"
    {
        return;
    }
    let Some(cart) = &mut data.minecart else {
        return;
    };
    let command = cart.command.get_or_insert_with(Compound::new);
    command.insert("Command".into(), Tag::String(edit.command.clone()));
    command.insert("TrackOutput".into(), Tag::Byte(i8::from(edit.track_output)));
    if !edit.track_output {
        command.shift_remove("LastOutput");
    }
}

impl Actions<'_> {
    pub fn handle(&self, uuid: Uuid, permission: u8, mailbox: &Mailbox, action: ServerboundPlay) {
        let Some(viewer) = self.online.get(&uuid) else {
            return;
        };
        let Some(&world) = self.locations.get(&uuid) else {
            return;
        };
        let mode = || {
            self.state
                .lock()
                .ok()?
                .players
                .iter()
                .find(|entry| entry.uuid == uuid)
                .map(|p| p.game_mode)
        };
        let player = |id| {
            self.online
                .iter()
                .find(|(who, p)| p.entity == id && self.locations.get(who) == Some(&world))
                .map(|(&who, _)| who)
        };
        let entity = |id| {
            let index = self.index.lock().ok()?;
            let target = index
                .entries()
                .find(|e| e.network_id == id && WorldId::Vanilla(e.dimension) == world)?;
            Some((
                target.uuid,
                target.pos,
                target.dimension,
                target.yaw,
                target.pitch,
            ))
        };
        match action {
            ServerboundPlay::EntityTagQuery(query) if query_allowed(permission) => {
                let nbt = if let Some(target) = player(query.entity.0) {
                    self.state.lock().ok().and_then(|state| {
                        let p = state.players.iter().find(|p| p.uuid == target)?;
                        let Tag::Compound(data) = commands_data::player_tag(p, state.game_time)
                        else {
                            return None;
                        };
                        Some(data)
                    })
                } else {
                    let index = self.index.lock().unwrap_or_else(|e| e.into_inner());
                    index
                        .entries()
                        .find(|e| {
                            e.network_id == query.entity.0 && WorldId::Vanilla(e.dimension) == world
                        })
                        .and_then(|e| index.visible_nbt_of(e.uuid))
                };
                let _ = viewer.outbound.send(game::packet(&TagQueryResponse {
                    transaction: query.transaction,
                    nbt,
                }));
            }
            ServerboundPlay::SetCommandMinecart(edit)
                if mode().is_some_and(|m| editable(permission, m)) =>
            {
                let Some((target, pos, ..)) = entity(edit.entity.0) else {
                    return;
                };
                if (0..3)
                    .map(|i| (viewer.pos[i] - pos[i]).powi(2))
                    .sum::<f64>()
                    > 64.0
                {
                    return;
                }
                let chunk = ChunkPos((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
                if self.worlds.owner_world(world, chunk).is_some() {
                    let connection = Arc::downgrade(mailbox);
                    self.worlds.schedule_at_world_chunk(world, chunk, move |r| {
                        if connection.upgrade().is_some() {
                            edit_cart(&mut r.entities, target, &edit);
                        }
                    });
                }
            }
            ServerboundPlay::SpectatorAction(request) if spectating(mode()) => {
                let Some(id) = request.target.0.checked_sub(1).filter(|id| *id >= 0) else {
                    return;
                };
                let Some((other, pos)) = player(id)
                    .and_then(|who| Some((who, self.online.get(&who)?.pos)))
                    .or_else(|| entity(id).map(|e| (e.0, e.1)))
                else {
                    return;
                };
                if !camera_reach(viewer.pos, pos)
                    || !self.state.lock().is_ok_and(|state| {
                        state
                            .borders
                            .of(viewer.dimension)
                            .holds_block(pos[0].floor() as i32, pos[2].floor() as i32)
                    })
                {
                    return;
                }
                if other == uuid {
                    ride::unfollow(uuid);
                } else {
                    ride::follow(uuid, other);
                }
                let _ = viewer
                    .outbound
                    .send(game::packet(&SetCamera { entity: VarInt(id) }));
            }
            ServerboundPlay::TeleportToEntity(request) if spectating(mode()) => {
                let target = request.target;
                let (world, dimension, pos, yaw, pitch) = if let Some(p) = self.online.get(&target)
                {
                    let Some(&world) = self.locations.get(&target) else {
                        return;
                    };
                    (world, p.dimension, p.pos, p.yaw, p.pitch)
                } else {
                    let index = self.index.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(e) = index.get(target) else { return };
                    (
                        WorldId::Vanilla(e.dimension),
                        e.dimension,
                        e.pos,
                        e.yaw,
                        e.pitch,
                    )
                };
                let Some(source) = world_source(self.dimensions, self.catalog, world) else {
                    return;
                };
                mailbox
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push_back(Command::ChangeWorld {
                        world,
                        dimension,
                        source,
                        pos,
                        yaw,
                        pitch,
                        cause: Some("SPECTATE"),
                    });
            }
            _ => {}
        }
    }
}

#[test]
fn cart_requires_creative_operator_and_exact_identity() {
    assert!(editable(2, 1));
    for (permission, mode) in [(1, 1), (4, 0), (4, 3)] {
        assert!(!editable(permission, mode));
    }
    let mut store = ferrite_entity::EntityStore::default();
    let cart = ferrite_entity::vehicle::new_minecart(
        "minecraft:command_block_minecart",
        Default::default(),
    )
    .unwrap();
    let owner = cart.data.uuid;
    let key = store.insert(cart);
    let edit = SetCommandMinecart {
        entity: VarInt(store.data(key).unwrap().id),
        command: "say done".into(),
        track_output: false,
    };
    let read = |store: &ferrite_entity::EntityStore| {
        store
            .data(key)
            .unwrap()
            .minecart
            .as_ref()
            .unwrap()
            .command
            .clone()
    };
    let old = read(&store);
    edit_cart(&mut store, Uuid::new_v4(), &edit);
    assert_eq!(read(&store), old);
    edit_cart(&mut store, owner, &edit);
    assert_eq!(
        read(&store).unwrap().get("Command"),
        Some(&Tag::String(edit.command))
    );
}

#[test]
fn spectator_and_query_authorization() {
    assert!(spectating(Some(3)));
    for mode in [None, Some(0), Some(1), Some(2)] {
        assert!(!spectating(mode));
    }
    assert!(!query_allowed(1));
    assert!(query_allowed(2));
    assert!(camera_reach([0.; 3], [3., 0., 4.]));
    assert!(!camera_reach([0.; 3], [5., 0., 5.]));
    assert!(!camera_reach([0.; 3], [f64::NAN; 3]));
}
