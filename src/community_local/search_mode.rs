//! Local search preferences and intent detection. No network access.
use crate::community_memory::{SettingsFile, WorldStore};

const FILE: SettingsFile = SettingsFile::Search;

/// Local preference, not authorization to send a query.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum SearchMode {
    Off,
    #[default]
    Manual,
    Assisted,
}

// Require a string, not Serde's alternate externally tagged object form.
impl TryFrom<String> for SearchMode {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "off" => Ok(Self::Off),
            "manual" => Ok(Self::Manual),
            "assisted" => Ok(Self::Assisted),
            _ => Err("Mode de recherche inconnu"),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    version: u8,
    mode: SearchMode,
}

/// Only an absent file defaults to manual search.
pub fn load(store: &WorldStore) -> Result<SearchMode, String> {
    let Some(bytes) = store.read_settings(FILE).map_err(|e| e.to_string())? else {
        return Ok(SearchMode::Manual);
    };
    // Serde also accepts positional arrays for structs; require a JSON object.
    if bytes.trim_ascii_start().starts_with(b"{") {
        if let Ok(Preferences { version: 1, mode }) = serde_json::from_slice(&bytes) {
            return Ok(mode);
        }
    }
    Err("Préférences de recherche invalides ou incompatibles.".into())
}

/// Preserve unreadable or newer settings rather than replacing them.
pub fn save(store: &WorldStore, mode: SearchMode) -> Result<(), String> {
    load(store)?;
    let bytes = serde_json::to_vec(&Preferences { version: 1, mode }).map_err(|e| e.to_string())?;
    store
        .write_settings(FILE, &bytes)
        .map_err(|e| e.to_string())
}

fn after_phrase<'a>(text: &'a str, phrases: &[&str]) -> Option<&'a str> {
    phrases.iter().find_map(|phrase| {
        let prefix = text.get(..phrase.len())?;
        let rest = &text[phrase.len()..];
        (rest.starts_with(char::is_whitespace) && prefix.to_lowercase() == *phrase)
            .then(|| rest.trim_start())
    })
}

/// Recognize an explicit leading instruction without rewriting the borrowed topic.
pub fn suggested_query(text: &str) -> Option<&str> {
    let text = text.trim();
    let request = after_phrase(
        text,
        &[
            "s'il te plaît",
            "s’il te plaît",
            "s'il te plait",
            "s’il te plait",
            "s'il vous plaît",
            "s’il vous plaît",
            "s'il te plaît,",
            "s’il te plaît,",
            "s'il te plait,",
            "s’il te plait,",
            "s'il vous plaît,",
            "s’il vous plaît,",
            "stp",
            "stp,",
        ],
    )
    .unwrap_or(text);
    let (command, verbs, research) = match after_phrase(
        request,
        &[
            "peux-tu",
            "peux tu",
            "pourrais-tu",
            "pourrais tu",
            "pouvez-vous",
            "pourriez-vous",
            "tu peux",
        ],
    ) {
        Some(rest) => (
            rest,
            &["regarder", "chercher", "rechercher", "vérifier", "verifier"][..],
            "faire une recherche sur",
        ),
        None => (
            request,
            &["regarde", "cherche", "recherche", "vérifie", "verifie"][..],
            "fais une recherche sur",
        ),
    };
    let topic = if let Some(rest) = after_phrase(command, &[research]) {
        rest
    } else {
        let rest = after_phrase(command, verbs)?;
        after_phrase(
            rest,
            &[
                "sur internet",
                "sur le web",
                "sur le site officiel",
                "en ligne",
            ],
        )?
    };
    let first = topic
        .split(|c: char| !c.is_alphanumeric())
        .find(|word| !word.is_empty())?;
    if matches!(
        first.to_lowercase().as_str(),
        "pas" | "non" | "jamais" | "ne" | "n" | "plus"
    ) || topic.starts_with(['«', '“', '"', '\'', '`'])
    {
        return None;
    }
    Some(topic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_until_saved_then_survives_reopen() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        assert_eq!(load(&store), Ok(SearchMode::Manual));
        for mode in [SearchMode::Assisted, SearchMode::Off, SearchMode::Manual] {
            save(&store, mode).unwrap();
            drop(store);
            store = WorldStore::open(root.path()).unwrap();
            assert_eq!(load(&store), Ok(mode));
        }
    }

    #[test]
    fn invalid_preferences_are_not_used_or_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let store = WorldStore::open(root.path()).unwrap();
        for invalid in [
            "{",
            r#"[1,"assisted"]"#,
            r#"{"mode":"assisted"}"#,
            r#"{"version":2,"mode":"assisted"}"#,
            r#"{"version":1,"mode":"auto"}"#,
            r#"{"version":1,"mode":{"assisted":null}}"#,
            r#"{"version":1,"mode":"off","mode":"assisted"}"#,
            r#"{"version":1,"mode":"assisted","extra":true}"#,
        ] {
            store.write_settings(FILE, invalid.as_bytes()).unwrap();
            assert!(load(&store).is_err(), "{invalid}");
            assert!(save(&store, SearchMode::Assisted).is_err());
            assert_eq!(
                store.read_settings(FILE).unwrap().unwrap(),
                invalid.as_bytes()
            );
        }
    }

    #[test]
    fn explicit_requests_preserve_the_original_topic() {
        for (command, topic) in [
            (
                "Regarde sur internet",
                "quelle est la derniere version de python",
            ),
            ("Peux-tu chercher sur le Web", "Rust  1.90 ?"),
            (
                "S’il te plaît, vérifie sur le site officiel",
                "la date de sortie",
            ),
            ("Fais une recherche sur", "les échos"),
            ("CHERCHE SUR LE WEB", "Été 2026"),
        ] {
            let text = format!("  {command}   {topic}  ");
            let query = suggested_query(&text).unwrap();
            assert_eq!(query, topic);
            assert_eq!(query.as_ptr(), text[command.len() + 5..].as_ptr());
        }
    }

    #[test]
    fn ignores_negation_quotes_conversation_and_missing_topics() {
        for text in [
            "Ne cherche pas sur Internet Python",
            "Peux-tu ne pas chercher sur le Web Python ?",
            "Cherche sur le web pas maintenant",
            "« Regarde sur internet Python »",
            "Cherche sur le web « Python »",
            "Il dit : cherche sur le Web Python",
            "Internet est lent",
            "Cherche sur le webmaster",
            "Cherche sur le Web   ",
            "Fais une recherche sur ...",
            "Regarde sur Internet ?",
        ] {
            assert_eq!(suggested_query(text), None, "{text}");
        }
    }
}
