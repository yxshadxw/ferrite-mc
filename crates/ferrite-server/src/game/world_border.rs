//! Vanilla `WorldBorder`: one border per dimension, resized at once or over time.

use super::Dimension;
use ferrite_protocol::packets::play::{InitializeBorder, SetBorderLerpSize};
use ferrite_protocol::{VarInt, VarLong};

/// `WorldBorder.MAX_SIZE`, a float constant in vanilla.
pub const MAX_SIZE: f64 = 59_999_968.0;
/// `WorldBorder.MAX_CENTER_COORDINATE`.
pub const MAX_CENTER: f64 = 29_999_984.0;

/// `WorldBorder.MovingBorderExtent`: a resize in progress.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moving {
    pub from: f64,
    pub to: f64,
    pub duration: i64,
    /// Ticks left.
    pub left: i64,
}

/// The border of one dimension.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldBorderState {
    pub center_x: f64,
    pub center_z: f64,
    /// The current size, also while it moves.
    pub diameter: f64,
    pub moving: Option<Moving>,
    pub warning_distance: i32,
    /// Warning time in ticks.
    pub warning_time: i32,
    pub damage_per_block: f64,
    pub damage_buffer: f64,
}

impl Default for WorldBorderState {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_z: 0.0,
            diameter: MAX_SIZE,
            moving: None,
            warning_distance: 5,
            warning_time: 300,
            damage_per_block: 0.2,
            damage_buffer: 5.0,
        }
    }
}

impl WorldBorderState {
    /// Resizes at once.
    pub fn set_size(&mut self, size: f64) {
        self.diameter = size;
        self.moving = None;
    }

    /// Resizes from the current size to `to` over `ticks`.
    pub fn lerp_size(&mut self, to: f64, ticks: i64) {
        self.moving = (self.diameter != to && ticks > 0).then_some(Moving {
            from: self.diameter,
            to,
            duration: ticks,
            left: ticks,
        });
        if self.moving.is_none() {
            self.diameter = to;
        }
    }

    pub fn tick(&mut self) {
        let Some(moving) = &mut self.moving else {
            return;
        };
        moving.left -= 1;
        if moving.left <= 0 {
            self.diameter = moving.to;
            self.moving = None;
            return;
        }
        let progress = (moving.duration - moving.left) as f64 / moving.duration as f64;
        self.diameter = moving.from + progress * (moving.to - moving.from);
    }

    pub fn lerp_target(&self) -> f64 {
        self.moving.map_or(self.diameter, |moving| moving.to)
    }

    /// Ticks until the border stops moving.
    pub fn lerp_time(&self) -> i64 {
        self.moving.map_or(0, |moving| moving.left)
    }

    /// `[min x, min z, max x, max z]`.
    fn bounds(&self) -> [f64; 4] {
        let half = self.diameter / 2.0;
        [
            self.center_x - half,
            self.center_z - half,
            self.center_x + half,
            self.center_z + half,
        ]
        .map(|edge| edge.clamp(-MAX_CENTER, MAX_CENTER))
    }

    pub fn contains(&self, x: f64, z: f64) -> bool {
        let [min_x, min_z, max_x, max_z] = self.bounds();
        x >= min_x && x < max_x && z >= min_z && z < max_z
    }

    /// `WorldBorder.isWithinBounds(BlockPos)`: by the block's low corner.
    pub fn holds_block(&self, x: i32, z: i32) -> bool {
        self.contains(f64::from(x), f64::from(z))
    }

    /// `WorldBorder.clampToBounds`, keeping `margin` blocks clear of each side where it can.
    pub fn clamp(&self, x: f64, z: f64, margin: f64) -> [f64; 2] {
        let [min_x, min_z, max_x, max_z] = self.bounds();
        let within = |at: f64, low: f64, high: f64| {
            let high = high - 1.0e-5 - margin;
            at.clamp((low + margin).min(high), high)
        };
        [within(x, min_x, max_x), within(z, min_z, max_z)]
    }

