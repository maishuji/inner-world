//! Persisted, recipient-local admission and contact permissions.

use crate::community::{
    queue::{PendingContact, Purpose, TakenSyntheticContact},
    storage::{self, DirectoryLock},
    Contact, ContactBlock, ContactBlocks,
};
use serde::{
    de::{MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

const VERSION: u64 = 5;

/// A recipient-approved shared topic, independent of persona rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedInterest {
    /// The fixed COM-02 daily-rituals thread.
    DailyRituals,
}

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
/// Reload authoritative policy before each future delivery; evaluation does not refresh this snapshot.
pub struct Policy {
    path: PathBuf,
    pub(crate) snapshot: Option<Vec<u8>>,
    pub(crate) introduction: super::introductions::IntroductionState,
    daily_rituals: bool,
    personas: BTreeMap<String, PersonaPolicy>,
    pub(crate) next_contact_id: u64,
    pub(crate) pending: Vec<PendingContact>,
}

impl Policy {
    /// Load a strict version-1 through version-5 policy; a missing file is an empty, deny-by-default policy.
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        storage::create_policy_parent(path)?;
        let guard = DirectoryLock::acquire(path)?;
        Self::load_locked(path, &guard)
    }

    pub(crate) fn load_locked(path: &Path, guard: &DirectoryLock) -> io::Result<Self> {
        guard.check(path)?;
        let path = path.to_owned();
        let (snapshot, (personas, next_contact_id, pending, introduction, daily_rituals)) =
            match fs::read(&path) {
                Ok(bytes) => (Some(bytes.clone()), decode(&bytes)?),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (
                    None,
                    (
                        BTreeMap::new(),
                        0,
                        Vec::new(),
                        super::introductions::IntroductionState::NotOffered,
                        false,
                    ),
                ),
                Err(error) => return Err(error),
            };
        Ok(Self {
            path,
            daily_rituals,
            snapshot,
            introduction,
            personas,
            next_contact_id,
            pending,
        })
    }

    /// Return explicit approval for a shared interest; legacy policies default off.
    pub fn interest_enabled(&self, interest: SharedInterest) -> bool {
        match interest {
            SharedInterest::DailyRituals => self.daily_rituals,
        }
    }

    /// Set explicit approval without changing persona rights, introductions or contacts.
    pub fn set_interest_enabled(&mut self, interest: SharedInterest, enabled: bool) {
        match interest {
            SharedInterest::DailyRituals => self.daily_rituals = enabled,
        }
    }

    /// Evaluate daily-rituals approval together with Rook's existing posting checks.
    pub fn allows_daily_rituals_thread(&self, at: SystemTime, blocks: &ContactBlocks) -> bool {
        self.daily_rituals && self.allows_post(super::thread::PERSONA_ID, at, blocks)
    }

    /// Replace one stable persona's settings without changing its identity.
    /// Any non-`None` block immediately suppresses its pending contacts, even if expired.
    /// For Rook/Kit it also terminally suppresses a NotOffered/Pending introduction.
    /// Unblocking before saving does not restore them; suppression and settings save together.
    pub fn set(&mut self, persona_id: impl Into<String>, settings: PersonaPolicy) {
        let persona_id = persona_id.into();
        if settings.block != PersonaBlock::None {
            if super::introductions::is_participant(&persona_id) {
                self.introduction.suppress();
            }
            self.pending
                .retain(|item| !item.record.contact.involves(&persona_id));
        }
        self.personas.insert(persona_id, settings);
    }

    // Edit only display and rights fields; never replay a retained block.
    pub(crate) fn update_contact_preferences(
        &mut self,
        id: &str,
        nickname: String,
        may_post: bool,
        may_interrupt: bool,
    ) -> io::Result<()> {
        let settings = self
            .personas
            .get_mut(id)
            .filter(|settings| settings.admitted)
            .ok_or(io::ErrorKind::PermissionDenied)?;
        settings.nickname = nickname;
        settings.may_post = may_post;
        settings.may_interrupt = may_interrupt;
        Ok(())
    }

    // Acceptance changes admission, not block policy: replaying an expired block
    // through set() would incorrectly suppress unrelated retained ledger records.
    pub(crate) fn admit_introduction_subject(&mut self) {
        let subject = self
            .personas
            .entry(super::introductions::KIT_ID.into())
            .or_insert_with(|| PersonaPolicy {
                nickname: "Kit".into(),
                admitted: false,
                may_post: true,
                may_interrupt: false,
                block: PersonaBlock::None,
            });
        subject.admitted = true;
    }

    /// Return the settings associated with a stable persona ID.
    pub fn get(&self, persona_id: &str) -> Option<&PersonaPolicy> {
        self.personas.get(persona_id)
    }

    /// Atomically persist changes only if the file still matches this loaded snapshot.
    pub fn save(&mut self) -> io::Result<()> {
        storage::create_policy_parent(&self.path)?;
        let guard = DirectoryLock::acquire(&self.path)?;
        self.save_locked(&guard)
    }

    pub(crate) fn save_locked(&mut self, guard: &DirectoryLock) -> io::Result<()> {
        self.save_with_directory_sync(guard, |parent| fs::File::open(parent)?.sync_all())
    }

    #[cfg(test)]
    pub(crate) fn save_with_test_directory_sync(
        &mut self,
        guard: &DirectoryLock,
        sync: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        self.save_with_directory_sync(guard, sync)
    }

    fn save_with_directory_sync(
        &mut self,
        guard: &DirectoryLock,
        sync: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        guard.check(&self.path)?;
        let bytes = encode(
            &self.personas,
            self.next_contact_id,
            &self.pending,
            self.introduction,
            self.daily_rituals,
        )?;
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
        sync(parent)?;
        self.snapshot = Some(bytes);
        Ok(())
    }

    /// Evaluate this snapshot’s posting permission and supplied blocks at the given delivery time.
    pub fn allows_post(&self, persona_id: &str, at: SystemTime, blocks: &ContactBlocks) -> bool {
        self.permitted(persona_id, at, blocks, |p| p.may_post)
    }

    /// Evaluate this snapshot’s interruption permission and supplied blocks at the given delivery time.
    pub fn allows_interruption(
        &self,
        persona_id: &str,
        at: SystemTime,
        blocks: &ContactBlocks,
    ) -> bool {
        self.permitted(persona_id, at, blocks, |p| p.may_interrupt)
    }

    /// Check admission and blocks only, using this snapshot and the supplied delivery time.
    /// This does not grant action or sharing consent, nor automatically admit an introduced subject.
    /// Reload authoritative policy for future deliveries.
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

fn encode(
    personas: &BTreeMap<String, PersonaPolicy>,
    next_contact_id: u64,
    pending: &[PendingContact],
    introduction: super::introductions::IntroductionState,
    daily_rituals: bool,
) -> io::Result<Vec<u8>> {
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
    serde_json::to_vec(&serde_json::json!({"version": VERSION, "shared_interests": {"daily_rituals": daily_rituals}, "personas": records, "next_contact_id": next_contact_id, "pending": pending, "introduction": super::introductions::IntroductionRecord::new(introduction)}))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyPolicyDocument {
    version: u64,
    #[serde(deserialize_with = "deserialize_personas")]
    personas: BTreeMap<String, PersonaRecord>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueuePolicyDocument {
    version: u64,
    #[serde(deserialize_with = "deserialize_personas")]
    personas: BTreeMap<String, PersonaRecord>,
    next_contact_id: u64,
    pending: Vec<TakenSyntheticContact>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IntroductionPolicyDocument {
    version: u64,
    #[serde(deserialize_with = "deserialize_personas")]
    personas: BTreeMap<String, PersonaRecord>,
    next_contact_id: u64,
    pending: Vec<TakenSyntheticContact>,
    #[serde(deserialize_with = "deserialize_object")]
    introduction: super::introductions::IntroductionRecord,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedInterests {
    daily_rituals: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InterestPolicyDocument {
    version: u64,
    #[serde(deserialize_with = "deserialize_personas")]
    personas: BTreeMap<String, PersonaRecord>,
    next_contact_id: u64,
    pending: Vec<VersionedPending>,
    #[serde(deserialize_with = "deserialize_object")]
    introduction: super::introductions::IntroductionRecord,
    #[serde(deserialize_with = "deserialize_object")]
    shared_interests: SharedInterests,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum VersionedPending {
    Marked(PendingContact),
    Legacy(TakenSyntheticContact),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PolicyDocument {
    Interest(#[serde(deserialize_with = "deserialize_object")] InterestPolicyDocument),
    Introduction(#[serde(deserialize_with = "deserialize_object")] IntroductionPolicyDocument),
    Queue(#[serde(deserialize_with = "deserialize_object")] QueuePolicyDocument),
    Legacy(#[serde(deserialize_with = "deserialize_object")] LegacyPolicyDocument),
}

type DecodedPolicy = (
    BTreeMap<String, PersonaPolicy>,
    u64,
    Vec<PendingContact>,
    super::introductions::IntroductionState,
    bool,
);

struct PersonaRecord {
    nickname: String,
    admitted: bool,
    may_post: bool,
    may_interrupt: bool,
    block: BlockRecord,
}

impl<'de> Deserialize<'de> for PersonaRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Record {
            nickname: String,
            admitted: bool,
            may_post: bool,
            may_interrupt: bool,
            block: BlockRecord,
        }
        let record: Record = deserialize_object(deserializer)?;
        Ok(Self {
            nickname: record.nickname,
            admitted: record.admitted,
            may_post: record.may_post,
            may_interrupt: record.may_interrupt,
            block: record.block,
        })
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BlockRecord {
    Named(String),
    Deadline(#[serde(deserialize_with = "deserialize_object")] DeadlineRecord),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeadlineRecord {
    until_seconds: u64,
    until_nanos: u32,
}

// Serde's enum decoder can accept externally tagged maps for unit variants.
// Force the JSON token to be a string before handing it to the enum decoder.
pub(crate) fn deserialize_enum_string<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    use serde::de::IntoDeserializer;
    T::deserialize(String::deserialize(deserializer)?.into_deserializer())
}

// Delegate the original map directly to Serde so duplicate keys remain visible.
// Derived structs alone also accept positional sequences, which are not our JSON schema.
pub(crate) fn deserialize_object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct ObjectVisitor<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a JSON object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_map(ObjectVisitor(std::marker::PhantomData))
}

fn deserialize_personas<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, PersonaRecord>, D::Error> {
    struct PersonasVisitor;
    impl<'de> Visitor<'de> for PersonasVisitor {
        type Value = BTreeMap<String, PersonaRecord>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map of unique persona IDs")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut personas = BTreeMap::new();
            while let Some((id, record)) = map.next_entry::<String, PersonaRecord>()? {
                if personas.insert(id, record).is_some() {
                    return Err(serde::de::Error::custom("duplicate persona ID"));
                }
            }
            Ok(personas)
        }
    }
    deserializer.deserialize_map(PersonasVisitor)
}

fn decode(bytes: &[u8]) -> io::Result<DecodedPolicy> {
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidData, message);
    let document: PolicyDocument = serde_json::from_slice(bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    use super::introductions::IntroductionState;
    let generic = |pending: Vec<TakenSyntheticContact>| {
        pending
            .into_iter()
            .map(Into::into)
            .collect::<Vec<PendingContact>>()
    };
    let (personas, next_contact_id, pending, introduction, daily_rituals) = match document {
        PolicyDocument::Legacy(doc) if doc.version == 1 => (
            doc.personas,
            0,
            Vec::new(),
            IntroductionState::NotOffered,
            false,
        ),
        PolicyDocument::Queue(doc) if doc.version == 2 => (
            doc.personas,
            doc.next_contact_id,
            generic(doc.pending),
            IntroductionState::NotOffered,
            false,
        ),
        PolicyDocument::Introduction(doc) if doc.version == 3 => {
            doc.introduction.validate()?;
            (
                doc.personas,
                doc.next_contact_id,
                generic(doc.pending),
                doc.introduction.state,
                false,
            )
        }
        PolicyDocument::Interest(doc) if matches!(doc.version, 4 | VERSION) => {
            doc.introduction.validate()?;
            let pending = doc
                .pending
                .into_iter()
                .map(|item| match (doc.version, item) {
                    (4, VersionedPending::Legacy(item)) => Ok(item.into()),
                    (VERSION, VersionedPending::Marked(item)) => Ok(item),
                    _ => Err(invalid("pending contact does not match policy version")),
                })
                .collect::<io::Result<_>>()?;
            (
                doc.personas,
                doc.next_contact_id,
                pending,
                doc.introduction.state,
                doc.shared_interests.daily_rituals,
            )
        }
        _ => return Err(invalid("unsupported policy version")),
    };
    if pending
        .iter()
        .filter(|item| item.purpose == Purpose::DailyRitualsPost)
        .count()
        > 1
        || pending.len() > super::queue::MAX_PENDING
        || pending.iter().any(|item| item.record.id >= next_contact_id)
        || pending
            .windows(2)
            .any(|pair| pair[0].record.id >= pair[1].record.id)
    {
        return Err(invalid("invalid pending contact ledger"));
    }
    let personas = personas
        .into_iter()
        .map(|(id, record)| {
            let block = match record.block {
                BlockRecord::Named(name) => match name.as_str() {
                    "none" => PersonaBlock::None,
                    "indefinitely" => PersonaBlock::Indefinitely,
                    _ => return Err(invalid("unknown block setting")),
                },
                BlockRecord::Deadline(deadline) => {
                    if deadline.until_nanos >= 1_000_000_000 {
                        return Err(invalid("block deadline nanos are invalid"));
                    }
                    let duration =
                        std::time::Duration::new(deadline.until_seconds, deadline.until_nanos);
                    PersonaBlock::Until(
                        std::time::UNIX_EPOCH
                            .checked_add(duration)
                            .ok_or_else(|| invalid("block deadline is out of range"))?,
                    )
                }
            };
            Ok((
                id,
                PersonaPolicy {
                    nickname: record.nickname,
                    admitted: record.admitted,
                    may_post: record.may_post,
                    may_interrupt: record.may_interrupt,
                    block,
                },
            ))
        })
        .collect::<io::Result<_>>()?;
    Ok((
        personas,
        next_contact_id,
        pending,
        introduction,
        daily_rituals,
    ))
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
    fn successful_save_migrates_to_v4_retaining_the_ledger() {
        let (_dir, path) = temp_store();
        let bytes = br#"{"version":2,"personas":{},"next_contact_id":7,"pending":[]}"#;
        fs::write(&path, bytes).unwrap();
        let mut policy = Policy::load(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        policy.save().unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["version"], 5);
        assert_eq!(saved["next_contact_id"], 7);
        assert_eq!(saved["pending"], serde_json::json!([]));
        assert_eq!(saved["introduction"]["state"], "NotOffered");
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
    fn duplicate_fields_and_ids_are_rejected_without_rewriting() {
        let (_dir, path) = temp_store();
        let record = r#"{"nickname":"P","admitted":true,"may_post":true,"may_interrupt":true,"block":"none"}"#;
        let valid = format!(r#"{{"version":1,"personas":{{"p":{record}}}}}"#);
        let mut cases = vec![
            valid.replacen("\"version\":1", "\"version\":1,\"version\":1", 1),
            valid.replacen("\"personas\":", "\"personas\":{},\"personas\":", 1),
            format!(r#"{{"version":1,"personas":{{"p":{record},"p":{record}}}}}"#),
        ];
        for field in [
            "\"nickname\":\"P\"",
            "\"admitted\":true",
            "\"may_post\":true",
            "\"may_interrupt\":true",
            "\"block\":\"none\"",
        ] {
            cases.push(valid.replace(field, &format!("{field},{field}")));
        }
        let timed = valid.replace("\"none\"", r#"{"until_seconds":10,"until_nanos":123}"#);
        for field in ["\"until_seconds\":10", "\"until_nanos\":123"] {
            cases.push(timed.replace(field, &format!("{field},{field}")));
        }
        for bytes in cases {
            fs::write(&path, &bytes).unwrap();
            assert!(Policy::load(&path).is_err(), "accepted {bytes}");
            assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        }
    }

    #[test]
    fn permission_matrix_survives_reload_without_granting_action_consent() {
        let (_dir, path) = temp_store();
        let mut policy = Policy::load(&path).unwrap();
        for (id, post, interrupt) in [
            ("00", false, false),
            ("01", false, true),
            ("10", true, false),
            ("11", true, true),
        ] {
            policy.set(id, entry(id, true, post, interrupt));
        }
        policy.save().unwrap();
        let policy = Policy::load(&path).unwrap();
        let blocks = ContactBlocks::default();
        for (id, post, interrupt) in [
            ("00", false, false),
            ("01", false, true),
            ("10", true, false),
            ("11", true, true),
        ] {
            assert_eq!(policy.allows_post(id, UNIX_EPOCH, &blocks), post);
            assert_eq!(
                policy.allows_interruption(id, UNIX_EPOCH, &blocks),
                interrupt
            );
            assert!(policy.allows_contact(Contact::Direct { sender: id }, UNIX_EPOCH, &blocks));
        }
    }

    #[test]
    fn every_indirect_role_requires_explicit_admission() {
        let (_dir, path) = temp_store();
        for denied in ["a", "b"] {
            let mut policy = Policy::load(&path).unwrap();
            for id in ["a", "b"] {
                policy.set(id, entry(id, id != denied, true, true));
            }
            policy.save().unwrap();
            let policy = Policy::load(&path).unwrap();
            for contact in [
                Contact::Relay {
                    sender: "a",
                    via: "b",
                },
                Contact::Introduction {
                    introducer: "a",
                    subject: "b",
                },
            ] {
                assert!(!policy.allows_contact(contact, UNIX_EPOCH, &ContactBlocks::default()));
                assert!(!policy.get(denied).unwrap().admitted);
            }
        }
    }

    #[test]
    fn nanosecond_deadlines_are_exact_for_runtime_and_persisted_blocks_independently() {
        let (_dir, path) = temp_store();
        let deadline = UNIX_EPOCH + Duration::new(10, 123_456_789);
        for persisted in [false, true] {
            let mut policy = Policy::load(&path).unwrap();
            let mut settings = entry("A", true, true, true);
            let mut blocks = ContactBlocks::default();
            if persisted {
                settings.block = PersonaBlock::Until(deadline);
            } else {
                blocks.set("a", ContactBlock::Until(deadline));
            }
            policy.set("a", settings.clone());
            policy.save().unwrap();
            let policy = Policy::load(&path).unwrap();
            assert_eq!(policy.get("a"), Some(&settings));
            for (at, allowed) in [
                (deadline - Duration::from_nanos(1), false),
                (deadline, true),
                (deadline + Duration::from_nanos(1), true),
            ] {
                assert_eq!(policy.allows_post("a", at, &blocks), allowed);
                assert_eq!(policy.allows_interruption("a", at, &blocks), allowed);
                assert_eq!(
                    policy.allows_contact(Contact::Direct { sender: "a" }, at, &blocks),
                    allowed
                );
            }
        }
    }

    #[test]
    fn future_delivery_reloads_authoritative_admission() {
        let (_dir, path) = temp_store();
        let mut writer = Policy::load(&path).unwrap();
        writer.set("a", entry("A", true, true, true));
        writer.save().unwrap();
        let snapshot = Policy::load(&path).unwrap();
        writer.set("a", entry("A", false, true, true));
        writer.save().unwrap();
        let blocks = ContactBlocks::default();
        assert!(snapshot.allows_post("a", UNIX_EPOCH, &blocks));
        assert!(!Policy::load(&path)
            .unwrap()
            .allows_post("a", UNIX_EPOCH, &blocks));
    }

    #[test]
    fn deleted_policy_is_not_resurrected_by_stale_snapshot() {
        let (_dir, path) = temp_store();
        let mut policy = Policy::load(&path).unwrap();
        policy.save().unwrap();
        fs::remove_file(&path).unwrap();
        policy.set("a", entry("A", true, true, true));
        assert!(policy.save().is_err());
        assert!(!path.exists());
    }

    #[test]
    fn concurrent_stale_snapshots_cannot_both_save() {
        let (_dir, path) = temp_store();
        let mut first = Policy::load(&path).unwrap();
        let mut second = Policy::load(&path).unwrap();
        first.set("a", entry("A", true, true, true));
        second.set("b", entry("B", true, true, true));
        let barrier = std::sync::Barrier::new(2);
        let (a, b) = std::thread::scope(|scope| {
            let a = scope.spawn(|| {
                barrier.wait();
                first.save()
            });
            let b = scope.spawn(|| {
                barrier.wait();
                second.save()
            });
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_ne!(a.is_ok(), b.is_ok());
        let policy = Policy::load(&path).unwrap();
        assert_ne!(policy.get("a").is_some(), policy.get("b").is_some());
    }

    #[test]
    fn held_directory_lock_returns_would_block_without_mutation() {
        let (dir, path) = temp_store();
        let mut policy = Policy::load(&path).unwrap();
        policy.save().unwrap();
        let bytes = fs::read(&path).unwrap();
        let lock = fs::File::open(dir.path()).unwrap();
        lock.lock().unwrap();
        assert_eq!(
            Policy::load(&path).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(policy.save().unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        lock.unlock().unwrap();
        policy.save().unwrap();
    }

    #[test]
    fn strict_schema_and_deadline_bounds_reject_without_rewriting() {
        let (_dir, path) = temp_store();
        let valid = r#"{"version":1,"personas":{"a":{"nickname":"A","admitted":true,"may_post":true,"may_interrupt":true,"block":{"until_seconds":10,"until_nanos":123}}}}"#;
        let mut cases = vec![
            r#"{"version":1}"#.to_owned(),
            valid.replace(r#","block":{"until_seconds":10,"until_nanos":123}"#, ""),
        ];
        for field in [
            "\"version\":1,",
            "\"nickname\":\"A\",",
            "\"admitted\":true,",
            "\"may_post\":true,",
            "\"may_interrupt\":true,",
            "\"until_seconds\":10,",
        ] {
            cases.push(valid.replace(field, ""));
        }
        cases.push(valid.replace(",\"until_nanos\":123", ""));
        cases.push(valid.replace("\"personas\"", "\"unknown\""));
        for marker in [
            "\"version\":1",
            "\"nickname\":\"A\"",
            "\"until_seconds\":10",
        ] {
            cases.push(valid.replace(marker, &format!("{marker},\"unknown\":true")));
        }
        cases.push(valid.replace("123", "1000000000"));
        cases.push(valid.replace("10", "18446744073709551615"));
        cases.push(valid.replace("123", "-1"));
        cases.push(valid.replace("123", "1.5"));
        for bytes in cases {
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                Policy::load(&path).err().unwrap().kind(),
                io::ErrorKind::InvalidData,
                "{bytes}"
            );
            assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        }
        let mut policy = Policy::load(path.with_file_name("new.json")).unwrap();
        policy.set(
            "a",
            PersonaPolicy {
                block: PersonaBlock::Until(UNIX_EPOCH - Duration::from_nanos(1)),
                ..entry("A", true, true, true)
            },
        );
        assert_eq!(
            policy.save().unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(!path.with_file_name("new.json").exists());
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
