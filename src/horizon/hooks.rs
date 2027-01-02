//! The hook handlers the crate root's `Hooks` impl delegates to.

use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, CommandSource, Config, ConfigFile,
    ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent, Flow, HostSide, NodeDefault,
    PermissionError, PermissionNode, PermissionHandlerQueryEvent, PermissionValue,
    PermissionValueType, RegisterCommandsEvent, RegisterConfigsEvent, RegisterNodeCommandsEvent,
    Registrar, RunModCommandEvent, ServerHost, Text,
};

use super::args::{
    GroupArgument, NodeArgument, ParentArgument, TrackArgument, UserArgument, state_argument,
};
use super::state::{
    self, ADMIN_NODE, CONFIG_FILE, GROUPS_FILE, HANDLER_ID, MOD_ID,
};

// ----- registration ---------------------------------------------------------

pub(crate) fn register(r: &mut dyn Registrar, _cx: &mod_api::RegistrationContext) {
    r.register_command_argument("ruperms:node", NodeArgument);
    r.register_command_argument("ruperms:group", GroupArgument);
    r.register_command_argument("ruperms:parent", ParentArgument);
    r.register_command_argument("ruperms:track", TrackArgument);
    r.register_command_argument("ruperms:user", UserArgument);
    r.register_command_argument("ruperms:state", state_argument());
}

pub(crate) fn register_configs(_host: HostSide<'_>, event: &mut RegisterConfigsEvent<'_>) {
    event
        .configs
        .push(Config::new(MOD_ID, ConfigKind::Common, state::default_config_toml()).file(CONFIG_FILE));
    event.configs.push(
        Config::new(MOD_ID, ConfigKind::Server, state::default_groups_toml()).file(GROUPS_FILE),
    );
}

pub(crate) fn config_loading(_host: HostSide<'_>, event: &mut ConfigLoadingEvent<'_>) {
    apply_config(event.config);
}

pub(crate) fn config_reloading(_host: HostSide<'_>, event: &mut ConfigReloadingEvent<'_>) {
    apply_config(event.config);
}

fn apply_config(config: &ConfigFile) {
    if config.mod_id != MOD_ID {
        return;
    }
    match config.file.as_str() {
        CONFIG_FILE => match crate::core::defaults::parse_config(&config.text) {
            Ok(new_config) => {
                state::write(|engine| engine.config = new_config);
                log("config.toml applied");
            }
            Err(e) => log(format!("config.toml refused, keeping the previous one: {}", e)),
        },
        GROUPS_FILE => {
            *state::groups_toml_text()
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(config.text.clone());
            log("groups.toml stored (usable by /rup import)");
        }
        _ => {}
    }
}

// ----- lifecycle ------------------------------------------------------------

pub(crate) fn server_started(host: &mut dyn ServerHost, _event: &mut mod_api::ServerStartedEvent) {
    for note in state::load_database(host) {
        log(note);
    }
    if let Some(note) = state::save_database(host) {
        log(note);
    }
}

pub(crate) fn server_stopping(host: &mut dyn ServerHost, _event: &mut mod_api::ServerStoppingEvent) {
    if let Some(note) = state::save_database(host) {
        log(note);
    }
}

// ----- permission service ---------------------------------------------------

pub(crate) fn permission_gather_handler(
    _host: &mut dyn ServerHost,
    event: &mut mod_api::PermissionGatherHandlerEvent<'_>,
) {
    event.handlers.push(HANDLER_ID.to_owned());
}

