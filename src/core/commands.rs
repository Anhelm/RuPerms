//! The command surface, game-agnostic: routing, argument shaping, feedback
//! lines, and the mutation effects the glue layer applies (save, resend).
//!
//! The game already gates admin usages by the `ruperms.admin` node and the
//! console by usage level, but the dispatcher re-checks here for every
//! player-run admin command, so functions and command blocks cannot reach a
//! mutation through a stale tree. `rup info` is public (level 0) and shows the
//! sender's own groups.
//!
//! Routing reads action words from the literal path (`rup user group add`)
//! and values from named arguments the glue layer resolved.

use super::model::Database;

/// The named argument values the glue layer resolved for one run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args<'a> {
    /// The `<player:player>` argument's UUID (as our hex key).
    pub player: Option<&'a str>,
    /// The `<group:ruperms:group>` argument's name.
    pub group: Option<&'a str>,
    /// The second group value of `parent add|remove` (named `parent`).
    pub group_parent: Option<&'a str>,
    /// The `<node:ruperms:node>` argument's pattern (normalized).
    pub node: Option<&'a str>,
    /// The `[state:ruperms:state]` argument (`true`/`false`).
    pub state: Option<&'a str>,
    /// The `<track:ruperms:track>` argument's name.
    pub track: Option<&'a str>,
    /// The `[weight:integer]` argument.
    pub weight: Option<i64>,
}

/// Whether the command came from the console/RCON (always trusted) or a
/// player (subject to the admin node).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sender {
    /// Whether the sender passes the admin check. The glue layer computes
    /// this: `true` for the console, otherwise the node's answer, or the
    /// player's operator level at or above the configured fallback level.
    pub admin_ok: bool,
    /// The running player's UUID (empty for non-player sources).
    pub uuid: String,
}

/// A whole-command effect the glue layer performs after the core ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Re-read groups/users/tracks from disk.
    Reload,
    /// Re-seed groups missing from the database out of `groups.toml`.
    Import,
}

/// What a command did: feedback lines, whether to persist, and which online
/// players need their command tree resent.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub lines: Vec<String>,
    pub save: bool,
    pub resend: Vec<String>,
    pub op: Option<Op>,
}

impl Outcome {
    fn say(mut self, line: impl Into<String>) -> Outcome {
        self.lines.push(line.into());
        self
    }

    fn refuse(mut self, line: impl Into<String>) -> Outcome {
        self.lines.push(line.into());
        self
    }

    fn saved(mut self, affected: Vec<String>) -> Outcome {
        self.save = true;
        self.resend = affected;
        self
    }

    fn with_op(mut self, op: Op) -> Outcome {
        self.op = Some(op);
        self
    }
}

