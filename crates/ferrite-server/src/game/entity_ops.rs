//! Commands that act on whole entities: `/kill`, `/teleport`, `/rotate`, `/spreadplayers`,
//! `/effect`, `/enchant`, `/attribute`, `/ride`, `/swing`, `/damage` and `/spectate`.
//!
//! Each one picks its targets and settles its answer while the command runs, from the state the
//! regions published, and then hands the owning regions what to do through [`Action`]s. That way
//! the result, the failures and what the next command sees are vanilla's.

use ferrite_command::arguments::{EntityTarget, SelectorKind, coords};
use ferrite_command::{CommandContext, CommandError, EntityAnchor};
use ferrite_entity::effect::{Effect, MobEffectInstance};
use ferrite_nbt::{Compound, List, Tag};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use super::attributes::{self, Stored};
use super::commands::{Action, AttributeOp, Feedback, Source, coordinates, failure, send};
use super::commands_exec::{EntityView, resolve};
use super::commands_extras::java_fixed;
use super::{Dimension, ride};

type Answer = Result<i32, CommandError>;

/// Tells what was done and gives the command's result.
fn answer(source: &Source, key: &'static str, args: Vec<String>, result: usize) -> Answer {
    send(source, Action::Feedback(Feedback::new(key, args)))?;
    Ok(i32::try_from(result).unwrap_or(i32::MAX))
}

/// `CommandResponseTracker.sendFeedback`: one answer for the only target something happened to,
/// another for several. `args` gets the target's name or how many there were.
fn told(
    source: &Source,
    reached: &[&EntityView],
    single: &'static str,
    multiple: &'static str,
    args: impl Fn(String) -> Vec<String>,
) -> Answer {
    match reached {
        [only] => answer(source, single, args(super::names::shown(source, only)), 1),
        many => answer(source, multiple, args(many.len().to_string()), many.len()),
    }
}

fn targets(ctx: &CommandContext<Source>, name: &str) -> Result<Vec<EntityView>, CommandError> {
    super::commands_exec::resolve_in(ctx, name)
}

/// `EntityArgument.getEntity`.
pub(super) fn single(ctx: &CommandContext<Source>, name: &str) -> Result<EntityView, CommandError> {
    let mut found = targets(ctx, name)?;
    match found.len() {
        1 => Ok(found.remove(0)),
        _ => Err(failure("argument.entity.toomany", vec![])),
    }
}

/// `CommandSourceStack.getEntityOrException`.
pub(super) fn own_entity(source: &Source) -> Result<EntityView, CommandError> {
    let missing = || failure("permissions.requires.entity", vec![]);
    let uuid = source.uuid.ok_or_else(missing)?;
    let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    let myself = EntityTarget::Selector {
        kind: SelectorKind::Myself,
        options: Vec::new(),
    };
    resolve(&state, &myself, Some(uuid), source.origin)
        .ok()
        .and_then(|found| found.into_iter().next())
        .ok_or_else(missing)
}

/// The named targets, or the entity that runs the command when the form has none.
fn targets_or_self(ctx: &CommandContext<Source>) -> Result<Vec<EntityView>, CommandError> {
    if ctx.argument("targets").is_some() {
        targets(ctx, "targets")
    } else {
        Ok(vec![own_entity(ctx.source())?])
    }
}

/// Whether the entity is a `LivingEntity`: exactly those types have attributes.
fn living(entity: &EntityView) -> bool {
    entity
        .kind
        .is_none_or(|kind| !ferrite_data::entity_props::get(kind).attributes.is_empty())
}

fn type_key(entity: &EntityView) -> &'static str {
    entity.kind.map_or("minecraft:player", |kind| {
        ferrite_data::entity_props::get(kind).key
    })
}

/// `Entity.getEyeY` above the feet.
fn eyes(entity: &EntityView) -> f64 {
    entity.kind.map_or(1.62, |kind| {
        f64::from(ferrite_data::entity_props::get(kind).eye_height)
    })
}

pub(super) fn anchor_point(entity: &EntityView, anchor: EntityAnchor) -> [f64; 3] {
    let up = match anchor {
        EntityAnchor::Feet => 0.0,
        EntityAnchor::Eyes => eyes(entity),
    };
    [entity.pos[0], entity.pos[1] + up, entity.pos[2]]
}

// ---------------------------------------------------------------------------------------------
// /kill
// ---------------------------------------------------------------------------------------------

pub(super) fn kill(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let victims = targets_or_self(ctx)?;
    // What a command changed just now is still on its way to the region, and the kill has to come
    // after it.
    let mut here: HashMap<_, Vec<Uuid>> = HashMap::new();
    {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
        for victim in &victims {
            if !victim.player && !entities.is_held(victim.uuid) {
                let [x, _, z] = victim.pos.map(|axis| axis.floor() as i32);
                let chunk = ferrite_region::ChunkPos(x >> 4, z >> 4);
                (here.entry((victim.dimension, chunk)).or_default()).push(victim.uuid);
            }
            entities.forget(victim.uuid);
        }
    }
    let (killed, dropped) = match &source.editor {
        Some(editor) if !here.is_empty() => editor.kill(here),
        _ => Default::default(),
    };
    if !dropped.is_empty() {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
        for (dimension, record) in dropped {
            entities.announce(record, dimension);
        }
    }
    let killed: HashSet<Uuid> = killed.into_iter().collect();
    for victim in victims.iter().filter(|v| !killed.contains(&v.uuid)) {
        send(source, Action::Kill(victim.clone()))?;
    }
    let all: Vec<&EntityView> = victims.iter().collect();
    told(
        source,
        &all,
        "commands.kill.success.single",
        "commands.kill.success.multiple",
        |who| vec![who],
    )
}

// ---------------------------------------------------------------------------------------------
// /teleport, /rotate, /spreadplayers
// ---------------------------------------------------------------------------------------------

/// `Entity.lookAt` with the command's anchor, for the entity standing at `pos`.
fn look_at(source: &Source, entity: &EntityView, pos: [f64; 3], point: [f64; 3]) -> (f32, f32) {
    let up = match source.anchor {
        EntityAnchor::Eyes => eyes(entity),
        EntityAnchor::Feet => 0.0,
    };
    super::commands_exec::look_angles([pos[0], pos[1] + up, pos[2]], point)
}

/// `Level.isInSpawnableBounds`.
fn spawnable(pos: [f64; 3]) -> bool {
    let [x, y, z] = pos.map(f64::floor);
    let across = |v: f64| (-30_000_000.0..30_000_000.0).contains(&v);
    across(x) && across(z) && (-20_000_000.0..20_000_000.0).contains(&y)
}

