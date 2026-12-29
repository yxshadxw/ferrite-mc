//! `/op`, `/deop`, `/whitelist`, `/ban`, `/ban-ip`, `/pardon`, `/pardon-ip`, `/banlist` and
//! `/kick`: the lists change while the command runs, so its result says what happened.

use super::commands::{
    Action, Feedback, Source, failure, offline_uuid, parse_ip, resolved_targets, send,
};
use super::{names, text_components};
use ferrite_admin::AdminLists;
use ferrite_command::arguments::EntityTarget;
use ferrite_command::{
    ArgumentType, CommandContext, CommandDispatcher, CommandError, NodeBuilder, argument, literal,
};
use ferrite_protocol::types::PlainText;
use std::sync::Arc;
use uuid::Uuid;

type Answer = Result<i32, CommandError>;
type Profile = (Uuid, String);

/// The reason of a ban without one (`BanListEntry.getReasonMessage`).
const BAN_REASON: (&str, &str) = (
    "multiplayer.disconnect.banned.reason.default",
    "Banned by an operator.",
);

fn lists(source: &Source) -> Result<Arc<AdminLists>, CommandError> {
    (source.admin.clone())
        .ok_or_else(|| CommandError::failed("Administration lists are unavailable"))
}

fn save(lists: &AdminLists) {
    if let Err(error) = lists.flush() {
        tracing::error!(%error, "failed to save admin lists");
    }
}

/// `GameProfileArgument.getGameProfiles`: whoever is online or known by name or UUID, and an
/// offline profile for a name nobody has used yet.
fn profiles(ctx: &CommandContext<Source>) -> Result<Vec<Profile>, CommandError> {
    let source = ctx.source();
    let target = super::commands::entity(ctx, "targets")?;
    let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    let cache = source.admin.as_ref().map(|admin| &admin.usercache);
    let raw = match &target {
        EntityTarget::Selector { .. } => {
            let found =
                super::selectors::resolve_selection(&state, &target, source.uuid, source.origin)
                    .map_err(super::commands::players_only)?;
            return Ok(found
                .into_iter()
                .filter(|entity| entity.player)
                .map(|entity| (entity.uuid, entity.name))
                .collect());
        }
        EntityTarget::Name(raw) | EntityTarget::Uuid(raw) => raw,
    };
    if let Ok(uuid) = Uuid::parse_str(raw) {
        let online = state.players.iter().find(|player| player.uuid == uuid);
        let name = (online.map(|player| player.name.clone()))
            .or_else(|| cache.and_then(|cache| cache.name_for(uuid)))
            .unwrap_or_else(|| uuid.to_string());
        return Ok(vec![(uuid, name)]);
    }
    let mut online = state.players.iter();
    if let Some(player) = online.find(|player| player.name.eq_ignore_ascii_case(raw)) {
        return Ok(vec![(player.uuid, player.name.clone())]);
    }
    let uuid = (cache.and_then(|cache| cache.uuid_for(raw))).unwrap_or_else(|| offline_uuid(raw));
    let name = cache.and_then(|cache| cache.name_for(uuid));
    Ok(vec![(uuid, name.unwrap_or_else(|| raw.clone()))])
}