/// Runs one parsed `/rup …` line. `literals` is the full literal path
/// (`["rup", "user", "group", "add"]`); `args` holds the named values.
pub fn run(db: &mut Database, sender: Sender, literals: &[String], args: &Args<'_>) -> Outcome {
    let lit = |i: usize| -> Option<&str> { literals.get(i).map(|s| s.as_str()) };
    match lit(0) {
        Some("rup") | Some("permissions") => {}
        _ => return Outcome::default().refuse("unknown command"),
    }

    // `/rup info` is the public usage: everyone may see their own groups.
    if lit(1) == Some("info") {
        return if sender.uuid.is_empty() {
            Outcome::default().say("the console has no groups")
        } else {
            self_info(db, &sender.uuid)
        };
    }

    if !sender.admin_ok {
        return Outcome::default().refuse("you do not have permission to use this command");
    }

    match (lit(1), lit(2), lit(3)) {
        (None, _, _) | (Some("help"), _, _) => help(),
        (Some("reload"), _, _) => Outcome::default().with_op(Op::Reload),
        (Some("import"), _, _) => Outcome::default().with_op(Op::Import),

        (Some("user"), Some("info"), _) => match args.player {
            Some(uuid) => user_info(db, uuid),
            None => usage("rup user <player> info"),
        },
        (Some("user"), Some("group"), Some("add")) => {
            let (uuid, group) = want_user_group(args);
            match (uuid, group) {
                (Some(uuid), Some(group)) => match db.user_add_group(uuid, group) {
                    Ok(line) => Outcome::default().say(line).saved(db.members_of(group)),
                    Err(e) => Outcome::default().refuse(e),
                },
                (None, _) | (_, None) => usage("rup user <player> group add <group>"),
            }
        }
        (Some("user"), Some("group"), Some("remove")) => {
            let (uuid, group) = want_user_group(args);
            match (uuid, group) {
                (Some(uuid), Some(group)) => match db.user_remove_group(uuid, group) {
                    Ok(line) => Outcome::default().say(line).saved(db.members_of(group)),
                    Err(e) => Outcome::default().refuse(e),
                },
                (None, _) | (_, None) => usage("rup user <player> group remove <group>"),
            }
        }
        (Some("user"), Some("group"), _) => usage("rup user <player> group add|remove <group>"),
        (Some("user"), Some("parent"), Some("set")) => {
            let (uuid, group) = want_user_group(args);
            match (uuid, group) {
                (Some(uuid), Some(group)) => match db.user_set_primary(uuid, group) {
                    Ok(line) => Outcome::default().say(line).saved(db.members_of(group)),
                    Err(e) => Outcome::default().refuse(e),
                },
                (None, _) | (_, None) => usage("rup user <player> parent set <group>"),
            }
        }
        (Some("user"), Some("parent"), _) => usage("rup user <player> parent set <group>"),
        (Some("user"), Some("permission"), Some("set")) => {
            let (uuid, pattern) = want_user_node(args);
            match (uuid, pattern) {
                (Some(uuid), Some(pattern)) => {
                    match state_of(args) {
                        Ok(granted) => match db.user_set_node(uuid, pattern, granted) {
                            Ok((line, _)) => {
                                Outcome::default().say(line).saved(vec![uuid.to_owned()])
                            }
                            Err(e) => Outcome::default().refuse(e),
                        },
                        Err(e) => Outcome::default().refuse(e),
                    }
                }
                (None, _) | (_, None) => {
                    usage("rup user <player> permission set <node> [true|false]")
                }
            }
        }
        (Some("user"), Some("permission"), Some("unset")) => {
            let (uuid, pattern) = want_user_node(args);
            match (uuid, pattern) {
                (Some(uuid), Some(pattern)) => match db.user_unset_node(uuid, pattern) {
                    Ok(line) => Outcome::default().say(line).saved(vec![uuid.to_owned()]),
                    Err(e) => Outcome::default().refuse(e),
                },
                (None, _) | (_, None) => usage("rup user <player> permission unset <node>"),
            }
        }
        (Some("user"), Some("permission"), _) => {
            usage("rup user <player> permission set|unset <node> [true|false]")
        }
        (Some("user"), Some("clear"), _) => match args.player {
            Some(uuid) => match db.user_clear(uuid) {
                Ok(line) => Outcome::default().say(line).saved(vec![uuid.to_owned()]),
                Err(e) => Outcome::default().refuse(e),
            },
            None => usage("rup user <player> clear"),
        },
        (Some("user"), _, _) => usage("rup user <player> info|group|parent|permission|clear"),

        (Some("group"), Some("create"), _) => {
            let Some(name) = args.group else {
                return usage("rup group create <group> [weight]");
            };
            match db.group_create(name) {
                Err(e) => Outcome::default().refuse(e),
                Ok(line) => {
                    let mut out = Outcome::default().say(line);
                    if let Some(weight) = args.weight {
                        match db.group_set_weight(name, weight) {
                            Ok((line, _)) => out = out.say(line),
                            Err(e) => out = out.refuse(e),
                        }
                    }
                    out.saved(Vec::new())
                }
            }
        }
        (Some("group"), Some("delete"), _) => match args.group {
            Some(name) => match db.group_delete(name) {
                Ok((line, affected)) => Outcome::default().say(line).saved(affected),
                Err(e) => Outcome::default().refuse(e),
            },
            None => usage("rup group delete <group>"),
        },
        (Some("group"), Some("list"), _) => group_list(db),
        (Some("group"), Some("info"), _) => group_info(db, args.group),
        (Some("group"), Some("permission"), Some("set")) => {
            let (group, pattern) = want_group_node(args);
            match (group, pattern) {
                (Some(group), Some(pattern)) => match state_of(args) {
                    Ok(granted) => match db.group_set_node(group, pattern, granted) {
                        Ok((line, _, members)) => Outcome::default().say(line).saved(members),
                        Err(e) => Outcome::default().refuse(e),
                    },
                    Err(e) => Outcome::default().refuse(e),
                },
                (None, _) | (_, None) => {
                    usage("rup group <group> permission set <node> [true|false]")
                }
            }
        }
        (Some("group"), Some("permission"), Some("unset")) => {
            let (group, pattern) = want_group_node(args);
            match (group, pattern) {
                (Some(group), Some(pattern)) => match db.group_unset_node(group, pattern) {
                    Ok((line, members)) => Outcome::default().say(line).saved(members),
                    Err(e) => Outcome::default().refuse(e),
                },
                (None, _) | (_, None) => usage("rup group <group> permission unset <node>"),
            }
        }
        (Some("group"), Some("permission"), _) => {
            usage("rup group <group> permission set|unset <node> [true|false]")
        }
        (Some("group"), Some("parent"), Some("add")) => {
            // The child is the named <group> argument; the parent arrives in
            // the second <group> slot the usage names `parent`.
            let (child, parent) = want_group_parent(args);
            match (child, parent) {
                (Some(child), Some(parent)) => match db.group_add_parent(child, parent) {
                    Ok((line, members)) => Outcome::default().say(line).saved(members),
                    Err(e) => Outcome::default().refuse(e),
                },
                (None, _) | (_, None) => usage("rup group <group> parent add <parent>"),
            }
        }
        (Some("group"), Some("parent"), Some("remove")) => {
            let (child, parent) = want_group_parent(args);
            match (child, parent) {
                (Some(child), Some(parent)) => match db.group_remove_parent(child, parent) {
                    Ok((line, members)) => Outcome::default().say(line).saved(members),
                    Err(e) => Outcome::default().refuse(e),
                },
                (None, _) | (_, None) => usage("rup group <group> parent remove <parent>"),
            }
        }
        (Some("group"), Some("parent"), _) => {
            usage("rup group <group> parent add|remove <parent>")
        }
        (Some("group"), _, _) => usage("rup group create|delete|list|info|permission|parent"),

        (Some("track"), Some("list"), _) => track_list(db),
        (Some("track"), Some("promote"), _) => track_move(db, args, 1),
        (Some("track"), Some("demote"), _) => track_move(db, args, -1),
        (Some("track"), _, _) => usage("rup track list|promote|demote"),
        _ => help(),
    }
}