    /// `WorldBorder.getDistanceToBorder`: negative outside.
    pub fn distance(&self, x: f64, z: f64) -> f64 {
        let [min_x, min_z, max_x, max_z] = self.bounds();
        (x - min_x).min(max_x - x).min(z - min_z).min(max_z - z)
    }

    /// The hit `LivingEntity.baseTick` gives a player this tick, whose box reaches `half_width`
    /// around its position.
    pub fn damage(&self, x: f64, z: f64, half_width: f64) -> Option<f32> {
        const EDGE: f64 = 1.0e-5_f32 as f64;
        if self.contains(x - half_width, z - half_width)
            && self.contains(x + half_width - EDGE, z + half_width - EDGE)
        {
            return None;
        }
        let distance = self.distance(x, z) + self.damage_buffer;
        (distance < 0.0 && self.damage_per_block > 0.0)
            .then(|| (-distance * self.damage_per_block).floor().max(1.0) as f32)
    }

    /// The border as a client entering the dimension needs it.
    pub fn initialize(&self) -> InitializeBorder {
        InitializeBorder {
            x: self.center_x,
            z: self.center_z,
            old_diameter: self.diameter,
            new_diameter: self.lerp_target(),
            speed: VarLong(self.lerp_time()),
            portal_teleport_boundary: VarInt(MAX_CENTER as i32),
            warning_blocks: VarInt(self.warning_distance),
            warning_time: VarInt(self.warning_time),
        }
    }

    pub fn lerp_packet(&self) -> SetBorderLerpSize {
        SetBorderLerpSize {
            old_diameter: self.diameter,
            new_diameter: self.lerp_target(),
            speed: VarLong(self.lerp_time()),
        }
    }
}

/// The borders of the dimensions.
#[derive(Debug, Clone, PartialEq)]
pub struct Borders(Vec<WorldBorderState>);

impl Default for Borders {
    fn default() -> Self {
        Self(
            Dimension::installed()
                .map(|_| WorldBorderState::default())
                .collect(),
        )
    }
}

impl Borders {
    pub fn of(&self, dimension: Dimension) -> &WorldBorderState {
        &self.0[dimension.index()]
    }

    pub fn of_mut(&mut self, dimension: Dimension) -> &mut WorldBorderState {
        &mut self.0[dimension.index()]
    }

    pub fn tick(&mut self) {
        self.0.iter_mut().for_each(WorldBorderState::tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_inside_by_their_low_corner_and_exits_are_clamped() {
        let border = WorldBorderState {
            diameter: 32.0,
            ..WorldBorderState::default()
        };
        assert!(border.holds_block(-16, 15));
        assert!(!border.holds_block(16, 0));
        assert!(!border.holds_block(0, -17));
        let [x, z] = border.clamp(100.0, -100.0, 0.0);
        assert_eq!((x.floor(), z.floor()), (15.0, -16.0));
        let [x, _] = border.clamp(100.0, 0.0, 2.0);
        assert_eq!(x.floor(), 13.0);
    }

    #[test]
    fn a_timed_resize_moves_every_tick_and_reports_the_ticks_left() {
        let mut border = WorldBorderState::default();
        border.set_size(100.0);
        border.lerp_size(200.0, 4);
        assert_eq!(border.lerp_packet().speed.0, 4);
        border.tick();
        assert_eq!(border.diameter, 125.0);
        let packet = border.initialize();
        assert_eq!(
            (packet.old_diameter, packet.new_diameter, packet.speed.0),
            (125.0, 200.0, 3)
        );
        (0..3).for_each(|_| border.tick());
        assert_eq!((border.diameter, border.moving), (200.0, None));
    }

    #[test]
    fn players_past_the_buffer_are_hurt() {
        let mut border = WorldBorderState::default();
        border.set_size(10.0);
        assert_eq!(border.damage(0.0, 0.0, 0.3), None);
        assert_eq!(border.damage(9.0, 0.0, 0.3), None, "inside the buffer");
        assert_eq!(border.damage(11.0, 0.0, 0.3), Some(1.0));
        assert_eq!(border.damage(30.0, 0.0, 0.3), Some(4.0));
    }
}
