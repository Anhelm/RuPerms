//! The typed answer surface: what `permission_handler_query` needs from the engine.

use super::model::{Answer, Database};
use super::node::NodePattern;

/// The value types a node can answer with (mirrors Horizon's `PermissionValueType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    Boolean,
    Integer,
    String,
    Text,
}

/// A typed answer (mirrors Horizon's `PermissionValue`).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Boolean(bool),
    Integer(i64),
    String(String),
    /// A text answer; the mod renders it as a literal component.
    Text(String),
}

impl Value {
    /// The value type this answer has.
    pub fn value_type(&self) -> ValueType {
        match self {
            Value::Boolean(_) => ValueType::Boolean,
            Value::Integer(_) => ValueType::Integer,
            Value::String(_) => ValueType::String,
            Value::Text(_) => ValueType::Text,
        }
    }
}

/// The default a node was declared with (mirrors Horizon's `NodeDefault`).
#[derive(Clone, Debug, PartialEq)]
pub enum NodeDefault {
    /// A Boolean node granted to players whose operator level is at least `n`.
    Level(u8),
    /// A Boolean node granted to no one.
    Nobody,
    /// Any other node: this value.
    Value(Value),
}

/// Why a query could not be answered (mirrors the `PermissionError` cases a
/// handler can produce).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerError {
    /// The node name breaks Horizon's naming rule.
    InvalidInput,
    /// The node's value type does not match what the storage answered with.
    WrongType,
}

/// The resolution result: an answer, or the reason the declared default must
/// decide.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    /// A definite answer with the matching entry that decided it.
    Answer(Value, Answer),
    /// No stored entry answered the node: answer from the declared default.
    Fallback,
}

/// Answers `node` (of type `ty`) for `uuid`.
///
/// Boolean nodes resolve through the full precedence engine. Integer, string
/// and text nodes have no LuckPerms-style storage (a permissions plugin owns
/// yes/no decisions); they answer from the node's declared default, exactly
/// like Horizon's built-in handler.
pub fn resolve(db: &Database, uuid: &str, node: &str, ty: ValueType) -> Result<Resolved, AnswerError> {
    // The queried node is always an exact name: a wildcard in a query is
    // invalid input, not a pattern.
    let pattern = NodePattern::parse(node).map_err(|_| AnswerError::InvalidInput)?;
    if pattern.is_wildcard() {
        return Err(AnswerError::InvalidInput);
    }
    match ty {
        ValueType::Boolean => {
            match db.resolve(pattern.as_str(), uuid) {
                Some(answer) => Ok(Resolved::Answer(Value::Boolean(answer.granted), answer)),
                None => Ok(Resolved::Fallback),
            }
        }
        ValueType::Integer | ValueType::String | ValueType::Text => Ok(Resolved::Fallback),
    }
}

/// Turns an engine result into a final answer given the node's declared default.
///
/// `op_level` is the querying player's operator level (`None` for sources
/// without a player behind them); it decides `NodeDefault::Level`.
pub fn finalize(
    resolved: Resolved,
    default: &NodeDefault,
    op_level: Option<u8>,
) -> Result<Value, AnswerError> {
    match resolved {
        Resolved::Answer(value, _) => {
            let default_ty = match default {
                NodeDefault::Level(_) | NodeDefault::Nobody => ValueType::Boolean,
                NodeDefault::Value(value) => value.value_type(),
            };
            if value.value_type() != default_ty {
                // A stored answer of another type than the node's declared one
                // is refused, never read as a denial.
                return Err(AnswerError::WrongType);
            }
            Ok(value)
        }
        Resolved::Fallback => match default {
            NodeDefault::Level(level) => Ok(Value::Boolean(op_level.unwrap_or(0) >= *level)),
            NodeDefault::Nobody => Ok(Value::Boolean(false)),
            NodeDefault::Value(value) => Ok(value.clone()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Database {
        let mut db = Database::new();
        db.group_set_node("default", "essentials.fly", true).unwrap();
        db.group_set_node("default", "essentials.*", false).unwrap();
        db.group_set_node("default", "*", false).unwrap();
        db
    }

    #[test]
    fn boolean_specificity_wins() {
        let db = db();
        // essentials.fly (exact, true) beats essentials.* (false).
        let resolved = resolve(&db, "no-such-user", "essentials.fly", ValueType::Boolean).unwrap();
        match resolved {
            Resolved::Answer(Value::Boolean(true), answer) => {
                assert_eq!(answer.pattern, "essentials.fly");
                assert_eq!(answer.source, "default");
            }
            other => panic!("unexpected {:?}", other),
        }
        // essentials.home matches only the wildcard (false).
        let resolved = resolve(&db, "no-such-user", "essentials.home", ValueType::Boolean).unwrap();
        match resolved {
            Resolved::Answer(Value::Boolean(false), answer) => {
                assert_eq!(answer.pattern, "essentials.*");
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn fallback_uses_declared_default() {
        // A database without any entries: every query falls back.
        let db = Database::new();
        let resolved = resolve(&db, "no-such-user", "unrelated.node", ValueType::Boolean).unwrap();
        let value = finalize(resolved, &NodeDefault::Level(2), Some(0)).unwrap();
        assert_eq!(value, Value::Boolean(false)); // op level 2 grants nothing by default here
        let resolved = resolve(&db, "no-such-user", "unrelated.node", ValueType::Boolean).unwrap();
        let value = finalize(resolved, &NodeDefault::Level(0), Some(2)).unwrap();
        assert_eq!(value, Value::Boolean(true));
        let resolved = resolve(&db, "no-such-user", "unrelated.node", ValueType::Boolean).unwrap();
        let value = finalize(resolved, &NodeDefault::Nobody, Some(4)).unwrap();
        assert_eq!(value, Value::Boolean(false));
    }

    #[test]
    fn non_boolean_types_fall_back_to_defaults() {
        let db = Database::new();
        let resolved =
            resolve(&db, "u", "economy.balance", ValueType::Integer).unwrap();
        let value = finalize(resolved, &NodeDefault::Value(Value::Integer(100)), Some(0)).unwrap();
        assert_eq!(value, Value::Integer(100));
    }

    #[test]
    fn invalid_node_names_refuse() {
        let db = Database::new();
        assert_eq!(
            resolve(&db, "u", "bad node!", ValueType::Boolean),
            Err(AnswerError::InvalidInput)
        );
    }

    #[test]
    fn type_mismatch_refuses() {
        let db = db();
        let resolved = resolve(&db, "u", "essentials.fly", ValueType::Boolean).unwrap();
        assert_eq!(
            finalize(resolved, &NodeDefault::Value(Value::String("x".to_owned())), Some(0)),
            Err(AnswerError::WrongType)
        );
    }
}