/// The user and the group value, or a usage line for the feedback.
fn want_user_group<'a>(args: &Args<'a>) -> (Option<&'a str>, Option<&'a str>) {
    if args.player.is_none() || args.group.is_none() {
        return (None, None);
    }
    (args.player, args.group)
}

/// The user and the node pattern value.
fn want_user_node<'a>(args: &Args<'a>) -> (Option<&'a str>, Option<&'a str>) {
    if args.player.is_none() || args.node.is_none() {
        return (None, None);
    }
    (args.player, args.node)
}

/// The group and the node pattern value.
fn want_group_node<'a>(args: &Args<'a>) -> (Option<&'a str>, Option<&'a str>) {
    if args.group.is_none() || args.node.is_none() {
        return (None, None);
    }
    (args.group, args.node)
}

/// The child group (`group`) and the parent group (`parent`).
fn want_group_parent<'a>(args: &Args<'a>) -> (Option<&'a str>, Option<&'a str>) {
    if args.group.is_none() || args.group_parent.is_none() {
        return (None, None);
    }
    (args.group, args.group_parent)
}

/// The `[state]` argument as a Boolean (`true` when absent).
fn state_of(args: &Args<'_>) -> Result<bool, String> {
    match args.state.unwrap_or("true") {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!("'{}' is not a boolean (true/false)", other)),
    }
}

