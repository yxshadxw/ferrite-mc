//! Sends command answers the way vanilla does: as translatable components the client shows in its
//! own language, with failures in red.
//!
//! Many commands build their answer as an English line. That line is vanilla's own `en_us` text,
//! so the translation key and arguments are recovered by matching it against the language file.
//! A line that matches nothing is sent unchanged.

use std::collections::HashMap;
use std::sync::OnceLock;

use ferrite_command::CommandError;
use ferrite_protocol::types::PlainText;

use super::commands::lang;

/// Key prefixes of the lines a command can answer with.
const LINES: [&str; 10] = [
    "commands.",
    "command.",
    "argument",
    "parsing.",
    "permissions.",
    "gameMode.changed",
    "team.notFound",
    "recipe.notFound",
    "advancement.advancementNotFound",
    "slot.unknown",
];

/// Fewest literal characters a template needs before a line may match it: `%s: %s` fits anything.
const LEAST_LITERAL: usize = 7;

struct Template {
    key: &'static str,
    /// The literal text around the arguments: one more than there are arguments.
    parts: Vec<&'static str>,
    /// Which argument each gap is (`%2$s` is argument 1).
    order: Vec<usize>,
}

struct Lines {
    exact: HashMap<&'static str, &'static str>,
    templates: Vec<Template>,
}

/// Splits `"Set %1$s to %s"` into its literal parts and argument numbers.
fn split(text: &'static str) -> (Vec<&'static str>, Vec<usize>) {
    let (mut parts, mut order) = (Vec::new(), Vec::new());
    let (mut start, mut at, mut next) = (0, 0, 0);
    while let Some(found) = text[at..].find('%') {
        let percent = at + found;
        let rest = &text[percent + 1..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let (index, length) = if rest.starts_with('s') {
            next += 1;
            (next - 1, 2)
        } else if digits > 0 && rest[digits..].starts_with("$s") {
            let number: usize = rest[..digits].parse().unwrap_or(1);
            (number.saturating_sub(1), digits + 3)
        } else {
            at = percent + 1;
            continue;
        };
        parts.push(&text[start..percent]);
        order.push(index);
        start = percent + length;
        at = start;
    }
    parts.push(&text[start..]);
    (parts, order)
}

fn lines() -> Option<&'static Lines> {
    static ALL: OnceLock<Lines> = OnceLock::new();
    let lang = lang()?;
    Some(ALL.get_or_init(|| {
        let mut keys: Vec<(&'static str, &'static str)> = lang
            .iter()
            .filter(|(key, _)| LINES.iter().any(|prefix| key.starts_with(prefix)))
            .map(|(key, text)| (key.as_str(), text.as_str()))
            .collect();
        // One text can have several keys; always pick the same one.
        keys.sort_unstable();
        let mut lines = Lines {
            exact: HashMap::new(),
            templates: Vec::new(),
        };
        for (key, text) in keys {
            let (parts, order) = split(text);
            if order.is_empty() {
                lines.exact.entry(text).or_insert(key);
            } else if parts.iter().map(|part| part.len()).sum::<usize>() >= LEAST_LITERAL {
                lines.templates.push(Template { key, parts, order });
            }
        }
        lines
    }))
}

impl Template {
    fn arguments(&self, line: &str) -> Option<Vec<String>> {
        let (first, last) = (self.parts.first()?, self.parts.last()?);
        let mut rest = line.strip_prefix(first)?.strip_suffix(last)?;
        let mut args = vec![String::new(); self.order.iter().max()? + 1];
        for (part, &index) in self.parts[1..].iter().zip(&self.order[..]) {
            let is_last = std::ptr::eq(part, last);
            let value = if is_last {
                std::mem::take(&mut rest)
            } else {
                let (value, after) = rest.split_once(part)?;
                rest = after;
                value
            };
            value.clone_into(&mut args[index]);
        }
        Some(args)
    }
}

