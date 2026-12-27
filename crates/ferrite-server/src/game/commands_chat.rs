//! `/say`, `/me`, `/msg` and `/teammsg`: chat in someone's name, which clients show through the
//! chat types of the `chat_type` registry.

use super::commands::{Action, Feedback, Source, failure, resolved_targets, send};
use super::commands_extras::PlayerPacket;
use super::{names, text_components};
use ferrite_command::{
    ArgumentType, CommandContext, CommandDispatcher, CommandError, argument, literal,
};
use ferrite_nbt::Tag;
use ferrite_protocol::VarInt;
use ferrite_protocol::packets::play::{ChatTypeBound, ClientboundDisguisedChat};
use ferrite_protocol::types::PlainText;
use uuid::Uuid;

/// The chat types commands use, with the line each one shows (`ChatType.bootstrap`).
const TYPES: [(&str, &str); 6] = [
    ("say_command", "chat.type.announcement"),
    ("emote_command", "chat.type.emote"),
    ("msg_command_incoming", "commands.message.display.incoming"),
    ("msg_command_outgoing", "commands.message.display.outgoing"),
    ("team_msg_command_incoming", "chat.type.team.text"),
    ("team_msg_command_outgoing", "chat.type.team.sent"),
];

/// `message` said by `sender` as the line `key`.
fn disguised(
    key: &str,
    sender: &str,
    target: Option<&str>,
    message: &str,
) -> Option<ClientboundDisguisedChat> {
    let (kind, _) = TYPES.iter().find(|(_, line)| *line == key)?;
    let id = ferrite_data::registries::data_entries("chat_type")?
        .iter()
        .position(|entry| entry.trim_start_matches("minecraft:") == *kind)?;
    Some(ClientboundDisguisedChat {
        message: PlainText(message.to_owned()),
        chat_type: ChatTypeBound {
            chat_type: VarInt(i32::try_from(id).ok()?),
            name: PlainText(sender.to_owned()),
            target_name: target.map(|target| PlainText(target.to_owned())),
        },
    })
}

/// `/say` and `/me` as the chat they are; other broadcasts have no chat type.
pub(super) fn broadcast(line: &Feedback) -> Option<ClientboundDisguisedChat> {
    match (line.key, line.args.as_slice()) {
        ("chat.type.announcement" | "chat.type.emote", [sender, message]) => {
            disguised(line.key, sender, None, message)
        }
        _ => None,
    }
}

/// `CommandSourceStack.getDisplayName`.
pub(super) fn sender(source: &Source) -> String {
    (source.uuid)
        .and_then(|uuid| names::by_uuid(source, uuid))
        .unwrap_or_else(|| source.sender_name())
}

fn message(ctx: &CommandContext<Source>, name: &str) -> Result<String, CommandError> {
    text_components::message(ctx.source(), ctx.string(name).unwrap_or_default())
}

fn to_everyone(
    ctx: &CommandContext<Source>,
    key: &'static str,
    argument: &str,
) -> Result<i32, CommandError> {
    let line = Feedback::new(key, vec![sender(ctx.source()), message(ctx, argument)?]);
    send(ctx.source(), Action::Broadcast(line))
}

fn to_player(
    source: &Source,
    player: Uuid,
    chat: Option<ClientboundDisguisedChat>,
) -> Result<i32, CommandError> {
    let Some(chat) = chat else {
        return Ok(0);
    };
    let packet = PlayerPacket::Chat(chat);
    let targets = vec![player];
    send(source, Action::Packets { targets, packet })
}

fn msg(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let source = ctx.source();
    let targets = resolved_targets(ctx, "targets")?;
    let message = message(ctx, "message")?;
    let sender = sender(source);
    let writer = source.uuid.filter(|uuid| {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        state.players.iter().any(|player| player.uuid == *uuid)
    });
    for (target, name) in targets.iter().zip(names::players(source, &targets)) {
        let key = "commands.message.display.outgoing";
        match writer {
            _ if source.silent => {}
            Some(writer) => {
                to_player(
                    source,
                    writer,
                    disguised(key, &sender, Some(&name), &message),
                )?;
            }
            None => {
                let line = Feedback::new(key, vec![name, message.clone()]);
                send(source, Action::Feedback(line))?;
            }
        }
        let incoming = "commands.message.display.incoming";
        to_player(
            source,
            *target,
            disguised(incoming, &sender, None, &message),
        )?;
    }
    Ok(i32::try_from(targets.len()).unwrap_or(i32::MAX))
}

fn teammsg(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let source = ctx.source();
    let myself = (source.uuid).ok_or_else(|| failure("permissions.requires.entity", Vec::new()))?;
    let (team, members) = {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        let holder = (state.players.iter())
            .find(|player| player.uuid == myself)
            .map_or_else(|| myself.to_string(), |player| player.name.clone());
        let team = state
            .teams
            .iter()
            .find(|(_, team)| team.members.contains(&holder));
        let Some((id, team)) = team else {
            return Err(failure("commands.teammsg.failed.noteam", vec![]));
        };
        let members: Vec<Uuid> = (state.players.iter())
            .filter(|player| team.members.contains(&player.name))
            .map(|player| player.uuid)
            .collect();
        (names::team(id, team), members)
    };
    let mut team = text_components::of_argument(&team);
    let field = |key: &str, value: Tag| (key.to_owned(), value);
    let translated = [field(
        "translate",
        Tag::String("chat.type.team.hover".into()),
    )];
    let hover = [
        field("action", Tag::String("show_text".into())),
        field("value", Tag::Compound(translated.into_iter().collect())),
    ];
    let click = [
        field("action", Tag::String("suggest_command".into())),
        field("command", Tag::String("/teammsg ".into())),
    ];
    team.insert(
        "hover_event".into(),
        Tag::Compound(hover.into_iter().collect()),
    );
    team.insert(
        "click_event".into(),
        Tag::Compound(click.into_iter().collect()),
    );
    let team = text_components::argument(team);
    if members.is_empty() {
        return Ok(0);
    }
    let message = message(ctx, "message")?;
    let sender = sender(source);
    for member in &members {
        let key = match *member == myself {
            true => "chat.type.team.sent",
            false => "chat.type.team.text",
        };
        to_player(
            source,
            *member,
            disguised(key, &sender, Some(&team), &message),
        )?;
    }
    Ok(i32::try_from(members.len()).unwrap_or(i32::MAX))
}

pub(super) fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(
        literal::<Source>("say")
            .requires(|source| source.permission >= 2)
            .then(
                argument("message", ArgumentType::Message)
                    .executes(|ctx| to_everyone(ctx, "chat.type.announcement", "message")),
            ),
    );
    tree.register(
        literal::<Source>("me").then(
            argument("action", ArgumentType::Message)
                .executes(|ctx| to_everyone(ctx, "chat.type.emote", "action")),
        ),
    );
    let whisper = tree.register(
        literal::<Source>("msg").then(
            argument("targets", ArgumentType::players())
                .then(argument("message", ArgumentType::Message).executes(msg)),
        ),
    );
    for alias in ["tell", "w"] {
        tree.register(literal::<Source>(alias).redirect(whisper));
    }
    let team = tree.register(
        literal::<Source>("teammsg")
            .then(argument::<Source>("message", ArgumentType::Message).executes(teammsg)),
    );
    tree.register(literal::<Source>("tm").redirect(team));
}