/// Tells about every profile `change` did something to; the result is how many those were.
fn each_profile(
    ctx: &CommandContext<Source>,
    [success, failed]: [&'static str; 2],
    change: impl Fn(&AdminLists, &Profile) -> Result<bool, CommandError>,
    args: impl Fn(&Profile) -> Vec<String>,
) -> Answer {
    let lists = lists(ctx.source())?;
    let mut count = 0;
    for profile in profiles(ctx)? {
        if change(&lists, &profile)? {
            count += 1;
            let line = Feedback::new(success, args(&profile));
            send(ctx.source(), Action::Feedback(line))?;
        }
    }
    if count == 0 {
        return Err(failure(failed, vec![]));
    }
    save(&lists);
    Ok(count)
}

fn permission(source: &Source, player: Uuid, level: u8) -> Answer {
    send(source, Action::SetPermission { player, level })
}

fn disconnect(source: &Source, player: Uuid, reason: PlainText, cause: &'static str) -> Answer {
    let reason = reason.0;
    let leave = Action::Disconnect {
        player,
        reason,
        cause,
    };
    send(source, leave)
}

fn translated(key: &str, english: &str) -> PlainText {
    PlainText::translatable(key, &[], None, Some(english))
}

/// The `reason` argument as it is shown and as the lists keep it.
fn reason(
    ctx: &CommandContext<Source>,
    (key, english): (&str, &str),
) -> Result<(String, String), CommandError> {
    match ctx.string("reason") {
        Some(raw) => {
            let shown = text_components::message(ctx.source(), raw)?;
            let plain = names::plain(&shown);
            Ok((shown, plain))
        }
        None => Ok((translated(key, english).0, english.to_owned())),
    }
}

fn op(ctx: &CommandContext<Source>) -> Answer {
    each_profile(
        ctx,
        ["commands.op.success", "commands.op.failed"],
        |lists, (uuid, name)| {
            let new = lists.ops.level_of(*uuid).is_none();
            if new {
                lists.ops.add_op(*uuid, name, 4, false);
                permission(ctx.source(), *uuid, 4)?;
            }
            Ok(new)
        },
        |(_, name)| vec![name.clone()],
    )
}

fn deop(ctx: &CommandContext<Source>) -> Answer {
    let count = each_profile(
        ctx,
        ["commands.deop.success", "commands.deop.failed"],
        |lists, (uuid, _)| {
            let gone = lists.ops.remove_op(*uuid);
            if gone {
                permission(ctx.source(), *uuid, 0)?;
            }
            Ok(gone)
        },
        |(_, name)| vec![name.clone()],
    )?;
    kick_unlisted(ctx.source())?;
    Ok(count)
}

/// `MinecraftServer.kickUnlistedPlayers`.
fn kick_unlisted(source: &Source) -> Result<(), CommandError> {
    let Some(lists) = &source.admin else {
        return Ok(());
    };
    let unlisted: Vec<Uuid> = {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        if !(state.whitelist && state.enforce_whitelist) {
            return Ok(());
        }
        (state.players.iter().map(|player| player.uuid))
            .filter(|uuid| !lists.whitelist.contains(*uuid))
            .collect()
    };
    for player in unlisted {
        let reason = translated(
            "multiplayer.disconnect.not_whitelisted",
            "You are not white-listed on this server!",
        );
        disconnect(source, player, reason, "WHITELIST")?;
    }
    Ok(())
}

fn whitelist_add(ctx: &CommandContext<Source>) -> Answer {
    each_profile(
        ctx,
        [
            "commands.whitelist.add.success",
            "commands.whitelist.add.failed",
        ],
        |lists, (uuid, name)| {
            let new = !lists.whitelist.contains(*uuid);
            if new {
                lists.whitelist.add(*uuid, name);
            }
            Ok(new)
        },
        |(_, name)| vec![name.clone()],
    )
}

fn whitelist_remove(ctx: &CommandContext<Source>) -> Answer {
    let count = each_profile(
        ctx,
        [
            "commands.whitelist.remove.success",
            "commands.whitelist.remove.failed",
        ],
        // A name listed under another UUID, as after a change of the online mode.
        |lists, (uuid, name)| Ok(lists.whitelist.remove(*uuid) || lists.whitelist.remove_name(name)),
        |(_, name)| vec![name.clone()],
    )?;
    kick_unlisted(ctx.source())?;
    Ok(count)
}

fn told(source: &Source, key: &'static str, args: Vec<String>, result: usize) -> Answer {
    send(source, Action::Feedback(Feedback::new(key, args)))?;
    Ok(i32::try_from(result).unwrap_or(i32::MAX))
}

fn whitelist_list(ctx: &CommandContext<Source>) -> Answer {
    let names = lists(ctx.source())?.whitelist.names();
    if names.is_empty() {
        return told(ctx.source(), "commands.whitelist.none", vec![], 0);
    }
    let args = vec![names.len().to_string(), names.join(", ")];
    told(ctx.source(), "commands.whitelist.list", args, names.len())
}

fn whitelist_switch(ctx: &CommandContext<Source>, on: bool) -> Answer {
    let source = ctx.source();
    let was = {
        let mut state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut state.whitelist, on)
    };
    let [success, failed] = match on {
        true => ["commands.whitelist.enabled", "commands.whitelist.alreadyOn"],
        false => [
            "commands.whitelist.disabled",
            "commands.whitelist.alreadyOff",
        ],
    };
    if was == on {
        return Err(failure(failed, vec![]));
    }
    told(source, success, vec![], 1)?;
    kick_unlisted(source)?;
    Ok(1)
}

