//! Command answers other operators see (vanilla `CommandSourceStack.broadcastToAdmins`):
//! `[Name: Set the time to 1000]` in gray italics, for every online operator but the one who ran
//! the command, and in the log. Also the shape of a command block's `LastOutput`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ferrite_nbt::{Compound, List, Tag};
use ferrite_net::game::{Outbound, OutboundSender};
use ferrite_protocol::packets::play::SystemChat;
use ferrite_protocol::types::PlainText;
use uuid::Uuid;

/// The answers vanilla sends with `sendSuccess(..., false)`: queries, mostly.
const QUIET: [&str; 80] = [
    "commands.attribute.base_value.get.success",
    "commands.attribute.base_value.reset.success",
    "commands.attribute.base_value.set.success",
    "commands.attribute.modifier.add.success",
    "commands.attribute.modifier.remove.success",
    "commands.attribute.modifier.value.get.success",
    "commands.attribute.value.get.success",
    "commands.banlist.entry",
    "commands.banlist.list",
    "commands.banlist.none",
    "commands.bossbar.list.bars.none",
    "commands.bossbar.list.bars.some",
    "commands.datapack.list.available.none",
    "commands.datapack.list.available.success",
    "commands.datapack.list.enabled.none",
    "commands.datapack.list.enabled.success",
    "commands.difficulty.query",
    "commands.execute.conditional.pass",
    "commands.execute.conditional.pass_count",
    "commands.fetchprofile.copy_component",
    "commands.fetchprofile.copy_text",
    "commands.fetchprofile.give_item",
    "commands.fetchprofile.summon_mannequin",
    "commands.forceload.list.multiple",
    "commands.forceload.list.single",
    "commands.forceload.query.success",
    "commands.gamerule.query",
    "commands.help.failed",
    "commands.jfr.started",
    "commands.jfr.stopped",
    "commands.list.players",
    "commands.perf.reportSaved",
    "commands.perf.started",
    "commands.perf.stopped",
    "commands.posteffect.list.empty",
    "commands.posteffect.list.success",
    "commands.random.reset.all.success",
    "commands.random.reset.success",
    "commands.random.sample.success",
    "commands.save.saving",
    "commands.scoreboard.objectives.list.empty",
    "commands.scoreboard.objectives.list.success",
    "commands.scoreboard.players.get.success",
    "commands.scoreboard.players.list.empty",
    "commands.scoreboard.players.list.entity.empty",
    "commands.scoreboard.players.list.entity.entry",
    "commands.scoreboard.players.list.entity.success",
    "commands.scoreboard.players.list.success",
    "commands.seed.success",
    "commands.spectate.success.started",
    "commands.spectate.success.stopped",
    "commands.team.list.members.empty",
    "commands.team.list.members.success",
    "commands.team.list.teams.empty",
    "commands.team.list.teams.success",
    "commands.team.option.prefix.success",
    "commands.team.option.suffix.success",
    "commands.tick.query.percentiles",
    "commands.tick.query.rate.running",
    "commands.tick.query.rate.sprinting",
    "commands.tick.status.lagging",
    "commands.time.query.absolute",
    "commands.time.query.gametime",
    "commands.time.query.timeline",
    "commands.time.query.timeline.repetitions",
    "commands.waypoint.list.empty",
    "commands.waypoint.list.success",
    "commands.waypoint.modify.color",
    "commands.waypoint.modify.color.reset",
    "commands.waypoint.modify.style",
    "commands.whitelist.list",
    "commands.whitelist.none",
    "commands.worldborder.get",
    "commands.data.entity.query",
    "commands.data.entity.get",
    "commands.data.block.query",
    "commands.data.block.get",
    "commands.data.storage.query",
    "commands.data.storage.get",
    "commands.trigger.failed.invalid",
];

/// Whole groups that are quiet: `/locate` and `/experience query` pick their key at run time,
/// `/msg` and friends are chat, not answers.
const QUIET_GROUPS: [&str; 4] = [
    "commands.locate.",
    "commands.experience.query.",
    "commands.message.",
    "commands.raid.",
];

fn is_loud(key: &str) -> bool {
    key.starts_with("commands.")
        && !QUIET.contains(&key)
        && !QUIET_GROUPS.iter().any(|group| key.starts_with(group))
}