/// Moves one entity, for the commands that follow at once and for its region soon after.
fn put(
    source: &Source,
    entity: &EntityView,
    dimension: Dimension,
    pos: [f64; 3],
    (yaw, pitch): (f32, f32),
) -> Result<(), CommandError> {
    let (yaw, pitch) = (
        super::commands_exec::wrap_degrees(yaw),
        super::commands_exec::wrap_degrees(pitch).clamp(-90.0, 90.0),
    );
    {
        let mut state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        if entity.player {
            if let Some(player) = state.players.iter_mut().find(|p| p.uuid == entity.uuid) {
                player.pos = pos;
                player.yaw = yaw;
                player.pitch = pitch;
                player.dimension = dimension;
            }
        } else {
            (state.entities.lock().unwrap_or_else(|e| e.into_inner())).set_place(
                entity.uuid,
                dimension,
                pos,
                yaw,
                pitch,
            );
        }
    }
    send(
        source,
        Action::Teleport {
            target: entity.clone(),
            dimension,
            pos,
            yaw,
            pitch,
        },
    )?;
    Ok(())
}

/// What a teleported entity faces.
pub(super) enum Facing {
    /// Where it faced before.
    Keep,
    /// The `rotation` argument.
    Rotation,
    /// The `facingLocation` argument.
    Location,
    /// The `facingEntity` argument, at the `facingAnchor` argument or its feet.
    Entity,
}

/// The point the `facing` form of a command looks at, `None` for the other forms.
fn facing_point(
    ctx: &CommandContext<Source>,
    facing: &Facing,
) -> Result<Option<[f64; 3]>, CommandError> {
    let source = ctx.source();
    Ok(match facing {
        Facing::Keep | Facing::Rotation => None,
        Facing::Location => Some(source.locate(&coordinates(ctx, "facingLocation")?)),
        Facing::Entity => {
            let anchor = if ctx.argument("facingAnchor").is_some() {
                super::commands::anchor(ctx, "facingAnchor")?
            } else {
                EntityAnchor::Feet
            };
            Some(anchor_point(&single(ctx, "facingEntity")?, anchor))
        }
    })
}

fn rotation(
    ctx: &CommandContext<Source>,
    facing: &Facing,
) -> Result<Option<(f32, f32)>, CommandError> {
    let source = ctx.source();
    Ok(match facing {
        Facing::Rotation => Some(coords::resolve_rotation(
            super::commands::rotation(ctx, "rotation")?,
            source.yaw,
            source.pitch,
        )),
        _ => None,
    })
}

pub(super) fn teleport_to_pos(ctx: &CommandContext<Source>, facing: Facing) -> Answer {
    let source = ctx.source();
    let moved = targets_or_self(ctx)?;
    let pos = source.locate(&coordinates(ctx, "location")?);
    let point = facing_point(ctx, &facing)?;
    let turned = rotation(ctx, &facing)?;
    if !spawnable(pos) {
        return Err(failure("commands.teleport.invalidPosition", vec![]));
    }
    for entity in &moved {
        let look = match point {
            Some(point) => look_at(source, entity, pos, point),
            None => turned.unwrap_or((entity.yaw, entity.pitch)),
        };
        put(source, entity, source.dimension, pos, look)?;
    }
    let all: Vec<&EntityView> = moved.iter().collect();
    told(
        source,
        &all,
        "commands.teleport.success.location.single",
        "commands.teleport.success.location.multiple",
        |who| {
            let [x, y, z] = pos.map(|v| java_fixed(v, 6));
            vec![who, x, y, z]
        },
    )
}

pub(super) fn teleport_to_entity(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let moved = targets_or_self(ctx)?;
    let to = single(ctx, "destination")?;
    if !spawnable(to.pos) {
        return Err(failure("commands.teleport.invalidPosition", vec![]));
    }
    for entity in &moved {
        put(source, entity, to.dimension, to.pos, (to.yaw, to.pitch))?;
    }
    let all: Vec<&EntityView> = moved.iter().collect();
    told(
        source,
        &all,
        "commands.teleport.success.entity.single",
        "commands.teleport.success.entity.multiple",
        |who| vec![who, super::names::shown(source, &to)],
    )
}

pub(super) fn rotate(ctx: &CommandContext<Source>, facing: Facing) -> Answer {
    let source = ctx.source();
    let target = single(ctx, "target")?;
    let look = match facing_point(ctx, &facing)? {
        Some(point) => look_at(source, &target, target.pos, point),
        None => rotation(ctx, &facing)?.unwrap_or((target.yaw, target.pitch)),
    };
    put(source, &target, target.dimension, target.pos, look)?;
    answer(source, "commands.rotate.success", vec![target.name], 1)
}

/// The blocks `/spreadplayers` looks for ground in.
struct Ground<'a> {
    world: Option<&'a std::sync::Arc<super::anvil::AnvilChunkSource>>,
    min_y: i32,
    max_height: i32,
}

impl Ground<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        let state = self.world.and_then(|world| world.block(x, y, z));
        state
            .and_then(|state| u16::try_from(state).ok())
            .unwrap_or(0)
    }

    /// `Position.getSpawnY`: the highest floor below the limit with two blocks of air above.
    fn floor(&self, x: f64, z: f64) -> i32 {
        if x.abs().max(z.abs()) >= 30_000_000.0 {
            return self.max_height + 1;
        }
        let (x, z) = (x.floor() as i32, z.floor() as i32);
        if let Some(world) = self.world
            && world.block(x, self.min_y, z).is_none()
        {
            let wait = std::time::Duration::from_secs(5);
            world.ensure_chunk_loaded(x.div_euclid(16), z.div_euclid(16), wait);
        }
        let air = |y| ferrite_data::block_props::get(self.block(x, y, z)).is_air;
        let mut above = [air(self.max_height + 1), air(self.max_height)];
        let mut y = self.max_height;
        while y > self.min_y {
            y -= 1;
            let here = air(y);
            if !here && above == [true, true] {
                return y + 1;
            }
            above = [above[1], here];
        }
        self.max_height + 1
    }

    fn safe(&self, x: f64, z: f64) -> bool {
        let y = self.floor(x, z) - 1;
        let state = self.block(x.floor() as i32, y, z.floor() as i32);
        let name = ferrite_data::blocks::state(state).map_or("minecraft:air", |(name, _)| name);
        y < self.max_height
            && ferrite_data::tags::contains("block", "entities_can_teleport_to", name)
    }
}

/// `SpreadPlayersCommand.spreadPositions`: pushes points in the square apart until they keep
/// `distance` and all stand on safe ground, or gives the distance that was reached.
pub(super) fn spread_positions(
    count: usize,
    center: [f64; 2],
    distance: f64,
    range: f64,
    mut random: impl FnMut() -> f64,
    safe: impl Fn([f64; 2]) -> bool,
) -> Result<Vec<[f64; 2]>, f64> {
    let low = center.map(|c| c - range);
    let high = center.map(|c| c + range);
    let mut anywhere = || [0, 1].map(|axis| low[axis] + random() * (high[axis] - low[axis]));
    let mut points: Vec<[f64; 2]> = (0..count).map(|_| anywhere()).collect();
    let mut closest = f64::from(f32::MAX);
    for _ in 0..10_000 {
        let mut moved = false;
        closest = f64::from(f32::MAX);
        for i in 0..points.len() {
            let mut near = 0;
            let mut away = [0.0, 0.0];
            for j in (0..points.len()).filter(|j| *j != i) {
                let apart = [0, 1].map(|axis| points[j][axis] - points[i][axis]);
                let gap = apart[0].hypot(apart[1]);
                closest = closest.min(gap);
                if gap < distance {
                    near += 1;
                    away = [away[0] + apart[0], away[1] + apart[1]];
                }
            }
            if near > 0 {
                let away = away.map(|v| v / f64::from(near));
                let length = away[0].hypot(away[1]);
                points[i] = if length > 0.0 {
                    [0, 1].map(|axis| points[i][axis] - away[axis] / length)
                } else {
                    anywhere()
                };
                moved = true;
            }
            for axis in [0, 1] {
                let kept = points[i][axis].clamp(low[axis], high[axis]);
                moved |= kept != points[i][axis];
                points[i][axis] = kept;
            }
        }
        if !moved {
            for point in &mut points {
                if !safe(*point) {
                    *point = anywhere();
                    moved = true;
                }
            }
        }
        if !moved {
            return Ok(points);
        }
    }
    Err(if closest == f64::from(f32::MAX) {
        0.0
    } else {
        closest
    })
}

