//! Players who come in, leave, change worlds and ask for commands, as plugins hear of it.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use ferrite_admin::AdminLists;
use ferrite_command::{CommandDispatcher, ParserRegistry};
use ferrite_net::game::{Outbound, OutboundSender};
use ferrite_protocol::packets::login::Property;
use ferrite_protocol::types::PlainText;
use ferrite_protocol::{Encode as _, VarInt};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use uuid::Uuid;

use super::PluginEventPolicy;
use super::commands::{GameState, Source, Weather};
use super::plugin_events::{ask, component_json};
use super::plugin_types::ServerHooks;

/// How long the plugins may take to let a player in.
const LOGIN_PATIENCE: Duration = Duration::from_secs(30);

/// Why the server itself does not let a player in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bar {
    Banned,
    Whitelist,
    Full,
}

impl Bar {
    /// The name in `PlayerLoginEvent.Result`.
    fn result(self) -> &'static str {
        match self {
            Self::Banned => "KICK_BANNED",
            Self::Whitelist => "KICK_WHITELIST",
            Self::Full => "KICK_FULL",
        }
    }
}

/// `PlayerList.canPlayerLogin`: bans come before the whitelist.
pub(super) fn barred(
    lists: Option<&AdminLists>,
    whitelist: bool,
    full: impl FnOnce() -> bool,
    uuid: Uuid,
    address: Option<IpAddr>,
) -> Option<(Bar, String)> {
    if let Some(lists) = lists {
        if let Some(ban) = lists.bans.player_ban(uuid) {
            // `multiplayer.disconnect.banned.reason`.
            let reason = format!("You are banned from this server!\nReason: {}", ban.reason);
            return Some((Bar::Banned, reason));
        }
        if let Some(ban) = address.and_then(|ip| lists.bans.ip_ban(&ip.to_string())) {
            // `multiplayer.disconnect.banned_ip.reason`.
            let reason = format!(
                "Your IP address is banned from this server!\nReason: {}",
                ban.reason
            );
            return Some((Bar::Banned, reason));
        }
        if whitelist && !lists.whitelist.contains(uuid) && lists.ops.level_of(uuid).is_none() {
            let reason = "You are not white-listed on this server!".to_owned();
            return Some((Bar::Whitelist, reason));
        }
    }
    full().then(|| (Bar::Full, "The server is full!".to_owned()))
}

/// What plugins decided about a player who wants to come in.
#[derive(Debug, Default)]
pub(super) struct Admission {
    /// Why the player may not come in.
    pub(super) refused: Option<String>,
    /// What the server had against the player, when the plugins let them in all the same.
    despite: Option<Bar>,
    /// The textures and other properties of the profile, if a plugin changed them.
    pub(super) properties: Option<Vec<Property>>,
}

impl Admission {
    /// Whether the player still may not come in, now that the server says this.
    pub(super) fn still_refused(&self, barred: Option<(Bar, String)>) -> Option<String> {
        if self.refused.is_some() {
            return self.refused.clone();
        }
        barred
            .filter(|(bar, _)| self.despite != Some(*bar))
            .map(|(_, reason)| reason)
    }
}

/// The logins plugins have not decided about yet, by a number only the plugin host knows.
static LOGINS: LazyLock<Mutex<HashMap<Uuid, oneshot::Sender<Value>>>> =
    LazyLock::new(Mutex::default);

fn logins() -> std::sync::MutexGuard<'static, HashMap<Uuid, oneshot::Sender<Value>>> {
    LOGINS.lock().unwrap_or_else(|error| error.into_inner())
}

/// Passes on what the plugins decided about a login.
pub(crate) fn decide_login(login: Uuid, answer: Value) -> bool {
    let waiting = logins().remove(&login);
    waiting.is_some_and(|waiting| waiting.send(answer).is_ok())
}

/// Asks plugins whether a player may come in. They may look things up first, so this waits
/// without holding anything up.
pub(super) async fn admit(
    hooks: Arc<dyn ServerHooks>,
    uuid: Uuid,
    name: String,
    address: Option<IpAddr>,
    properties: Vec<Property>,
    barred: Option<(Bar, String)>,
) -> Admission {
    let login = Uuid::new_v4();
    let (decided, answer) = oneshot::channel();
    logins().insert(login, decided);
    hooks.tell(
        "player_login",
        json!({
            "login": login.to_string(),
            "player_uuid": uuid.to_string(),
            "player_name": name,
            "refused": barred.as_ref().map(|(bar, _)| bar.result()),
            "message": barred.as_ref().map(|(_, reason)| json!({"text": reason}).to_string()),
            "properties": properties_json(&properties),
            "client": client_json(uuid, address),
        }),
    );
    match tokio::time::timeout(LOGIN_PATIENCE, answer).await {
        Ok(Ok(answer)) => admission(&answer, barred),
        _ => {
            logins().remove(&login);
            tracing::warn!(
                player = name,
                "the plugins took too long to let a player in"
            );
            let slow = "Took too long to log in";
            let refused =
                PlainText::translatable("multiplayer.disconnect.slow_login", &[], None, Some(slow));
            Admission {
                refused: Some(refused.0),
                ..Admission::default()
            }
        }
    }
}