/// The online operators of one server and their connections.
#[derive(Debug, Clone, Default)]
pub struct Admins(Arc<Mutex<HashMap<Uuid, OutboundSender>>>);

/// Who ran a command, for `chat.type.admin`.
#[derive(Debug, Clone)]
pub struct Speaker {
    pub name: String,
    /// The player to leave out: it already got the answer itself.
    pub uuid: Option<Uuid>,
    /// The `send_command_feedback` and `log_admin_commands` rules.
    pub show: bool,
    pub log: bool,
}

/// A text component as the NBT clients read.
fn tag_of(text: &PlainText) -> Option<Tag> {
    let mut bytes = Vec::new();
    ferrite_protocol::Encode::encode(text, &mut bytes);
    ferrite_nbt::binary::read_network(&bytes).ok()
}

pub(super) fn text_tag(text: &str) -> Tag {
    let mut tag = Compound::new();
    tag.insert("text".into(), Tag::String(text.into()));
    Tag::Compound(tag)
}

/// Vanilla components carry no `fallback`; ours do, for clients without the key.
fn without_fallback(tag: Tag) -> Tag {
    match tag {
        Tag::Compound(mut compound) => {
            compound.shift_remove("fallback");
            Tag::Compound(
                compound
                    .into_iter()
                    .map(|(key, value)| (key, without_fallback(value)))
                    .collect(),
            )
        }
        Tag::List(List::Compound(list)) => Tag::List(List::Compound(
            list.into_iter()
                .filter_map(|entry| match without_fallback(Tag::Compound(entry)) {
                    Tag::Compound(entry) => Some(entry),
                    _ => None,
                })
                .collect(),
        )),
        other => other,
    }
}

impl Admins {
    /// Replaces the list; the world loop calls this when a player joins, leaves or is (de)opped.
    pub fn set(&self, admins: HashMap<Uuid, OutboundSender>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = admins;
    }

    /// Tells the operators about one answer. Failures and quiet answers are not passed on.
    fn inform(&self, speaker: &Speaker, answer: &Tag) {
        let Tag::Compound(compound) = answer else {
            return;
        };
        let Some(Tag::String(key)) = compound.get("translate") else {
            return;
        };
        if !is_loud(key) || compound.get("color").is_some() {
            return;
        }
        if speaker.show {
            let mut message = Compound::new();
            message.insert("translate".into(), Tag::String("chat.type.admin".into()));
            message.insert("color".into(), Tag::String("gray".into()));
            message.insert("italic".into(), Tag::Byte(1));
            let Tag::Compound(name) = text_tag(&speaker.name) else {
                return;
            };
            message.insert(
                "with".into(),
                Tag::List(List::Compound(vec![name, compound.clone()])),
            );
            let update = ferrite_net::game::packet(&SystemChat {
                content: PlainText::rich(&ferrite_nbt::snbt::format(&Tag::Compound(message))),
                overlay: false,
            });
            let admins = self.0.lock().unwrap_or_else(|e| e.into_inner());
            for (uuid, outbound) in admins.iter() {
                if Some(*uuid) != speaker.uuid {
                    let _ = outbound.send(update.clone());
                }
            }
        }
        if speaker.log
            && let Some(Tag::String(text)) = compound.get("fallback")
        {
            tracing::info!("[{}: {text}]", speaker.name);
        }
    }

    /// [`Self::inform`] for an answer known as its English line.
    pub fn inform_line(&self, speaker: &Speaker, line: &str) {
        if let Some(tag) = tag_of(&super::localize::line(line)) {
            self.inform(speaker, &tag);
        }
    }

    /// A connection that stands in for an operator's own while one of its commands runs: every
    /// packet goes on to the player, and each answer among them to the other operators.
    pub fn listen(&self, own: &OutboundSender, speaker: Speaker) -> OutboundSender {
        let (sender, mut receiver) = OutboundSender::channel(usize::MAX / 2);
        let (admins, own) = (self.clone(), own.clone());
        tokio::spawn(async move {
            while let Some(message) = receiver.recv().await {
                if let Outbound::Packet(bytes) = &message
                    && let Some(answer) = system_chat(bytes)
                {
                    admins.inform(&speaker, &answer);
                }
                let _ = own.send(message);
            }
        });
        sender
    }
}