pub(super) fn spread_players(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let Some(ferrite_command::ArgumentValue::Vec2(pair)) = ctx.argument("center") else {
        return Err(CommandError::failed("missing center"));
    };
    let center = [
        pair[0].resolve(source.origin[0]),
        pair[1].resolve(source.origin[2]),
    ]
    .map(|v| f64::from(v as f32));
    let float = |name: &str| {
        let value = ctx.argument(name).and_then(|value| value.as_f32());
        f64::from(value.unwrap_or(0.0))
    };
    let by_team = (ctx.argument("respectTeams"))
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let moved = targets(ctx, "targets")?;
    let min_y = source.dimension.min_y();
    let max_height = (ctx.integer("maxHeight")).unwrap_or(min_y + source.dimension.height());
    if max_height < min_y {
        return Err(failure(
            "commands.spreadplayers.failed.invalid.height",
            vec![max_height.to_string(), min_y.to_string()],
        ));
    }
    // Which point each target goes to: its own, or its team's (`null` for all but players).
    let mut teams: Vec<Option<String>> = Vec::new();
    let group: Vec<usize> = {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        (moved.iter().enumerate())
            .map(|(index, entity)| {
                if !by_team {
                    return index;
                }
                let player = state.players.iter().find(|p| p.uuid == entity.uuid);
                let team = player.and_then(|player| player.team.clone());
                teams
                    .iter()
                    .position(|known| *known == team)
                    .unwrap_or_else(|| {
                        teams.push(team);
                        teams.len() - 1
                    })
            })
            .collect()
    };
    let count = if by_team { teams.len() } else { moved.len() };
    let ground = Ground {
        world: source.block_world(),
        min_y,
        max_height,
    };
    let mut rng = ferrite_entity::Rng::new(Uuid::new_v4().as_u128() as u64);
    let shown = |gap: f64| {
        let [x, z] = center.map(|v| ferrite_command::error::java_float(v as f32));
        vec![count.to_string(), x, z, java_fixed(gap, 2)]
    };
    let points = spread_positions(
        count,
        center,
        float("spreadDistance"),
        float("maxRange"),
        || rng.next_f64(),
        |[x, z]| ground.safe(x, z),
    )
    .map_err(|gap| {
        let key = if by_team {
            "commands.spreadplayers.failed.teams"
        } else {
            "commands.spreadplayers.failed.entities"
        };
        failure(key, shown(gap))
    })?;
    let mut total = 0.0;
    for (entity, &at) in moved.iter().zip(&group) {
        let [x, z] = points[at];
        let pos = [
            x.floor() + 0.5,
            f64::from(ground.floor(x, z)),
            z.floor() + 0.5,
        ];
        put(
            source,
            entity,
            source.dimension,
            pos,
            (entity.yaw, entity.pitch),
        )?;
        total += (points.iter().enumerate())
            .filter(|(other, _)| *other != at)
            .map(|(_, other)| (x - other[0]).hypot(z - other[1]))
            .fold(f64::MAX, f64::min);
    }
    let average = if moved.len() < 2 {
        0.0
    } else {
        total / moved.len() as f64
    };
    let key = if by_team {
        "commands.spreadplayers.success.teams"
    } else {
        "commands.spreadplayers.success.entities"
    };
    answer(source, key, shown(average), count)
}

// ---------------------------------------------------------------------------------------------
// /effect
// ---------------------------------------------------------------------------------------------

/// `LivingEntity.canBeAffected`, and the two bosses that take no effects at all.
fn can_be_affected(entity: &EntityView, effect: Effect) -> bool {
    let key = type_key(entity);
    let tagged = |tag| ferrite_data::tags::contains("entity_type", tag, key);
    match key.strip_prefix("minecraft:").unwrap_or(key) {
        "ender_dragon" | "wither" => false,
        "nautilus" | "zombie_nautilus" | "spider" | "cave_spider" if effect == Effect::Poison => {
            false
        }
        "parched" if effect == Effect::Weakness => false,
        "wither_skeleton" if effect == Effect::Wither => false,
        _ if tagged("immune_to_infested") => effect != Effect::Infested,
        _ if tagged("immune_to_oozing") => effect != Effect::Oozing,
        _ if tagged("ignores_poison_and_regen") => {
            !matches!(effect, Effect::Poison | Effect::Regeneration)
        }
        _ => true,
    }
}

/// `MobEffectInstance.update`: whether the new effect changes the one that is there.
fn updates(old: &MobEffectInstance, new: &MobEffectInstance) -> bool {
    let longer = !old.is_infinite() && (old.duration < new.duration || new.is_infinite());
    new.amplifier > old.amplifier
        || (longer && new.amplifier == old.amplifier)
        || new.visible != old.visible
        || new.show_icon != old.show_icon
}

/// The effects an entity has, as its region last told.
fn effects_of(source: &Source, entity: &EntityView) -> Vec<MobEffectInstance> {
    let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    if entity.player {
        let player = state.players.iter().find(|p| p.uuid == entity.uuid);
        return player.map_or_else(Vec::new, |player| {
            (player.effects.iter())
                .map(|(&id, &(amplifier, ticks))| MobEffectInstance::new(id, ticks, amplifier))
                .collect()
        });
    }
    let entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
    match (entities.nbt_of(entity.uuid)).and_then(|mut nbt| nbt.shift_remove("active_effects")) {
        Some(Tag::List(List::Compound(list))) => {
            (list.iter().filter_map(super::entity_layout::effect_of)).collect()
        }
        _ => Vec::new(),
    }
}

/// Shows the next command the effects this one leaves.
fn note_effects(source: &Source, entity: &EntityView, effects: &[MobEffectInstance]) {
    let mut state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    if entity.player {
        if let Some(player) = state.players.iter_mut().find(|p| p.uuid == entity.uuid) {
            player.effects = (effects.iter())
                .map(|e| (e.effect, (e.amplifier, e.duration)))
                .collect();
        }
        return;
    }
    let mut entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut nbt) = entities.nbt_of(entity.uuid) {
        nbt.shift_remove("active_effects");
        if !effects.is_empty() {
            let list: Vec<Compound> = effects
                .iter()
                .map(super::entity_layout::effect_tag)
                .collect();
            nbt.insert("active_effects".into(), Tag::List(List::Compound(list)));
        }
        entities.set_nbt(entity.uuid, nbt);
    }
}

