//! The warden's senses (vanilla 26.3 `Warden`, `WardenAi`, `AngerManagement`).
//!
//! A warden is blind: it learns about players from vibrations within 16 blocks (one every 40
//! ticks), from being touched, from sniffing, and from being hurt. Each raises its anger at that
//! player (`AngerLevel`: 40 agitated, 80 angry, 150 at most; one point fades every 20 ticks). An
//! angry warden roars for 84 ticks before it attacks; one that is hit turns on its attacker at
//! once. Undisturbed for 1200 ticks, it digs itself away.
//!
//! Only players are suspects here, and the only vibrations modelled are their steps.

use crate::ai::{MobEvent, Target};
use crate::mob::{self, MobKind};
use crate::store::Flags;
use crate::{EntityKey, EntityStore, Rng};
use ferrite_math::Vec3;
use uuid::Uuid;

/// `Pose` ids of the warden's animations.
const POSE_STANDING: i32 = 0;
const POSE_ROARING: i32 = 11;
const POSE_SNIFFING: i32 = 12;
const POSE_EMERGING: i32 = 13;
const POSE_DIGGING: i32 = 14;

/// `AngerManagement.MAX_ANGER`.
pub const MAX_ANGER: u16 = 150;
/// `AngerLevel.AGITATED` and `AngerLevel.ANGRY`.
pub const AGITATED: u16 = 40;
pub const ANGRY: u16 = 80;
/// `Warden.increaseAngerAt(Entity)`.
const DISTURBED: u16 = 35;
/// `Roar.ROAR_ANGER_INCREASE`, and what a hit adds (`ANGRY + 20`).
const ROAR_ANGER: u16 = 20;
const HURT_ANGER: u16 = ANGRY + 20;
/// `Warden$VibrationUser.GAME_EVENT_LISTENER_RANGE`.
const PROJECTILE_ANGER: u16 = 10;
const PROJECTILE_MEMORY: u8 = 100;
const VIBRATION_COOLDOWN: u8 = 40;
const TOUCH_COOLDOWN: u8 = 20;
const DISTURBANCE_TICKS: u8 = 100;
/// `WardenAi.DIGGING_COOLDOWN`.
const DIG_COOLDOWN: u16 = 1200;
/// `WardenAi.EMERGE_DURATION`, `DIGGING_DURATION`, `ROAR_DURATION` and `SNIFFING_DURATION`.
const EMERGE_TICKS: u8 = 134;
const DIG_TICKS: u8 = 100;
const ROAR_TICKS: u8 = 84;
const SNIFF_TICKS: u8 = 84;
/// `Roar.TICKS_BEFORE_PLAYING_ROAR_SOUND`.
const ROAR_SOUND_TICK: u8 = 25;
/// `Warden.setAttackTarget`: no sonic boom for this long.
const SONIC_COOLDOWN: u16 = 200;
/// `Warden.applyDarknessAround`, every 120 ticks within 20 blocks.
const DARKNESS_INTERVAL: u16 = 120;
const DARKNESS_RANGE: f64 = 20.0;
const DARKNESS_TICKS: i32 = 260;
/// Speeds of `WardenAi`.
pub const IDLE_SPEED: f64 = 0.5;
pub const INVESTIGATE_SPEED: f64 = 0.7;
/// `GoToTargetLocation` stops this close to the disturbance.
const INVESTIGATE_REACHED: f64 = 2.0;

/// What a warden is busy with; everything but `Free` holds it in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Free,
    Emerging,
    Digging,
    Roaring,
    Sniffing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Suspect {
    uuid: Uuid,
    anger: u16,
}

/// A vibration as `Warden$VibrationUser.onReceiveVibration` gets it. Entities the warden may not
/// target are left out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub at: Vec3,
    pub source: Option<Uuid>,
    /// Whoever fired the projectile that made it, and where they are if within 30 blocks.
    pub shooter: Option<(Uuid, Option<Vec3>)>,
}

