//! Persisted, recipient-local admission and contact permissions.

use crate::community::{Contact, ContactBlock, ContactBlocks};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

const VERSION: u64 = 1;

/// A persisted temporary or indefinite block for one persona.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersonaBlock {
    /// No policy-level block.
    None,
    /// Block until the supplied deadline (exclusive), using `ContactBlocks` evaluation.
    Until(SystemTime),
    /// Block without an expiry.
    Indefinitely,
}

/// Explicit admission and independent posting/interruption permissions for one stable persona ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonaPolicy {
    /// Display name; identity remains the key passed to [`Policy::set`].
    pub nickname: String,
    /// Whether this persona has been explicitly admitted.
    pub admitted: bool,
    /// Whether this persona may post to the recipient.
    pub may_post: bool,
    /// Whether this persona may interrupt the recipient.
    pub may_interrupt: bool,
    /// Persisted block, independently of admission and messaging permissions.
    pub block: PersonaBlock,
}

/// A snapshot of the recipient's persisted policy. Missing entries deny by default.
pub struct Policy {
    path: PathBuf,
    snapshot: Option<Vec<u8>>,
    personas: BTreeMap<String, PersonaPolicy>,
}

impl Policy {
    /// Load a strict version-1 policy; a missing file is an empty, deny-by-default policy.
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_owned();
        let (snapshot, personas) = with_directory_lock(&path, || match fs::read(&path) {
            Ok(bytes) => Ok((Some(bytes.clone()), decode(&bytes)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((None, BTreeMap::new())),
            Err(error) => Err(error),
        })?;
        Ok(Self {
            path,
            snapshot,
            personas,
        })
    }

    /// Replace one stable persona's settings without changing its identity.
    pub fn set(&mut self, persona_id: impl Into<String>, settings: PersonaPolicy) {
        self.personas.insert(persona_id.into(), settings);
    }

    /// Return the settings associated with a stable persona ID.
    pub fn get(&self, persona_id: &str) -> Option<&PersonaPolicy> {
        self.personas.get(persona_id)
    }

    /// Atomically persist changes only if the file still matches this loaded snapshot.
    pub fn save(&mut self) -> io::Result<()> {
        let bytes = encode(&self.personas)?;
        let (snapshot, _) = with_directory_lock(&self.path, || {
            let current = match fs::read(&self.path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            if current != self.snapshot {
                return Err(io::Error::other("policy changed since it was loaded"));
            }
            let parent = self
                .path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
            io::Write::write_all(&mut temporary, &bytes)?;
            temporary.as_file().sync_all()?;
            temporary.persist(&self.path).map_err(|error| error.error)?;
            fs::File::open(parent)?.sync_all()?;
            Ok((Some(bytes.clone()), ()))
        })?;
        self.snapshot = snapshot;
        Ok(())
    }

    /// Evaluate posting permission and current contact blocks at delivery time.
    pub fn allows_post(&self, persona_id: &str, at: SystemTime, blocks: &ContactBlocks) -> bool {
        self.permitted(persona_id, at, blocks, |p| p.may_post)
    }

    /// Evaluate interruption permission and current contact blocks at delivery time.
    pub fn allows_interruption(
        &self,
        persona_id: &str,
        at: SystemTime,
        blocks: &ContactBlocks,
    ) -> bool {
        self.permitted(persona_id, at, blocks, |p| p.may_interrupt)
    }

    /// Require every participant to be admitted and let `ContactBlocks` decide current block status.
    pub fn allows_contact(
        &self,
        contact: Contact<'_>,
        at: SystemTime,
        blocks: &ContactBlocks,
    ) -> bool {
        let admitted = |id: &str| self.personas.get(id).is_some_and(|p| p.admitted);
        let participants = match contact {
            Contact::Direct { sender } => admitted(sender),
            Contact::Relay { sender, via } => admitted(sender) && admitted(via),
            Contact::Introduction {
                introducer,
                subject,
            } => admitted(introducer) && admitted(subject),
        };
        participants
            && blocks.allows(contact, at)
            && self.policy_blocks(contact).allows(contact, at)
    }

    fn permitted(
        &self,
        id: &str,
        at: SystemTime,
        blocks: &ContactBlocks,
        permission: impl FnOnce(&PersonaPolicy) -> bool,
    ) -> bool {
        self.personas
            .get(id)
            .is_some_and(|p| p.admitted && permission(p))
            && blocks.allows(Contact::Direct { sender: id }, at)
            && self
                .policy_blocks(Contact::Direct { sender: id })
                .allows(Contact::Direct { sender: id }, at)
    }

    fn policy_blocks(&self, contact: Contact<'_>) -> ContactBlocks {
        let mut blocks = ContactBlocks::default();
        let mut add = |id: &str| {
            if let Some(persona) = self.personas.get(id) {
                match persona.block {
                    PersonaBlock::None => {}
                    PersonaBlock::Until(deadline) => blocks.set(id, ContactBlock::Until(deadline)),
                    PersonaBlock::Indefinitely => blocks.set(id, ContactBlock::Indefinitely),
                }
            }
        };
        match contact {
            Contact::Direct { sender } => add(sender),
            Contact::Relay { sender, via } => {
                add(sender);
                add(via);
            }
            Contact::Introduction {
                introducer,
                subject,
            } => {
                add(introducer);
                add(subject);
            }
        }
        blocks
    }
}

fn with_directory_lock<T>(path: &Path, operation: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let lock = fs::File::open(parent)?;
    lock.lock()?;
    let result = operation();
    let unlock_result = lock.unlock();
    match (result, unlock_result) {
        (Err(error), _) => Err(error),
        (Ok(_), Err(error)) => Err(error),
        (Ok(value), Ok(())) => Ok(value),
    }
}

fn encode(personas: &BTreeMap<String, PersonaPolicy>) -> io::Result<Vec<u8>> {
    let mut records = Map::new();
    for (id, p) in personas {
        let mut record = Map::new();
        record.insert("nickname".into(), Value::String(p.nickname.clone()));
        record.insert("admitted".into(), Value::Bool(p.admitted));
        record.insert("may_post".into(), Value::Bool(p.may_post));
        record.insert("may_interrupt".into(), Value::Bool(p.may_interrupt));
        let block = match p.block {
            PersonaBlock::None => Value::String("none".into()),
            PersonaBlock::Indefinitely => Value::String("indefinitely".into()),
            PersonaBlock::Until(deadline) => {
                let duration = deadline
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
                serde_json::json!({"until_seconds": duration.as_secs(), "until_nanos": duration.subsec_nanos()})
            }
        };
        record.insert("block".into(), block);
        records.insert(id.clone(), Value::Object(record));
    }
    serde_json::to_vec(&serde_json::json!({"version": VERSION, "personas": records}))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn decode(bytes: &[u8]) -> io::Result<BTreeMap<String, PersonaPolicy>> {
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidData, message);
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let root = value
        .as_object()
        .ok_or_else(|| invalid("policy must be an object"))?;
    if root.len() != 2 || root.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Err(invalid("unsupported or malformed policy schema"));
    }
    let records = root
        .get("personas")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("personas must be an object"))?;
    let mut personas = BTreeMap::new();
    for (id, value) in records {
        let record = value
            .as_object()
            .ok_or_else(|| invalid("persona policy must be an object"))?;
        if record.len() != 5 {
            return Err(invalid("persona policy has unknown or missing fields"));
        }
        let nickname = record
            .get("nickname")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("nickname must be a string"))?;
        let bool_field = |name| {
            record
                .get(name)
                .and_then(Value::as_bool)
                .ok_or_else(|| invalid("permission fields must be booleans"))
        };
        let block_value = record
            .get("block")
            .ok_or_else(|| invalid("block is required"))?;
        let block = match block_value.as_str() {
            Some("none") => PersonaBlock::None,
            Some("indefinitely") => PersonaBlock::Indefinitely,
            Some(_) => return Err(invalid("unknown block setting")),
            None => {
                let block = block_value
                    .as_object()
                    .ok_or_else(|| invalid("block must be none, indefinitely, or a deadline"))?;
                if block.len() != 2 {
                    return Err(invalid("deadline block has unknown or missing fields"));
                }
                let seconds = block
                    .get("until_seconds")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| invalid("block deadline seconds are invalid"))?;
                let nanos = block
                    .get("until_nanos")
                    .and_then(Value::as_u64)
                    .filter(|n| *n < 1_000_000_000)
                    .ok_or_else(|| invalid("block deadline nanos are invalid"))?;
                let duration = std::time::Duration::new(seconds, nanos as u32);
                PersonaBlock::Until(
                    std::time::UNIX_EPOCH
                        .checked_add(duration)
                        .ok_or_else(|| invalid("block deadline is out of range"))?,
                )
            }
        };
        personas.insert(
            id.clone(),
            PersonaPolicy {
                nickname: nickname.to_owned(),
                admitted: bool_field("admitted")?,
                may_post: bool_field("may_post")?,
                may_interrupt: bool_field("may_interrupt")?,
                block,
            },
        );
    }
    Ok(personas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::{ContactBlock, ContactBlocks};
    use std::{
        fs,
        time::{Duration, UNIX_EPOCH},
    };

    fn temp_store() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("permissions.json");
        (dir, path)
    }
    fn entry(name: &str, admitted: bool, posts: bool, interruptions: bool) -> PersonaPolicy {
        PersonaPolicy {
            nickname: name.into(),
            admitted,
            may_post: posts,
            may_interrupt: interruptions,
            block: PersonaBlock::None,
        }
    }

    #[test]
    fn absent_policy_denies_unknown_and_unadmitted_personas() {
        let (_dir, path) = temp_store();
        let policy = Policy::load(&path).unwrap();
        assert!(!policy.allows_post("unknown", UNIX_EPOCH, &ContactBlocks::default()));
        assert!(!policy.allows_contact(
            Contact::Direct { sender: "unknown" },
            UNIX_EPOCH,
            &ContactBlocks::default()
        ));
        let mut policy = Policy::load(&path).unwrap();
        policy.set("p", entry("P", false, true, true));
        assert!(!policy.allows_post("p", UNIX_EPOCH, &ContactBlocks::default()));
    }

    #[test]
    fn posting_and_interruption_permissions_are_independent() {
        let (_dir, path) = temp_store();
        let mut policy = Policy::load(&path).unwrap();
        policy.set("p", entry("Renamed", true, true, false));
        policy.save().unwrap();
        assert!(policy.allows_post("p", UNIX_EPOCH, &ContactBlocks::default()));
        assert!(!policy.allows_interruption("p", UNIX_EPOCH, &ContactBlocks::default()));
    }

    #[test]
    fn contact_admission_and_existing_blocks_are_checked_after_reload() {
        let (_dir, path) = temp_store();
        let mut policy = Policy::load(&path).unwrap();
        policy.set("a", entry("A", true, true, true));
        policy.set("b", entry("B", true, true, true));
        policy.save().unwrap();
        let policy = Policy::load(&path).unwrap();
        let contact = Contact::Relay {
            sender: "a",
            via: "b",
        };
        assert!(policy.allows_contact(contact, UNIX_EPOCH, &ContactBlocks::default()));
        for blocked in ["a", "b"] {
            let mut blocks = ContactBlocks::default();
            blocks.set(
                blocked,
                ContactBlock::Until(UNIX_EPOCH + Duration::from_secs(10)),
            );
            assert!(!policy.allows_contact(contact, UNIX_EPOCH, &blocks));
        }
        let intro = Contact::Introduction {
            introducer: "a",
            subject: "b",
        };
        assert!(policy.allows_contact(intro, UNIX_EPOCH, &ContactBlocks::default()));
    }

    #[test]
    fn nickname_changes_do_not_change_persona_identity() {
        let (_dir, path) = temp_store();
        let mut policy = Policy::load(&path).unwrap();
        policy.set("stable-id", entry("Old", true, true, false));
        policy.save().unwrap();
        let mut policy = Policy::load(&path).unwrap();
        policy.set("stable-id", entry("New", true, false, true));
        policy.save().unwrap();
        let policy = Policy::load(&path).unwrap();
        assert!(!policy.allows_post("stable-id", UNIX_EPOCH, &ContactBlocks::default()));
        assert!(policy.allows_interruption("stable-id", UNIX_EPOCH, &ContactBlocks::default()));
        assert!(!policy.allows_post("New", UNIX_EPOCH, &ContactBlocks::default()));
    }

    #[test]
    fn indefinite_and_timed_blocks_use_contact_blocks_deadline_rule() {
        let (_dir, path) = temp_store();
        let mut policy = Policy::load(&path).unwrap();
        policy.set("a", entry("A", true, true, true));
        policy.save().unwrap();
        let policy = Policy::load(&path).unwrap();
        let mut blocks = ContactBlocks::default();
        let deadline = UNIX_EPOCH + Duration::from_secs(10);
        blocks.set("a", ContactBlock::Until(deadline));
        assert!(!policy.allows_post("a", deadline - Duration::from_nanos(1), &blocks));
        assert!(policy.allows_post("a", deadline, &blocks));
        blocks.set("a", ContactBlock::Indefinitely);
        assert!(!policy.allows_post("a", deadline, &blocks));
    }

    #[test]
    fn persisted_blocks_are_honored_for_all_contact_kinds_and_expire_at_delivery() {
        let (_dir, path) = temp_store();
        let deadline = UNIX_EPOCH + Duration::from_secs(10);
        let mut policy = Policy::load(&path).unwrap();
        for id in ["a", "b", "c"] {
            policy.set(id, entry(id, true, true, true));
        }
        policy.set(
            "a",
            PersonaPolicy {
                block: PersonaBlock::Until(deadline),
                ..entry("A", true, true, true)
            },
        );
        policy.set(
            "c",
            PersonaPolicy {
                block: PersonaBlock::Indefinitely,
                ..entry("C", true, true, true)
            },
        );
        policy.save().unwrap();
        let policy = Policy::load(&path).unwrap();
        let blocks = ContactBlocks::default();
        assert!(!policy.allows_contact(
            Contact::Direct { sender: "a" },
            deadline - Duration::from_nanos(1),
            &blocks
        ));
        assert!(policy.allows_contact(Contact::Direct { sender: "a" }, deadline, &blocks));
        assert!(!policy.allows_contact(
            Contact::Introduction {
                introducer: "a",
                subject: "b"
            },
            UNIX_EPOCH,
            &blocks
        ));
        assert!(!policy.allows_contact(
            Contact::Relay {
                sender: "b",
                via: "c"
            },
            UNIX_EPOCH,
            &blocks
        ));
        assert!(!policy.allows_post("c", UNIX_EPOCH, &blocks));
    }

    #[test]
    fn malformed_or_unsupported_policy_is_an_error_and_never_rewritten() {
        let (_dir, path) = temp_store();
        for bytes in [
            br"{".as_slice(),
            br#"{"version":99,"personas":{}}"#.as_slice(),
        ] {
            fs::write(&path, bytes).unwrap();
            assert!(Policy::load(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn stale_snapshot_cannot_overwrite_external_edits() {
        let (_dir, path) = temp_store();
        let mut first = Policy::load(&path).unwrap();
        let mut stale = Policy::load(&path).unwrap();
        first.set("one", entry("One", true, true, true));
        first.save().unwrap();
        stale.set("two", entry("Two", true, true, true));
        assert!(stale.save().is_err());
        let bytes = fs::read(&path).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("one"));
        assert!(!String::from_utf8_lossy(&bytes).contains("two"));
    }
}