pub(super) fn give_effect(
    ctx: &CommandContext<Source>,
    id: i32,
    shown: String,
    duration: i32,
) -> Answer {
    let source = ctx.source();
    let found = targets(ctx, "targets")?;
    let hidden = (ctx.argument("hideParticles"))
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let effect = Effect::from_id(id);
    let mut instance = MobEffectInstance::new(id, duration, ctx.integer("amplifier").unwrap_or(0));
    instance.visible = !hidden;
    instance.show_icon = !hidden;
    let mut reached = Vec::new();
    for entity in found.iter().filter(|entity| living(entity)) {
        if !can_be_affected(entity, effect) {
            continue;
        }
        let mut effects = effects_of(source, entity);
        match effects.iter_mut().find(|old| old.effect == id) {
            Some(old) if entity.player => {
                // A player's particles are not part of what is published.
                (old.visible, old.show_icon) = (instance.visible, instance.show_icon);
                if !updates(old, &instance) {
                    continue;
                }
                *old = instance;
            }
            Some(old) if updates(old, &instance) => *old = instance,
            Some(_) => continue,
            None if effect.is_instant() => {}
            None => effects.push(instance),
        }
        note_effects(source, entity, &effects);
        send(
            source,
            Action::GiveEffect {
                target: entity.clone(),
                instance,
            },
        )?;
        reached.push(entity);
    }
    if reached.is_empty() {
        return Err(failure("commands.effect.give.failed", vec![]));
    }
    told(
        source,
        &reached,
        "commands.effect.give.success.single",
        "commands.effect.give.success.multiple",
        |who| vec![shown.clone(), who, (duration / 20).to_string()],
    )
}

/// `/effect clear`, for one effect (its id and name) or all of them.
pub(super) fn clear_effect(ctx: &CommandContext<Source>, only: Option<(i32, String)>) -> Answer {
    let source = ctx.source();
    let found = targets_or_self(ctx)?;
    let mut reached = Vec::new();
    for entity in found.iter().filter(|entity| living(entity)) {
        let (removed, kept): (Vec<_>, Vec<_>) = (effects_of(source, entity).into_iter())
            .partition(|effect| only.as_ref().is_none_or(|(id, _)| effect.effect == *id));
        if removed.is_empty() {
            continue;
        }
        note_effects(source, entity, &kept);
        for effect in removed {
            send(
                source,
                Action::RemoveEffect {
                    target: entity.clone(),
                    effect: effect.effect,
                },
            )?;
        }
        reached.push(entity);
    }
    match only {
        Some(_) if reached.is_empty() => {
            Err(failure("commands.effect.clear.specific.failed", vec![]))
        }
        None if reached.is_empty() => {
            Err(failure("commands.effect.clear.everything.failed", vec![]))
        }
        Some((_, name)) => told(
            source,
            &reached,
            "commands.effect.clear.specific.success.single",
            "commands.effect.clear.specific.success.multiple",
            |who| vec![name.clone(), who],
        ),
        None => told(
            source,
            &reached,
            "commands.effect.clear.everything.success.single",
            "commands.effect.clear.everything.success.multiple",
            |who| vec![who],
        ),
    }
}

// ---------------------------------------------------------------------------------------------
// /enchant
// ---------------------------------------------------------------------------------------------

pub(super) fn enchant(ctx: &CommandContext<Source>, enchantment: &str, level: i32) -> Answer {
    let source = ctx.source();
    let found = targets(ctx, "targets")?;
    let crafter = super::crafting::crafter();
    let max = (crafter.enchantment_rules(enchantment, &ferrite_item::ItemStack::default()))
        .map_or(i32::MAX, |rules| rules.max_level);
    if level > max {
        return Err(failure(
            "commands.enchant.failed.level",
            vec![level.to_string(), max.to_string()],
        ));
    }
    let alone = found.len() == 1;
    let mut reached = Vec::new();
    for entity in &found {
        let refused = |key, name: String| match alone {
            true => Err(failure(key, vec![name])),
            false => Ok(()),
        };
        if !living(entity) {
            refused(
                "commands.enchant.failed.entity",
                super::names::shown(source, entity),
            )?;
            continue;
        }
        let Some(stack) = super::slot_ops::main_hand(source, entity) else {
            refused(
                "commands.enchant.failed.itemless",
                super::names::shown(source, entity),
            )?;
            continue;
        };
        // An enchanted book keeps its enchantments in a component of its own.
        let component = if stack.name() == Some("minecraft:enchanted_book") {
            ferrite_item::component_ids::STORED_ENCHANTMENTS
        } else {
            ferrite_item::component_ids::ENCHANTMENTS
        };
        let mut enchantments = match stack.components.get(component) {
            Some(
                ferrite_item::Component::Enchantments(found)
                | ferrite_item::Component::StoredEnchantments(found),
            ) => found.clone(),
            _ => ferrite_item::Enchantments::new(),
        };
        let supported =
            (crafter.enchantment_rules(enchantment, &stack)).is_some_and(|rules| rules.supported);
        let clashes = enchantments.levels.keys().any(|other| {
            other == enchantment
                || crafter.enchantments_exclusive(enchantment, other)
                || crafter.enchantments_exclusive(other, enchantment)
        });
        if !supported || clashes {
            let name = super::commands::stack_name(&stack);
            refused("commands.enchant.failed.incompatible", name)?;
            continue;
        }
        if level > 0 {
            enchantments.set(enchantment.to_owned(), level);
            let mut stack = stack;
            let value = if component == ferrite_item::component_ids::ENCHANTMENTS {
                ferrite_item::Component::Enchantments(enchantments)
            } else {
                ferrite_item::Component::StoredEnchantments(enchantments)
            };
            stack.components.insert(component, value);
            super::slot_ops::set_main_hand(source, entity, stack)?;
        }
        reached.push(entity);
    }
    if reached.is_empty() {
        return Err(failure("commands.enchant.failed", vec![]));
    }
    let name = super::region::enchantment_name(enchantment, level);
    told(
        source,
        &reached,
        "commands.enchant.success.single",
        "commands.enchant.success.multiple",
        |who| vec![name.clone(), who],
    )
}

// ---------------------------------------------------------------------------------------------
// /attribute
// ---------------------------------------------------------------------------------------------