/// The memories of a warden's brain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mind {
    suspects: [Option<Suspect>; 4],
    pub phase: Phase,
    phase_ticks: u8,
    attack_target: Option<Uuid>,
    roar_target: Option<Uuid>,
    vibration_cooldown: u8,
    /// A vibration that reached it, until its next tick.
    pub heard: Option<Heard>,
    /// `RECENT_PROJECTILE`.
    projectile_ticks: u8,
    touch_cooldown: u8,
    sniff_cooldown: u16,
    dig_cooldown: u16,
    disturbance: Option<Vec3>,
    disturbance_ticks: u8,
    clock: u16,
}

impl Default for Mind {
    fn default() -> Self {
        Self {
            suspects: [None; 4],
            phase: Phase::Free,
            phase_ticks: 0,
            attack_target: None,
            roar_target: None,
            vibration_cooldown: 0,
            heard: None,
            projectile_ticks: 0,
            touch_cooldown: 0,
            sniff_cooldown: 0,
            dig_cooldown: DIG_COOLDOWN,
            disturbance: None,
            disturbance_ticks: 0,
            clock: 0,
        }
    }
}

impl Mind {
    /// Whether nothing can hurt it (`Warden.isDiggingOrEmerging`).
    pub fn underground(&self) -> bool {
        matches!(self.phase, Phase::Digging | Phase::Emerging)
    }

    /// Whether a vibration can reach it now (`Warden$VibrationUser.canReceiveVibration`).
    pub fn listens(&self) -> bool {
        self.vibration_cooldown == 0 && self.heard.is_none() && !self.underground()
    }

    /// `AngerManagement.getActiveEntity` with its anger.
    fn active(&self) -> Option<(Uuid, u16)> {
        self.suspects
            .iter()
            .flatten()
            .max_by_key(|s| s.anger)
            .map(|s| (s.uuid, s.anger))
    }

    fn anger(&self) -> u16 {
        self.active().map_or(0, |(_, anger)| anger)
    }

    /// `Warden.increaseAngerAt`.
    fn increase(&mut self, uuid: Uuid, by: u16) {
        self.dig_cooldown = DIG_COOLDOWN;
        if let Some(suspect) = self.suspects.iter_mut().flatten().find(|s| s.uuid == uuid) {
            suspect.anger = (suspect.anger + by).min(MAX_ANGER);
            return;
        }
        let slot = match self.suspects.iter().position(Option::is_none) {
            Some(free) => free,
            // The least suspicious one is forgotten.
            None => self
                .suspects
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| s.map_or(0, |s| s.anger))
                .map_or(0, |(i, _)| i),
        };
        self.suspects[slot] = Some(Suspect {
            uuid,
            anger: by.min(MAX_ANGER),
        });
    }

    /// `AngerManagement.tick`: one point fades, and suspects that cannot be targeted any more are
    /// forgotten.
    fn fade(&mut self, valid: impl Fn(Uuid) -> bool) {
        for slot in &mut self.suspects {
            *slot = slot
                .filter(|s| s.anger > 1 && valid(s.uuid))
                .map(|s| Suspect {
                    anger: s.anger - 1,
                    ..s
                });
        }
    }

    /// `WardenAi.setDisturbanceLocation`.
    fn disturb(&mut self, at: Vec3) {
        if self.anger() >= ANGRY || self.attack_target.is_some() {
            return;
        }
        self.dig_cooldown = DIG_COOLDOWN;
        self.sniff_cooldown = 100;
        self.disturbance = Some(at);
        self.disturbance_ticks = DISTURBANCE_TICKS;
    }
}

/// What the warden does with its body this tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Strolls about.
    Idle,
    /// Holds still, maybe looking at something.
    Still(Option<Vec3>),
    /// Goes to look where a disturbance was.
    Investigate(Vec3),
    Fight(Target),
}