fn ban(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let (shown, plain) = reason(ctx, BAN_REASON)?;
    let online = |uuid: Uuid| {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        state.players.iter().any(|player| player.uuid == uuid)
    };
    each_profile(
        ctx,
        ["commands.ban.success", "commands.ban.failed"],
        |lists, (uuid, name)| {
            let new = !lists.bans.is_banned(*uuid);
            if new {
                (lists.bans).ban(*uuid, name, &plain, &source.sender_name(), None);
                if online(*uuid) {
                    let reason = translated(
                        "multiplayer.disconnect.banned",
                        "You are banned from this server",
                    );
                    disconnect(source, *uuid, reason, "BANNED")?;
                }
            }
            Ok(new)
        },
        |(_, name)| vec![name.clone(), shown.clone()],
    )
}

fn pardon(ctx: &CommandContext<Source>) -> Answer {
    each_profile(
        ctx,
        ["commands.pardon.success", "commands.pardon.failed"],
        |lists, (uuid, name)| {
            let bans = lists.bans.player_bans();
            let known = bans.iter().find(|ban| ban.uuid == *uuid);
            let known =
                known.or_else(|| bans.iter().find(|ban| ban.name.eq_ignore_ascii_case(name)));
            Ok(known.is_some_and(|ban| lists.bans.unban(ban.uuid)))
        },
        |(_, name)| vec![name.clone()],
    )
}

fn ban_ip(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let lists = lists(source)?;
    let target = ctx.string("target").unwrap_or_default();
    let (shown, plain) = reason(ctx, BAN_REASON)?;
    let (ip, players) = {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut online = state.players.iter();
        let ip = parse_ip(target).or_else(|| {
            let player = online.find(|player| player.name.eq_ignore_ascii_case(target))?;
            player.address
        });
        let Some(ip) = ip else {
            return Err(failure("commands.banip.invalid", vec![]));
        };
        let players: Vec<Uuid> = (state.players.iter())
            .filter(|player| player.address == Some(ip))
            .map(|player| player.uuid)
            .collect();
        (ip.to_string(), players)
    };
    if lists.bans.is_ip_banned(&ip) {
        return Err(failure("commands.banip.failed", vec![]));
    }
    (lists.bans).ban_ip(&ip, &plain, &source.sender_name(), None);
    save(&lists);
    told(source, "commands.banip.success", vec![ip, shown], 1)?;
    if !players.is_empty() {
        let who = names::list(names::players(source, &players));
        let args = vec![players.len().to_string(), who];
        told(source, "commands.banip.info", args, 1)?;
    }
    for player in &players {
        let reason = translated(
            "multiplayer.disconnect.ip_banned",
            "You have been IP banned from this server",
        );
        disconnect(source, *player, reason, "IP_BANNED")?;
    }
    Ok(i32::try_from(players.len()).unwrap_or(i32::MAX))
}

fn pardon_ip(ctx: &CommandContext<Source>) -> Answer {
    let lists = lists(ctx.source())?;
    let Some(ip) = parse_ip(ctx.string("target").unwrap_or_default()) else {
        return Err(failure("commands.pardonip.invalid", vec![]));
    };
    let ip = ip.to_string();
    if !lists.bans.unban_ip(&ip) {
        return Err(failure("commands.pardonip.failed", vec![]));
    }
    save(&lists);
    told(ctx.source(), "commands.pardonip.success", vec![ip], 1)
}

/// `BanListCommands.showList`; without a kind, both lists.
fn ban_list(ctx: &CommandContext<Source>, players: bool, ips: bool) -> Answer {
    let bans = &lists(ctx.source())?.bans;
    let mut entries: Vec<[String; 3]> = Vec::new();
    if players {
        let bans = bans.player_bans().into_iter();
        entries.extend(bans.map(|ban| [ban.name, ban.source, ban.reason]));
    }
    if ips {
        let bans = bans.ip_bans().into_iter();
        entries.extend(bans.map(|ban| [ban.ip, ban.source, ban.reason]));
    }
    let count = entries.len();
    if count == 0 {
        return told(ctx.source(), "commands.banlist.none", vec![], 0);
    }
    told(
        ctx.source(),
        "commands.banlist.list",
        vec![count.to_string()],
        1,
    )?;
    for entry in entries {
        told(ctx.source(), "commands.banlist.entry", entry.to_vec(), 1)?;
    }
    Ok(i32::try_from(count).unwrap_or(i32::MAX))
}

