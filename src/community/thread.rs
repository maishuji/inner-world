//! A small, synthetic-only thread store for headless prototypes.
//!
//! These low-level helpers perform no permission checks and create no archive.
//! Store operations
//! serialize per parent directory, so unrelated stores in the same directory
//! can briefly contend; this keeps the lock inode stable across atomic replaces.

use super::{
    permissions::{deserialize_enum_string, deserialize_object},
    storage::DirectoryLock,
};
use std::fs;
use std::path::Path;

pub(crate) const PERSONA_ID: &str = "persona:synthetic-01";
const THREAD_ID: &str = "thread:synthetic-01";
const OPENING_TURN_ID: &str = "turn:synthetic-opening-01";
const REPLY_TURN_ID: &str = "turn:owner-reply-01";
const OPENING_TEXT: &str = "I have been thinking about how small daily rituals shape a place.";

/// A reply selected from the supplied synthetic options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuppliedReply {
    /// Agree with the scripted persona.
    Agree,
    /// Disagree with the scripted persona.
    Disagree,
    /// Ask for more detail.
    AskMore,
}

/// The one fixed direct post delivered into the synthetic thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowUp {
    queue_id: u64,
    #[serde(deserialize_with = "deserialize_enum_string")]
    route: FollowUpRoute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum FollowUpRoute {
    DirectRook,
}

impl FollowUp {
    /// Original recipient-local queue ID.
    pub fn queue_id(&self) -> u64 {
        self.queue_id
    }

    /// Stable author identity, independent of the current nickname.
    pub fn author_id(&self) -> &'static str {
        PERSONA_ID
    }

    /// Fixed directly authored Rook text, with no stored payload.
    pub fn text(&self) -> &'static str {
        "I notice those daily rituals most when I come back after being away."
    }
}

/// Stable identities and turns for the scripted local opening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// Stable synthetic persona identity.
    pub persona_id: String,
    /// Stable thread identity.
    pub thread_id: String,
    /// Stable scripted opening turn identity.
    pub opening_turn_id: String,
    /// Stable owner reply turn identity when supplied.
    pub reply_turn_id: Option<String>,
    /// Supplied reply choice, if one was recorded.
    pub reply: Option<SuppliedReply>,
    follow_up: Option<FollowUp>,
}

impl Thread {
    /// The delivered fixed post, if the slot has been filled.
    pub fn follow_up(&self) -> Option<FollowUp> {
        self.follow_up
    }

    pub(crate) fn prepare_follow_up(&mut self, queue_id: u64) -> Result<Vec<u8>, ThreadError> {
        self.follow_up = Some(FollowUp {
            queue_id,
            route: FollowUpRoute::DirectRook,
        });
        encode(self)
    }

    /// Return the scripted opening shown to the caller.
    pub fn opening_text(&self) -> &'static str {
        OPENING_TEXT
    }

    /// Return the fixed display text for a supplied reply, if present.
    pub fn reply_text(&self) -> Option<&'static str> {
        self.reply.map(|reply| match reply {
            SuppliedReply::Agree => "That sounds worth paying attention to.",
            SuppliedReply::Disagree => "I see it differently.",
            SuppliedReply::AskMore => "What makes you say that?",
        })
    }
}

/// Failure to safely load or update the explicitly selected synthetic store.
#[derive(Debug)]
pub enum ThreadError {
    /// Store I/O failed.
    Io(std::io::Error),
    /// Existing store bytes are corrupt or use an unsupported schema.
    InvalidStore,
    /// A concurrent writer changed the snapshot.
    ConcurrentChange,
}

impl From<std::io::Error> for ThreadError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

fn fixture() -> Thread {
    Thread {
        persona_id: PERSONA_ID.into(),
        thread_id: THREAD_ID.into(),
        opening_turn_id: OPENING_TURN_ID.into(),
        reply_turn_id: None,
        reply: None,
        follow_up: None,
    }
}

fn reply_name(reply: SuppliedReply) -> &'static str {
    match reply {
        SuppliedReply::Agree => "agree",
        SuppliedReply::Disagree => "disagree",
        SuppliedReply::AskMore => "ask_more",
    }
}

