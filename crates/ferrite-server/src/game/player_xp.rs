//! A player's experience bar, as `Player` and `ServerPlayer` keep it: the level, how full the
//! bar is and the points ever gained are three values of their own.

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Experience {
    pub level: i32,
    pub progress: f32,
    pub total: i32,
}

impl Experience {
    /// `Player.getXpNeededForNextLevel`.
    pub fn needed(&self) -> i32 {
        match self.level {
            30.. => 112 + (self.level - 30) * 9,
            15..30 => 37 + (self.level - 15) * 5,
            level => 7 + level * 2,
        }
    }

    fn share(&self, points: f32) -> f32 {
        points / self.needed() as f32
    }

    /// The points in the bar.
    pub fn points(&self) -> i32 {
        (self.progress * self.needed() as f32).floor() as i32
    }

    /// `Player.giveExperiencePoints`.
    pub fn give_points(&mut self, points: i32) {
        self.progress += self.share(points as f32);
        self.total = self.total.saturating_add(points).max(0);
        while self.progress < 0.0 {
            let left = self.progress * self.needed() as f32;
            let empty = self.level == 0;
            self.give_levels(-1);
            self.progress = if empty { 0.0 } else { 1.0 + self.share(left) };
        }
        while self.progress >= 1.0 {
            let over = (self.progress - 1.0) * self.needed() as f32;
            self.give_levels(1);
            self.progress = self.share(over);
        }
    }

    /// `Player.giveExperienceLevels`: the bar stays as full as it was.
    pub fn give_levels(&mut self, levels: i32) {
        self.level = self.level.saturating_add(levels);
        if self.level < 0 {
            *self = Self::default();
        }
    }

    /// `ServerPlayer.setExperiencePoints`: fills the bar without changing the level. `false` when
    /// the bar cannot hold so many.
    pub fn set_points(&mut self, points: i32) -> bool {
        let needed = self.needed();
        if points >= needed {
            return false;
        }
        let limit = needed as f32;
        self.progress = (points as f32 / limit).clamp(0.0, (limit - 1.0) / limit);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_points_change_like_in_vanilla() {
        let mut xp = Experience::default();
        xp.give_points(7);
        assert_eq!((xp.level, xp.points(), xp.total), (1, 0, 7));
        xp.give_points(5);
        assert_eq!((xp.level, xp.points()), (1, 5));
        // Levels leave the bar and the total alone.
        xp.give_levels(3);
        assert_eq!((xp.level, xp.total), (4, 12));
        assert_eq!(xp.progress, 5.0 / 9.0);
        assert!(!xp.set_points(15));
        assert!(xp.set_points(14));
        assert_eq!((xp.level, xp.points()), (4, 14));
        xp.give_points(-20);
        assert_eq!((xp.level, xp.total), (3, 0));
        xp.give_levels(-9);
        assert_eq!(xp, Experience::default());
        xp.give_points(-3);
        assert_eq!(xp, Experience::default());
        // 1395 points make 30 levels.
        xp.give_points(1395);
        assert!(xp.level == 30 || (xp.level == 29 && xp.progress > 0.999));
    }
}