pub(crate) fn permission_handler_query(
    host: &mut dyn ServerHost,
    event: &mut PermissionHandlerQueryEvent<'_>,
) -> Option<Result<PermissionValue, PermissionError>> {
    let key = state::uuid_key(event.uuid);
    let value_type = match event.node.value_type {
        PermissionValueType::Boolean => crate::core::engine::ValueType::Boolean,
        PermissionValueType::Integer => crate::core::engine::ValueType::Integer,
        PermissionValueType::String => crate::core::engine::ValueType::String,
        PermissionValueType::Text => crate::core::engine::ValueType::Text,
        // Non-exhaustive enum: an unknown future type falls back to string.
        _ => crate::core::engine::ValueType::String,
    };

    let resolved = state::read(|engine| {
        if !engine.loaded {
            return None;
        }
        Some(crate::core::engine::resolve(
            &engine.db,
            &key,
            &event.node.name,
            value_type,
        ))
    });
    let Some(resolved) = resolved else {
        // A query before the server started (no data files yet): fail closed.
        return Some(Err(PermissionError::HandlerFailed));
    };

    match resolved {
        Err(crate::core::engine::AnswerError::InvalidInput) => {
            Some(Err(PermissionError::InvalidInput))
        }
        Err(_) => Some(Err(PermissionError::WrongType)),
        Ok(crate::core::engine::Resolved::Answer(value, _answer)) => match value {
            crate::core::engine::Value::Boolean(granted) => {
                Some(Ok(PermissionValue::Boolean(granted)))
            }
            _ => Some(Err(PermissionError::WrongType)),
        },
        Ok(crate::core::engine::Resolved::Fallback) => {
            let value = match event.default {
                NodeDefault::Level(level) => {
                    let op = host.operator_level(event.uuid).unwrap_or(0);
                    PermissionValue::Boolean(op >= level.level())
                }
                NodeDefault::Nobody => PermissionValue::Boolean(false),
                NodeDefault::Value(value) => value.clone(),
                _ => PermissionValue::Boolean(false),
            };
            Some(Ok(value))
        }
    }
}

// ----- commands -------------------------------------------------------------

const ADMIN_USAGES: &[&str] = &[
    "rup user <user:ruperms:user> info",
    "rup user <user:ruperms:user> group add <group:ruperms:group>",
    "rup user <user:ruperms:user> group remove <group:ruperms:group>",
    "rup user <user:ruperms:user> parent set <group:ruperms:group>",
    "rup user <user:ruperms:user> permission set <node:ruperms:node> [state:ruperms:state]",
    "rup user <user:ruperms:user> permission unset <node:ruperms:node>",
    "rup user <user:ruperms:user> clear",
    "rup group create <group:ruperms:group> [weight:integer(0,1000)]",
    "rup group delete <group:ruperms:group>",
    "rup group list",
    "rup group <group:ruperms:group> info",
    "rup group <group:ruperms:group> permission set <node:ruperms:node> [state:ruperms:state]",
    "rup group <group:ruperms:group> permission unset <node:ruperms:node>",
    "rup group <group:ruperms:group> parent add <parent:ruperms:parent>",
    "rup group <group:ruperms:group> parent remove <parent:ruperms:parent>",
    "rup track list",
    "rup track promote <track:ruperms:track> <user:ruperms:user>",
    "rup track demote <track:ruperms:track> <user:ruperms:user>",
    "rup reload",
    "rup import",
];

pub(crate) fn register_commands(
    _host: &mut dyn ServerHost,
    event: &mut RegisterCommandsEvent<'_>,
) {
    // The public usages: help and one's own groups.
    event.commands.push(Command::new("rup"));
    event.commands.push(Command::new("rup info"));
}

pub(crate) fn register_node_commands(
    _host: &mut dyn ServerHost,
    event: &mut RegisterNodeCommandsEvent<'_>,
) {
    let admin = PermissionNode::new(ADMIN_NODE, PermissionValueType::Boolean);
    for usage in ADMIN_USAGES {
        event
            .commands
            .push(Command::op(usage, 3).with_node(&admin));
    }
}