fn admission(answer: &Value, barred: Option<(Bar, String)>) -> Admission {
    let text = |name: &str| answer.get(name).and_then(Value::as_str);
    let refused = answer.get("refused").and_then(Value::as_bool) == Some(true);
    let bar = barred.as_ref().map(|(bar, _)| *bar);
    Admission {
        refused: refused.then(|| match (text("message"), barred) {
            (Some(message), _) => PlainText::rich(message).0,
            (None, Some((_, reason))) => reason,
            (None, None) => String::new(),
        }),
        despite: bar.filter(|_| !refused),
        properties: answer
            .get("properties")
            .and_then(Value::as_array)
            .map(|all| all.iter().filter_map(property).collect()),
    }
}

fn properties_json(properties: &[Property]) -> Value {
    let one = |property: &Property| {
        json!({
            "name": property.name,
            "value": property.value,
            "signature": property.signature,
        })
    };
    properties.iter().map(one).collect()
}

fn property(described: &Value) -> Option<Property> {
    let text = |name: &str| Some(described.get(name)?.as_str()?.to_owned());
    Some(Property {
        name: text("name")?,
        value: text("value")?,
        signature: text("signature"),
    })
}

/// Where the player connects from, and what their client is set to.
fn client_json(uuid: Uuid, address: Option<IpAddr>) -> Value {
    let settings = ferrite_net::settings::get(uuid);
    let host = ferrite_net::settings::virtual_host(uuid);
    json!({
        "address": address.map(|address| address.to_string()),
        "host": host.as_ref().map(|(host, _)| host),
        "port": host.as_ref().map(|(_, port)| port),
        "locale": settings.as_ref().map(|settings| &settings.locale),
        "view_distance": settings.as_ref().map(|settings| settings.view_distance),
        "left_handed": settings.as_ref().map(|settings| settings.left_handed),
        "skin_parts": settings.as_ref().map(|settings| settings.skin_parts),
    })
}

/// Tells plugins that the client was set to something else.
pub(super) fn settings_changed(hooks: &dyn ServerHooks, uuid: Uuid) {
    if hooks.listens("player_settings") {
        hooks.tell(
            "player_settings",
            json!({"player_uuid": uuid.to_string(), "client": client_json(uuid, None)}),
        );
    }
}

/// `PlayerJoinEvent`: the message everyone reads. `Some(None)` is no message, `None` the usual
/// one.
pub(super) fn joined(
    hooks: &dyn ServerHooks,
    uuid: Uuid,
    name: &str,
    address: Option<IpAddr>,
    properties: &[Property],
) -> Option<Option<PlainText>> {
    passes(
        hooks,
        "player_join",
        "multiplayer.player.joined",
        uuid,
        name,
        |event| {
            event["client"] = client_json(uuid, address);
            event["properties"] = properties_json(properties);
        },
    )
}

/// `PlayerQuitEvent`, with the same answer as [`joined`].
pub(super) fn left(hooks: &dyn ServerHooks, uuid: Uuid, name: &str) -> Option<Option<PlainText>> {
    passes(
        hooks,
        "player_quit",
        "multiplayer.player.left",
        uuid,
        name,
        |_| {},
    )
}

fn passes(
    hooks: &dyn ServerHooks,
    event: &'static str,
    key: &str,
    uuid: Uuid,
    name: &str,
    more: impl FnOnce(&mut Value),
) -> Option<Option<PlainText>> {
    // An error says no more than that there is no other message.
    let answer = ask(Some(hooks), PluginEventPolicy::Allow, event, || {
        let usual = PlainText::translatable(key, &[name.to_owned()], Some("yellow"), None);
        let mut event = json!({
            "player_uuid": uuid.to_string(),
            "player_name": name,
            "message": component_json(&usual),
        });
        more(&mut event);
        event
    })?;
    answer.message("message")
}

/// `PlayerAdvancementDoneEvent`: the message everyone reads in place of `usual`.
pub(super) fn advanced(
    hooks: Option<&dyn ServerHooks>,
    uuid: Uuid,
    id: &str,
    usual: Option<PlainText>,
) -> Option<PlainText> {
    let answer = ask(hooks, PluginEventPolicy::Allow, "advancement_done", || {
        let message = usual.as_ref().map(component_json);
        json!({"player_uuid": uuid.to_string(), "id": id, "message": message})
    });
    match answer.and_then(|answer| answer.message("message")) {
        Some(message) => message,
        None => usual,
    }
}

/// `PlayerKickEvent`: what the player reads, or `None` when a plugin keeps them in.
pub(super) fn kicked(
    hooks: Option<&dyn ServerHooks>,
    policy: PluginEventPolicy,
    uuid: Uuid,
    reason: String,
    cause: &str,
) -> Option<String> {
    let reason = PlainText(reason);
    let Some(answer) = ask(hooks, policy, "player_kick", || {
        json!({
            "player_uuid": uuid.to_string(),
            "reason": component_json(&reason),
            "cause": cause,
        })
    }) else {
        return Some(reason.0);
    };
    if answer.cancelled {
        return None;
    }
    Some(match answer.message("reason") {
        Some(changed) => changed.map_or_else(String::new, |reason| reason.0),
        None => reason.0,
    })
}