fn usage(line: &str) -> Outcome {
    Outcome::default().refuse(format!("usage: {}", line))
}

fn help() -> Outcome {
    Outcome::default()
        .say("RuPerms — LuckPerms-style permissions for Horizon")
        .say("rup info — your own groups")
        .say("rup user <player> info|group add|remove|parent set|permission set|unset|clear")
        .say("rup group create|delete|list|info|permission set|unset|parent add|remove")
        .say("rup track list|promote|demote, rup reload, rup import")
}

fn self_info(db: &Database, uuid: &str) -> Outcome {
    let mut out = Outcome::default();
    out.lines
        .push(format!("your groups: {}", join(&db.effective_groups(uuid))));
    match db.users.get(uuid) {
        None => out.lines.push("personal nodes: none".to_owned()),
        Some(user) if user.nodes.is_empty() => {
            out.lines.push("personal nodes: none".to_owned())
        }
        Some(user) => {
            out.lines.push("personal nodes:".to_owned());
            for (pattern, granted) in &user.nodes {
                out.lines.push(format!("  {} = {}", pattern, granted));
            }
        }
    }
    out
}

fn user_info(db: &Database, uuid: &str) -> Outcome {
    let mut out = Outcome::default();
    match db.users.get(uuid) {
        None => {
            out.lines.push(format!("'{}' has no RuPerms record yet", uuid));
            return out;
        }
        Some(user) => {
            let name = user.name.as_deref().unwrap_or("(name unknown)");
            out.lines.push(format!("user {} ({}):", name, uuid));
            out.lines
                .push(format!("  direct groups: {}", join(&user.groups)));
            if let Some(primary) = &user.primary {
                out.lines.push(format!("  primary group: {}", primary));
            }
            out.lines.push(format!(
                "  effective groups: {}",
                join(&db.effective_groups(uuid))
            ));
            if user.nodes.is_empty() {
                out.lines.push("  personal nodes: none".to_owned());
            } else {
                out.lines.push("  personal nodes:".to_owned());
                for (pattern, granted) in &user.nodes {
                    out.lines.push(format!("    {} = {}", pattern, granted));
                }
            }
        }
    }
    out
}

fn group_list(db: &Database) -> Outcome {
    let mut names: Vec<String> = db.groups.keys().cloned().collect();
    names.sort();
    Outcome::default().say(format!("groups: {}", join(&names)))
}

fn group_info(db: &Database, name: Option<&str>) -> Outcome {
    let Some(name) = name else {
        return usage("rup group <group> info");
    };
    let mut out = Outcome::default();
    match db.groups.get(name) {
        None => out.lines.push(format!("group '{}' does not exist", name)),
        Some(def) => {
            out.lines.push(format!("group '{}':", name));
            if let Some(display) = &def.display_name {
                out.lines.push(format!("  display name: {}", display));
            }
            if let Some(prefix) = &def.prefix {
                out.lines.push(format!("  prefix: {}", prefix));
            }
            out.lines.push(format!("  weight: {}", def.weight));
            out.lines.push(format!("  parents: {}", join(&def.parents)));
            out.lines.push(format!(
                "  members (direct or inherited): {}",
                db.members_of(name).len()
            ));
            if def.nodes.is_empty() {
                out.lines.push("  nodes: none".to_owned());
            } else {
                out.lines.push("  nodes:".to_owned());
                for (pattern, granted) in &def.nodes {
                    out.lines.push(format!("    {} = {}", pattern, granted));
                }
            }
        }
    }
    out
}

fn track_list(db: &Database) -> Outcome {
    if db.tracks.is_empty() {
        return Outcome::default().say("no tracks are defined (edit tracks.json)");
    }
    let mut out = Outcome::default();
    for (name, ladder) in &db.tracks {
        out.lines.push(format!("track '{}': {}", name, join(ladder)));
    }
    out
}

