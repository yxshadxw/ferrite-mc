//! What touches in a region pushes each other, and vehicles take in what they run into.

use super::super::ride;
use super::*;
use ferrite_entity::push::{self, Person, Riders};
use ferrite_math::Vec3;

/// The riders and players of the region for one entity phase.
pub(super) struct Crowd {
    people: Vec<Person>,
    /// The players that ride something, with where they want to go.
    drivers: Vec<(Uuid, Vec3)>,
}

impl Riders for Crowd {
    fn crew(&self, vehicle: Uuid) -> usize {
        ride::passengers_of(vehicle).len()
    }

    fn vehicle_of(&self, rider: Uuid) -> Option<Uuid> {
        ride::vehicle_of(rider)
    }

    fn steered(&self, vehicle: Uuid) -> bool {
        (ride::passengers_of(vehicle).first())
            .is_some_and(|first| self.drivers.iter().any(|(uuid, _)| uuid == first))
    }

    fn intent(&self, vehicle: Uuid) -> Vec3 {
        (ride::passengers_of(vehicle).first())
            .and_then(|first| self.drivers.iter().find(|(uuid, _)| uuid == first))
            .map_or(Vec3::ZERO, |(_, intent)| *intent)
    }

    fn board(&self, rider: Uuid, vehicle: Uuid, kind: &str) -> bool {
        ride::mount_in(rider, vehicle, false, Some(kind)).is_ok()
    }

    fn people(&self) -> &[Person] {
        &self.people
    }
}

/// `ServerPlayer.getLastClientMoveIntent`: the movement keys, turned to where the player looks.
fn intent(input: u8, yaw: f32) -> Vec3 {
    let axis = |plus: u8, minus: u8| match (input & plus != 0, input & minus != 0) {
        (true, false) => 1.0,
        (false, true) => -1.0,
        _ => 0.0,
    };
    let (side, ahead): (f64, f64) = (axis(4, 8), axis(1, 2));
    let length = side.hypot(ahead).max(1.0);
    let (side, ahead) = (side / length, ahead / length);
    let (sin, cos) = f64::from(yaw.to_radians()).sin_cos();
    Vec3::new(side * cos - ahead * sin, 0.0, ahead * cos + side * sin)
}

impl Region {
    pub(super) fn crowd(&self) -> Crowd {
        let people = self.players.values().filter_map(|p| {
            Some(Person {
                uuid: p.uuid,
                pos: Vec3::new(p.pos[0], p.pos[1], p.pos[2]),
                bounds: building_body(p)?,
            })
        });
        let drivers = self
            .players
            .values()
            .filter(|p| ride::vehicle_of(p.uuid).is_some())
            .map(|p| (p.uuid, intent(p.input, p.yaw)));
        Crowd {
            people: people.collect(),
            drivers: drivers.collect(),
        }
    }

    /// `LivingEntity.pushEntities` of the players and mobs, at the end of their ticks.
    pub(super) fn push_crowd(&mut self, limit: i32) {
        if self.entities.is_empty() {
            return;
        }
        let crowd = self.crowd();
        for &person in crowd.people() {
            push::person_pushes(&mut self.entities, person, &crowd);
        }
        let limit = usize::try_from(limit).unwrap_or(0);
        let crammed = push::mobs_push(&mut self.entities, limit, &mut self.rng, &crowd);
        for key in crammed {
            mob::hurt_with(&mut self.entities, key, 6.0, None, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_turn_with_the_player() {
        let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-6;
        assert!(near(intent(1, 0.0), Vec3::new(0.0, 0.0, 1.0)));
        assert!(near(intent(1, 90.0), Vec3::new(-1.0, 0.0, 0.0)));
        assert!(near(intent(4, 0.0), Vec3::new(1.0, 0.0, 0.0)));
        assert!(near(intent(3, 0.0), Vec3::ZERO));
        assert!((intent(1 | 8, 0.0).length() - 1.0).abs() < 1e-6);
    }
}
