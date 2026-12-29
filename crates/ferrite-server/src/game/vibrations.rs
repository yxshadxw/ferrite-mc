//! What a listener makes of game events (vanilla 26.3 `VibrationSystem`): it picks one of those
//! it hears in a tick, which then takes a tick per block to arrive.

use ferrite_entity::game_event::{Event, Posted};
use ferrite_math::Vec3;
use ferrite_nbt::{Compound, List, Tag};
use uuid::Uuid;

/// A vibration on its way (`VibrationInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct Vibration {
    pub event: Event,
    pub distance: f32,
    pub at: Vec3,
    pub source: Option<Uuid>,
    pub projectile_owner: Option<Uuid>,
}

/// `VibrationSystem.Data` with its `VibrationSelector`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hearing {
    pub current: Option<Vibration>,
    /// The best vibration of the tick in which it was heard.
    candidate: Option<(Vibration, i64)>,
    pub delay: i32,
}

/// What [`Hearing::tick`] asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    Nothing,
    /// A vibration set out: its particle flies for this many ticks. It may have arrived at once.
    Chosen {
        at: Vec3,
        ticks: i32,
        arrived: bool,
    },
    /// It is here; [`Hearing::receive`] takes it.
    Arrived,
}

impl Progress {
    pub fn arrives(&self) -> bool {
        matches!(self, Self::Arrived | Self::Chosen { arrived: true, .. })
    }
}

impl Hearing {
    pub fn is_idle(&self) -> bool {
        self.current.is_none() && self.candidate.is_none()
    }

    /// `VibrationSelector.addCandidate`: the closest of a tick wins, then the higher frequency.
    pub fn hear(&mut self, vibration: Vibration, now: i64) {
        let better = match &self.candidate {
            None => true,
            Some((_, tick)) if *tick != now => false,
            Some((best, _)) => {
                vibration.distance < best.distance
                    || vibration.distance == best.distance
                        && vibration.event.frequency() > best.event.frequency()
            }
        };
        if better {
            self.candidate = Some((vibration, now));
        }
    }

    /// `VibrationSystem.Ticker.tick`.
    pub fn tick(&mut self, now: i64) -> Progress {
        let mut chosen = None;
        if self.current.is_none()
            && let Some((vibration, _)) = self.candidate.take_if(|(_, tick)| *tick < now)
        {
            self.delay = vibration.distance.floor() as i32;
            chosen = Some((vibration.at, self.delay));
            self.current = Some(vibration);
        }
        if self.current.is_none() {
            return Progress::Nothing;
        }
        self.delay = (self.delay - 1).max(0);
        let arrived = self.delay == 0;
        match chosen {
            Some((at, ticks)) => Progress::Chosen { at, ticks, arrived },
            None if arrived => Progress::Arrived,
            None => Progress::Nothing,
        }
    }

    pub fn receive(&mut self) -> Option<Vibration> {
        self.current.take()
    }

    /// `VibrationSystem.Data.CODEC`.
    pub fn to_nbt(&self) -> Compound {
        let mut selector = Compound::new();
        if let Some((vibration, _)) = &self.candidate {
            selector.insert("event".into(), Tag::Compound(vibration.to_nbt()));
        }
        let tick = self.candidate.as_ref().map_or(-1, |(_, tick)| *tick);
        selector.insert("tick".into(), Tag::Long(tick));
        let mut nbt = Compound::new();
        if let Some(vibration) = &self.current {
            nbt.insert("event".into(), Tag::Compound(vibration.to_nbt()));
        }
        nbt.insert("selector".into(), Tag::Compound(selector));
        nbt.insert("event_delay".into(), Tag::Int(self.delay));
        nbt
    }

    pub fn from_nbt(nbt: &Compound) -> Self {
        let event = |nbt: &Compound| match nbt.get("event") {
            Some(Tag::Compound(event)) => Vibration::from_nbt(event),
            _ => None,
        };
        let candidate = match nbt.get("selector") {
            Some(Tag::Compound(selector)) => {
                let tick = match selector.get("tick") {
                    Some(Tag::Long(tick)) => *tick,
                    _ => -1,
                };
                event(selector).map(|vibration| (vibration, tick))
            }
            _ => None,
        };
        Self {
            current: event(nbt),
            candidate,
            delay: match nbt.get("event_delay") {
                Some(Tag::Int(delay)) => (*delay).max(0),
                _ => 0,
            },
        }
    }
}

/// `UUIDUtil.CODEC`.
fn uuid_tag(uuid: Uuid) -> Tag {
    let bits = uuid.as_u128();
    Tag::IntArray((0..4).map(|i| (bits >> (96 - 32 * i)) as i32).collect())
}

