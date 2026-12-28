//! Permission node patterns: names with an optional trailing wildcard.

/// Why a pattern was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternError {
    /// Empty input.
    Empty,
    /// A character outside the allowed set.
    BadCharacter,
    /// A wildcard that is not a whole, final segment (`a.*.b`, `a**`, `*.a`).
    BadWildcard,
}

impl PatternError {
    /// A human-readable line for command feedback.
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "node name is empty",
            Self::BadCharacter => {
                "node segments may use letters, digits, '_' and '-' only"
            }
            Self::BadWildcard => "a wildcard must be a whole final segment: '*' or 'prefix.*'",
        }
    }
}

/// A normalized, lower-cased permission pattern: either an exact node name
/// (`essentials.fly`) or a wildcard (`essentials.*`, `*`).
///
/// Stored strings are the normalized pattern; matching is case-insensitive
/// because both sides are lower-cased at parse time.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodePattern {
    raw: String,
}

impl NodePattern {
    /// Parses and normalizes a pattern (lower-case, wildcard rules).
    pub fn parse(input: &str) -> Result<Self, PatternError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(PatternError::Empty);
        }
        let normalized = trimmed.to_lowercase();
        let segments: Vec<&str> = normalized.split('.').collect();
        for (index, segment) in segments.iter().enumerate() {
            if segment.is_empty() {
                return Err(PatternError::BadCharacter);
            }
            if *segment == "*" {
                if index + 1 != segments.len() {
                    return Err(PatternError::BadWildcard);
                }
                continue;
            }
            if segment.contains('*') {
                return Err(PatternError::BadWildcard);
            }
            if !segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err(PatternError::BadCharacter);
            }
        }
        Ok(Self { raw: normalized })
    }

    /// The normalized pattern text.
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Whether the pattern is a wildcard (`*` or `prefix.*`).
    pub fn is_wildcard(&self) -> bool {
        self.raw.ends_with('*')
    }

    /// How specific this pattern is: an exact name beats every wildcard, and
    /// among wildcards a longer prefix beats a shorter one.
    pub fn specificity(&self) -> u8 {
        if !self.is_wildcard() {
            return u8::MAX;
        }
        self.raw
            .split('.')
            .filter(|s| !s.is_empty() && *s != "*")
            .count() as u8
    }

    /// Whether this pattern answers the (normalized, wildcard-free) node.
    pub fn matches(&self, node: &str) -> bool {
        if !self.is_wildcard() {
            return self.raw == node;
        }
        let prefix_len = self.raw.len() - 1; // strip the trailing '*'
        let prefix = &self.raw[..prefix_len]; // keeps the trailing '.' when present
        if prefix.is_empty() {
            return true; // plain '*'
        }
        debug_assert!(prefix.ends_with('.'));
        node.len() > prefix.len() && node.starts_with(prefix)
    }
}

/// Normalizes a node name the way queries are matched: lower-cased. The caller
/// keeps the user's spelling for display where useful.
pub fn normalize_query(node: &str) -> String {
    node.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> NodePattern {
        NodePattern::parse(s).expect(s)
    }

    #[test]
    fn parse_normalizes_case() {
        assert_eq!(ok("Essentials.Fly").as_str(), "essentials.fly");
    }

    #[test]
    fn parse_refuses_bad_wildcards() {
        assert_eq!(NodePattern::parse("a.*.b"), Err(PatternError::BadWildcard));
        assert_eq!(NodePattern::parse("a**"), Err(PatternError::BadWildcard));
        assert_eq!(NodePattern::parse("*.a"), Err(PatternError::BadWildcard));
    }

    #[test]
    fn parse_refuses_bad_characters() {
        assert_eq!(NodePattern::parse("a.b c"), Err(PatternError::BadCharacter));
        assert_eq!(NodePattern::parse("a..b"), Err(PatternError::BadCharacter));
        assert_eq!(NodePattern::parse(".a"), Err(PatternError::BadCharacter));
        assert_eq!(NodePattern::parse(""), Err(PatternError::Empty));
        assert_eq!(NodePattern::parse("   "), Err(PatternError::Empty));
    }

    #[test]
    fn matches_exact() {
        let p = ok("essentials.fly");
        assert!(p.matches("essentials.fly"));
        assert!(!p.matches("essentials.fly.speed"));
        assert!(!p.matches("essentials"));
    }

    #[test]
    fn matches_wildcards() {
        let star = ok("*");
        assert!(star.matches("anything"));
        assert!(star.matches("a.b.c"));

        let sub = ok("essentials.*");
        assert!(sub.matches("essentials.fly"));
        assert!(sub.matches("essentials.fly.speed"));
        assert!(!sub.matches("essentials"));
        assert!(!sub.matches("ess"));

        let root = ok("a.*");
        assert!(root.matches("a.b"));
        assert!(!root.matches("a"));
    }

    #[test]
    fn specificity_orders() {
        let exact = ok("essentials.fly");
        let two = ok("essentials.fly.*");
        let one = ok("essentials.*");
        let root = ok("*");
        assert!(exact.specificity() > two.specificity());
        assert!(two.specificity() > one.specificity());
        assert!(one.specificity() > root.specificity());
        assert_eq!(root.specificity(), 0);
    }
}
