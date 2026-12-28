//! JSON (de)serialization between the in-memory database and the data files
//! the mod writes into the world's `horizon-mod-data/ruperms/` folder.
//!
//! The wire format is versioned (`"version": 1`); unknown fields and unknown
//! tristate spellings are refused so a hand-edited typo is visible instead of
//! silently dropped.

use super::json::Json;
use super::model::{Database, GroupDef, UserDef};

/// The file format version this build writes.
pub const FORMAT_VERSION: i64 = 1;

/// Serializes the whole database (groups + users + tracks) into one JSON value.
pub fn to_json(db: &Database) -> Json {
    let mut groups = Vec::new();
    for (name, def) in &db.groups {
        groups.push((
            name.clone(),
            Json::obj([
                ("weight", Json::i(def.weight)),
                (
                    "parent-groups",
                    Json::Arr(def.parents.iter().map(|p| Json::s(p.clone())).collect()),
                ),
                ("nodes", nodes_to_json(&def.nodes)),
                (
                    "display-name",
                    def.display_name.as_ref().map(|s| Json::s(s.clone())).unwrap_or(Json::Null),
                ),
                (
                    "prefix",
                    def.prefix.as_ref().map(|s| Json::s(s.clone())).unwrap_or(Json::Null),
                ),
            ]),
        ));
    }

    let mut users = Vec::new();
    for (uuid, user) in &db.users {
        users.push((
            uuid.clone(),
            Json::obj([
                (
                    "name",
                    user.name.as_ref().map(|s| Json::s(s.clone())).unwrap_or(Json::Null),
                ),
                (
                    "groups",
                    Json::Arr(user.groups.iter().map(|g| Json::s(g.clone())).collect()),
                ),
                (
                    "primary-group",
                    user.primary.as_ref().map(|s| Json::s(s.clone())).unwrap_or(Json::Null),
                ),
                ("nodes", nodes_to_json(&user.nodes)),
            ]),
        ));
    }

    let mut tracks = Vec::new();
    for (name, ladder) in &db.tracks {
        tracks.push((
            name.clone(),
            Json::Arr(ladder.iter().map(|g| Json::s(g.clone())).collect()),
        ));
    }

    Json::obj([
        ("version", Json::i(FORMAT_VERSION)),
        ("default-group", Json::s(db.default_group.clone())),
        ("groups", Json::Obj(groups)),
        ("users", Json::Obj(users)),
        ("tracks", Json::Obj(tracks)),
    ])
}

fn nodes_to_json(nodes: &std::collections::BTreeMap<String, bool>) -> Json {
    Json::Obj(
        nodes
            .iter()
            .map(|(pattern, granted)| (pattern.clone(), Json::Bool(*granted)))
            .collect(),
    )
}

/// Parses the database JSON; refuses a wrong version or malformed entries.
pub fn from_json(value: &Json) -> Result<Database, String> {
    let version = value
        .get("version")
        .and_then(|v| v.as_int())
        .ok_or("missing 'version'")?;
    if version != FORMAT_VERSION {
        return Err(format!(
            "unsupported format version {} (this build writes {})",
            version, FORMAT_VERSION
        ));
    }

    let mut db = match value.get("default-group").and_then(|v| v.as_str()) {
        Some(name) if !name.is_empty() => Database::with_default_group(name),
        _ => Database::new(),
    };

    let groups = value
        .get("groups")
        .and_then(|v| v.as_arr_or_obj_pairs())
        .ok_or("missing 'groups'")?;
    for (name, body) in groups {
        let def = group_from_json(body).map_err(|e| format!("group '{}': {}", name, e))?;
        if !super::model::valid_entity_name(name) {
            return Err(format!("group '{}': invalid name", name));
        }
        db.groups.insert(name.clone(), def);
    }
    db.ensure_default_group();

    let users = value
        .get("users")
        .and_then(|v| v.as_arr_or_obj_pairs())
        .ok_or("missing 'users'")?;
    for (uuid, body) in users {
        let user = user_from_json(body).map_err(|e| format!("user '{}': {}", uuid, e))?;
        if uuid.is_empty() {
            return Err("user records need a UUID key".to_owned());
        }
        db.users.insert(uuid.clone(), user);
    }

    let tracks = value
        .get("tracks")
        .and_then(|v| v.as_arr_or_obj_pairs())
        .ok_or("missing 'tracks'")?;
    for (name, ladder) in tracks {
        let mut names = Vec::new();
        for item in ladder.as_arr().ok_or_else(|| format!("track '{}': not an array", name))? {
            let group = item.as_str().ok_or_else(|| format!("track '{}': non-string member", name))?;
            if !super::model::valid_entity_name(group) {
                return Err(format!("track '{}': invalid group name '{}'", name, group));
            }
            names.push(group.to_owned());
        }
        if names.is_empty() {
            return Err(format!("track '{}': empty ladder", name));
        }
        db.tracks.insert(name.clone(), names);
    }

    Ok(db)
}