pub(super) fn attribute(ctx: &CommandContext<Source>, attribute: &str, op: AttributeOp) -> Answer {
    let source = ctx.source();
    let target = single(ctx, "target")?;
    let path = attribute.strip_prefix("minecraft:").unwrap_or(attribute);
    let shown = super::commands::translate(&format!("attribute.name.{path}"))
        .unwrap_or(attribute)
        .to_owned();
    let who = super::names::shown(source, &target);
    if !living(&target) {
        return Err(failure("commands.attribute.failed.entity", vec![who]));
    }
    let limits = attributes::limits_for(target.kind, path).ok_or_else(|| {
        failure(
            "commands.attribute.failed.no_attribute",
            vec![who.clone(), shown.clone()],
        )
    })?;
    let number = ferrite_command::error::java_double;
    let key = (target.uuid, path.to_owned());
    let mut state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    let stored = state.more.attributes.entry(key.clone()).or_default();
    let missing = |id: String| {
        Err(failure(
            "commands.attribute.failed.no_modifier",
            vec![shown.clone(), who.clone(), id],
        ))
    };
    let mut changed = true;
    let done = match op {
        AttributeOp::GetValue { scale } => {
            changed = false;
            let value = stored.value(limits, limits.default);
            Ok((
                "commands.attribute.value.get.success",
                vec![shown.clone(), who.clone(), number(value)],
                (value * scale) as i32,
            ))
        }
        AttributeOp::GetBase { scale } => {
            changed = false;
            let value = stored.base.unwrap_or(limits.default);
            Ok((
                "commands.attribute.base_value.get.success",
                vec![shown.clone(), who.clone(), number(value)],
                (value * scale) as i32,
            ))
        }
        AttributeOp::SetBase(value) => {
            stored.base = Some(value);
            Ok((
                "commands.attribute.base_value.set.success",
                vec![shown.clone(), who.clone(), number(value)],
                1,
            ))
        }
        AttributeOp::ResetBase => {
            stored.base = None;
            Ok((
                "commands.attribute.base_value.reset.success",
                vec![shown.clone(), who.clone(), number(limits.default)],
                1,
            ))
        }
        AttributeOp::AddModifier {
            id,
            amount,
            operation,
        } => {
            let args = vec![id.clone(), shown.clone(), who.clone()];
            if let std::collections::btree_map::Entry::Vacant(e) = stored.modifiers.entry(id) {
                e.insert((amount, operation));
                Ok(("commands.attribute.modifier.add.success", args, 1))
            } else {
                Err(failure(
                    "commands.attribute.failed.modifier_already_present",
                    args,
                ))
            }
        }
        AttributeOp::RemoveModifier { id } => match stored.modifiers.remove(&id) {
            Some(_) => Ok((
                "commands.attribute.modifier.remove.success",
                vec![id, shown.clone(), who.clone()],
                1,
            )),
            None => missing(id),
        },
        AttributeOp::GetModifier { id, scale } => {
            changed = false;
            match stored.modifiers.get(&id) {
                Some((amount, _)) => Ok((
                    "commands.attribute.modifier.value.get.success",
                    vec![id, shown.clone(), who.clone(), number(*amount)],
                    (amount * scale) as i32,
                )),
                None => missing(id),
            }
        }
    };
    let value = stored.value(limits, limits.default);
    if *stored == Stored::default() {
        state.more.attributes.remove(&key);
    }
    if changed && done.is_ok() {
        attributes::touch();
        if matches!(path, "waypoint_transmit_range" | "waypoint_receive_range") {
            state.more.waypoints_rev = state.more.waypoints_rev.wrapping_add(1);
        }
    }
    drop(state);
    let (key, args, result) = done?;
    // The one attribute a player's region is told about; it looks the others up itself.
    if changed && path == "max_health" && target.player {
        send(
            source,
            Action::MaxHealth {
                player: target.uuid,
                value: value as f32,
            },
        )?;
    }
    send(source, Action::Feedback(Feedback::new(key, args)))?;
    Ok(result)
}

// ---------------------------------------------------------------------------------------------
// /ride, /swing, /spectate
// ---------------------------------------------------------------------------------------------

/// How an entity that may not be selected any more is called.
fn name_of(source: &Source, uuid: Uuid) -> String {
    super::names::by_uuid(source, uuid).unwrap_or_default()
}

pub(super) fn mount(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let rider = single(ctx, "target")?;
    let vehicle = single(ctx, "vehicle")?;
    let names = vec![
        super::names::shown(source, &rider),
        super::names::shown(source, &vehicle),
    ];
    if let Some(current) = ride::vehicle_of(rider.uuid) {
        return Err(failure(
            "commands.ride.already_riding",
            vec![names[0].clone(), name_of(source, current)],
        ));
    }
    if vehicle.player {
        return Err(failure(
            "commands.ride.mount.failure.cant_ride_players",
            vec![],
        ));
    }
    if rider.dimension != vehicle.dimension {
        return Err(failure(
            "commands.ride.mount.failure.wrong_dimension",
            vec![],
        ));
    }
    match ride::force_mount(rider.uuid, vehicle.uuid) {
        Ok(()) => {}
        Err(ride::MountError::Loop | ride::MountError::SameEntity) => {
            return Err(failure("commands.ride.mount.failure.loop", vec![]));
        }
        Err(_) => return Err(failure("commands.ride.mount.failure.generic", names)),
    }
    send(
        source,
        Action::Ride {
            rider,
            vehicle: vehicle.uuid,
            mounted: true,
        },
    )?;
    answer(source, "commands.ride.mount.success", names, 1)
}

pub(super) fn dismount(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let rider = single(ctx, "target")?;
    let Some(vehicle) = ride::dismount(rider.uuid) else {
        return Err(failure(
            "commands.ride.not_riding",
            vec![super::names::shown(source, &rider)],
        ));
    };
    let names = vec![
        super::names::shown(source, &rider),
        name_of(source, vehicle),
    ];
    send(
        source,
        Action::Ride {
            rider,
            vehicle,
            mounted: false,
        },
    )?;
    answer(source, "commands.ride.dismount.success", names, 1)
}

/// The arm swing `/swing` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swing {
    pub off_hand: bool,
    /// `SwingAnimationType` id.
    pub animation: i32,
    pub duration: i32,
}

impl Swing {
    pub(super) fn packet(self, entity: i32) -> ferrite_protocol::packets::play::SwingAnimation {
        use ferrite_protocol::VarInt;
        ferrite_protocol::packets::play::SwingAnimation {
            entity_id: VarInt(entity),
            hand: VarInt(i32::from(self.off_hand)),
            animation_type: VarInt(self.animation),
            duration: VarInt(self.duration),
        }
    }
}

pub(super) fn swing(ctx: &CommandContext<Source>, swing: Swing) -> Answer {
    let source = ctx.source();
    let found = targets_or_self(ctx)?;
    let reached: Vec<&EntityView> = found.iter().filter(|entity| living(entity)).collect();
    if reached.is_empty() {
        return Err(failure("commands.swing.failed.notliving", vec![]));
    }
    for entity in &reached {
        send(
            source,
            Action::Swing {
                target: (*entity).clone(),
                swing,
            },
        )?;
    }
    told(
        source,
        &reached,
        "commands.swing.success.single",
        "commands.swing.success.multiple",
        |who| vec![who],
    )
}

