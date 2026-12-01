//! What a workspace, map instance or note belongs to: the first version of
//! the tagging system.
//!
//! Runs and saves do not exist yet, so a scope is keyed by human-readable
//! names (run, category, tags) plus the games it covers. `run_id` and
//! `save_id` are reserved for the future run/save subsystem: once it exists,
//! scopes gain stable IDs without changing what they mean today. A scope
//! with several games describes a multi-game run (for example a Soulsborne
//! marathon); an empty game list means "any game".

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Scope {
    /// Game route IDs, in run order for multi-game runs. Empty = any game.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
    /// Run name, e.g. "Sunday marathon".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run: String,
    /// Category, e.g. "Any% Glitchless" or "All Bosses".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// Free-form tags, normalized to lowercase without duplicates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Reserved: stable run identity from the future run subsystem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    /// Reserved: save/character identity from the future save subsystem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_id: Option<String>,
}

/// Lowercase, trimmed, deduplicated tags from comma or space separated text.
pub fn parse_tags(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(|tag| tag.trim().trim_start_matches('#').to_lowercase())
        .filter(|tag| !tag.is_empty())
        .map(|tag| tag.chars().take(32).collect())
        .collect();
    tags.dedup();
    let mut seen = std::collections::BTreeSet::new();
    tags.retain(|tag| seen.insert(tag.clone()));
    tags.truncate(16);
    tags
}

impl Scope {
    pub fn for_game(game: impl Into<String>) -> Self {
        Self {
            games: vec![game.into()],
            ..Self::default()
        }
    }

    /// Whether this scope applies to `game` (empty game lists apply to all).
    pub fn covers(&self, game: &str) -> bool {
        self.games.is_empty() || self.games.iter().any(|g| g == game)
    }

    /// Whether this scope spans several games.
    pub fn multi_game(&self) -> bool {
        self.games.len() > 1
    }

    /// Whether `self` satisfies every non-empty part of `filter`, so a
    /// future run/save picker can narrow workspaces and map instances.
    pub fn matches(&self, filter: &Scope) -> bool {
        filter.games.iter().all(|g| self.covers(g))
            && (filter.run.is_empty() || filter.run.eq_ignore_ascii_case(&self.run))
            && (filter.category.is_empty() || filter.category.eq_ignore_ascii_case(&self.category))
            && filter.tags.iter().all(|t| self.tags.contains(t))
            && filter
                .run_id
                .as_ref()
                .is_none_or(|id| self.run_id.as_ref() == Some(id))
            && filter
                .save_id
                .as_ref()
                .is_none_or(|id| self.save_id.as_ref() == Some(id))
    }

    /// "Run · Category · #tag" for headers and pickers; empty when unscoped.
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.run.is_empty() {
            parts.push(self.run.clone());
        }
        if !self.category.is_empty() {
            parts.push(self.category.clone());
        }
        parts.extend(self.tags.iter().map(|t| format!("#{t}")));
        parts.join(" · ")
    }

    /// Text searched by fuzzy pickers.
    pub fn search_text(&self) -> String {
        format!(
            "{} {} {} {}",
            self.games.join(" "),
            self.run,
            self.category,
            self.tags.join(" ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_match_runs_categories_tags_and_games() {
        let run = Scope {
            games: vec!["dark-souls-1".into(), "dark-souls-2".into()],
            run: "Marathon".into(),
            category: "All Bosses".into(),
            tags: parse_tags("#practice, route  Practice"),
            ..Scope::default()
        };
        assert_eq!(run.tags, vec!["practice", "route"]);
        assert!(run.multi_game() && run.covers("dark-souls-2") && !run.covers("bloodborne"));
        assert!(run.matches(&Scope::for_game("dark-souls-1")));
        assert!(run.matches(&Scope {
            category: "all bosses".into(),
            tags: vec!["route".into()],
            ..Scope::default()
        }));
        assert!(!run.matches(&Scope {
            run_id: Some("future".into()),
            ..Scope::default()
        }));
        assert!(Scope::default().covers("elden-ring"));
        assert_eq!(run.label(), "Marathon · All Bosses · #practice · #route");
    }
}