fn read_uuid(tag: Option<&Tag>) -> Option<Uuid> {
    let Some(Tag::IntArray(parts)) = tag else {
        return None;
    };
    let parts = <[i32; 4]>::try_from(&parts[..]).ok()?;
    let bits = (parts.iter()).fold(0u128, |bits, part| bits << 32 | u128::from(*part as u32));
    Some(Uuid::from_u128(bits))
}

impl Vibration {
    fn to_nbt(&self) -> Compound {
        let mut nbt = Compound::new();
        nbt.insert("game_event".into(), Tag::String(self.event.name().into()));
        nbt.insert("distance".into(), Tag::Float(self.distance));
        let at = vec![self.at.x, self.at.y, self.at.z];
        nbt.insert("pos".into(), Tag::List(List::Double(at)));
        if let Some(source) = self.source {
            nbt.insert("source".into(), uuid_tag(source));
        }
        if let Some(owner) = self.projectile_owner {
            nbt.insert("projectile_owner".into(), uuid_tag(owner));
        }
        nbt
    }

    fn from_nbt(nbt: &Compound) -> Option<Self> {
        let Some(Tag::String(name)) = nbt.get("game_event") else {
            return None;
        };
        let Some(Tag::Float(distance)) = nbt.get("distance") else {
            return None;
        };
        let Some(Tag::List(List::Double(at))) = nbt.get("pos") else {
            return None;
        };
        let &[x, y, z] = &at[..] else {
            return None;
        };
        Some(Self {
            event: Event::by_name(name)?,
            distance: *distance,
            at: Vec3::new(x, y, z),
            source: read_uuid(nbt.get("source")),
            projectile_owner: read_uuid(nbt.get("projectile_owner")),
        })
    }
}

/// `VibrationSystem.User.isValidVibration`, but for what a listener itself asks for. The flag
/// tells whether it was only ignored because its source moves carefully.
pub fn audible(tag: &'static str, posted: &Posted) -> Result<(), bool> {
    let name = posted.event.name();
    let listed = |tag| ferrite_data::tags::contains("game_event", tag, name);
    if !listed(tag) {
        return Err(false);
    }
    if let Some(source) = posted.source {
        if source.careful && listed("minecraft:ignore_vibrations_sneaking") {
            return Err(true);
        }
        if source.muffled {
            return Err(false);
        }
    }
    match posted.state {
        Some(state) if tagged(state, "minecraft:dampens_vibrations") => Err(false),
        _ => Ok(()),
    }
}

fn tagged(state: u16, tag: &str) -> bool {
    ferrite_data::blocks::state(state)
        .is_some_and(|(name, _)| ferrite_data::tags::contains("block", tag, name))
}

/// `VibrationSystem.Listener.isOccluded`: wool on every line between the two blocks.
pub fn occluded(block: impl Fn([i32; 3]) -> Option<u16>, origin: Vec3, target: Vec3) -> bool {
    let center = |at: Vec3| [at.x, at.y, at.z].map(|axis| axis.floor() + 0.5);
    let (from, to) = (center(origin), center(target));
    let nudge = f64::from(1.0e-5f32);
    (0..6).all(|side| {
        let mut from = from;
        from[side / 2] += if side % 2 == 0 { -nudge } else { nudge };
        line(from, to, |at| {
            block(at).is_some_and(|state| tagged(state, "minecraft:occludes_vibration_signals"))
        })
    })
}

/// `BlockGetter.traverseBlocks`: whether a block on the line from `from` to `to` is a `hit`.
fn line(from: [f64; 3], to: [f64; 3], hit: impl Fn([i32; 3]) -> bool) -> bool {
    const OVER: f64 = -1.0e-7;
    let start: [f64; 3] = std::array::from_fn(|i| from[i] + OVER * (to[i] - from[i]));
    let end: [f64; 3] = std::array::from_fn(|i| to[i] + OVER * (from[i] - to[i]));
    let mut at = start.map(|axis| axis.floor() as i32);
    if hit(at) {
        return true;
    }
    let step: [i32; 3] = std::array::from_fn(|i| match end[i] - start[i] {
        d if d > 0.0 => 1,
        d if d < 0.0 => -1,
        _ => 0,
    });
    let delta: [f64; 3] = std::array::from_fn(|i| match step[i] {
        0 => f64::MAX,
        sign => f64::from(sign) / (end[i] - start[i]),
    });
    let mut next: [f64; 3] = std::array::from_fn(|i| {
        let part = start[i] - start[i].floor();
        delta[i] * if step[i] > 0 { 1.0 - part } else { part }
    });
    while next.iter().any(|t| *t <= 1.0) {
        let axis = if next[0] < next[1] {
            if next[0] < next[2] { 0 } else { 2 }
        } else if next[1] < next[2] {
            1
        } else {
            2
        };
        at[axis] += step[axis];
        next[axis] += delta[axis];
        if hit(at) {
            return true;
        }
    }
    false
}