/// `Warden.finalizeSpawn` of one called by a shrieker: it digs its way out first.
pub fn emerge(store: &mut EntityStore, key: EntityKey) {
    if let Some(data) = store.data_mut(key) {
        data.metadata.set_pose(POSE_EMERGING);
        if let Some(mob) = data.mob.as_mut() {
            mob.warden.phase = Phase::Emerging;
            mob.warden.phase_ticks = EMERGE_TICKS;
        }
    }
}

/// One tick of the warden's brain. `players` are those it may attack.
#[allow(clippy::too_many_arguments)]
pub fn tick(
    store: &mut EntityStore,
    key: EntityKey,
    start: Vec3,
    on_ground: bool,
    players: &[Target],
    rng: &mut Rng,
    events: &mut Vec<MobEvent>,
) -> Step {
    let Some(state) = mob::state(store, key).copied() else {
        return Step::Idle;
    };
    let mut mind = state.warden;
    let mut sonic_cooldown = state.special_cooldown;
    let find = |uuid: Uuid| players.iter().find(|p| p.uuid == uuid).copied();
    let mut pose = None;
    let mut remove = false;
    let voice = crate::voice::pitch(rng, false);
    let sound = |events: &mut Vec<MobEvent>, sound: &'static str, volume: f32, pitch: f32| {
        events.push(MobEvent::Sound {
            at: start,
            sound,
            volume,
            pitch,
        });
    };

    mind.clock = mind.clock.wrapping_add(1);
    mind.vibration_cooldown = mind.vibration_cooldown.saturating_sub(1);
    mind.projectile_ticks = mind.projectile_ticks.saturating_sub(1);
    mind.touch_cooldown = mind.touch_cooldown.saturating_sub(1);
    mind.sniff_cooldown = mind.sniff_cooldown.saturating_sub(1);
    mind.dig_cooldown = mind.dig_cooldown.saturating_sub(1);
    mind.disturbance_ticks = mind.disturbance_ticks.saturating_sub(1);
    if mind.disturbance_ticks == 0 {
        mind.disturbance = None;
    }
    if state.persistent || store.data(key).is_some_and(|d| d.custom_name.is_some()) {
        mind.dig_cooldown = DIG_COOLDOWN;
    }
    if mind.clock.is_multiple_of(DARKNESS_INTERVAL) {
        for player in players {
            if player.pos.distance_to_sqr(start) < DARKNESS_RANGE * DARKNESS_RANGE {
                events.push(MobEvent::ApplyPlayerEffect {
                    player: player.uuid,
                    effect_id: crate::effect::Effect::Darkness.id(),
                    duration: DARKNESS_TICKS,
                    amplifier: 0,
                });
            }
        }
    }
    if mind.clock.is_multiple_of(20) {
        mind.fade(|uuid| find(uuid).is_some());
    }

    if !mind.underground() {
        // `Warden.hurtServer`.
        if state.hurt_time == mob::HURT_COOLDOWN - 1
            && let Some(attacker) = state.last_killer.and_then(find)
        {
            mind.increase(attacker.uuid, HURT_ANGER);
            let direct = state.last_damage.is_none_or(|d| d.direct.is_none());
            if mind.attack_target.is_none()
                && (direct || attacker.pos.distance_to_sqr(start) < 25.0)
            {
                if mind.phase != Phase::Free {
                    mind.phase = Phase::Free;
                    pose = Some(POSE_STANDING);
                }
                mind.roar_target = None;
                mind.attack_target = Some(attacker.uuid);
                sonic_cooldown = SONIC_COOLDOWN;
            }
        }
        let listening = |events: &mut Vec<MobEvent>, mind: &Mind| {
            if mind.phase != Phase::Roaring {
                let name = if mind.anger() >= AGITATED {
                    "minecraft:entity.warden.listening_angry"
                } else {
                    "minecraft:entity.warden.listening"
                };
                sound(events, name, 10.0, voice);
            }
        };
        // `Warden.doPush`.
        if mind.touch_cooldown == 0
            && let Some(touching) = players.iter().find(|p| {
                (p.pos.x - start.x).abs() < 0.75
                    && (p.pos.z - start.z).abs() < 0.75
                    && p.pos.y < start.y + 2.9
                    && p.pos.y + 1.8 > start.y
            })
        {
            mind.touch_cooldown = TOUCH_COOLDOWN;
            mind.increase(touching.uuid, DISTURBED);
            listening(events, &mind);
            mind.disturb(touching.pos);
        }
        // `Warden$VibrationUser.onReceiveVibration`.
        if let Some(heard) = mind.heard.take() {
            mind.vibration_cooldown = VIBRATION_COOLDOWN;
            events.push(MobEvent::Status { key, status: 61 });
            sound(events, "minecraft:entity.warden.tendril_clicks", 5.0, voice);
            let mut suspicious = heard.at;
            if let Some((shooter, near)) = heard.shooter {
                if let Some(near) = near {
                    let again = mind.projectile_ticks > 0;
                    if again {
                        suspicious = near;
                    }
                    mind.increase(shooter, if again { DISTURBED } else { PROJECTILE_ANGER });
                    listening(events, &mind);
                }
                mind.projectile_ticks = PROJECTILE_MEMORY;
            } else if let Some(source) = heard.source {
                mind.increase(source, DISTURBED);
                listening(events, &mind);
            }
            if heard.shooter.is_some()
                || (mind.active()).is_none_or(|(uuid, _)| Some(uuid) == heard.source)
            {
                mind.disturb(suspicious);
            }
        }
    }

    // `StopAttackingIfTargetInvalid`.
    if let Some(uuid) = mind.attack_target
        && (mind.anger() < ANGRY || find(uuid).is_none())
    {
        mind.attack_target = None;
        mind.dig_cooldown = DIG_COOLDOWN;
    }
    if mind.attack_target.is_some() {
        mind.dig_cooldown = DIG_COOLDOWN;
    }

    // What it was doing runs its course.
    let mut step = None;
    if mind.phase != Phase::Free {
        mind.phase_ticks = mind.phase_ticks.saturating_sub(1);
        let done = mind.phase_ticks == 0;
        let roar_target = mind.roar_target.and_then(find);
        step = Some(Step::Still(roar_target.map(|t| t.pos)));
        match mind.phase {
            Phase::Roaring => {
                if mind.phase_ticks == ROAR_TICKS - ROAR_SOUND_TICK {
                    sound(events, "minecraft:entity.warden.roar", 3.0, 1.0);
                }
                if done {
                    mind.roar_target = None;
                    if let Some(target) = roar_target {
                        mind.attack_target = Some(target.uuid);
                        sonic_cooldown = SONIC_COOLDOWN;
                    }
                }
            }
            Phase::Sniffing => {
                if done
                    && let Some(near) = nearest(
                        players,
                        start,
                        crate::mob::tuned(store, key).follow_range(MobKind::Warden),
                    )
                    && let (dx, dz) = (near.pos.x - start.x, near.pos.z - start.z)
                {
                    if dx * dx + dz * dz < 36.0 && (near.pos.y - start.y).abs() < 20.0 {
                        mind.increase(near.uuid, DISTURBED);
                        let name = if mind.anger() >= AGITATED {
                            "minecraft:entity.warden.listening_angry"
                        } else {
                            "minecraft:entity.warden.listening"
                        };
                        sound(events, name, 10.0, voice);
                    }
                    if mind.disturbance.is_none() {
                        mind.disturb(near.pos);
                    }
                }
            }
            Phase::Digging => remove = done,
            Phase::Emerging | Phase::Free => {}
        }
        if done && mind.phase != Phase::Digging {
            mind.phase = Phase::Free;
            pose = Some(POSE_STANDING);
        }
    }
    // `SetRoarTarget`; a sniffing warden breaks off for it.
    if matches!(mind.phase, Phase::Free | Phase::Sniffing)
        && mind.attack_target.is_none()
        && let Some((uuid, anger)) = mind.active()
        && anger >= ANGRY
        && let Some(target) = find(uuid)
    {
        mind.phase = Phase::Roaring;
        mind.phase_ticks = ROAR_TICKS;
        mind.roar_target = Some(uuid);
        mind.increase(uuid, ROAR_ANGER);
        pose = Some(POSE_ROARING);
        step = Some(Step::Still(Some(target.pos)));
    }
    let step = step.unwrap_or_else(|| {
        if let Some(target) = mind.attack_target.and_then(find) {
            return Step::Fight(target);
        }
        if mind.dig_cooldown == 0 && on_ground {
            mind.phase = Phase::Digging;
            mind.phase_ticks = DIG_TICKS;
            pose = Some(POSE_DIGGING);
            sound(events, "minecraft:entity.warden.dig", 5.0, 1.0);
            return Step::Still(None);
        }
        if let Some(at) = mind.disturbance {
            return if at.distance_to_sqr(start) > INVESTIGATE_REACHED * INVESTIGATE_REACHED {
                Step::Investigate(at)
            } else {
                Step::Still(Some(at))
            };
        }
        if mind.sniff_cooldown == 0
            && nearest(
                players,
                start,
                crate::mob::tuned(store, key).follow_range(MobKind::Warden),
            )
            .is_some()
        {
            mind.phase = Phase::Sniffing;
            mind.phase_ticks = SNIFF_TICKS;
            mind.sniff_cooldown = 100 + rng.next_int(101) as u16;
            pose = Some(POSE_SNIFFING);
            sound(events, "minecraft:entity.warden.sniff", 5.0, 1.0);
            return Step::Still(None);
        }
        Step::Idle
    });

    if let Some(data) = store.data_mut(key) {
        if let Some(pose) = pose {
            data.metadata.set_pose(pose);
        }
        if let Some(mob) = data.mob.as_mut() {
            mob.anger = mind.anger();
            mob.special_cooldown = sonic_cooldown;
            mob.warden = mind;
        }
        mob::sync_state_metadata(data);
    }
    if remove && let Some(flags) = store.flags_mut(key) {
        flags.set(Flags::REMOVED, true);
    }
    step
}

