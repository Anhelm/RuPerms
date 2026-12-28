//! The shipped defaults and the settings they parse into.

use super::model::{valid_entity_name, Database};
use super::toml_lite::{self, Document};

/// The default `config/ruperms/config.toml` the game writes when missing.
pub const DEFAULT_CONFIG_TOML: &str = r#"# RuPerms settings. See https://github.com/Anhelm/RuPerms.
# The prefix put in front of every RuPerms feedback line.
chat-prefix = "[RuPerms] "

# The group every player inherits when they have no other groups.
default-group = "default"

# Players at this operator level or above pass RuPerms' own admin re-check
# even without an explicit ruperms.admin grant (0 disables the shortcut).
op-fallback-level = 3
"#;

/// The default `config/ruperms/groups.toml` the game writes when missing.
/// It seeds `groups.json` on first start; `/rup import` re-adds groups that
/// are missing from `groups.json` out of this file.
pub const DEFAULT_GROUPS_TOML: &str = r#"# Default group definitions for RuPerms.
# These seed the server's groups.json on first start and on `/rup import`;
# groups.json stays the authoritative copy afterwards.
#
# Per group: `weight` (int, tie-breaker), `inherit` (parents), `nodes`
# (patterns; a trailing `.*` is a wildcard), `display-name`, `prefix`.

[groups.default]
weight = 0
nodes = []

[groups.vip]
weight = 10
inherit = ["default"]
nodes = ["essentials.fly", "essentials.hat"]
display-name = "VIP"
prefix = "[VIP] "

[groups.moderator]
weight = 20
inherit = ["vip"]
nodes = ["essentials.*", "minecraft.teleport.*"]

[groups.admin]
weight = 30
inherit = ["moderator"]
nodes = ["*"]
"#;

/// The settings the glue layer reads out of `config.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Prefix in front of every feedback line.
    pub prefix: String,
    /// The implicit group every player inherits.
    pub default_group: String,
    /// Operator level that passes the admin re-check without a grant.
    pub op_fallback_level: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            prefix: "[RuPerms] ".to_owned(),
            default_group: super::model::DEFAULT_GROUP.to_owned(),
            op_fallback_level: 3,
        }
    }
}

/// Parses `config.toml`; unknown values fall back to defaults, broken files
/// refuse with `"line N: …"` so the glue can log and keep the previous config.
pub fn parse_config(text: &str) -> Result<Config, String> {
    let doc = toml_lite::parse(text)?;
    Ok(config_from_document(&doc))
}

/// Applies a parsed document onto a config (shared by parse and reload).
pub fn config_from_document(doc: &Document) -> Config {
    let mut config = Config::default();
    if let Some(prefix) = doc.str("", "chat-prefix") {
        config.prefix = prefix.to_owned();
    }
    if let Some(group) = doc.str("", "default-group") {
        let group = group.trim().to_lowercase();
        if valid_entity_name(&group) {
            config.default_group = group;
        }
    }
    if let Some(level) = doc.int("", "op-fallback-level") {
        config.op_fallback_level = level.clamp(0, 4) as u8;
    }
    config
}

/// Parses `groups.toml` into group definitions and merges them into `db`,
/// refusing to overwrite groups that already exist there. Returns the names
/// of the groups that were added.
pub fn import_groups(db: &mut Database, text: &str) -> Result<Vec<String>, String> {
    let doc = toml_lite::parse(text)?;
    let mut added = Vec::new();
    for name in doc.tables("groups") {
        if db.groups.contains_key(&name) {
            continue;
        }
        if !valid_entity_name(&name) {
            return Err(format!("groups.toml: invalid group name '{}'", name));
        }
        let mut def = super::model::GroupDef::default();
        if let Some(weight) = doc.int(&format!("groups.{}", name), "weight") {
            def.weight = weight;
        }
        if let Some(parents) = doc.str_list(&format!("groups.{}", name), "inherit") {
            for parent in parents {
                let parent = parent.trim().to_lowercase();
                if !valid_entity_name(&parent) {
                    return Err(format!(
                        "groups.toml: group '{}': invalid parent '{}'",
                        name, parent
                    ));
                }
                def.parents.push(parent);
            }
        }
        if let Some(nodes) = doc.str_list(&format!("groups.{}", name), "nodes") {
            for node in nodes {
                let pattern = super::node::NodePattern::parse(&node)
                    .map_err(|e| format!("groups.toml: group '{}': '{}': {}", name, node, e.message()))?
                    .as_str()
                    .to_owned();
                // Defaults grant; a denial belongs in a comment for admins.
                def.nodes.insert(pattern, true);
            }
        }
        if let Some(display) = doc.str(&format!("groups.{}", name), "display-name") {
            def.display_name = Some(display.to_owned());
        }
        if let Some(prefix) = doc.str(&format!("groups.{}", name), "prefix") {
            def.prefix = Some(prefix.to_owned());
        }
        db.groups.insert(name.clone(), def);
        added.push(name);
    }
    added.sort();
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_parses() {
        let config = parse_config(DEFAULT_CONFIG_TOML).unwrap();
        assert_eq!(config.prefix, "[RuPerms] ");
        assert_eq!(config.default_group, "default");
        assert_eq!(config.op_fallback_level, 3);
    }

    #[test]
    fn broken_config_reports_the_line() {
        assert_eq!(
            parse_config("chat-prefix =\n"),
            Err("line 1: missing value".to_owned())
        );
    }

    #[test]
    fn default_groups_import() {
        let mut db = Database::new();
        let added = import_groups(&mut db, DEFAULT_GROUPS_TOML).unwrap();
        // `default` already exists, so it is not re-added; names come sorted.
        assert_eq!(
            added,
            vec!["admin".to_owned(), "moderator".to_owned(), "vip".to_owned()]
        );
        let admin = db.groups.get("admin").unwrap();
        assert_eq!(admin.weight, 30);
        assert!(admin.nodes.contains_key("*"));
        assert_eq!(admin.parents, vec!["moderator".to_owned()]);
        let vip = db.groups.get("vip").unwrap();
        assert_eq!(vip.display_name.as_deref(), Some("VIP"));
        assert_eq!(vip.prefix.as_deref(), Some("[VIP] "));
    }

    #[test]
    fn import_keeps_existing_groups() {
        let mut db = Database::new();
        db.group_set_node("default", "custom.node", false).unwrap();
        let added = import_groups(&mut db, DEFAULT_GROUPS_TOML).unwrap();
        assert!(!added.iter().any(|g| g == "default"));
        assert!(db.groups.get("default").unwrap().nodes.contains_key("custom.node"));
    }
}