pub(crate) fn run_mod_command(
    host: &mut dyn ServerHost,
    event: &mut RunModCommandEvent<'_>,
) -> Flow {
    let invocation: &CommandInvocation = event.command;
    let literals = invocation.literals.clone();
    // Pass foreign commands through: the chain stops at the first mod that
    // cancels, so swallowing someone else's `/ruc` breaks the other mods.
    if !matches!(
        literals.first().map(|s| s.as_str()),
        Some("rup") | Some("permissions")
    ) {
        return Flow::Continue;
    }

    let sender_uuid = match event.source {
        CommandSource::Player { player, .. } => state::uuid_key(player.uuid()),
        _ => String::new(),
    };
    let admin_ok = admin_check(host, event.source, &sender_uuid);

    let owned = owned_args(invocation);
    let args = crate::core::commands::Args {
        player: owned.player.as_deref(),
        group: owned.group.as_deref(),
        group_parent: owned.group_parent.as_deref(),
        node: owned.node.as_deref(),
        state: owned.state.as_deref(),
        track: owned.track.as_deref(),
        weight: owned.weight,
    };
    let sender = crate::core::commands::Sender {
        admin_ok,
        uuid: sender_uuid,
    };

    let outcome = state::write(|engine| {
        crate::core::commands::run(&mut engine.db, sender, &literals, &args)
    });

    // Effects the core cannot do itself: persist, reload, resend trees.
    if outcome.save {
        if let Some(note) = state::save_database(host) {
            log(note);
        }
    }
    match outcome.op {
        Some(crate::core::commands::Op::Reload) => {
            for note in state::load_database(host) {
                log(note);
            }
            if let Some(note) = state::save_database(host) {
                log(note);
            }
        }
        Some(crate::core::commands::Op::Import) => {
            for note in state::import_from_groups_toml() {
                log(note);
            }
            if let Some(note) = state::save_database(host) {
                log(note);
            }
        }
        None => {}
    }

    // Feedback: the source's chat, or the console/log pipeline.
    let prefix = state::read(|engine| engine.config.prefix.clone());
    for line in &outcome.lines {
        let text = Text::literal(format!("{}{}", prefix, line));
        match event.source {
            CommandSource::Player { player, .. } => {
                let _ = player.tell(host, text);
            }
            _ => {
                let _ = host.commands().feedback(text);
            }
        }
    }

    // Mutations change which usages the players' trees show.
    for key in &outcome.resend {
        if let Some(uuid) = state::uuid_of(key) {
            if let Some(player) = host.player(uuid) {
                let _ = host.player_resend_command_tree(player);
            }
        }
    }

    Flow::Cancel
}

/// Whether the source may run an admin command: a player needs the admin
/// node (or the operator-level fallback), every other source its level.
fn admin_check(_host: &mut dyn ServerHost, source: &CommandSource, key: &str) -> bool {
    match source {
        CommandSource::Player { permission, .. } => {
            let explicit = state::read(|engine| {
                if engine.loaded {
                    engine.db.resolve(ADMIN_NODE, key).map(|a| a.granted)
                } else {
                    None
                }
            });
            let fallback = state::read(|engine| engine.config.op_fallback_level);
            match explicit {
                Some(granted) => granted,
                None => permission.level() >= fallback,
            }
        }
        other => {
            let fallback = state::read(|engine| engine.config.op_fallback_level);
            other.permission().level() >= fallback
        }
    }
}

/// The named values one invocation carries.
struct OwnedArgs {
    player: Option<String>,
    group: Option<String>,
    group_parent: Option<String>,
    node: Option<String>,
    state: Option<String>,
    track: Option<String>,
    weight: Option<i64>,
}

fn owned_args(invocation: &CommandInvocation) -> OwnedArgs {
    let mut out = OwnedArgs {
        player: None,
        group: None,
        group_parent: None,
        node: None,
        state: None,
        track: None,
        weight: None,
    };
    let text_of = |value: &CommandArgumentValue| -> Option<String> {
        match value {
            CommandArgumentValue::String(text) => Some(text.clone()),
            CommandArgumentValue::Custom { value, .. } => Some(value.clone()),
            _ => None,
        }
    };
    for argument in &invocation.arguments {
        match argument.name.as_str() {
            "user" | "player" => match &argument.value {
                // The built-in player selector, when a usage names it.
                CommandArgumentValue::Player(player) => {
                    out.player = Some(state::uuid_key(player.uuid()))
                }
                other => out.player = text_of(other),
            },
            "group" => out.group = text_of(&argument.value),
            "parent" => out.group_parent = text_of(&argument.value),
            "node" => out.node = text_of(&argument.value),
            "state" => out.state = text_of(&argument.value),
            "track" => out.track = text_of(&argument.value),
            "weight" => {
                if let CommandArgumentValue::Integer(value) = argument.value {
                    out.weight = Some(value as i64);
                }
            }
            _ => {}
        }
    }
    out
}

// ----- players --------------------------------------------------------------

pub(crate) fn player_logged_in(
    host: &mut dyn ServerHost,
    event: &mut mod_api::PlayerLoggedInEvent<'_>,
) {
    let key = state::uuid_key(event.player);
    let changed = state::write(|engine| {
        let known = engine.db.users.get(&key).and_then(|user| user.name.clone());
        if known.as_deref() == Some(event.name) && engine.db.has_user(&key) {
            false
        } else {
            engine.db.user_set_name(&key, event.name);
            engine.dirty = true;
            true
        }
    });
    if changed {
        if let Some(note) = state::save_database(host) {
            log(note);
        }
    }
}

fn log(line: impl std::fmt::Display) {
    println!("ruperms: {}", line);
}
