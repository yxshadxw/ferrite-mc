//! A separate-process PvP workload for bots that joined the same spawn.
use super::Bot;
use ferrite_protocol::{
    Packet, VarInt,
    packets::play::{
        PlayerCombatKill, ServerboundAttack, ServerboundClientCommand, ServerboundClientTickEnd,
    },
};
use std::time::Duration;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep_until};

#[derive(Default)]
pub(super) struct CombatSample {
    pub attacks: u64,
    pub health_drops: u64,
    pub deaths: u64,
}

pub(super) async fn until(bot: &mut Bot, target: i32, deadline: Instant) -> CombatSample {
    let mut actions = interval(Duration::from_millis(500));
    actions.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let timer = sleep_until(deadline);
    tokio::pin!(timer);
    let mut sample = CombatSample::default();
    loop {
        let previous_health = bot.health;
        tokio::select! {
            _ = &mut timer => return sample,
            _ = actions.tick() => {
                bot.send(&ServerboundAttack { entity_id: VarInt(target) }).await;
                bot.send(&ServerboundClientTickEnd).await;
                sample.attacks += 1;
            }
            (id, _) = bot.next_play() => {
                sample.health_drops += u64::from(bot.health < previous_health);
                if id == PlayerCombatKill::ID {
                    bot.send(&ServerboundClientCommand { action: VarInt(0) }).await;
                    sample.deaths += 1;
                }
            }
        }
    }
}