/// `WardenEntitySensor`: the nearest one it may attack within its follow range.
fn nearest(players: &[Target], from: Vec3, range: f64) -> Option<Target> {
    players
        .iter()
        .filter(|p| p.pos.distance_to_sqr(from) <= range * range)
        .min_by(|a, b| {
            a.pos
                .distance_to_sqr(from)
                .total_cmp(&b.pos.distance_to_sqr(from))
        })
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: Uuid = Uuid::from_u128(7);

    fn warden() -> (EntityStore, EntityKey, Rng) {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(3);
        let key = store.insert(mob::new_mob(
            MobKind::Warden,
            Vec3::new(0.5, 64.0, 0.5),
            &mut rng,
        ));
        (store, key, rng)
    }

    const START: Vec3 = Vec3::new(0.5, 64.0, 0.5);
    const THERE: Vec3 = Vec3::new(8.5, 64.0, 0.5);

    /// Ticks the warden beside the player, whose steps reach it whenever it listens.
    fn run(
        store: &mut EntityStore,
        key: EntityKey,
        rng: &mut Rng,
        steps: bool,
        ticks: usize,
    ) -> (Vec<MobEvent>, Step) {
        let players = [Target {
            uuid: PLAYER,
            pos: THERE,
        }];
        let mut events = Vec::new();
        let mut step = Step::Idle;
        for _ in 0..ticks {
            let mind = &mut mob::state_mut(store, key).unwrap().warden;
            if steps && mind.listens() {
                mind.heard = Some(Heard {
                    at: THERE,
                    source: Some(PLAYER),
                    shooter: None,
                });
            }
            step = tick(store, key, START, true, &players, rng, &mut events);
        }
        (events, step)
    }

    fn sounds(events: &[MobEvent], name: &str) -> usize {
        events
            .iter()
            .filter(|e| matches!(e, MobEvent::Sound { sound, .. } if sound.ends_with(name)))
            .count()
    }

    #[test]
    fn steps_make_it_listen_then_roar_and_only_then_attack() {
        let (mut store, key, mut rng) = warden();
        let (events, step) = run(&mut store, key, &mut rng, true, 1);
        assert!(events.contains(&MobEvent::Status { key, status: 61 }));
        assert_eq!(sounds(&events, "tendril_clicks"), 1);
        assert_eq!(mob::state(&store, key).unwrap().anger, 35);
        assert!(matches!(step, Step::Investigate(_)));
        // The third vibration, 80 ticks later, makes it angry: it roars and does not attack yet.
        let (_, step) = run(&mut store, key, &mut rng, true, 82);
        assert_eq!(step, Step::Still(Some(Vec3::new(8.5, 64.0, 0.5))));
        assert_eq!(store.data(key).unwrap().metadata.pose(), POSE_ROARING);
        let (events, _) = run(&mut store, key, &mut rng, true, 30);
        assert_eq!(sounds(&events, "warden.roar"), 1);
        let (_, step) = run(&mut store, key, &mut rng, true, 60);
        assert!(matches!(step, Step::Fight(t) if t.uuid == PLAYER));
        assert_eq!(store.data(key).unwrap().metadata.pose(), POSE_STANDING);
    }

    #[test]
    fn a_sneaking_player_is_not_heard_but_is_sniffed_out() {
        let (mut store, key, mut rng) = warden();
        let (events, _) = run(&mut store, key, &mut rng, false, 1);
        assert!(!events.contains(&MobEvent::Status { key, status: 61 }));
        assert_eq!(sounds(&events, "warden.sniff"), 1);
        assert_eq!(store.data(key).unwrap().metadata.pose(), POSE_SNIFFING);
        // Eight blocks is out of the sniff's reach: it only comes closer.
        let (_, step) = run(&mut store, key, &mut rng, false, 85);
        assert_eq!(mob::state(&store, key).unwrap().anger, 0);
        assert!(matches!(step, Step::Investigate(_)));
    }

    #[test]
    fn a_second_projectile_gives_the_shooter_away() {
        let (mut store, key, mut rng) = warden();
        let landed = Vec3::new(0.5, 64.0, 9.5);
        let hit = |store: &mut EntityStore, rng: &mut Rng| {
            let mind = &mut mob::state_mut(store, key).unwrap().warden;
            assert!(mind.listens());
            mind.heard = Some(Heard {
                at: landed,
                source: None,
                shooter: Some((PLAYER, Some(THERE))),
            });
            run(store, key, rng, false, 1).1
        };
        assert_eq!(hit(&mut store, &mut rng), Step::Investigate(landed));
        run(&mut store, key, &mut rng, false, 40);
        assert_eq!(hit(&mut store, &mut rng), Step::Investigate(THERE));
        // Ten for the first, 35 for the second, less what faded in between.
        assert_eq!(mob::state(&store, key).unwrap().anger, 43);
    }

    #[test]
    fn a_hit_turns_it_on_its_attacker_without_a_roar() {
        let (mut store, key, mut rng) = warden();
        let state = mob::state_mut(&mut store, key).unwrap();
        state.last_killer = Some(PLAYER);
        state.hurt_time = mob::HURT_COOLDOWN - 1;
        let (_, step) = run(&mut store, key, &mut rng, false, 1);
        assert!(matches!(step, Step::Fight(t) if t.uuid == PLAYER));
        let state = mob::state(&store, key).unwrap();
        assert_eq!((state.anger, state.special_cooldown), (100, 200));
    }

    #[test]
    fn it_digs_itself_away_when_nothing_disturbs_it() {
        let (mut store, key, mut rng) = warden();
        let mut events = Vec::new();
        for _ in 0..1301 {
            tick(
                &mut store,
                key,
                Vec3::new(0.5, 64.0, 0.5),
                true,
                &[],
                &mut rng,
                &mut events,
            );
        }
        assert_eq!(sounds(&events, "warden.dig"), 1);
        assert!(store.flags(key).unwrap().has(Flags::REMOVED));
    }
}