/// The key and arguments of an English line, by the template that shares most of its text.
fn recover(line: &str) -> Option<(&'static str, Vec<String>)> {
    let lines = lines()?;
    if let Some(key) = lines.exact.get(line) {
        return Some((key, Vec::new()));
    }
    lines
        .templates
        .iter()
        .filter_map(|template| {
            let literal: usize = template.parts.iter().map(|part| part.len()).sum();
            Some((literal, template.key, template.arguments(line)?))
        })
        // The first of equals, so the choice does not depend on the iterator's order.
        .fold(
            None::<(usize, &str, Vec<String>)>,
            |best, found| match best {
                Some(best) if best.0 >= found.0 => Some(best),
                _ => Some(found),
            },
        )
        .map(|(_, key, args)| (key, args))
}

/// Whether vanilla throws this line (`sendFailure`, red) instead of reporting a success.
fn is_failure(key: &str) -> bool {
    if ["argument", "command.", "parsing.", "permissions."]
        .iter()
        .any(|prefix| key.starts_with(prefix))
    {
        return !key.starts_with("command.compute.") && !key.starts_with("command.context.");
    }
    const WORDS: [&str; 50] = [
        "failed",
        "failure",
        "fail",
        "fail_count",
        "error",
        "invalid",
        "unknown",
        "unchanged",
        "duplicate",
        "overlap",
        "toobig",
        "null",
        "not_set",
        "not_found",
        "not_riding",
        "already_riding",
        "already_exists",
        "alreadyEmpty",
        "alreadySet",
        "alreadyEnabled",
        "alreadyDisabled",
        "alreadyRunning",
        "notRunning",
        "alreadyOff",
        "alreadyOn",
        "alreadyPublished",
        "already_same",
        "already_paused",
        "already_running",
        "already_at_time",
        "already_at_time_marker",
        "no_held_items",
        "no_loot_table",
        "no_such_slot",
        "no_changes",
        "no_changed",
        "no_profile",
        "no_functions",
        "no_default_clock",
        "no_time_marker_found",
        "not_a_container",
        "wrong_timeline_for_clock",
        "criterionNotFound",
        "instantiationFailure",
        "does_not_exist",
        "invulnerable",
        "invalidPosition",
        "same_tick",
        "macro",
        "multiple_values",
    ];
    const KEYS: [&str; 14] = [
        "commands.data.get.multiple",
        "commands.data.modify.expected_list",
        "commands.data.modify.expected_object",
        "commands.data.modify.expected_value",
        "commands.data.modify.invalid_index",
        "commands.data.modify.invalid_substring",
        "commands.datapack.create.invalid_full_name",
        "commands.datapack.create.invalid_name",
        "commands.datapack.create.io_failure",
        "commands.datapack.create.metadata_encode_failure",
        "commands.forceload.added.none",
        "commands.spectate.cannot_spectate",
        "commands.spectate.not_spectator",
        "commands.spectate.self",
    ];
    if matches!(
        key,
        "team.notFound" | "recipe.notFound" | "advancement.advancementNotFound" | "slot.unknown"
    ) {
        return true;
    }
    // `banlist.entry.unknown` and `test.summary.failed` are ordinary lines.
    key != "commands.banlist.entry.unknown"
        && !key.starts_with("commands.test.summary")
        && (KEYS.contains(&key) || key.split('.').any(|word| WORDS.contains(&word)))
}

/// The groups of names a command's arguments can be, by the command's own key.
fn name_groups(key: &str) -> &'static [&'static str] {
    let command = key.strip_prefix("commands.").unwrap_or(key);
    match command.split('.').next().unwrap_or_default() {
        "give" | "item" | "drop" => &["item.minecraft.", "block.minecraft."],
        "effect" => &["effect.minecraft."],
        "enchant" => &["enchantment.minecraft."],
        "attribute" => &["attribute.name."],
        "difficulty" => &["options.difficulty."],
        "gamemode" | "defaultgamemode" | "gameMode" => &["gameMode."],
        "death" | "summon" | "kill" | "ride" | "data" | "teleport" | "rotate" | "damage"
        | "tag" => &["entity.minecraft."],
        _ => &[],
    }
}