fn kick(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let targets = resolved_targets(ctx, "targets")?;
    let default = ("multiplayer.disconnect.kicked", "Kicked by an operator");
    let (shown, _) = reason(ctx, default)?;
    for (player, name) in targets.iter().zip(names::players(source, &targets)) {
        disconnect(source, *player, PlainText(shown.clone()), "KICKED")?;
        told(
            source,
            "commands.kick.success",
            vec![name, shown.clone()],
            1,
        )?;
    }
    Ok(i32::try_from(targets.len()).unwrap_or(i32::MAX))
}

fn admins(name: &'static str) -> NodeBuilder<Source> {
    literal::<Source>(name)
        .requires(|source| source.permission >= 3)
        .restricted(true)
}

fn on_profiles(
    name: &'static str,
    run: fn(&CommandContext<Source>) -> Answer,
) -> NodeBuilder<Source> {
    admins(name).then(argument("targets", ArgumentType::GameProfile).executes(run))
}

fn with_reason(
    target: NodeBuilder<Source>,
    run: fn(&CommandContext<Source>) -> Answer,
) -> NodeBuilder<Source> {
    (target.executes(run)).then(argument("reason", ArgumentType::Message).executes(run))
}

pub(super) fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(on_profiles("op", op));
    tree.register(on_profiles("deop", deop));
    let listed = |name, run: fn(&CommandContext<Source>) -> Answer| {
        literal::<Source>(name).then(argument("targets", ArgumentType::GameProfile).executes(run))
    };
    tree.register(
        admins("whitelist")
            .then(listed("add", whitelist_add))
            .then(listed("remove", whitelist_remove))
            .then(literal("list").executes(whitelist_list))
            .then(literal("on").executes(|ctx| whitelist_switch(ctx, true)))
            .then(literal("off").executes(|ctx| whitelist_switch(ctx, false)))
            .then(literal("reload").executes(|ctx| send(ctx.source(), Action::WhitelistReload))),
    );
    tree.register(admins("ban").then(with_reason(
        argument("targets", ArgumentType::GameProfile),
        ban,
    )));
    tree.register(on_profiles("pardon", pardon));
    tree.register(admins("ban-ip").then(with_reason(
        argument("target", ArgumentType::word()),
        ban_ip,
    )));
    tree.register(
        admins("pardon-ip").then(argument("target", ArgumentType::word()).executes(pardon_ip)),
    );
    tree.register(
        admins("banlist")
            .executes(|ctx| ban_list(ctx, true, true))
            .then(literal("ips").executes(|ctx| ban_list(ctx, false, true)))
            .then(literal("players").executes(|ctx| ban_list(ctx, true, false))),
    );
    tree.register(admins("kick").then(with_reason(
        argument("targets", ArgumentType::players()),
        kick,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::commands::{GameState, dispatcher, tests::source};
    use std::sync::Mutex;

    struct Rig {
        state: Arc<Mutex<GameState>>,
        lists: Arc<AdminLists>,
        dir: std::path::PathBuf,
    }

    impl Rig {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("ferrite-admin-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let mut state = GameState::default();
            for (id, name) in [(1, "Ann"), (2, "Ben")] {
                state.join(Uuid::from_u128(id), name.into(), 0, 20);
            }
            state.players[0].address = parse_ip("10.0.0.1");
            Self {
                state: Arc::new(Mutex::new(state)),
                lists: Arc::new(AdminLists::load(&dir).unwrap()),
                dir,
            }
        }

        /// The result, the answers, and who is disconnected or gets another permission.
        fn run(&self, input: &str) -> (Option<i32>, Vec<String>) {
            let (actions, mut received) = tokio::sync::mpsc::unbounded_channel();
            let mut source = source(4);
            source.actions = actions;
            source.state = self.state.clone();
            source.admin = Some(self.lists.clone());
            let result = dispatcher().execute(input, source);
            let mut lines: Vec<String> = std::iter::from_fn(|| received.try_recv().ok())
                .map(|action| match action {
                    Action::Feedback(line) => line.text,
                    Action::SetPermission { player, level } => {
                        format!("{} is {level}", player.as_u128())
                    }
                    Action::Disconnect { player, .. } => format!("{} leaves", player.as_u128()),
                    other => panic!("{other:?}"),
                })
                .collect();
            match result {
                Ok(count) => (Some(count), lines),
                Err(error) => {
                    lines.push(error.to_string());
                    (None, lines)
                }
            }
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn results_count_who_changed_and_nobody_is_a_failure() {
        let rig = Rig::new();
        let check = |input: &str, result: Option<i32>, lines: &[&str]| {
            let (got, said) = rig.run(input);
            assert_eq!(got, result, "{input}: {said:?}");
            assert_eq!(said, lines, "{input}");
        };
        let made = |name: &str| format!("Made {name} a server operator");
        // An operator hears about their own promotion, so the permission comes first.
        check(
            "op @a",
            Some(2),
            &["1 is 4", &made("Ann"), "2 is 4", &made("Ben")],
        );
        check(
            "op Ann",
            None,
            &["Nothing changed. The player is already an operator"],
        );
        check(
            "deop ann",
            Some(1),
            &["1 is 0", "Made Ann no longer a server operator"],
        );
        check(
            "deop Ann",
            None,
            &["Nothing changed. The player is not an operator"],
        );
        check(
            "whitelist list",
            Some(0),
            &["There are no whitelisted players"],
        );
        check(
            "whitelist add Zed",
            Some(1),
            &["Added Zed to the whitelist"],
        );
        check(
            "whitelist add Zed",
            None,
            &["Player is already whitelisted"],
        );
        check(
            "whitelist list",
            Some(1),
            &["There are 1 whitelisted player(s): Zed"],
        );
        check("whitelist on", Some(1), &["Whitelist is now turned on"]);
        check("whitelist on", None, &["Whitelist is already turned on"]);
        check("whitelist off", Some(1), &["Whitelist is now turned off"]);
        check(
            "whitelist remove Zed",
            Some(1),
            &["Removed Zed from the whitelist"],
        );
        check("banlist", Some(0), &["There are no bans"]);
        check("ban Ben rude", Some(1), &["2 leaves", "Banned Ben: rude"]);
        check(
            "ban Ben",
            None,
            &["Nothing changed. The player is already banned"],
        );
        check(
            "ban-ip ann",
            Some(1),
            &[
                "Banned IP 10.0.0.1: Banned by an operator.",
                "This ban affects 1 player(s): Ann",
                "1 leaves",
            ],
        );
        check(
            "ban-ip Nobody",
            None,
            &["Invalid IP address or unknown player"],
        );
        check(
            "banlist",
            Some(2),
            &[
                "There are 2 ban(s):",
                "Ben was banned by Server: rude",
                "10.0.0.1 was banned by Server: Banned by an operator.",
            ],
        );
        check("pardon Ben", Some(1), &["Unbanned Ben"]);
        check(
            "pardon Ben",
            None,
            &["Nothing changed. The player isn't banned"],
        );
        check("pardon-ip 10.0.0.1", Some(1), &["Unbanned IP 10.0.0.1"]);
        check("pardon-ip x", None, &["Invalid IP address"]);
        check(
            "kick @a",
            Some(2),
            &[
                "1 leaves",
                "Kicked Ann: Kicked by an operator",
                "2 leaves",
                "Kicked Ben: Kicked by an operator",
            ],
        );
    }

    #[test]
    fn an_enforced_whitelist_removes_those_it_leaves_out() {
        let rig = Rig::new();
        rig.state.lock().unwrap().enforce_whitelist = true;
        rig.run("whitelist add Ann");
        let (result, lines) = rig.run("whitelist on");
        assert_eq!(result, Some(1));
        assert_eq!(lines, ["Whitelist is now turned on", "2 leaves"]);
    }

    #[test]
    fn profiles_are_online_cached_or_offline() {
        let rig = Rig::new();
        let old = Uuid::from_u128(9);
        rig.lists.usercache.cache("Old", old);
        rig.run("op old");
        rig.run("op Ghost");
        assert!(rig.lists.ops.level_of(old).is_some());
        assert!(rig.lists.ops.level_of(offline_uuid("Ghost")).is_some());
        let alice = Uuid::parse_str("10920508-d5d8-3eed-93d2-92f193afe7d7").unwrap();
        assert_eq!(offline_uuid("Alice"), alice);
    }
}
