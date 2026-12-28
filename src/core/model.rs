//! The permission database: groups, users, tracks, and LuckPerms-style
//! precedence resolution. Pure data — no host types — so everything here is
//! unit-testable without a running game.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::core::node::{normalize_query, NodePattern};
use crate::core::tristate::Tristate;

/// The group every user implicitly inherits.
pub const DEFAULT_GROUP: &str = "default";
/// The Boolean node Horizon uses to gate RuPerms' own admin commands.
pub const ADMIN_NODE: &str = "ruperms.admin";

/// Why a mutation was refused; the text goes straight to command feedback.
pub type Refused = String;

/// A named set of permission entries with inheritance and a weight.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupDef {
    /// Tie-breaker between groups: the higher weight wins.
    pub weight: i64,
    /// Groups this group inherits from, in declaration order.
    pub parents: Vec<String>,
    /// Normalized pattern → granted.
    pub nodes: BTreeMap<String, bool>,
    /// Optional display name shown by `/rup group info`.
    pub display_name: Option<String>,
    /// Optional chat prefix surfaced by `/rup user info`.
    pub prefix: Option<String>,
}

/// One player's permissions, keyed by UUID string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserDef {
    /// Last account name this server saw.
    pub name: Option<String>,
    /// Direct group memberships, in assignment order.
    pub groups: Vec<String>,
    /// The group a track ladder treats as the user's position.
    pub primary: Option<String>,
    /// Personal entries: normalized pattern → granted.
    pub nodes: BTreeMap<String, bool>,
}

/// The whole permission state of one server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Database {
    /// The group implicit membership falls back to (`default`).
    pub default_group: String,
    /// Every group.
    pub groups: BTreeMap<String, GroupDef>,
    /// Every known user, keyed by UUID string.
    pub users: BTreeMap<String, UserDef>,
    /// Promotion ladders: track name → ordered group list.
    pub tracks: BTreeMap<String, Vec<String>>,
}

/// Whether a name is a valid group or track name.
pub fn valid_entity_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A resolved entry: what answered, from where, and how specific it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The granted/denied value.
    pub granted: bool,
    /// The normalized pattern that answered.
    pub pattern: String,
    /// Where it came from: `"user"` or the group name.
    pub source: String,
}

impl Database {
    /// An empty database with the standard default group.
    pub fn new() -> Self {
        Self::with_default_group(DEFAULT_GROUP)
    }

    /// An empty database with a custom default group name.
    pub fn with_default_group(default_group: &str) -> Self {
        let mut db = Self {
            default_group: default_group.to_owned(),
            groups: BTreeMap::new(),
            users: BTreeMap::new(),
            tracks: BTreeMap::new(),
        };
        db.ensure_default_group();
        db
    }

    /// Makes sure the default group exists.
    pub fn ensure_default_group(&mut self) {
        let name = self.default_group.clone();
        self.groups.entry(name).or_default();
    }

    // ----- groups -------------------------------------------------------

    fn checked_group_name(name: &str) -> Result<String, Refused> {
        let name = name.trim().to_lowercase();
        if !valid_entity_name(&name) {
            return Err(format!(
                "'{}' is not a valid group name: use 1-32 letters, digits, '_' or '-'",
                name
            ));
        }
        Ok(name)
    }

    /// Creates a group.
    pub fn group_create(&mut self, name: &str) -> Result<String, Refused> {
        let name = Self::checked_group_name(name)?;
        if self.groups.contains_key(&name) {
            return Err(format!("group '{}' already exists", name));
        }
        self.groups.insert(name.clone(), GroupDef::default());
        Ok(format!("group '{}' created", name))
    }

    /// Deletes a group (the default group is protected).
    pub fn group_delete(&mut self, name: &str) -> Result<(String, Vec<String>), Refused> {
        let name = Self::checked_group_name(name)?;
        if name == self.default_group {
            return Err(format!("the default group '{}' cannot be deleted", name));
        }
        if self.groups.remove(&name).is_none() {
            return Err(format!("group '{}' does not exist", name));
        }
        let mut affected: Vec<String> = Vec::new();
        for (uuid, user) in self.users.iter_mut() {
            let before = user.groups.len();
            user.groups.retain(|g| g != &name);
            if user.primary.as_deref() == Some(name.as_str()) {
                user.primary = None;
            }
            if user.groups.len() != before {
                affected.push(uuid.clone());
            }
        }
        for group in self.groups.values_mut() {
            group.parents.retain(|p| p != &name);
        }
        for ladder in self.tracks.values_mut() {
            ladder.retain(|g| g != &name);
        }
        self.tracks.retain(|_, ladder| !ladder.is_empty());
        affected.sort();
        affected.dedup();
        Ok((format!("group '{}' deleted", name), affected))
    }