fn parse_reply(value: &serde_json::Value) -> Result<Option<SuppliedReply>, ThreadError> {
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(value) => match value.as_str() {
            "agree" => Ok(Some(SuppliedReply::Agree)),
            "disagree" => Ok(Some(SuppliedReply::Disagree)),
            "ask_more" => Ok(Some(SuppliedReply::AskMore)),
            _ => Err(ThreadError::InvalidStore),
        },
        _ => Err(ThreadError::InvalidStore),
    }
}

// Deserialize the fixed record directly so duplicate keys cannot collapse.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredThread {
    schema: u64,
    persona_id: String,
    thread_id: String,
    opening_turn_id: String,
    opening_text: String,
    // Value accepts explicit null but, unlike Option, does not default missing fields.
    reply_turn_id: serde_json::Value,
    reply: serde_json::Value,
    #[serde(default, deserialize_with = "decode_follow_up_field")]
    follow_up: Option<Option<FollowUp>>,
}

fn decode_follow_up_field<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<FollowUp>>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Slot {
        Occupied(#[serde(deserialize_with = "deserialize_object")] FollowUp),
        Empty(()),
    }
    use serde::Deserialize;
    Ok(Some(match Slot::deserialize(deserializer)? {
        Slot::Occupied(post) => Some(post),
        Slot::Empty(()) => None,
    }))
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Thread, ThreadError> {
    let stored: StoredThread = {
        use serde::Deserialize;
        #[derive(Deserialize)]
        struct Object(#[serde(deserialize_with = "deserialize_object")] StoredThread);
        let Object(stored) =
            serde_json::from_slice(bytes).map_err(|_| ThreadError::InvalidStore)?;
        stored
    };
    if !matches!((stored.schema, stored.follow_up), (1, None) | (2, Some(_)))
        || stored.persona_id != PERSONA_ID
        || stored.thread_id != THREAD_ID
        || stored.opening_turn_id != OPENING_TURN_ID
        || stored.opening_text != OPENING_TEXT
    {
        return Err(ThreadError::InvalidStore);
    }
    let reply = parse_reply(&stored.reply)?;
    if (reply.is_some() && stored.reply_turn_id.as_str() != Some(REPLY_TURN_ID))
        || (reply.is_none() && !stored.reply_turn_id.is_null())
    {
        return Err(ThreadError::InvalidStore);
    }
    let mut thread = fixture();
    thread.reply = reply;
    thread.follow_up = stored.follow_up.flatten();
    thread.reply_turn_id = reply.map(|_| REPLY_TURN_ID.to_owned());
    Ok(thread)
}

fn encode(thread: &Thread) -> Result<Vec<u8>, ThreadError> {
    let mut value = serde_json::json!({
        "schema": 1,
        "persona_id": PERSONA_ID,
        "thread_id": THREAD_ID,
        "opening_turn_id": OPENING_TURN_ID,
        "opening_text": OPENING_TEXT,
        "reply_turn_id": thread.reply_turn_id,
        "reply": thread.reply.map(reply_name),
    });
    if let Some(post) = thread.follow_up {
        value["schema"] = 2.into();
        value["follow_up"] = serde_json::to_value(post).map_err(|_| ThreadError::InvalidStore)?;
    }
    serde_json::to_vec_pretty(&value).map_err(|_| ThreadError::InvalidStore)
}

fn lock_directory(path: &Path) -> Result<DirectoryLock, ThreadError> {
    DirectoryLock::acquire(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::WouldBlock {
            ThreadError::ConcurrentChange
        } else {
            ThreadError::Io(error)
        }
    })
}

fn write_snapshot(
    path: &Path,
    old: Option<&[u8]>,
    thread: &Thread,
    directory_lock: &DirectoryLock,
) -> Result<(), ThreadError> {
    replace_snapshot(path, old, &encode(thread)?, directory_lock)
}

pub(crate) fn replace_snapshot(
    path: &Path,
    old: Option<&[u8]>,
    bytes: &[u8],
    directory_lock: &DirectoryLock,
) -> Result<(), ThreadError> {
    directory_lock.check(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let current = match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(ThreadError::Io(error)),
    };
    if current.as_deref() != old {
        return Err(ThreadError::ConcurrentChange);
    }
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    use std::io::Write;
    temporary.write_all(bytes)?;
    temporary
        .persist(path)
        .map_err(|error| ThreadError::Io(error.error))?;
    Ok(())
}

/// Open or initialize the same scripted thread without creating duplicates.
pub fn open(path: &Path) -> Result<Thread, ThreadError> {
    let directory_lock = lock_directory(path)?;
    open_locked(path, &directory_lock)
}

pub(crate) fn open_locked(
    path: &Path,
    directory_lock: &DirectoryLock,
) -> Result<Thread, ThreadError> {
    directory_lock.check(path)?;
    match fs::read(path) {
        Ok(bytes) => decode(&bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let thread = fixture();
            write_snapshot(path, None, &thread, directory_lock)?;
            Ok(thread)
        }
        Err(error) => Err(ThreadError::Io(error)),
    }
}

/// Record the selected supplied reply exactly once.
///
/// If another caller holds the parent-directory lock, this returns
/// [`ThreadError::ConcurrentChange`] without changing the store. A later
/// sequential call returns the already stored first choice.
pub fn reply(path: &Path, selection: SuppliedReply) -> Result<Thread, ThreadError> {
    let directory_lock = lock_directory(path)?;
    reply_locked(path, selection, &directory_lock)
}

pub(crate) fn reply_locked(
    path: &Path,
    selection: SuppliedReply,
    directory_lock: &DirectoryLock,
) -> Result<Thread, ThreadError> {
    directory_lock.check(path)?;
    let bytes = fs::read(path)?;
    let mut thread = decode(&bytes)?;
    if thread.reply.is_none() {
        thread.reply = Some(selection);
        thread.reply_turn_id = Some(REPLY_TURN_ID.to_owned());
        write_snapshot(path, Some(&bytes), &thread, directory_lock)?;
    }
    Ok(thread)
}

// Reset is a validated replacement, never a delete/recreate window.
pub(crate) fn reset_locked(path: &Path, guard: &DirectoryLock) -> Result<Thread, ThreadError> {
    guard.check(path)?;
    let old = match fs::read(path) {
        Ok(bytes) => {
            decode(&bytes)?;
            Some(bytes)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let thread = fixture();
    write_snapshot(path, old.as_deref(), &thread, guard)?;
    Ok(thread)
}

/// Explicitly delete the synthetic store; callers may then reopen the fixture.
///
/// Returns [`ThreadError::ConcurrentChange`] immediately when another caller
/// holds the parent-directory lock.
pub fn discard(path: &Path) -> Result<(), ThreadError> {
    let _directory_lock = lock_directory(path)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(ThreadError::Io(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_reply_and_restart_preserve_stable_fixture_and_choice() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        let first = open(&path).expect("open fixture");
        assert_eq!(first.persona_id, PERSONA_ID);
        assert_eq!(first.thread_id, THREAD_ID);
        assert_eq!(first.opening_turn_id, OPENING_TURN_ID);
        let recorded = reply(&path, SuppliedReply::Disagree).expect("record supplied reply");
        assert_eq!(recorded.reply_turn_id.as_deref(), Some(REPLY_TURN_ID));
        assert_eq!(recorded.reply, Some(SuppliedReply::Disagree));
        assert_eq!(open(&path).expect("restart"), recorded);
        assert_eq!(
            reply(&path, SuppliedReply::Agree).expect("repeat reply"),
            recorded
        );
    }

    #[test]
    fn unknown_or_corrupt_existing_bytes_are_never_overwritten() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        for bytes in [br"not json".as_slice(), br#"{"schema":99}"#.as_slice()] {
            fs::write(&path, bytes).expect("write input");
            assert!(matches!(open(&path), Err(ThreadError::InvalidStore)));
            assert_eq!(fs::read(&path).expect("read preserved input"), bytes);
        }
    }

    #[test]
    fn fixed_schema_rejects_unknown_fields_without_overwriting_existing_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        open(&path).expect("initialize");
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("read")).expect("valid JSON");
        value["future_field"] = serde_json::json!("must not be ignored");
        let bytes = serde_json::to_vec(&value).expect("encode");
        fs::write(&path, &bytes).expect("write extended state");
        assert!(matches!(open(&path), Err(ThreadError::InvalidStore)));
        assert!(matches!(
            reply(&path, SuppliedReply::Agree),
            Err(ThreadError::InvalidStore)
        ));
        assert_eq!(fs::read(&path).expect("preserved state"), bytes);
    }

    #[test]
    fn scripted_text_is_available_after_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        open(&path).expect("initialize");
        reply(&path, SuppliedReply::Disagree).expect("reply");
        let loaded = open(&path).expect("restart");
        assert_eq!(loaded.opening_text(), OPENING_TEXT);
        assert_eq!(loaded.reply_text(), Some("I see it differently."));
    }

    #[test]
    fn held_directory_lock_rejects_mutation_without_changing_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        open(&path).expect("initialize");
        let before = fs::read(&path).expect("snapshot");
        let lock = fs::File::open(dir.path()).expect("open directory");
        lock.lock().expect("hold directory lock");
        assert!(matches!(
            reply(&path, SuppliedReply::Agree),
            Err(ThreadError::ConcurrentChange)
        ));
        assert_eq!(fs::read(&path).expect("unchanged store"), before);
        assert!(matches!(discard(&path), Err(ThreadError::ConcurrentChange)));
        assert_eq!(fs::read(&path).expect("still present"), before);
    }

    #[test]
    fn directory_lock_is_released_when_guard_drops() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        let first = lock_directory(&path).expect("first lock");
        assert!(matches!(
            lock_directory(&path),
            Err(ThreadError::ConcurrentChange)
        ));
        let inherited_handle = first.duplicate_handle().expect("clone locked file handle");
        drop(first);
        let second = lock_directory(&path).expect("lock released before clone closes");
        drop(second);
        drop(inherited_handle);
    }

    #[test]
    fn concurrent_replies_return_and_persist_the_single_winning_choice() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        open(&path).expect("initialize");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
        let handles: Vec<_> = [SuppliedReply::Agree, SuppliedReply::Disagree]
            .into_iter()
            .map(|selection| {
                let barrier = barrier.clone();
                let path = path.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    reply(&path, selection)
                })
            })
            .collect();
        barrier.wait();
        let outcomes = handles
            .into_iter()
            .map(|handle| handle.join().expect("thread"))
            .collect::<Vec<_>>();
        let successful: Vec<_> = outcomes
            .iter()
            .filter_map(|outcome| outcome.as_ref().ok())
            .collect();
        assert!(
            !successful.is_empty(),
            "at least one concurrent caller wins"
        );
        assert!(outcomes.iter().all(
            |outcome| outcome.is_ok() || matches!(outcome, Err(ThreadError::ConcurrentChange))
        ));
        let stored = open(&path).expect("stored choice");
        assert!(successful.iter().all(|result| **result == stored));
        assert!(matches!(
            stored.reply,
            Some(SuppliedReply::Agree | SuppliedReply::Disagree)
        ));
    }

    #[test]
    fn malformed_reply_state_is_rejected_without_overwrite() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        open(&path).expect("initialize");
        let bytes = br#"{"schema":1,"persona_id":"persona:synthetic-01","thread_id":"thread:synthetic-01","opening_turn_id":"turn:synthetic-opening-01","opening_text":"I have been thinking about how small daily rituals shape a place.","reply":"free form","reply_turn_id":"turn:owner-reply-01"}"#;
        fs::write(&path, bytes).expect("write malformed state");
        assert!(matches!(open(&path), Err(ThreadError::InvalidStore)));
        assert_eq!(fs::read(&path).expect("preserved state"), bytes);
    }

    #[test]
    fn discard_is_explicit_and_reopening_reuses_fixture_identities() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("thread.json");
        let before = open(&path).expect("open fixture");
        reply(&path, SuppliedReply::Agree).expect("reply");
        discard(&path).expect("explicit discard");
        let after = open(&path).expect("reopen fixture");
        assert_eq!(before.persona_id, after.persona_id);
        assert_eq!(before.thread_id, after.thread_id);
        assert_eq!(after.reply, None);
    }
}
