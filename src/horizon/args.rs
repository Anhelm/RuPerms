//! The argument types RuPerms registers: node patterns, group and track
//! names, and the tristate state word.
//!
//! Providers must be shared (`Send + Sync`, no mutable state): the game asks
//! them from the server thread and, for completions, from other threads. They
//! read the engine through its lock and never write it.

use mod_api::{
    ChoiceArgument, CommandArgumentError, CommandArgumentKind, CommandArgumentType,
    CommandSuggestion, Text,
};

use super::state;

/// `<node:ruperms:node>`: a permission pattern, wildcard allowed inside
/// quotes. Canonical value: the normalized, lower-cased pattern.
pub(crate) struct NodeArgument;

impl CommandArgumentType for NodeArgument {
    fn kind(&self) -> CommandArgumentKind {
        // `*` is not a word character, so wildcards need a quoted phrase.
        CommandArgumentKind::Quotable
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        crate::core::node::NodePattern::parse(input)
            .map(|pattern| pattern.as_str().to_owned())
            .map_err(|e| CommandArgumentError::new(Text::literal(e.message())))
    }

    fn suggest(&self, _sender: Option<&mod_api::CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        // Completion offers stored patterns (exact ones first, then the
        // wildcard helpers) that extend the typed text. Quoted prefixes keep
        // their quote; unquoted prefixes only get word-safe values.
        let typed = prefix.trim_start_matches(['"', '\'']);
        if typed.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<CommandSuggestion> = Vec::new();
        let quote = if prefix.starts_with(['"', '\'']) {
            prefix.chars().next().unwrap_or('"')
        } else {
            '\0'
        };
        state::read(|engine| {
            let mut patterns: Vec<String> = Vec::new();
            for group in engine.db.groups.values() {
                for pattern in group.nodes.keys() {
                    push_prefix(&mut patterns, pattern, typed);
                }
            }
            for user in engine.db.users.values() {
                for pattern in user.nodes.keys() {
                    push_prefix(&mut patterns, pattern, typed);
                }
            }
            for helper in ["*", "ruperms.admin"] {
                push_prefix(&mut patterns, helper, typed);
            }
            patterns.sort();
            patterns.dedup();
            for pattern in patterns.into_iter().take(20) {
                if quote != '\0' {
                    let text = format!("{}{}{}", quote, pattern, quote);
                    out.push(CommandSuggestion::new(text));
                } else if pattern.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+')
                }) {
                    out.push(CommandSuggestion::new(pattern));
                }
            }
        });
        out
    }
}

/// `<group:ruperms:group>`: an existing group name, completing from the
/// database.
pub(crate) struct GroupArgument;

impl CommandArgumentType for GroupArgument {
    fn kind(&self) -> CommandArgumentKind {
        CommandArgumentKind::Word
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        let name = input.trim().to_lowercase();
        if crate::core::model::valid_entity_name(&name) {
            Ok(name)
        } else {
            Err(CommandArgumentError::new(Text::literal(
                "group names use 1-32 letters, digits, '_' or '-'",
            )))
        }
    }

    fn suggest(&self, _sender: Option<&mod_api::CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        let typed = prefix.trim().to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        state::read(|engine| {
            for name in engine.db.groups.keys() {
                if name.starts_with(&typed) {
                    out.push(CommandSuggestion::with_tooltip(name.clone(), "RuPerms group"));
                }
            }
        });
        out
    }
}

/// `<parent:ruperms:group>`: the same group name set, for inheritance edges.
pub(crate) struct ParentArgument;

impl CommandArgumentType for ParentArgument {
    fn kind(&self) -> CommandArgumentKind {
        CommandArgumentKind::Word
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        GroupArgument.parse(input)
    }

    fn suggest(&self, sender: Option<&mod_api::CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        GroupArgument.suggest(sender, prefix)
    }
}

/// `<track:ruperms:track>`: a track name, completing from the database.
pub(crate) struct TrackArgument;

impl CommandArgumentType for TrackArgument {
    fn kind(&self) -> CommandArgumentKind {
        CommandArgumentKind::Word
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        let name = input.trim().to_lowercase();
        if crate::core::model::valid_entity_name(&name) {
            Ok(name)
        } else {
            Err(CommandArgumentError::new(Text::literal(
                "track names use 1-32 letters, digits, '_' or '-'",
            )))
        }
    }

    fn suggest(&self, _sender: Option<&mod_api::CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        let typed = prefix.trim().to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        state::read(|engine| {
            for name in engine.db.tracks.keys() {
                if name.starts_with(&typed) {
                    out.push(CommandSuggestion::with_tooltip(name.clone(), "RuPerms track"));
                }
            }
        });
        out
    }
}

/// `<user:ruperms:user>`: an online or known player. Accepts a UUID (plain
/// hex, hyphenated or urn form) or an account name RuPerms has seen; the
/// canonical value is always our hex key, so commands work for offline users.
pub(crate) struct UserArgument;

impl CommandArgumentType for UserArgument {
    fn kind(&self) -> CommandArgumentKind {
        CommandArgumentKind::Word
    }

    fn parse(&self, input: &str) -> Result<String, CommandArgumentError> {
        let input = input.trim();
        let hex = input
            .trim_start_matches("urn:minecraft:")
            .replace('-', "")
            .to_lowercase();
        if hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(hex);
        }
        let found = state::read(|engine| engine.db.user_by_name(input).map(String::from));
        found.ok_or_else(|| {
            CommandArgumentError::new(Text::literal(format!(
                "'{}' is not a UUID and no player with that name is known yet",
                input
            )))
        })
    }

    fn suggest(&self, _sender: Option<&mod_api::CommandSender>, prefix: &str) -> Vec<CommandSuggestion> {
        let typed = prefix.trim().to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        state::read(|engine| {
            for (key, user) in &engine.db.users {
                if let Some(name) = &user.name {
                    if name.to_lowercase().starts_with(&typed) {
                        out.push(CommandSuggestion::with_tooltip(
                            name.clone(),
                            format!("user {}", key),
                        ));
                    }
                }
            }
        });
        out
    }
}

/// `[state:ruperms:state]`: `true` / `false`.
pub(crate) fn state_argument() -> ChoiceArgument {
    ChoiceArgument::new(["true", "false"])
}

fn push_prefix(into: &mut Vec<String>, pattern: &str, typed: &str) {
    if pattern.starts_with(typed) {
        into.push(pattern.to_owned());
    }
}