pub(super) fn spectate(ctx: &CommandContext<Source>, viewer: Uuid, looks: bool) -> Answer {
    let source = ctx.source();
    let target = looks.then(|| single(ctx, "target")).transpose()?;
    if target.as_ref().is_some_and(|target| target.uuid == viewer) {
        return Err(failure("commands.spectate.self", vec![]));
    }
    let mode = {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        let player = state.players.iter().find(|p| p.uuid == viewer);
        player.map(|player| player.game_mode)
    };
    if mode != Some(3) {
        let name = name_of(source, viewer);
        return Err(failure("commands.spectate.not_spectator", vec![name]));
    }
    let name = target
        .as_ref()
        .map(|target| super::names::shown(source, target));
    let target = target.map(|target| target.uuid);
    send(source, Action::Spectate { viewer, target })?;
    match name {
        Some(name) => answer(source, "commands.spectate.success.started", vec![name], 1),
        None => answer(source, "commands.spectate.success.stopped", vec![], 1),
    }
}

// ---------------------------------------------------------------------------------------------
// /damage
// ---------------------------------------------------------------------------------------------

/// Whether `Entity.hurtServer` would turn the damage away.
fn shrugs_off(source: &Source, target: &EntityView, amount: f32, damage_type: &str) -> bool {
    let tagged = |tag| ferrite_data::tags::contains("damage_type", tag, damage_type);
    let mut state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    let now = state.game_time;
    let recent = move |at: i64| (0..10).contains(&(now - at));
    state.commanded_hurts.retain(|_, (_, at)| recent(*at));
    let commanded = state.commanded_hurts.get(&target.uuid).copied();
    let covered = |last: Option<f32>| last.is_some_and(|last| amount <= last);
    let (refused, living) = if target.player {
        let Some(player) = state.players.iter().find(|p| p.uuid == target.uuid) else {
            return true;
        };
        let refused = amount <= 0.0
            || player.health <= 0.0
            || covered(player.hurt_guard)
            || (tagged("is_fire") && player.effects.contains_key(&Effect::FireResistance.id()))
            || (matches!(player.game_mode, 1 | 3) && !tagged("bypasses_invulnerability"));
        (refused, true)
    } else {
        let entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
        let props = target.kind.map(ferrite_data::entity_props::get);
        let nbt = entities.nbt_of(target.uuid);
        let invulnerable = nbt.is_some_and(|nbt| nbt.get("Invulnerable") == Some(&Tag::Byte(1)));
        let health = entities.get(target.uuid).and_then(|entity| entity.health);
        let refused = health == Some(0.0)
            || (invulnerable && !tagged("bypasses_invulnerability"))
            || (tagged("is_fire") && props.is_some_and(|props| props.fire_immune));
        (refused, health.is_some())
    };
    if refused || (living && covered(commanded.map(|(amount, _)| amount))) {
        return true;
    }
    // A harder hit within the cooldown does not start it again.
    let at = commanded.map_or(now, |(_, at)| at);
    state.commanded_hurts.insert(target.uuid, (amount, at));
    false
}