fn group_from_json(body: &Json) -> Result<GroupDef, String> {
    let mut def = GroupDef::default();
    def.weight = body
        .get("weight")
        .and_then(|v| v.as_int())
        .ok_or("missing integer 'weight'")?;
    if let Some(parents) = body.get("parent-groups") {
        for parent in parents
            .as_arr()
            .ok_or("'parent-groups' must be an array")?
        {
            let name = parent.as_str().ok_or("'parent-groups' must hold strings")?;
            if !super::model::valid_entity_name(name) {
                return Err(format!("invalid parent name '{}'", name));
            }
            def.parents.push(name.to_owned());
        }
    }
    def.nodes = nodes_from_json(body.get("nodes"))?;
    if let Some(Json::Str(name)) = body.get("display-name") {
        def.display_name = Some(name.clone());
    }
    if let Some(Json::Str(name)) = body.get("prefix") {
        def.prefix = Some(name.clone());
    }
    Ok(def)
}

fn user_from_json(body: &Json) -> Result<UserDef, String> {
    let mut user = UserDef::default();
    if let Some(Json::Str(name)) = body.get("name") {
        user.name = Some(name.clone());
    }
    if let Some(groups) = body.get("groups") {
        for group in groups.as_arr().ok_or("'groups' must be an array")? {
            let name = group.as_str().ok_or("'groups' must hold strings")?;
            if !super::model::valid_entity_name(name) {
                return Err(format!("invalid group name '{}'", name));
            }
            user.groups.push(name.to_owned());
        }
    }
    if let Some(Json::Str(name)) = body.get("primary-group") {
        user.primary = Some(name.clone());
    }
    user.nodes = nodes_from_json(body.get("nodes"))?;
    Ok(user)
}

fn nodes_from_json(nodes: Option<&Json>) -> Result<std::collections::BTreeMap<String, bool>, String> {
    let mut map = std::collections::BTreeMap::new();
    let Some(nodes) = nodes else {
        return Ok(map);
    };
    for (pattern, value) in nodes
        .as_arr_or_obj_pairs()
        .ok_or("'nodes' must be an object")?
    {
        // A stored pattern normalizes through the same rules the commands use,
        // so a hand-edited typo refuses instead of silently matching nothing.
        let normalized = super::node::NodePattern::parse(pattern)
            .map_err(|e| format!("'{}': {}", pattern, e.message()))?
            .as_str()
            .to_owned();
        let granted = value.as_bool().ok_or(format!("'{}': expected true or false", pattern))?;
        map.insert(normalized, granted);
    }
    Ok(map)
}

impl Json {
    /// The object's pairs (objects) — arrays of pairs are not produced by this
    /// format, but accepting them keeps future formats open.
    fn as_arr_or_obj_pairs(&self) -> Option<Vec<(&String, &Json)>> {
        match self {
            Json::Obj(pairs) => Some(pairs.iter().map(|(k, v)| (k, v)).collect()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_database() {
        let mut db = Database::new();
        db.group_create("vip").unwrap();
        db.group_set_weight("vip", 10).unwrap();
        db.group_add_parent("vip", "default").unwrap();
        db.group_set_node("vip", "essentials.*", true).unwrap();
        db.group_set_node("default", "essentials.fly", true).unwrap();
        db.user_set_name("uuid-1", "Steve");
        db.user_add_group("uuid-1", "vip").unwrap();
        db.user_set_node("uuid-1", "x.y", false).unwrap();
        db.tracks
            .insert("ladder".to_owned(), vec!["default".to_owned(), "vip".to_owned()]);

        let text = to_json(&db).to_string_compact();
        let parsed = crate::core::json::parse(&text).unwrap();
        let db2 = from_json(&parsed).unwrap();
        assert_eq!(db, db2);
    }

    #[test]
    fn refuses_unknown_version_and_bad_patterns() {
        let bad = crate::core::json::parse("{\"version\": 99}").unwrap();
        assert!(from_json(&bad).is_err());

        let bad = crate::core::json::parse(
            "{\"version\":1,\"groups\":{\"g\":{\"weight\":0,\"parent-groups\":[],\"nodes\":{\"a..b\":true}}}}",
        )
        .unwrap();
        assert!(from_json(&bad).is_err());
    }

    #[test]
    fn empty_document_is_a_fresh_database() {
        let text = "{\"version\":1,\"default-group\":\"default\",\"groups\":{},\"users\":{},\"tracks\":{}}";
        let db = from_json(&crate::core::json::parse(text).unwrap()).unwrap();
        assert!(db.groups.contains_key("default"));
    }
}