/// The translation key of an English name in one of `groups`.
fn name_key(name: &str, groups: &[&str]) -> Option<&'static str> {
    static NAMES: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    const GROUPS: [&str; 9] = [
        "item.minecraft.",
        "block.minecraft.",
        "effect.minecraft.",
        "enchantment.minecraft.",
        "enchantment.level.",
        "attribute.name.",
        "options.difficulty.",
        "gameMode.",
        "entity.minecraft.",
    ];
    let lang = lang()?;
    let names = NAMES.get_or_init(|| {
        let mut names: HashMap<&str, Vec<&str>> = HashMap::new();
        for (key, text) in lang {
            let direct = GROUPS.iter().any(|group| {
                key.strip_prefix(group)
                    .is_some_and(|rest| !rest.contains('.'))
            });
            if direct {
                names.entry(text).or_default().push(key);
            }
        }
        for keys in names.values_mut() {
            keys.sort_unstable();
        }
        names
    });
    let keys = names.get(name)?;
    groups
        .iter()
        .find_map(|group| keys.iter().find(|key| key.starts_with(group)).copied())
}

fn translatable(key: &str, args: &[String], english: &str) -> String {
    PlainText::translatable(key, args, None, Some(english)).0
}

/// An argument as a nested component when it is a name the client can translate.
fn argument(argument: &str, groups: &[&str]) -> String {
    let found = (|| {
        if groups.is_empty() || argument.starts_with('\0') {
            return None;
        }
        if let Some(inner) = argument
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            let name = translatable(name_key(inner, groups)?, &[], inner);
            return Some(translatable("chat.square_brackets", &[name], argument));
        }
        if let Some(key) = name_key(argument, groups) {
            return Some(translatable(key, &[], argument));
        }
        // `Sharpness III`: the client has no line for the pair, and shows an unknown key as the
        // format it looks like.
        let (name, level) = argument.rsplit_once(' ')?;
        let name = translatable(name_key(name, groups)?, &[], name);
        let level = translatable(name_key(level, &["enchantment.level."])?, &[], level);
        Some(translatable("%s %s", &[name, level], argument))
    })();
    found.unwrap_or_else(|| argument.to_owned())
}

/// The component of a line whose key and arguments are known.
pub fn component(key: &str, args: &[String], english: &str) -> PlainText {
    let groups = name_groups(key);
    let args: Vec<String> = args.iter().map(|arg| argument(arg, groups)).collect();
    PlainText::translatable(key, &args, is_failure(key).then_some("red"), Some(english))
}

/// The component of an English command answer.
pub fn line(english: &str) -> PlainText {
    match recover(english) {
        Some((key, args)) => component(key, &args, english),
        None => PlainText(english.to_owned()),
    }
}

/// The lines a player sees when a command does not parse or run (vanilla
/// `Commands.finishParsing`): the reason, then the input with `<--[HERE]` where it went wrong.
/// The same lines as plain text: what the console, RCON and command blocks get.
pub fn failure_lines(error: &CommandError) -> Vec<String> {
    let CommandError::Syntax(syntax) = error else {
        return vec![error.to_string()];
    };
    let mut lines = vec![syntax.message().to_owned()];
    if let Some(context) = syntax.error_context() {
        let ellipsis = if context.ellipsis { "..." } else { "" };
        lines.push(format!(
            "{ellipsis}{}{}<--[HERE]",
            context.before, context.after
        ));
    }
    lines
}