pub(super) fn damage(
    ctx: &CommandContext<Source>,
    amount: f32,
    damage_type: String,
    at: Option<[f64; 3]>,
) -> Answer {
    let source = ctx.source();
    let target = single(ctx, "target")?;
    let named = |name: &str| ctx.argument(name).map(|_| single(ctx, name)).transpose();
    let by = named("entity")?;
    let cause = named("cause")?;
    // `EndCrystal.hurtServer` shrugs the dragon off.
    let is = |entity: Option<&EntityView>, name: &str| {
        (entity.and_then(|entity| entity.kind))
            .is_some_and(|kind| ferrite_data::entity_props::get(kind).key == name)
    };
    let dragon = is(cause.as_ref().or(by.as_ref()), "minecraft:ender_dragon")
        && is(Some(&target), "minecraft:end_crystal");
    if dragon || shrugs_off(source, &target, amount, &damage_type) {
        return Err(failure("commands.damage.invulnerable", vec![]));
    }
    let args = vec![
        ferrite_command::error::java_float(amount),
        super::names::shown(source, &target),
    ];
    send(
        source,
        Action::Damage {
            target,
            amount,
            damage_type,
            at,
            by,
            cause,
        },
    )?;
    answer(source, "commands.damage.success", args, 1)
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::commands::{GameState, dispatcher};
    use super::*;
    use ferrite_entity::mob::{MobKind, new_mob};
    use std::sync::{Arc, Mutex};

    const ALICE: Uuid = Uuid::from_u128(1);
    const ZOMBIE: Uuid = Uuid::from_u128(2);
    const CREEPER: Uuid = Uuid::from_u128(3);

    /// Alice, a zombie at 4 64 0 and a creeper at 8 64 0.
    pub(in super::super) struct World(pub Arc<Mutex<GameState>>);

    impl World {
        pub fn new() -> Self {
            let mut state = GameState::default();
            state.join(ALICE, "Alice".into(), 0, 20);
            for (kind, uuid, x) in [
                (MobKind::Zombie, ZOMBIE, 4.0),
                (MobKind::Creeper, CREEPER, 8.0),
            ] {
                let at = ferrite_math::Vec3::new(x, 64.0, 0.0);
                let mut mob = new_mob(kind, at, &mut ferrite_entity::Rng::new(1));
                mob.data.uuid = uuid;
                (state.entities.lock().unwrap()).announce(mob, Dimension::Overworld);
            }
            Self(Arc::new(Mutex::new(state)))
        }

        /// Runs `line`: its result, what it answered and what it sends to the regions.
        fn run_as(
            &self,
            runner: Option<Uuid>,
            permission: u8,
            line: &str,
        ) -> (Answer, String, Vec<Action>) {
            let tree = Arc::new(dispatcher());
            let (actions, mut received) = tokio::sync::mpsc::unbounded_channel();
            let source = Source {
                permission,
                origin: [0.0, 64.0, 0.0],
                yaw: 0.0,
                pitch: 0.0,
                uuid: runner,
                name: None,
                state: self.0.clone(),
                actions,
                anchor: EntityAnchor::Feet,
                dimension: Dimension::Overworld,
                world: None,
                dimensions: None,
                admin: None,
                tree: Some(tree.clone()),
                function_depth: 0,
                silent: false,
                editor: None,
            };
            let result = tree.execute(line, source);
            let mut said = String::new();
            let mut sent = Vec::new();
            while let Ok(action) = received.try_recv() {
                match action {
                    Action::Feedback(feedback) => said.push_str(&feedback.text),
                    action => sent.push(action),
                }
            }
            if let Err(error) = &result {
                said = error.to_string();
            }
            (result, said, sent)
        }

        pub fn run(&self, line: &str) -> (Option<i32>, String) {
            let (result, said, _) = self.run_as(Some(ALICE), 2, line);
            (result.ok(), said)
        }

        fn check(&self, cases: &[(&str, Option<i32>, &str)]) {
            for (line, result, said) in cases {
                assert_eq!(self.run(line), (*result, (*said).to_owned()), "{line}");
            }
        }
    }

    #[test]
    fn repeated_damage_is_refused_until_it_is_harder() {
        let world = World::new();
        let refused = "Target is invulnerable to the given damage type";
        world.check(&[
            ("damage Alice 2", Some(1), "Applied 2.0 damage to Alice"),
            ("damage Alice 2", None, refused),
            ("damage Alice 3", Some(1), "Applied 3.0 damage to Alice"),
            ("damage Alice 0", None, refused),
            (
                "damage @n[type=zombie] 1",
                Some(1),
                "Applied 1.0 damage to Zombie",
            ),
            ("damage @n[type=zombie] 1", None, refused),
        ]);
        world.0.lock().unwrap().game_time += 10;
        world.check(&[("damage Alice 2", Some(1), "Applied 2.0 damage to Alice")]);
    }

    #[test]
    fn every_command_needs_a_gamemaster() {
        for line in [
            "kill @s",
            "tp @s 1 2 3",
            "teleport @s ~ ~ ~",
            "rotate @s 1 2",
            "spreadplayers 0 0 1 5 false @s",
            "effect give @s speed",
            "enchant @s sharpness",
            "attribute @s armor get",
            "ride @s dismount",
            "swing @s",
            "spectate @s",
            "damage @s 1",
        ] {
            let (result, _, sent) = World::new().run_as(Some(ALICE), 1, line);
            assert!(result.is_err(), "{line}");
            assert!(sent.is_empty(), "{line}");
        }
    }

    #[test]
    fn kill_counts_its_victims_and_they_are_gone_at_once() {
        let world = World::new();
        world.check(&[
            ("kill @e[type=zombie]", Some(1), "Killed Zombie"),
            ("kill @e[type=#zombies]", None, "No entity was found"),
            ("kill @e", Some(2), "Killed 2 entities"),
            ("kill", Some(1), "Killed Alice"),
        ]);
        let (_, said, _) = world.run_as(None, 2, "kill");
        assert_eq!(said, "An entity is required to run this command here");
    }

    #[test]
    fn teleports_answer_like_vanilla_and_the_next_command_sees_them() {
        let world = World::new();
        world.check(&[
            (
                "tp @e[type=zombie] 1 70.25 -3",
                Some(1),
                "Teleported Zombie to 1.500000, 70.250000, -2.500000",
            ),
            (
                "tp @e[type=!player] ~ ~5 ~",
                Some(2),
                "Teleported 2 entities to 0.000000, 69.000000, 0.000000",
            ),
            (
                "tp @e[type=creeper] @s",
                Some(1),
                "Teleported Creeper to Alice",
            ),
            ("tp @s 40000000 5 5", None, "Invalid position for teleport"),
        ]);
        let zombie = |world: &World| {
            let state = world.0.lock().unwrap();
            let entities = state.entities.lock().unwrap();
            let zombie = entities.get(ZOMBIE).unwrap().clone();
            assert_eq!(
                entities.nbt_of(ZOMBIE).unwrap().get("Pos"),
                Some(&Tag::List(List::Double(zombie.pos.to_vec())))
            );
            zombie
        };
        assert_eq!(zombie(&world).pos, [0.0, 69.0, 0.0]);
        world.run("tp @e[type=zombie] 0.0 64 0.0 90 -10");
        assert_eq!((zombie(&world).yaw, zombie(&world).pitch), (90.0, -10.0));
        // South is yaw 0. The angle starts at the feet unless the command is anchored to the eyes,
        // 1.74 blocks up on a zombie.
        world.run("tp @e[type=zombie] 0.0 64 0.0 facing 0.0 64 10.0");
        let turned = zombie(&world);
        assert!(turned.yaw.abs() < 1.0e-3 && turned.pitch.abs() < 1.0e-3);
        world.run("execute anchored eyes run tp @e[type=zombie] 0.0 64 0.0 facing 0.0 65.74 10.0");
        assert!(zombie(&world).pitch.abs() < 1.0e-3);
        // Straight at its own feet there is no direction, which reads as east.
        world.run("tp @e[type=zombie] 0.0 64 0.0 facing 0.0 64 0.0");
        assert_eq!((zombie(&world).yaw, zombie(&world).pitch), (-90.0, 0.0));
        world.run("tp @e[type=zombie] 0.0 64 0.0 facing entity @e[type=creeper,limit=1] eyes");
        let (_, _, sent) = world.run_as(
            None,
            2,
            "execute in the_nether run tp @e[type=zombie] 1 2 3",
        );
        assert!(matches!(
            sent.as_slice(),
            [Action::Teleport { target, dimension: Dimension::Nether, pos: [1.5, 2.0, 3.5], .. }]
                if target.dimension == Dimension::Overworld
        ));
        assert_eq!(zombie(&world).dimension, Dimension::Nether);
    }

    #[test]
    fn rotate_turns_one_entity() {
        let world = World::new();
        world.check(&[
            (
                "rotate @e[type=zombie,limit=1] 450 95",
                Some(1),
                "Rotated Zombie",
            ),
            (
                "rotate @e[type=zombie,limit=1] facing 1 2 3",
                Some(1),
                "Rotated Zombie",
            ),
            (
                "rotate @s facing entity @e[type=zombie,limit=1] eyes",
                Some(1),
                "Rotated Alice",
            ),
        ]);
        world.run("rotate @s 450 95");
        let state = world.0.lock().unwrap();
        assert_eq!((state.players[0].yaw, state.players[0].pitch), (90.0, 90.0));
    }

    #[test]
    fn spread_points_keep_their_distance_and_fail_when_crowded() {
        let mut rng = ferrite_entity::Rng::new(7);
        let mut spread = |count, distance, range| {
            spread_positions(
                count,
                [0.0, 0.0],
                distance,
                range,
                || rng.next_f64(),
                |_| true,
            )
        };
        let points = spread(10, 20.0, 100.0).unwrap();
        for (i, a) in points.iter().enumerate() {
            assert!(a.iter().all(|v| v.abs() <= 100.0));
            assert!(
                points[i + 1..]
                    .iter()
                    .all(|b| (a[0] - b[0]).hypot(a[1] - b[1]) >= 20.0)
            );
        }
        assert!(spread(50, 100.0, 5.0).is_err());
        // Nothing to stand on: this world has no blocks.
        let world = World::new();
        let (result, said) = world.run("spreadplayers 0 0 1 5 false @e");
        assert_eq!(result, None);
        assert!(
            said.starts_with("Could not spread 3 entity/entities around 0.5, 0.5"),
            "{said}"
        );
        let (result, said) = world.run("spreadplayers 0 0 1 5 under -100 false @s");
        assert_eq!((result, said.contains("-100")), (None, true), "{said}");
    }

    #[test]
    fn effects_reach_every_living_entity_that_can_have_them() {
        World::new().check(&[
            ("effect clear @e", None, "Target has no effects to remove"),
            ("effect give @e speed 5 1", Some(3), "Applied effect Speed to 3 targets"),
            (
                "effect give @e speed 5 1",
                None,
                "Unable to apply this effect (target is either immune to effects, or has something stronger)",
            ),
            ("effect give @s speed infinite 1", Some(1), "Applied effect Speed to Alice"),
            (
                "effect give @e poison",
                Some(2),
                "Applied effect Poison to 2 targets",
            ),
            (
                "effect give @e[type=zombie] instant_health",
                Some(1),
                "Applied effect Instant Health to Zombie",
            ),
            ("effect clear @e poison", Some(2), "Removed effect Poison from 2 targets"),
            (
                "effect clear @e poison",
                None,
                "Target doesn't have the requested effect",
            ),
            ("effect clear", Some(1), "Removed every effect from Alice"),
            ("effect clear @e", Some(2), "Removed every effect from 2 targets"),
        ]);
    }

    #[test]
    fn effects_keep_their_length_and_particles() {
        let given = |line: &str| {
            let (_, said, sent) = World::new().run_as(Some(ALICE), 2, line);
            let [Action::GiveEffect { instance, .. }] = sent.as_slice() else {
                panic!("{line}: {said}");
            };
            (instance.duration, instance.amplifier, instance.visible)
        };
        // Without a time: 30 seconds, or one tick of an instantaneous effect.
        assert_eq!(given("effect give @s speed"), (600, 0, true));
        assert_eq!(given("effect give @s instant_health"), (1, 0, true));
        // The seconds of an instantaneous effect are not multiplied by 20.
        assert_eq!(given("effect give @s instant_health 3 1"), (3, 1, true));
        assert_eq!(given("effect give @s speed 10 2 true"), (200, 2, false));
        assert_eq!(
            given("effect give @s speed infinite 1 true"),
            (-1, 1, false)
        );
        let (_, said) = World::new().run("effect give @s not_an_effect 5");
        assert!(said.contains("not_an_effect"), "{said}");
    }

    #[test]
    fn enchant_reaches_what_entities_hold() {
        let world = World::new();
        world.check(&[
            (
                "enchant @e[type=zombie] sharpness 6",
                None,
                "6 is higher than the maximum level of 5 supported by that enchantment",
            ),
            (
                "enchant @e[type=zombie] sharpness",
                None,
                "Zombie is not holding any item",
            ),
            (
                "enchant @e[type=!player] sharpness",
                None,
                "Nothing changed. Targets either have no item in their hands or the enchantment could not be applied",
            ),
        ]);
        world.run("item replace entity @e[type=zombie] weapon.mainhand with stick");
        world.check(&[(
            "enchant @e[type=zombie] sharpness",
            None,
            "Stick cannot support that enchantment",
        )]);
        world.run("item replace entity @e[type=zombie] weapon.mainhand with iron_sword");
        world.check(&[
            (
                "enchant @e[type=zombie] sharpness 3",
                Some(1),
                "Applied enchantment Sharpness III to Zombie's item",
            ),
            (
                "enchant @e[type=zombie] smite",
                None,
                "Iron Sword cannot support that enchantment",
            ),
            (
                "enchant @e[type=!player] unbreaking",
                Some(1),
                "Applied enchantment Unbreaking I to Zombie's item",
            ),
        ]);
        let (_, said) = world.run("enchant @s not_an_enchantment 1");
        assert!(said.contains("not_an_enchantment"), "{said}");
    }

    #[test]
    fn attributes_answer_with_scaled_results() {
        World::new().check(&[
            (
                "attribute @s max_health get 2",
                Some(40),
                "The value of attribute Max Health for entity Alice is 20.0",
            ),
            (
                "attribute @s armor base set 5",
                Some(1),
                "The base value for attribute Armor for entity Alice set to 5.0",
            ),
            (
                "attribute @s armor modifier add test:a 1.5 add_value",
                Some(1),
                "Added modifier test:a to attribute Armor for entity Alice",
            ),
            (
                "attribute @s armor modifier add test:a 1.5 add_value",
                None,
                "Modifier test:a is already present on attribute Armor for entity Alice",
            ),
            (
                "attribute @s armor get",
                Some(6),
                "The value of attribute Armor for entity Alice is 6.5",
            ),
            (
                "attribute @s armor modifier value get test:a 10",
                Some(15),
                "The value of modifier test:a on attribute Armor for entity Alice is 1.5",
            ),
            (
                "attribute @s armor modifier remove test:b",
                None,
                "Attribute Armor for entity Alice has no modifier test:b",
            ),
            (
                "attribute @s armor modifier remove test:a",
                Some(1),
                "Removed modifier test:a from attribute Armor for entity Alice",
            ),
            (
                "attribute @s armor base reset",
                Some(1),
                "The base value for attribute Armor for entity Alice reset to default 0.0",
            ),
            (
                "attribute @e[type=zombie,limit=1] flying_speed get",
                None,
                "Entity Zombie has no attribute Flying Speed",
            ),
        ]);
    }

    #[test]
    fn swings_name_the_hand_the_animation_and_the_time() {
        let swung = |line: &str| {
            let (_, said, sent) = World::new().run_as(Some(ALICE), 2, line);
            let [Action::Swing { swing, .. }] = sent.as_slice() else {
                panic!("{line}: {said}");
            };
            (swing.off_hand, swing.animation, swing.duration)
        };
        assert_eq!(swung("swing"), (false, 1, 6));
        assert_eq!(swung("swing @s offhand"), (true, 1, 6));
        assert_eq!(swung("swing @s offhand stab 5"), (true, 2, 5));
        assert_eq!(swung("swing @s mainhand none"), (false, 0, 6));
        assert!(World::new().run("swing @s mainhand flail").0.is_none());
        World::new().check(&[("swing @e", Some(3), "Made 3 entities swing their arms")]);
    }

    #[test]
    fn damage_reports_who_it_hurts() {
        let world = World::new();
        world.check(&[
            (
                "damage @s 4 generic at 1 2 3",
                Some(1),
                "Applied 4.0 damage to Alice",
            ),
            (
                "damage @e[type=zombie,limit=1] 2.5",
                Some(1),
                "Applied 2.5 damage to Zombie",
            ),
        ]);
        world.0.lock().unwrap().players[0].game_mode = 1;
        world.check(&[(
            "damage @s 4",
            None,
            "Target is invulnerable to the given damage type",
        )]);
        let line = "damage @e[type=zombie,limit=1] 4 arrow by @e[type=creeper,limit=1] from @s";
        let (result, _, sent) = world.run_as(Some(ALICE), 2, line);
        assert_eq!(result.unwrap(), 1);
        assert!(matches!(
            sent.as_slice(),
            [Action::Damage { by: Some(by), cause: Some(cause), .. }]
                if by.uuid == CREEPER && cause.uuid == ALICE
        ));
        assert!(world.run("damage @s -1").0.is_none());
        if super::super::damage_source::data_available() {
            let (_, said) = world.run("damage @s 4 minecraft:not_a_type");
            assert!(said.contains("not_a_type"), "{said}");
        }
    }

    #[test]
    fn spectate_needs_a_spectator() {
        let world = World::new();
        world.check(&[
            ("spectate @s", None, "Cannot spectate yourself"),
            ("spectate", None, "Alice is not in spectator mode"),
        ]);
        world.0.lock().unwrap().players[0].game_mode = 3;
        world.check(&[
            (
                "spectate @e[type=zombie,limit=1]",
                Some(1),
                "Now spectating Zombie",
            ),
            ("spectate", Some(1), "No longer spectating an entity"),
        ]);
        assert!(world.run_as(None, 2, "spectate").0.is_err(), "no camera");
    }
}