    /// Sets a group's weight.
    pub fn group_set_weight(&mut self, name: &str, weight: i64) -> Result<(String, Vec<String>), Refused> {
        let name = Self::checked_group_name(name)?;
        let group = self
            .groups
            .get_mut(&name)
            .ok_or_else(|| format!("group '{}' does not exist", name))?;
        group.weight = weight;
        Ok((
            format!("group '{}' weight set to {}", name, weight),
            Self::members_of(self, &name),
        ))
    }

    /// Sets (or replaces) an entry on a group.
    pub fn group_set_node(
        &mut self,
        name: &str,
        pattern: &str,
        granted: bool,
    ) -> Result<(String, NodePattern, Vec<String>), Refused> {
        let name = Self::checked_group_name(name)?;
        let pattern = NodePattern::parse(pattern).map_err(|e| e.message().to_owned())?;
        let group = self
            .groups
            .get_mut(&name)
            .ok_or_else(|| format!("group '{}' does not exist", name))?;
        group
            .nodes
            .insert(pattern.as_str().to_owned(), granted);
        Ok((
            format!(
                "group '{}': '{}' set to {}",
                name,
                pattern.as_str(),
                Tristate::from_bool(granted).as_str()
            ),
            pattern,
            Self::members_of(self, &name),
        ))
    }

    /// Removes an entry from a group (an exact stored pattern).
    pub fn group_unset_node(
        &mut self,
        name: &str,
        pattern: &str,
    ) -> Result<(String, Vec<String>), Refused> {
        let name = Self::checked_group_name(name)?;
        let pattern = NodePattern::parse(pattern).map_err(|e| e.message().to_owned())?;
        let group = self
            .groups
            .get_mut(&name)
            .ok_or_else(|| format!("group '{}' does not exist", name))?;
        if group.nodes.remove(pattern.as_str()).is_none() {
            return Err(format!(
                "group '{}' has no entry '{}' to unset",
                name,
                pattern.as_str()
            ));
        }
        Ok((
            format!(
                "group '{}': '{}' unset",
                name,
                pattern.as_str()
            ),
            Self::members_of(self, &name),
        ))
    }

    /// Adds an inheritance edge `child` → `parent`.
    pub fn group_add_parent(&mut self, child: &str, parent: &str) -> Result<(String, Vec<String>), Refused> {
        let child = Self::checked_group_name(child)?;
        let parent = Self::checked_group_name(parent)?;
        if child == parent {
            return Err("a group cannot inherit from itself".to_owned());
        }
        if !self.groups.contains_key(&parent) {
            return Err(format!("group '{}' does not exist", parent));
        }
        if self.group_chain_of(&child).contains(&parent) {
            return Err(format!(
                "'{}' already inherits from '{}' (or that edge would make a cycle)",
                child, parent
            ));
        }
        let group = self
            .groups
            .get_mut(&child)
            .ok_or_else(|| format!("group '{}' does not exist", child))?;
        if group.parents.contains(&parent) {
            return Err(format!(
                "'{}' already lists '{}' as a parent",
                child, parent
            ));
        }
        group.parents.push(parent.clone());
        Ok((
            format!("'{}' now inherits from '{}'", child, parent),
            Self::members_of(self, &child),
        ))
    }

    /// Removes an inheritance edge `child` → `parent`.
    pub fn group_remove_parent(&mut self, child: &str, parent: &str) -> Result<(String, Vec<String>), Refused> {
        let child = Self::checked_group_name(child)?;
        let parent = Self::checked_group_name(parent)?;
        let group = self
            .groups
            .get_mut(&child)
            .ok_or_else(|| format!("group '{}' does not exist", child))?;
        let before = group.parents.len();
        group.parents.retain(|p| p != &parent);
        if group.parents.len() == before {
            return Err(format!(
                "'{}' does not inherit from '{}'",
                child, parent
            ));
        }
        Ok((
            format!("'{}' no longer inherits from '{}'", child, parent),
            Self::members_of(self, &child),
        ))
    }

    /// The groups a group's inheritance reaches, breadth-first, cycle-safe.
    pub fn group_chain_of(&self, group: &str) -> Vec<String> {
        let mut chain: Vec<String> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        if self.groups.contains_key(group) {
            seen.insert(group.to_owned());
            queue.push_back(group.to_owned());
        }
        while let Some(name) = queue.pop_front() {
            chain.push(name.clone());
            if let Some(def) = self.groups.get(&name) {
                for parent in &def.parents {
                    if self.groups.contains_key(parent) && seen.insert(parent.clone()) {
                        queue.push_back(parent.clone());
                    }
                }
            }
        }
        chain
    }

    // ----- users --------------------------------------------------------