pub fn failure(error: &CommandError) -> Vec<PlainText> {
    let CommandError::Syntax(syntax) = error else {
        let english = error.to_string();
        return vec![match recover(&english) {
            Some((key, args)) => PlainText::translatable(
                key,
                &args
                    .iter()
                    .map(|arg| argument(arg, name_groups(key)))
                    .collect::<Vec<_>>(),
                Some("red"),
                Some(&english),
            ),
            None => PlainText::colored(&english, "red"),
        }];
    };
    let mut lines = vec![PlainText::translatable(
        syntax.translation_key(),
        syntax.args(),
        Some("red"),
        Some(syntax.message()),
    )];
    if let (Some(context), Some(input)) = (syntax.error_context(), syntax.input()) {
        let quote = |text: &str| serde_json::Value::String(text.to_owned()).to_string();
        let mut before = String::new();
        if context.ellipsis {
            before.push_str("...");
        }
        before.push_str(&context.before);
        let mut extra = Vec::new();
        if !before.is_empty() {
            extra.push(format!("{{\"text\":{}}}", quote(&before)));
        }
        if !context.after.is_empty() {
            extra.push(format!(
                "{{\"text\":{},\"color\":\"red\",\"underlined\":true}}",
                quote(&context.after)
            ));
        }
        extra.push(
            "{\"translate\":\"command.context.here\",\"color\":\"red\",\"italic\":true}".to_owned(),
        );
        let slash = if input.starts_with('/') { "" } else { "/" };
        lines.push(PlainText::rich(&format!(
            "{{\"text\":\"\",\"color\":\"gray\",\"click_event\":{{\"action\":\"suggest_command\",\"command\":{}}},\"extra\":[{}]}}",
            quote(&format!("{slash}{input}")),
            extra.join(",")
        )));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> bool {
        lang().is_some()
    }

    #[test]
    fn the_console_reads_the_message_and_then_the_place() {
        let error = |command: &str| {
            let mut reader = ferrite_command::StringReader::new(command);
            reader.set_cursor(command.find('x').unwrap());
            failure_lines(&CommandError::Syntax(
                ferrite_command::error::builtin::expected_argument_separator(&reader),
            ))
        };
        assert_eq!(
            error("gamemode creative x y"),
            [
                "Expected whitespace to end one argument, but found trailing data",
                "... creative x y<--[HERE]"
            ]
        );
        assert_eq!(
            failure_lines(&CommandError::failed("No")),
            ["No".to_owned()]
        );
    }

    #[test]
    fn templates_split_into_text_and_argument_numbers() {
        assert_eq!(split("Seed: %s"), (vec!["Seed: ", ""], vec![0]));
        assert_eq!(
            split("Function '%2$s' returned %1$s"),
            (vec!["Function '", "' returned ", ""], vec![1, 0])
        );
        assert_eq!(split("100% sure"), (vec!["100% sure"], vec![]));
    }

    #[test]
    fn english_answers_find_their_key_and_arguments() {
        if !installed() {
            return;
        }
        assert_eq!(
            recover("Changed the block at 1, -60, 3"),
            Some((
                "commands.setblock.success",
                vec!["1".into(), "-60".into(), "3".into()]
            ))
        );
        assert_eq!(
            recover("That position is not loaded"),
            Some(("argument.pos.unloaded", vec![]))
        );
        assert_eq!(
            recover("Gave 1 [Diamond Sword] to Alice").map(|(key, _)| key),
            Some("commands.give.success.single")
        );
        assert_eq!(recover("Pregen: 40 of 90 chunks"), None);
        assert_eq!(line("Pregen: 40 of 90 chunks").0, "Pregen: 40 of 90 chunks");
    }

    #[test]
    fn names_are_translated_and_failures_are_red() {
        if !installed() {
            return;
        }
        let give = line("Gave 1 [Diamond Sword] to Alice").0;
        assert!(give.contains("chat.square_brackets"), "{give:?}");
        assert!(give.contains("item.minecraft.diamond_sword"), "{give:?}");
        assert!(!give.contains("red"), "{give:?}");
        let enchant = line("Applied enchantment Sharpness III to Alice's item").0;
        assert!(enchant.contains("enchantment.minecraft.sharpness"));
        assert!(enchant.contains("enchantment.level.3"));
        // A name is only looked up where the command puts one.
        let team = line("Added Alice to team [Stone]").0;
        assert!(!team.contains("block.minecraft.stone"), "{team:?}");
        assert!(line("No blocks were filled").0.contains("red"));
        assert!(!is_failure("commands.fill.success"));
        assert!(is_failure("argument.pos.unloaded"));
    }

    #[test]
    fn a_syntax_error_shows_where_the_command_went_wrong() {
        let mut reader = ferrite_command::StringReader::new("gamemode wrong");
        reader.set_cursor(9);
        let error = CommandError::Syntax(
            ferrite_command::CommandSyntaxError::new(
                "argument.gamemode.invalid",
                vec!["wrong".into()],
                "Unknown game mode: wrong".into(),
            )
            .with_context(&reader),
        );
        let lines = failure(&error);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].0.contains("argument.gamemode.invalid"));
        assert!(lines[1].0.contains("command.context.here"));
        assert!(lines[1].0.contains("\"gamemode \""), "{:?}", lines[1]);
        assert!(lines[1].0.contains("/gamemode wrong"));
    }
}
