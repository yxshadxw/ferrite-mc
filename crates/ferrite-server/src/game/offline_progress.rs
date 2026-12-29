//! Lets go of what the server knows of players who left: their advancements, recipes and the
//! last things seen of them. A player who comes back is read from the files again.

use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::commands_more::MoreState;
use super::{advancement_packets, commands_loot, recipe_packets, recipe_unlock, waypoints};

/// How long it is kept after the player left. The threads that send and save progress work on
/// copies, which are long written by then, so they cannot write over what is saved here.
const KEPT: Duration = Duration::from_secs(60);
/// How many players one tick lets go of, as each writes three small files.
const AT_ONCE: usize = 8;

#[derive(Default)]
pub(super) struct Leavers(VecDeque<(Instant, Uuid)>);

impl Leavers {
    pub(super) fn left(&mut self, player: Uuid, now: Instant) {
        self.0.push_back((now, player));
    }

    /// The players to let go of now. One who `is_back` is left alone until they leave again.
    pub(super) fn due(&mut self, now: Instant, is_back: impl Fn(Uuid) -> bool) -> Vec<Uuid> {
        let mut due = Vec::new();
        while due.len() < AT_ONCE
            && let Some(&(left, player)) = self.0.front()
            && now.saturating_duration_since(left) >= KEPT
        {
            self.0.pop_front();
            // Someone who left again since then has a later entry.
            if !is_back(player) && !self.0.iter().any(|(_, later)| *later == player) {
                due.push(player);
            }
        }
        due
    }
}

/// Saves the progress of `player`, who is not online, and forgets it.
pub(super) fn forget(more: &mut MoreState, player: Uuid, dir: &Path) {
    if let Some(done) = more.advancements.remove(&player) {
        advancement_packets::save(dir, &player, &done);
    }
    if let Some(known) = more.recipes.remove(&player) {
        recipe_packets::save(dir, &player, &known);
    }
    if let Some(flags) = more.recipe_settings.remove(&player) {
        recipe_packets::save_settings(dir, &player, &flags);
    }
    recipe_unlock::forget(player);
    commands_loot::HELD_TOOLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&player);
    waypoints::HEAD_HIDDEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&player);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_let_go_of_a_minute_after_leaving_and_is_in_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let (gone, back) = (Uuid::from_u128(0x0ff1), Uuid::from_u128(0x0ff2));
        let mut leavers = Leavers::default();
        leavers.left(gone, start);
        leavers.left(back, start);
        let mut more = MoreState::default();
        for player in [gone, back] {
            (more.advancements).insert(player, ["minecraft:story/root#a".to_owned()].into());
            (more.recipes).insert(player, ["minecraft:stick".to_owned()].into());
            more.recipe_settings.insert(player, [1; 8]);
        }
        let is_back = |player| player == back;
        assert!(leavers.due(start + KEPT / 2, is_back).is_empty());
        assert_eq!(leavers.due(start + KEPT, is_back), [gone]);
        assert!(leavers.due(start + KEPT * 9, is_back).is_empty());
        forget(&mut more, gone, dir.path());
        assert_eq!(more.recipes.keys().collect::<Vec<_>>(), [&back]);
        assert_eq!(more.advancements.len() + more.recipe_settings.len(), 2);
        let done = advancement_packets::load(dir.path(), &gone);
        assert_eq!(done, more.advancements[&back]);
        assert_eq!(recipe_packets::load(dir.path(), &gone), more.recipes[&back]);
        assert_eq!(recipe_packets::load_settings(dir.path(), &gone), [1; 8]);
    }

    #[test]
    fn who_left_twice_waits_from_the_last_time() {
        let start = Instant::now();
        let player = Uuid::from_u128(1);
        let mut leavers = Leavers::default();
        leavers.left(player, start);
        leavers.left(player, start + KEPT / 2);
        assert!(leavers.due(start + KEPT, |_| false).is_empty());
        assert_eq!(leavers.due(start + KEPT * 2, |_| false), [player]);
    }
}