/// Whether plugins have a say in which commands a player is shown.
pub(super) fn choose_commands(hooks: Option<&Arc<dyn ServerHooks>>) -> bool {
    hooks.is_some_and(|hooks| hooks.listens("player_commands"))
}

/// Shows a player the commands they may use, without those plugins hide from them.
pub(super) fn send_commands(
    hooks: Option<&Arc<dyn ServerHooks>>,
    tree: &CommandDispatcher<Source>,
    source: &Source,
    registry: &ParserRegistry,
    outbound: &OutboundSender,
) {
    let hidden = hidden_commands(hooks, tree, source);
    let hidden: Vec<&str> = hidden.iter().map(String::as_str).collect();
    if let Ok(tree) = tree.serialize_commands_without(source, registry, &hidden) {
        let mut packet = Vec::with_capacity(tree.body.len() + 2);
        VarInt(16).encode(&mut packet);
        packet.extend(tree.body);
        let _ = outbound.send(Outbound::Packet(packet.into()));
    }
}

/// `PlayerCommandSendEvent`, and the commands of plugins the player has no permission for.
fn hidden_commands(
    hooks: Option<&Arc<dyn ServerHooks>>,
    tree: &CommandDispatcher<Source>,
    source: &Source,
) -> Vec<String> {
    let (Some(hooks), Some(uuid)) = (hooks, source.uuid) else {
        return Vec::new();
    };
    let answer = ask(
        Some(hooks.as_ref()),
        PluginEventPolicy::Allow,
        "player_commands",
        || json!({"player_uuid": uuid.to_string(), "commands": tree.root_names(source)}),
    );
    let hidden = answer.and_then(|answer| answer.changes.get("hidden")?.as_array().cloned());
    (hidden.unwrap_or_default().iter())
        .filter_map(|name| Some(name.as_str()?.to_owned()))
        .collect()
}

/// Lets plugins decide about the weather that has just begun. `told` is the rain and thunder
/// they last heard of.
pub(super) fn weather(
    hooks: Option<&dyn ServerHooks>,
    policy: PluginEventPolicy,
    state: &Mutex<GameState>,
    told: &mut Option<[bool; 2]>,
) {
    let game = || state.lock().unwrap_or_else(|error| error.into_inner());
    let now = {
        let weather = game().weather;
        [weather != Weather::Clear, weather == Weather::Thunder]
    };
    let before = *told.get_or_insert(now);
    if before == now {
        return;
    }
    let mut left = now;
    for (thunder, (before, now)) in before.into_iter().zip(now).enumerate() {
        let refused = before != now
            && ask(hooks, policy, "weather_changing", || {
                json!({
                    "world": super::Dimension::Overworld.key(),
                    "thunder": thunder == 1,
                    "to_weather_state": now,
                })
            })
            .is_some_and(|answer| answer.cancelled);
        if refused {
            left[thunder] = before;
        }
    }
    if left != now {
        game().keep_weather(left[0], left[1]);
    }
    *told = Some([left[0], left[0] && left[1]]);
}

/// `minecraft:register` and `minecraft:unregister`: the channels a client says it listens to.
pub(super) fn channels(hooks: &dyn ServerHooks, uuid: Uuid, channel: &str, data: &[u8]) -> bool {
    let listens = match channel {
        "minecraft:register" => true,
        "minecraft:unregister" => false,
        _ => return false,
    };
    if hooks.listens("player_channels") {
        let names: Vec<_> = data
            .split(|byte| *byte == 0)
            .filter_map(|name| std::str::from_utf8(name).ok())
            .filter(|name| !name.is_empty())
            .collect();
        hooks.tell(
            "player_channels",
            json!({"player_uuid": uuid.to_string(), "listens": listens, "channels": names}),
        );
    }
    true
}

/// The logins plugins decided about, until the player has come in.
pub(super) type Admissions = super::fx::FxMap<(Uuid, u64), Admission>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_let_players_in_or_not() {
        let barred = || Some((Bar::Whitelist, "no".to_owned()));
        let let_in = admission(&json!({}), barred());
        assert_eq!(let_in.still_refused(barred()), None);
        let full = Some((Bar::Full, "full".to_owned()));
        assert_eq!(let_in.still_refused(full), Some("full".to_owned()));

        let kept_out = admission(&json!({"refused": true}), barred());
        assert_eq!(kept_out.still_refused(None), Some("no".to_owned()));
        let answer = json!({"refused": true, "message": "{\"text\":\"later\"}"});
        let kept_out = admission(&answer, None);
        assert_eq!(
            kept_out.refused,
            Some(PlainText::rich("{\"text\":\"later\"}").0)
        );
        let skin = json!({"properties": [{"name": "textures", "value": "abc"}]});
        let properties = admission(&skin, None).properties.unwrap();
        assert_eq!(properties[0].value, "abc");
        assert_eq!(properties[0].signature, None);
    }
}
