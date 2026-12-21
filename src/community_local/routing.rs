//! Local model preferences are not conversation state or consent to remote disclosure.
use super::{local_name, Persona, MODEL};
use crate::community_memory::{SettingsFile, ThreadId, WorldStore};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

const FILE: SettingsFile = SettingsFile::Models;

/// Provider identity is explicit: a local model name never designates a remote route.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "provider", rename_all = "lowercase", deny_unknown_fields)]
pub enum Route {
    Ollama { model: String },
    CodexLuna {},
}

impl Route {
    /// Reject cloud aliases and invalid model names before changing the selection.
    pub fn local(model: &str) -> Option<Self> {
        local_name(model).then(|| Self::Ollama {
            model: model.into(),
        })
    }

    fn valid(&self) -> bool {
        match self {
            Self::Ollama { model } => local_name(model),
            Self::CodexLuna {} => true,
        }
    }

    pub fn model(&self) -> &str {
        match self {
            Self::Ollama { model } => model,
            Self::CodexLuna {} => crate::codex::CodexTurn::MODEL,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    version: u8,
    #[serde(deserialize_with = "crate::community_memory::unique_map")]
    personas: BTreeMap<String, Route>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Scope {
    Thread,
    Persona,
    Default,
}

/// Temporary choices never enter the serialized preference map.
pub struct Routes {
    saved: Option<Preferences>,
    overrides: BTreeMap<ThreadId, Route>,
}

impl Routes {
    /// Missing settings mean local defaults; unreadable settings require manual selection.
    pub fn load(store: &WorldStore) -> Self {
        let saved = match store.read_settings(FILE) {
            Ok(None) => Some(Preferences {
                version: 1,
                personas: BTreeMap::new(),
            }),
            Ok(Some(bytes)) => serde_json::from_slice::<Preferences>(&bytes)
                .ok()
                .filter(|p| {
                    p.version == 1
                        && p.personas
                            .iter()
                            .all(|(id, route)| Persona::from_id(id).is_some() && route.valid())
                }),
            Err(_) => None,
        };
        Self {
            saved,
            overrides: BTreeMap::new(),
        }
    }

    pub fn readable(&self) -> bool {
        self.saved.is_some()
    }

    /// Candidate names for startup only, not evidence that the models are installed.
    pub fn initial_models(&self) -> Vec<String> {
        let mut names = vec![MODEL.to_owned()];
        for route in self.saved.iter().flat_map(|p| p.personas.values()) {
            if matches!(route, Route::Ollama { .. })
                && !names.iter().any(|name| name == route.model())
            {
                names.push(route.model().into());
            }
        }
        names
    }

    /// Resolve before checking availability. Never silently substitute another model.
    pub fn resolve(&self, id: ThreadId, persona: Persona) -> Option<(Route, Scope)> {
        if let Some(route) = self.overrides.get(&id) {
            return Some((route.clone(), Scope::Thread));
        }
        match self.saved.as_ref()?.personas.get(persona.id()) {
            Some(route) => Some((route.clone(), Scope::Persona)),
            None => Some((Route::local(MODEL)?, Scope::Default)),
        }
    }

    pub fn choose(&mut self, id: ThreadId, route: Route) {
        self.overrides.insert(id, route);
    }

    pub fn inherit(&mut self, id: ThreadId) {
        self.overrides.remove(&id);
    }
    pub fn clear_overrides(&mut self) {
        self.overrides.clear();
    }

    /// Commit the current choice before discarding its temporary override.
    pub fn save(&mut self, store: &WorldStore, id: ThreadId) -> io::Result<()> {
        let thread = store.threads().get(&id).ok_or(io::ErrorKind::NotFound)?;
        let persona = Persona::from_id(thread.persona_id()).ok_or(io::ErrorKind::InvalidInput)?;
        if thread.is_archived() || store.blocked_personas().contains(persona.id()) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut next = self.saved.clone().ok_or(io::ErrorKind::InvalidData)?;
        let (route, _) = self
            .resolve(id, persona)
            .ok_or(io::ErrorKind::InvalidInput)?;
        if !route.valid() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        next.personas.insert(persona.id().into(), route);
        store.write_settings(FILE, &serde_json::to_vec(&next)?)?;
        self.saved = Some(next);
        self.inherit(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_save_keeps_override_and_previous_preference() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let a = store.create("rook").unwrap();
        let b = store.create("rook").unwrap();
        let mut routes = Routes::load(&store);
        routes.choose(a, Route::local("first:1b").unwrap());
        routes.choose(b, Route::local("other:1b").unwrap());
        routes.save(&store, a).unwrap();
        assert_eq!(routes.resolve(b, Persona::Rook).unwrap().1, Scope::Thread);
        let path = root.path().join("community/models.json");
        std::fs::rename(&path, root.path().join("backup")).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(routes.save(&store, b).is_err());
        assert_eq!(
            routes.resolve(b, Persona::Rook).unwrap().0.model(),
            "other:1b"
        );
        routes.inherit(b);
        assert_eq!(
            routes.resolve(b, Persona::Rook).unwrap().0.model(),
            "first:1b"
        );
        store.block("rook").unwrap();
        assert_eq!(
            routes.save(&store, a).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn invalid_settings_allow_manual_local_choice_but_no_overwrite() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("kit").unwrap();
        for bad in [
            "{",
            r#"{"version":1,"personas":{"kit":{"provider":"ollama","model":"qwen2.5:14b"},"kit":{"provider":"codexluna"}}}"#,
            r#"{"version":2,"personas":{}}"#,
            r#"{"version":1,"personas":{"kit":{"provider":"ollama","model":"test:cloud"}}}"#,
            r#"{"version":1,"personas":{"kit":{"provider":"codex","model":"luna"}}}"#,
        ] {
            store.write_settings(FILE, bad.as_bytes()).unwrap();
            let mut routes = Routes::load(&store);
            assert!(routes.resolve(id, Persona::Kit).is_none());
            routes.choose(id, Route::local(MODEL).unwrap());
            assert_eq!(routes.resolve(id, Persona::Kit).unwrap().1, Scope::Thread);
            assert!(routes.save(&store, id).is_err());
            assert_eq!(store.read_settings(FILE).unwrap().unwrap(), bad.as_bytes());
        }
    }
}