/// The component of an encoded [`SystemChat`] packet.
fn system_chat(bytes: &[u8]) -> Option<Tag> {
    use ferrite_protocol::{Decode, Packet, VarInt};
    let mut rest = bytes;
    if VarInt::decode(&mut rest).ok()?.0 != SystemChat::ID {
        return None;
    }
    let (tag, _) = ferrite_nbt::binary::read_network_prefix(rest).ok()?;
    Some(tag)
}

/// `BaseCommandBlock.lastOutput`: the time in front of the answer, which is red when it failed
/// (`CommandSourceStack.sendFailure`).
pub fn last_output(line: &str, success: bool, now: &str) -> Tag {
    let answer = tag_of(&super::localize::line(line)).map(without_fallback);
    let answer = match answer {
        Some(Tag::Compound(mut compound)) => {
            compound.shift_remove("color");
            compound
        }
        _ => match text_tag(line) {
            Tag::Compound(compound) => compound,
            _ => Compound::new(),
        },
    };
    let answer = if success {
        answer
    } else {
        let mut red = Compound::new();
        red.insert("text".into(), Tag::String(String::new()));
        red.insert("color".into(), Tag::String("red".into()));
        red.insert("extra".into(), Tag::List(List::Compound(vec![answer])));
        red
    };
    let mut output = Compound::new();
    output.insert("text".into(), Tag::String(format!("[{now}] ")));
    output.insert("extra".into(), Tag::List(List::Compound(vec![answer])));
    Tag::Compound(output)
}

/// `BaseCommandBlock.TIME_FORMAT` (`HH:mm:ss`) of the local time.
pub fn clock() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speaker(uuid: Option<Uuid>) -> Speaker {
        Speaker {
            name: "Steve".into(),
            uuid,
            show: true,
            log: false,
        }
    }

    #[tokio::test]
    async fn an_answer_reaches_the_other_operators_and_the_player_itself() {
        let (own, mut own_rx) = OutboundSender::channel(1 << 20);
        let (other, mut other_rx) = OutboundSender::channel(1 << 20);
        let (me, them) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let admins = Admins::default();
        admins.set(HashMap::from([(me, own.clone()), (them, other)]));
        let listening = admins.listen(&own, speaker(Some(me)));
        let answer = |key: &str| {
            ferrite_net::game::packet(&SystemChat {
                content: PlainText::translatable(key, &["0".into()], None, Some("text")),
                overlay: false,
            })
        };
        listening
            .send(answer("commands.time.set.absolute"))
            .unwrap();
        listening.send(answer("commands.seed.success")).unwrap();
        for _ in 0..2 {
            assert!(matches!(own_rx.recv().await, Some(Outbound::Packet(_))));
        }
        assert!(own_rx.try_recv().is_none(), "no echo to the one who ran it");
        let Some(Outbound::Packet(bytes)) = other_rx.recv().await else {
            panic!("the other operator hears nothing");
        };
        let Some(Tag::Compound(message)) = system_chat(&bytes) else {
            panic!("not a chat component");
        };
        assert_eq!(
            message.get("translate"),
            Some(&Tag::String("chat.type.admin".into()))
        );
        assert_eq!(message.get("italic"), Some(&Tag::Byte(1)));
        let Some(Tag::List(List::Compound(with))) = message.get("with") else {
            panic!("no arguments");
        };
        assert_eq!(with[0].get("text"), Some(&Tag::String("Steve".into())));
        assert_eq!(
            with[1].get("translate"),
            Some(&Tag::String("commands.time.set.absolute".into()))
        );
        assert!(other_rx.try_recv().is_none(), "a query stays private");
    }

    #[test]
    fn a_failed_command_blocks_output_is_red_behind_the_time() {
        let Tag::Compound(output) = last_output("nothing vanilla says", false, "01:02:03") else {
            panic!("not a component");
        };
        assert_eq!(output.get("text"), Some(&Tag::String("[01:02:03] ".into())));
        let Some(Tag::List(List::Compound(extra))) = output.get("extra") else {
            panic!("no answer");
        };
        assert_eq!(extra[0].get("color"), Some(&Tag::String("red".into())));
    }
}