fn track_move(db: &mut Database, args: &Args<'_>, step: i64) -> Outcome {
    let (Some(track), Some(uuid)) = (args.track, args.player) else {
        return usage("rup track promote|demote <track> <player>");
    };
    let ladder: Vec<String> = match db.tracks.get(track) {
        None => return Outcome::default().refuse(format!("track '{}' does not exist", track)),
        Some(ladder) => ladder.clone(),
    };
    if ladder.len() < 2 {
        return Outcome::default()
            .refuse(format!("track '{}' needs at least two groups", track));
    }
    // Current rung: the highest group of the ladder the user holds; promote
    // moves one up, demote one down.
    let held: Vec<usize> = ladder
        .iter()
        .enumerate()
        .filter(|(_, group)| db.user_chain(uuid).iter().any(|g| g == *group))
        .map(|(index, _)| index)
        .collect();
    let current = held.last().copied();
    let target = match current {
        None => {
            if step > 0 {
                0
            } else {
                return Outcome::default()
                    .refuse(format!("'{}' is not on track '{}'", uuid, track));
            }
        }
        Some(index) => {
            let next = index as i64 + step;
            if next < 0 {
                return Outcome::default()
                    .refuse(format!("'{}' is already at the bottom of '{}'", uuid, track));
            }
            if next as usize >= ladder.len() {
                return Outcome::default()
                    .refuse(format!("'{}' is already at the top of '{}'", uuid, track));
            }
            next as usize
        }
    };
    let target_group = ladder[target].clone();
    // Replace every ladder group the user holds with the target rung.
    let mut outcome = Outcome::default();
    let mut affected: Vec<String> = Vec::new();
    for group in &ladder {
        if db.user_chain(uuid).iter().any(|g| g == group) {
            if let Ok(line) = db.user_remove_group(uuid, group) {
                outcome.lines.push(line);
            }
        }
    }
    match db.user_add_group(uuid, &target_group) {
        Ok(line) => {
            outcome.lines.push(line);
            affected.push(uuid.to_owned());
        }
        Err(e) => return Outcome::default().refuse(e),
    }
    outcome.saved(affected)
}