    /// Makes sure the user record exists and returns its UUID key.
    pub fn user_ensure(&mut self, uuid: &str) -> &mut UserDef {
        self.users.entry(uuid.to_owned()).or_default()
    }

    /// Whether the UUID has a record.
    pub fn has_user(&self, uuid: &str) -> bool {
        self.users.contains_key(uuid)
    }

    /// Records a user's last seen name (creating the record if needed).
    pub fn user_set_name(&mut self, uuid: &str, name: &str) {
        let user = self.user_ensure(uuid);
        user.name = Some(name.to_owned());
    }

    /// Looks up a UUID by last known account name (case-insensitive).
    pub fn user_by_name(&self, name: &str) -> Option<&str> {
        let needle = name.to_lowercase();
        for (uuid, user) in &self.users {
            if let Some(known) = user.name.as_deref() {
                if known.eq_ignore_ascii_case(&needle) {
                    return Some(uuid.as_str());
                }
            }
        }
        None
    }

    /// Adds a user to a group.
    pub fn user_add_group(&mut self, uuid: &str, group: &str) -> Result<String, Refused> {
        let group = Self::checked_group_name(group)?;
        if !self.groups.contains_key(&group) {
            return Err(format!("group '{}' does not exist", group));
        }
        let user = self.user_ensure(uuid);
        if user.groups.contains(&group) {
            return Err(format!(
                "'{}' is already in group '{}'",
                user.name.as_deref().unwrap_or(uuid),
                group
            ));
        }
        user.groups.push(group.clone());
        Ok(format!(
            "'{}' added to group '{}'",
            user.name.as_deref().unwrap_or(uuid),
            group
        ))
    }

    /// Removes a user from a group.
    pub fn user_remove_group(&mut self, uuid: &str, group: &str) -> Result<String, Refused> {
        let group = Self::checked_group_name(group)?;
        let user = self
            .users
            .get_mut(uuid)
            .ok_or_else(|| "unknown user (they need to join once, or edit users.json)".to_owned())?;
        let before = user.groups.len();
        user.groups.retain(|g| g != &group);
        if user.groups.len() == before {
            return Err(format!(
                "'{}' is not in group '{}'",
                user.name.as_deref().unwrap_or(uuid),
                group
            ));
        }
        if user.primary.as_deref() == Some(group.as_str()) {
            user.primary = None;
        }
        Ok(format!(
            "'{}' removed from group '{}'",
            user.name.as_deref().unwrap_or(uuid),
            group
        ))
    }

    /// Sets the user's primary group (adding membership if needed).
    pub fn user_set_primary(&mut self, uuid: &str, group: &str) -> Result<String, Refused> {
        let group = Self::checked_group_name(group)?;
        if !self.groups.contains_key(&group) {
            return Err(format!("group '{}' does not exist", group));
        }
        let user = self.user_ensure(uuid);
        let message;
        if !user.groups.contains(&group) {
            user.groups.push(group.clone());
        }
        user.primary = Some(group);
        message = format!(
            "'{}' primary group set to '{}'",
            user.name.as_deref().unwrap_or(uuid),
            user.primary.as_deref().unwrap_or_default()
        );
        Ok(message)
    }

    /// Sets (or replaces) a personal entry.
    pub fn user_set_node(
        &mut self,
        uuid: &str,
        pattern: &str,
        granted: bool,
    ) -> Result<(String, NodePattern), Refused> {
        let pattern = NodePattern::parse(pattern).map_err(|e| e.message().to_owned())?;
        let user = self.user_ensure(uuid);
        user.nodes
            .insert(pattern.as_str().to_owned(), granted);
        Ok((
            format!(
                "'{}': '{}' set to {}",
                user.name.as_deref().unwrap_or(uuid),
                pattern.as_str(),
                Tristate::from_bool(granted).as_str()
            ),
            pattern,
        ))
    }

    /// Removes a personal entry (an exact stored pattern).
    pub fn user_unset_node(&mut self, uuid: &str, pattern: &str) -> Result<String, Refused> {
        let pattern = NodePattern::parse(pattern).map_err(|e| e.message().to_owned())?;
        let user = self
            .users
            .get_mut(uuid)
            .ok_or_else(|| "unknown user".to_owned())?;
        if user.nodes.remove(pattern.as_str()).is_none() {
            return Err(format!(
                "'{}' has no personal entry '{}'",
                user.name.as_deref().unwrap_or(uuid),
                pattern.as_str()
            ));
        }
        Ok(format!(
            "'{}': '{}' unset",
            user.name.as_deref().unwrap_or(uuid),
            pattern.as_str()
        ))
    }