/// `VibrationSystem.getRedstoneStrengthForDistance`.
pub fn strength(distance: f32, radius: i32) -> u8 {
    let scale = 15.0 / f64::from(radius);
    (15 - (scale * f64::from(distance)).floor() as i32).clamp(1, 15) as u8
}

/// `VibrationSystem.Listener.distanceBetweenInBlocks`.
pub fn blocks_between(a: [i32; 3], b: [i32; 3]) -> f32 {
    let squared: f64 = (0..3).map(|i| f64::from(a[i] - b[i]).powi(2)).sum();
    squared.sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_entity::game_event::Source;

    fn vibration(event: Event, distance: f32) -> Vibration {
        Vibration {
            event,
            distance,
            at: Vec3::new(1.5, 2.0, -3.25),
            source: Some(Uuid::from_u128(0x1234_5678_9abc_def0_1122_3344_5566_7788)),
            projectile_owner: None,
        }
    }

    #[test]
    fn the_closest_vibration_of_a_tick_wins_and_takes_a_tick_per_block() {
        let mut ear = Hearing::default();
        ear.hear(vibration(Event::Step, 5.0), 10);
        ear.hear(vibration(Event::Explode, 5.5), 10);
        ear.hear(vibration(Event::BlockPlace, 5.0), 10);
        ear.hear(vibration(Event::Eat, 5.0), 10);
        // A later tick changes nothing any more.
        ear.hear(vibration(Event::EntityDie, 1.0), 11);
        assert_eq!(ear.tick(10), Progress::Nothing);
        let started = ear.tick(11);
        assert!(matches!(
            started,
            Progress::Chosen {
                ticks: 5,
                arrived: false,
                ..
            }
        ));
        for now in 12..15 {
            assert_eq!(ear.tick(now), Progress::Nothing);
        }
        assert_eq!(ear.tick(15), Progress::Arrived);
        assert_eq!(ear.receive().unwrap().event, Event::BlockPlace);
        assert!(ear.is_idle());
    }

    #[test]
    fn hearing_survives_a_save() {
        let mut ear = Hearing::default();
        assert_eq!(Hearing::from_nbt(&ear.to_nbt()), ear);
        ear.hear(vibration(Event::Resonate(7), 6.5), 99);
        assert_eq!(Hearing::from_nbt(&ear.to_nbt()), ear);
        ear.tick(100);
        ear.current.as_mut().unwrap().projectile_owner = Some(Uuid::from_u128(u128::MAX - 5));
        assert_eq!(Hearing::from_nbt(&ear.to_nbt()), ear);
    }

    #[test]
    fn wool_on_every_line_hides_a_vibration() {
        let wool = ferrite_data::blocks::default_state("white_wool").unwrap();
        let (from, to) = (Vec3::new(0.2, 0.0, 0.9), Vec3::new(4.5, 0.5, 0.5));
        let beside = |pos: [i32; 3]| (pos == [2, 0, 0]).then_some(wool);
        assert!(occluded(beside, from, to));
        assert!(!occluded(|_| None, from, to));
        // Diagonally, one line passes a single block of wool.
        let to = Vec3::new(4.5, 4.5, 0.5);
        assert!(occluded(
            |pos: [i32; 3]| (pos == [2, 2, 0]).then_some(wool),
            from,
            to
        ));
        assert!(!occluded(
            |pos: [i32; 3]| (pos == [2, 1, 0]).then_some(wool),
            from,
            to
        ));
    }

    #[test]
    fn careful_steps_and_wool_are_not_heard() {
        let wool = ferrite_data::blocks::default_state("white_wool");
        let mut source = Source::new(Uuid::nil());
        let posted = |event, source, state| Posted {
            event,
            at: Vec3::new(0.0, 0.0, 0.0),
            source: Some(source),
            state,
        };
        let sensor = "minecraft:vibrations";
        assert_eq!(audible(sensor, &posted(Event::Step, source, None)), Ok(()));
        assert_eq!(
            audible(sensor, &posted(Event::Step, source, wool)),
            Err(false)
        );
        assert_eq!(
            audible(sensor, &posted(Event::Shriek, source, None)),
            Err(false)
        );
        source.careful = true;
        assert_eq!(
            audible(sensor, &posted(Event::Step, source, None)),
            Err(true)
        );
        assert_eq!(audible(sensor, &posted(Event::Eat, source, None)), Ok(()));
    }

    #[test]
    fn a_signal_fades_with_the_distance() {
        assert_eq!(strength(0.0, 8), 15);
        assert_eq!(strength(1.0, 8), 14);
        assert_eq!(strength(8.0, 8), 1);
        assert_eq!(strength(8.0, 16), 8);
    }
}