fn join(items: &[String]) -> String {
    if items.is_empty() {
        "(none)".to_owned()
    } else {
        items.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sender(uuid: &str) -> Sender {
        Sender {
            admin_ok: true,
            uuid: uuid.to_owned(),
        }
    }

    fn console() -> Sender {
        Sender {
            admin_ok: true,
            uuid: String::new(),
        }
    }

    fn args<'a>(player: Option<&'a str>, group: Option<&'a str>) -> Args<'a> {
        Args {
            player,
            group,
            node: Some("essentials.fly"),
            state: Some("false"),
            track: Some("staff"),
            group_parent: Some("default"),
            weight: None,
        }
    }

    fn run_line(db: &mut Database, sender: Sender, line: &str, a: &Args<'_>) -> Outcome {
        let literals: Vec<String> = line.split_whitespace().map(String::from).collect();
        run(db, sender, &literals, a)
    }

    #[test]
    fn info_is_public_and_shows_own_groups() {
        let mut db = Database::new();
        db.user_set_name("u1", "Steve");
        db.group_create("vip").unwrap();
        db.user_add_group("u1", "vip").unwrap();
        let out = run_line(&mut db, sender("u1"), "rup info", &args(Some("u1"), None));
        assert!(out.lines.iter().any(|l| l.contains("vip")));
        let out = run_line(&mut db, console(), "rup info", &args(None, None));
        assert!(out.lines.iter().any(|l| l.contains("console has no groups")));
    }

    #[test]
    fn admin_check_blocks_mutations() {
        let mut db = Database::new();
        let sender = Sender {
            admin_ok: false,
            uuid: "u1".to_owned(),
        };
        let out = run_line(&mut db, sender, "rup group list", &args(None, None));
        assert!(out.lines.iter().any(|l| l.contains("do not have permission")));
    }

    #[test]
    fn group_create_delete_round_trip() {
        let mut db = Database::new();
        let out = run_line(&mut db, console(), "rup group create", &args(None, Some("vip")));
        assert!(out.lines.iter().any(|l| l.contains("created")));
        assert!(out.save);
        let out = run_line(&mut db, console(), "rup group delete", &args(None, Some("default")));
        assert!(out.lines.iter().any(|l| l.contains("cannot be deleted")));
        let out = run_line(&mut db, console(), "rup group delete", &args(None, Some("vip")));
        assert!(out.lines.iter().any(|l| l.contains("deleted")));
    }

    #[test]
    fn user_group_add_reports_members() {
        let mut db = Database::new();
        db.group_create("vip").unwrap();
        db.user_set_name("u1", "Steve");
        let out = run_line(&mut db, console(), "rup user group add", &args(Some("u1"), Some("vip")));
        assert!(out.lines.iter().any(|l| l.contains("added to group")));
        assert_eq!(out.resend, vec!["u1".to_owned()]);
        assert!(out.save);
        let out = run_line(&mut db, console(), "rup user group remove", &args(Some("u1"), Some("vip")));
        assert!(out.lines.iter().any(|l| l.contains("removed from group")));
    }

    #[test]
    fn permission_set_reports_and_saves() {
        let mut db = Database::new();
        db.user_set_name("u1", "Steve");
        let out = run_line(&mut db, console(), "rup user permission set", &args(Some("u1"), None));
        assert!(out.lines.iter().any(|l| l.contains("essentials.fly")));
        assert!(out.save);
        let answer = db.resolve("essentials.fly", "u1").unwrap();
        assert!(!answer.granted);
    }

    #[test]
    fn group_parent_add_sets_inheritance() {
        let mut db = Database::new();
        db.group_create("vip").unwrap();
        let out = run_line(
            &mut db,
            console(),
            "rup group parent add",
            &args(None, Some("vip")), // child vip, parent default
        );
        assert!(out.lines.iter().any(|l| l.contains("now inherits from")));
        let out = run_line(
            &mut db,
            console(),
            "rup group parent remove",
            &args(None, Some("vip")),
        );
        assert!(out.lines.iter().any(|l| l.contains("no longer inherits")));
    }

    #[test]
    fn track_promote_walks_the_ladder() {
        let mut db = Database::new();
        db.group_create("member").unwrap();
        db.group_create("mod").unwrap();
        db.group_create("admin").unwrap();
        db.tracks.insert(
            "staff".to_owned(),
            vec!["member".into(), "mod".into(), "admin".into()],
        );
        db.user_set_name("u1", "Steve");
        let out = run_line(&mut db, console(), "rup track promote", &args(Some("u1"), None));
        assert!(out.lines.iter().any(|l| l.contains("member")));
        let out = run_line(&mut db, console(), "rup track promote", &args(Some("u1"), None));
        assert!(out.lines.iter().any(|l| l.contains("mod")));
        let out = run_line(&mut db, console(), "rup track promote", &args(Some("u1"), None));
        assert!(out.lines.iter().any(|l| l.contains("admin")));
        let out = run_line(&mut db, console(), "rup track promote", &args(Some("u1"), None));
        assert!(out.lines.iter().any(|l| l.contains("already at the top")));
        let out = run_line(&mut db, console(), "rup track demote", &args(Some("u1"), None));
        assert!(out.lines.iter().any(|l| l.contains("mod")));
    }

    #[test]
    fn reload_and_import_report_ops() {
        let mut db = Database::new();
        let out = run_line(&mut db, console(), "rup reload", &args(None, None));
        assert_eq!(out.op, Some(Op::Reload));
        let out = run_line(&mut db, console(), "rup import", &args(None, None));
        assert_eq!(out.op, Some(Op::Import));
    }

    #[test]
    fn unknown_roots_refuse() {
        let mut db = Database::new();
        let out = run_line(&mut db, console(), "notlp info", &args(None, None));
        assert!(out.lines.iter().any(|l| l.contains("unknown command")));
    }
}