    /// Deletes the user's record entirely.
    pub fn user_clear(&mut self, uuid: &str) -> Result<String, Refused> {
        let removed = self
            .users
            .remove(uuid)
            .ok_or_else(|| "unknown user".to_owned())?;
        Ok(format!(
            "'{}' cleared (all groups and personal nodes removed)",
            removed.name.as_deref().unwrap_or(uuid)
        ))
    }

    /// The user's effective group chain: direct groups breadth-first, then the
    /// default group, then inherited parents. Existing groups only.
    pub fn user_chain(&self, uuid: &str) -> Vec<String> {
        let mut chain: Vec<String> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        let enqueue = |name: &str, seen: &mut BTreeSet<String>, queue: &mut VecDeque<String>| {
            if self.groups.contains_key(name) && seen.insert(name.to_owned()) {
                queue.push_back(name.to_owned());
            }
        };
        if let Some(user) = self.users.get(uuid) {
            for group in &user.groups {
                enqueue(group, &mut seen, &mut queue);
            }
        }
        enqueue(&self.default_group, &mut seen, &mut queue);
        while let Some(name) = queue.pop_front() {
            chain.push(name.clone());
            if let Some(def) = self.groups.get(&name) {
                for parent in &def.parents {
                    enqueue(parent, &mut seen, &mut queue);
                }
            }
        }
        chain
    }

    /// The user's effective groups as a sorted, deduplicated display list.
    pub fn effective_groups(&self, uuid: &str) -> Vec<String> {
        let mut names = self.user_chain(uuid);
        names.sort();
        names.dedup();
        names
    }

    /// Every user whose effective chain contains `group`.
    pub fn members_of(&self, group: &str) -> Vec<String> {
        let mut affected: Vec<String> = Vec::new();
        for (uuid, _) in &self.users {
            if self.user_chain(uuid).iter().any(|g| g == group) {
                affected.push(uuid.clone());
            }
        }
        affected
    }

    // ----- resolution ---------------------------------------------------

    /// Resolves the (normalized) node for the user: `None` when no stored
    /// entry answers, so the caller applies the node's declared default.
    ///
    /// Precedence: a more specific pattern beats a less specific one; the
    /// user's own entries beat every group; between groups the higher weight
    /// wins; remaining ties go to the entry collected first (the user's first
    /// stored entry, then the group closest in inheritance order).
    pub fn resolve(&self, node: &str, uuid: &str) -> Option<Answer> {
        let node = normalize_query(node);
        let mut best: Option<Candidate> = None;

        if let Some(user) = self.users.get(uuid) {
            for (pattern, granted) in &user.nodes {
                if pattern_matches(pattern, &node) {
                    let cand = Candidate {
                        specificity: pattern_specificity(pattern),
                        priority: i64::MAX,
                        order: 0,
                        granted: *granted,
                        pattern: pattern.clone(),
                        source: "user".to_owned(),
                    };
                    best = Some(keep_winner(best, cand));
                }
            }
        }

        let chain = self.user_chain(uuid);
        for (position, group) in chain.iter().enumerate() {
            if let Some(def) = self.groups.get(group) {
                for (pattern, granted) in &def.nodes {
                    if pattern_matches(pattern, &node) {
                        let cand = Candidate {
                            specificity: pattern_specificity(pattern),
                            priority: def.weight,
                            order: position as u64 + 1,
                            granted: *granted,
                            pattern: pattern.clone(),
                            source: group.clone(),
                        };
                        best = Some(keep_winner(best, cand));
                    }
                }
            }
        }

        best.map(|cand| Answer {
            granted: cand.granted,
            pattern: cand.pattern,
            source: cand.source,
        })
    }
}

/// One matching entry during resolution.
struct Candidate {
    specificity: u8,
    priority: i64,
    order: u64,
    granted: bool,
    pattern: String,
    source: String,
}

/// Keeps whichever candidate wins under the documented precedence.
fn keep_winner(best: Option<Candidate>, cand: Candidate) -> Candidate {
    match best {
        None => cand,
        Some(existing) => {
            if cand_beats_existing(&existing, &cand) {
                cand
            } else {
                existing
            }
        }
    }
}

fn cand_beats_existing(existing: &Candidate, cand: &Candidate) -> bool {
    if cand.specificity != existing.specificity {
        return cand.specificity > existing.specificity;
    }
    if cand.priority != existing.priority {
        return cand.priority > existing.priority;
    }
    cand.order < existing.order
}

fn pattern_matches(pattern: &str, node: &str) -> bool {
    match NodePattern::parse(pattern) {
        Ok(p) => p.matches(node),
        Err(_) => false,
    }
}

fn pattern_specificity(pattern: &str) -> u8 {
    match NodePattern::parse(pattern) {
        Ok(p) => p.specificity(),
        Err(_) => 0,
    }
}
