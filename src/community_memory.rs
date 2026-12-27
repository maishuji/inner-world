//! Local persistence for live Community threads, independent of GTK and Ollama.

use crate::community_local::{Message, Role, MAX_USER_BYTES};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, BufWriter, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;
const WEB_VERSION: u32 = 2;
const STAGING_PREFIX: &str = ".world-staging-";
const STAGING_SUFFIX: &str = ".tmp";
const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;
const MAX_SETTINGS_BYTES: usize = 8192;

pub(crate) enum SettingsFile {
    Appearance,
    Models,
    Search,
}

impl SettingsFile {
    fn name(self) -> &'static str {
        match self {
            Self::Appearance => "appearance.json",
            Self::Models => "models.json",
            Self::Search => "search.json",
        }
    }
}
const MAX_THREADS: usize = 256;
const MAX_BLOCKS: usize = 256;
const MAX_PERSONA_BYTES: usize = 64;
/// Maximum UTF-8 bytes in a stored reply, including all continuations.
pub const MAX_ASSISTANT_BYTES: usize = 16 * 1024;
const MAX_SUMMARY_BYTES: usize = 3072;
/// Stored history limit, independent of the engine's per-request context window.
pub const MAX_PAIRS_PER_THREAD: usize = 256;

/// Stable ID, never reused by this store, including after reset.
pub type ThreadId = u64;

/// A summary of a nonempty prefix of a thread's completed exchanges.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    /// Number of pairs covered, counting from the start of the thread.
    pub through: usize,
    /// Nonblank UTF-8 text of at most 3072 bytes, without NUL.
    pub text: String,
}

impl Summary {
    fn valid_for(&self, pairs: usize) -> bool {
        (1..=pairs).contains(&self.through) && valid_turn(&self.text, MAX_SUMMARY_BYTES)
    }
}

/// A saved thread with complete user–assistant exchanges only.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    persona_id: String,
    archived: bool,
    history: Vec<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summary: Option<Summary>,
    #[serde(
        default,
        deserialize_with = "unique_set",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    truncated: BTreeSet<usize>,
    #[serde(
        default,
        deserialize_with = "unique_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    web_sources: BTreeMap<usize, Vec<String>>,
}

// Display-only HTTPS subset. Never resolve, open or fetch a returned URL.
pub(crate) fn reference(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    url.len() <= 384
        && host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && url
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~:/?#%&=+".contains(&b))
}

fn valid_sources(urls: &[String]) -> bool {
    urls.len() <= 5
        && urls
            .iter()
            .enumerate()
            .all(|(i, url)| reference(url) && !urls[..i].contains(url))
}

impl Thread {
    /// Ordinary replies return None. Only legacy snapshots may have empty references.
    pub fn web_sources(&self, pair: usize) -> Option<&[String]> {
        self.web_sources.get(&pair).map(Vec::as_slice)
    }

    /// Stable persona identifier, independent of the model.
    pub fn persona_id(&self) -> &str {
        &self.persona_id
    }

    /// Whether this thread is in Archives and cannot receive replies.
    pub fn is_archived(&self) -> bool {
        self.archived
    }

    /// Completed turns, alternating user and assistant in chronological order.
    pub fn history(&self) -> &[Message] {
        &self.history
    }

    /// Whether the assistant hit its length limit in this one-based pair.
    pub fn is_truncated(&self, pair: usize) -> bool {
        self.truncated.contains(&pair)
    }

    /// Saved summary of the history prefix, if any.
    pub fn summary(&self) -> Option<&Summary> {
        self.summary.as_ref()
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    next_id: ThreadId,
    #[serde(deserialize_with = "unique_map")]
    threads: BTreeMap<ThreadId, Thread>,
    #[serde(deserialize_with = "unique_set")]
    blocked: BTreeSet<String>,
}

// Never let a later JSON entry silently replace a thread or a provider choice.
pub(crate) fn unique_map<'de, D, K, V>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de>,
{
    struct Unique<K, V>(std::marker::PhantomData<(K, V)>);
    impl<'de, K: Deserialize<'de> + Ord, V: Deserialize<'de>> serde::de::Visitor<'de> for Unique<K, V> {
        type Value = BTreeMap<K, V>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map of unique IDs")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut entries: A,
        ) -> Result<Self::Value, A::Error> {
            let mut values = BTreeMap::new();
            while let Some((id, value)) = entries.next_entry()? {
                if values.insert(id, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate ID"));
                }
            }
            Ok(values)
        }
    }
    deserializer.deserialize_map(Unique(std::marker::PhantomData))
}

fn unique_set<'de, D: serde::Deserializer<'de>, T: Deserialize<'de> + Ord>(
    deserializer: D,
) -> Result<BTreeSet<T>, D::Error> {
    let mut values = BTreeSet::new();
    for value in Vec::<T>::deserialize(deserializer)? {
        if !values.insert(value) {
            return Err(serde::de::Error::custom("duplicate set entry"));
        }
    }
    Ok(values)
}

impl Snapshot {
    fn json_budget(&self) -> usize {
        // IDs need no JSON escaping. Reserve two quotes per ID, commas between
        // IDs, and one byte per `true` flag that could become `false` on restore.
        let full_blocks = MAX_BLOCKS * (MAX_PERSONA_BYTES + 3) - 1;
        let used_blocks = self.blocked.iter().map(|id| id.len() + 2).sum::<usize>()
            + self.blocked.len().saturating_sub(1);
        let restore_bytes = self
            .threads
            .values()
            .filter(|thread| thread.archived)
            .count();
        MAX_SNAPSHOT_BYTES - (full_blocks - used_blocks) - restore_bytes
    }

    fn write_json(&self, writer: impl Write) -> io::Result<()> {
        let mut bounded = BoundedWriter {
            writer,
            remaining: self.json_budget(),
        };
        serde_json::to_writer(&mut bounded, self).map_err(io::Error::from)?;
        bounded.flush()
    }

    fn required_version(&self) -> u32 {
        if self.threads.values().any(|t| !t.web_sources.is_empty()) {
            WEB_VERSION
        } else {
            VERSION
        }
    }

    fn validate(&self) -> io::Result<()> {
        if self.version != self.required_version() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown Community snapshot version",
            ));
        }
        if self.next_id == 0
            || self.threads.len() > MAX_THREADS
            || self.blocked.len() > MAX_BLOCKS
            || self.blocked.iter().any(|id| !valid_persona(id))
            || self.threads.iter().any(|(&id, thread)| {
                id == 0
                    || id >= self.next_id
                    || !valid_persona(&thread.persona_id)
                    || thread.history.len() > MAX_PAIRS_PER_THREAD * 2
                    || thread.history.len() % 2 != 0
                    || thread
                        .truncated
                        .iter()
                        .any(|&pair| pair == 0 || pair > thread.history.len() / 2)
                    || thread
                        .summary()
                        .is_some_and(|s| !s.valid_for(thread.history.len() / 2))
                    || thread.web_sources.iter().any(|(&pair, urls)| {
                        pair == 0 || pair > thread.history.len() / 2 || !valid_sources(urls)
                    })
                    || thread.history.chunks_exact(2).any(|pair| {
                        pair[0].role != Role::User
                            || pair[1].role != Role::Assistant
                            || !valid_turn(&pair[0].content, MAX_USER_BYTES)
                            || !valid_turn(&pair[1].content, MAX_ASSISTANT_BYTES)
                    })
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid Community snapshot state",
            ));
        }
        Ok(())
    }
}

fn valid_persona(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_PERSONA_BYTES
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn valid_turn(text: &str, limit: usize) -> bool {
    text.len() <= limit && !text.trim().is_empty() && !text.contains('\0')
}

/// Owns the live Community snapshot and its exclusive writer lock until dropped.
pub struct WorldStore {
    dir: PathBuf,
    owner: u32,
    state: Snapshot,
    lock: File,
}

impl Drop for WorldStore {
    fn drop(&mut self) {
        // A concurrent child may still hold the same file description until exec.
        let _ = self.lock.unlock();
    }
}

impl WorldStore {
    /// Open `<user_data_dir>/community`, returning `WouldBlock` for a second writer.
    /// A missing snapshot starts empty; an invalid or unreadable one is an error.
    /// Under the writer lock, discard verified `.world-staging-*.tmp` crash residue.
    /// Unsafe staging entries or cleanup failures prevent opening. Ambiguous legacy
    /// temporary names are not managed and are left untouched.
    ///
    /// The caller supplies an existing, trusted XDG application data directory
    /// owned by the session UID, with trusted ancestors. This Linux store checks
    /// child ownership against that directory's UID, not the process UID. It
    /// rejects symlinks at the parent and store paths before opening them. The
    /// checks assume cooperative writers, not concurrent path substitution by a
    /// process that can already modify the trusted directory.
    pub fn open(user_data_dir: &Path) -> io::Result<Self> {
        let user_data_dir: PathBuf = user_data_dir.components().collect();
        let parent = fs::symlink_metadata(&user_data_dir)?;
        if !parent.is_dir() || parent.mode() & 0o022 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "untrusted Community data parent",
            ));
        }
        let owner = parent.uid();
        let dir = user_data_dir.canonicalize()?.join("community");
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error),
        }
        let metadata = fs::symlink_metadata(&dir)?;
        if !metadata.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Community path is not a directory",
            ));
        }
        check_private(&metadata, owner, 0o700)?;

        let lock_path = dir.join("world.lock");
        let options = || {
            let mut options = OpenOptions::new();
            options.read(true).write(true);
            options
        };
        let lock = match options().create_new(true).mode(0o600).open(&lock_path) {
            Ok(lock) => {
                lock.set_permissions(fs::Permissions::from_mode(0o600))?;
                lock
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                check_private_file(&lock_path, owner)?;
                options().open(&lock_path)?
            }
            Err(error) => return Err(error),
        };
        check_private(&lock.metadata()?, owner, 0o600)?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => io::ErrorKind::WouldBlock.into(),
            TryLockError::Error(error) => error,
        })?;
        clean_staging(&dir, owner)?;

        let path = dir.join("world.json");
        let state = if check_private_file(&path, owner)? {
            let mut bytes = Vec::new();
            File::open(path)?
                .take(MAX_SNAPSHOT_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > MAX_SNAPSHOT_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Community snapshot is too large",
                ));
            }
            let snapshot: Snapshot = serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            snapshot.validate()?;
            snapshot
                .write_json(io::sink())
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            snapshot
        } else {
            Snapshot {
                version: VERSION,
                next_id: 1,
                threads: BTreeMap::new(),
                blocked: BTreeSet::new(),
            }
        };
        Ok(Self {
            dir,
            owner,
            state,
            lock,
        })
    }

    /// All active and archived threads, keyed by stable ID.
    pub fn threads(&self) -> &BTreeMap<ThreadId, Thread> {
        &self.state.threads
    }

    /// Stable persona IDs the user has blocked.
    pub fn blocked_personas(&self) -> &BTreeSet<String> {
        &self.state.blocked
    }

    /// Create an empty active thread. Persona IDs use ASCII letters, digits, `-` and `_`.
    pub fn create(&mut self, persona_id: &str) -> io::Result<ThreadId> {
        if !valid_persona(persona_id) || self.state.threads.len() >= MAX_THREADS {
            return Err(invalid_input("invalid persona ID or thread limit reached"));
        }
        let id = self.state.next_id;
        let mut next = self.state.clone();
        next.next_id = id
            .checked_add(1)
            .ok_or_else(|| invalid_input("thread IDs exhausted"))?;
        next.threads.insert(
            id,
            Thread {
                persona_id: persona_id.into(),
                archived: false,
                history: Vec::new(),
                summary: None,
                truncated: BTreeSet::new(),
                web_sources: BTreeMap::new(),
            },
        );
        self.persist(next)?;
        Ok(id)
    }

    /// Move an existing thread to Archives without changing its ID or history.
    pub fn archive(&mut self, id: ThreadId) -> io::Result<()> {
        self.set_archived(id, true)
    }

    /// Return an archived thread to the active list without unblocking its persona.
    pub fn restore(&mut self, id: ThreadId) -> io::Result<()> {
        self.set_archived(id, false)
    }

    fn set_archived(&mut self, id: ThreadId, archived: bool) -> io::Result<()> {
        if self.thread(id)?.archived == archived {
            return Ok(());
        }
        let mut next = self.state.clone();
        next.threads
            .get_mut(&id)
            .ok_or(io::ErrorKind::NotFound)?
            .archived = archived;
        self.persist(next)
    }

    /// Permanently remove a thread. Active threads must first be archived.
    pub fn delete_archived(&mut self, id: ThreadId) -> io::Result<()> {
        if !self.thread(id)?.archived {
            return Err(invalid_input("only archived threads can be deleted"));
        }
        let mut next = self.state.clone();
        next.threads.remove(&id);
        self.persist(next)
    }

    /// Block a stable persona ID without modifying its threads.
    pub fn block(&mut self, persona_id: &str) -> io::Result<()> {
        if !valid_persona(persona_id) {
            return Err(invalid_input("invalid persona ID"));
        }
        if self.state.blocked.contains(persona_id) {
            return Ok(());
        }
        if self.state.blocked.len() >= MAX_BLOCKS {
            return Err(invalid_input("blocked persona limit reached"));
        }
        let mut next = self.state.clone();
        next.blocked.insert(persona_id.into());
        self.persist(next)
    }

    /// Unblock a persona without restoring threads or restarting any requests.
    pub fn unblock(&mut self, persona_id: &str) -> io::Result<()> {
        if !valid_persona(persona_id) {
            return Err(invalid_input("invalid persona ID"));
        }
        if !self.state.blocked.contains(persona_id) {
            return Ok(());
        }
        let mut next = self.state.clone();
        next.blocked.remove(persona_id);
        self.persist(next)
    }

    /// Clear threads and blocks, retaining the ID high-water mark and session lock.
    pub fn reset(&mut self) -> io::Result<()> {
        self.persist(Snapshot {
            version: VERSION,
            next_id: self.state.next_id,
            threads: BTreeMap::new(),
            blocked: BTreeSet::new(),
        })
    }

    /// Commit both turns together; reject missing, archived or blocked threads.
    /// The caller must separately verify that this reply is still current.
    pub fn commit_pair(&mut self, id: ThreadId, user: &str, assistant: &str) -> io::Result<()> {
        self.commit_pair_with_summary(id, user, assistant, None)
    }

    /// Atomically append a pair and optionally replace the summary of prior pairs.
    /// `None` keeps the previous summary. The caller must verify reply freshness.
    pub fn commit_pair_with_summary(
        &mut self,
        id: ThreadId,
        user: &str,
        assistant: &str,
        summary: Option<Summary>,
    ) -> io::Result<()> {
        self.commit_reply(id, user, assistant, summary, false)
    }

    /// Atomically append a pair, its length-limit marker and any updated prefix summary.
    pub fn commit_reply(
        &mut self,
        id: ThreadId,
        user: &str,
        assistant: &str,
        summary: Option<Summary>,
        truncated: bool,
    ) -> io::Result<()> {
        self.append_reply(id, user, assistant, summary, truncated, None)
    }

    /// Commit the answer, length-limit marker and search references atomically.
    pub fn commit_web(
        &mut self,
        id: ThreadId,
        user: &str,
        assistant: &str,
        sources: Vec<String>,
        truncated: bool,
    ) -> io::Result<()> {
        if sources.is_empty() || !valid_sources(&sources) {
            return Err(invalid_input("invalid web references"));
        }
        self.append_reply(id, user, assistant, None, truncated, Some(sources))
    }

    fn append_reply(
        &mut self,
        id: ThreadId,
        user: &str,
        assistant: &str,
        summary: Option<Summary>,
        truncated: bool,
        sources: Option<Vec<String>>,
    ) -> io::Result<()> {
        let thread = self.writable_thread(id)?;
        if !valid_turn(user, MAX_USER_BYTES)
            || !valid_turn(assistant, MAX_ASSISTANT_BYTES)
            || thread.history.len() >= MAX_PAIRS_PER_THREAD * 2
        {
            return Err(invalid_input(
                "invalid turn or thread history limit reached",
            ));
        }
        if summary
            .as_ref()
            .is_some_and(|s| !s.valid_for(thread.history.len() / 2))
        {
            return Err(invalid_input("invalid thread summary or source range"));
        }
        let mut next = self.state.clone();
        let thread = next.threads.get_mut(&id).ok_or(io::ErrorKind::NotFound)?;
        if let Some(summary) = summary {
            thread.summary = Some(summary);
        }
        thread.history.push(Message {
            role: Role::User,
            content: user.into(),
        });
        thread.history.push(Message {
            role: Role::Assistant,
            content: assistant.into(),
        });
        if let Some(sources) = sources {
            thread.web_sources.insert(thread.history.len() / 2, sources);
        }
        if truncated {
            thread.truncated.insert(thread.history.len() / 2);
        }
        self.persist(next)
    }

    /// Atomically extend the latest marked, unsummarized reply if it still matches `expected`.
    pub fn continue_reply(
        &mut self,
        id: ThreadId,
        expected: &str,
        combined: &str,
        truncated: bool,
    ) -> io::Result<()> {
        let thread = self.writable_thread(id)?;
        let pair = thread.history.len() / 2;
        if !thread.is_truncated(pair)
            || thread.web_sources(pair).is_some()
            || thread.summary().is_some_and(|s| s.through >= pair)
            || thread
                .history
                .last()
                .is_none_or(|reply| reply.content != expected)
        {
            return Err(invalid_input("latest reply cannot be continued"));
        }
        if combined.len() > MAX_ASSISTANT_BYTES
            || !combined
                .strip_prefix(expected)
                .is_some_and(|suffix| valid_turn(suffix, MAX_ASSISTANT_BYTES))
        {
            return Err(invalid_input("invalid reply continuation"));
        }
        let mut next = self.state.clone();
        let thread = next.threads.get_mut(&id).ok_or(io::ErrorKind::NotFound)?;
        let reply = thread.history.last_mut().ok_or(io::ErrorKind::NotFound)?;
        reply.content = combined.into();
        if !truncated {
            thread.truncated.remove(&pair);
        }
        self.persist(next)
    }

    fn writable_thread(&self, id: ThreadId) -> io::Result<&Thread> {
        let thread = self.thread(id)?;
        if thread.archived || self.state.blocked.contains(&thread.persona_id) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Community thread is read-only",
            ));
        }
        Ok(thread)
    }

    fn thread(&self, id: ThreadId) -> io::Result<&Thread> {
        self.state
            .threads
            .get(&id)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    /// Read optional Community appearance data separately from the conversation snapshot.
    pub fn read_appearance(&self) -> io::Result<Option<Vec<u8>>> {
        self.read_settings(SettingsFile::Appearance)
    }

    pub(crate) fn read_settings(&self, file: SettingsFile) -> io::Result<Option<Vec<u8>>> {
        let path = self.dir.join(file.name());
        if !check_private_file(&path, self.owner)? {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_SETTINGS_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_SETTINGS_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(bytes))
    }

    /// Atomically replace only the appearance sidecar under the Community writer lock.
    pub fn write_appearance(&self, bytes: &[u8]) -> io::Result<()> {
        self.write_settings(SettingsFile::Appearance, bytes)
    }

    pub(crate) fn write_settings(&self, file: SettingsFile, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > MAX_SETTINGS_BYTES {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let path = self.dir.join(file.name());
        check_private_file(&path, self.owner)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.dir)?;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
        temp.write_all(bytes)?;
        temp.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    fn persist(&mut self, mut next: Snapshot) -> io::Result<()> {
        next.version = next.required_version();
        let mut temp = tempfile::Builder::new()
            .prefix(STAGING_PREFIX)
            .suffix(STAGING_SUFFIX)
            .tempfile_in(&self.dir)?;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
        check_private(&temp.as_file().metadata()?, self.owner, 0o600)?;
        next.write_json(BufWriter::new(temp.as_file_mut()))?;
        temp.as_file().sync_all()?;
        temp.persist(self.dir.join("world.json"))
            .map_err(|error| error.error)?;
        self.state = next;
        Ok(())
    }
}

// Called only after locking. Cooperative writers cannot leave a live staging file here.
fn clean_staging(dir: &Path, owner: u32) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.as_encoded_bytes();
        if !name.starts_with(STAGING_PREFIX.as_bytes())
            || !name.ends_with(STAGING_SUFFIX.as_bytes())
        {
            continue;
        }
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_file() || metadata.nlink() != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsafe Community staging file type or link count",
            ));
        }
        let mode = metadata.mode() & 0o7777;
        // A crash before chmod can leave an empty file with owner bits masked off.
        let expected_mode = if metadata.len() == 0 && mode & !0o600 == 0 {
            mode
        } else {
            0o600
        };
        check_private(&metadata, owner, expected_mode)?;
        fs::remove_file(path)?;
    }
    Ok(())
}

fn check_private(metadata: &fs::Metadata, owner: u32, mode: u32) -> io::Result<()> {
    if metadata.uid() != owner || metadata.mode() & 0o7777 != mode {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe Community storage ownership or permissions",
        ));
    }
    Ok(())
}

fn check_private_file(path: &Path, owner: u32) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            check_private(&metadata, owner, 0o600)?;
            Ok(true)
        }
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Community storage path is not a regular file",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn invalid_input(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

struct BoundedWriter<W> {
    writer: W,
    remaining: usize,
}

impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(invalid_input("Community snapshot size limit reached"));
        }
        let written = self.writer.write(bytes)?;
        self.remaining -= written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_is_private_bounded_and_rejects_symlinks() {
        let root = tempfile::tempdir().unwrap();
        let store = WorldStore::open(root.path()).unwrap();
        let path = root.path().join("community/appearance.json");
        assert_eq!(store.read_appearance().unwrap(), None);
        store.write_appearance(b"{}").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        let oversized = vec![0; MAX_SETTINGS_BYTES + 1];
        assert!(store.write_appearance(&oversized).is_err());
        assert_eq!(store.read_appearance().unwrap().unwrap(), b"{}");
        fs::write(&path, oversized).unwrap();
        assert!(store.read_appearance().is_err());
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("world.lock", &path).unwrap();
        assert!(store.read_appearance().is_err());
        assert!(store.write_appearance(b"{}").is_err());
        assert!(path.is_symlink());
    }

    #[test]
    fn web_references_survive_restart_outside_prompt_history() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("kit").unwrap();
        store.commit_pair(id, "Q", "A").unwrap();
        let version = || {
            serde_json::from_slice::<serde_json::Value>(
                &fs::read(root.path().join("community/world.json")).unwrap(),
            )
            .unwrap()["version"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(version(), 1);
        drop(store);
        let mut store = WorldStore::open(root.path()).unwrap();
        assert!(store
            .commit_web(id, "Q", "A", vec!["file:///bad".into()], false)
            .is_err());
        store
            .commit_web(
                id,
                "Web",
                "Réponse",
                vec!["https://example.org/a".into()],
                false,
            )
            .unwrap();
        assert!(store
            .commit_web(id, "Autre", "Résultat", vec![], false)
            .is_err());
        // Pre-retrieval snapshots could contain empty reference lists.
        store
            .append_reply(id, "Autre", "Résultat", None, false, Some(vec![]))
            .unwrap();
        assert_eq!(version(), 2);
        drop(store);
        let store = WorldStore::open(root.path()).unwrap();
        let thread = &store.threads()[&id];
        assert_eq!(thread.web_sources(1), None);
        assert_eq!(thread.web_sources(2).unwrap(), ["https://example.org/a"]);
        assert!(thread.web_sources(3).unwrap().is_empty());
        assert_eq!(thread.history()[3].content, "Réponse");
        let mut store = store;
        store
            .commit_web(
                id,
                "Suite",
                "Début",
                vec!["https://example.org/b".into()],
                true,
            )
            .unwrap();
        drop(store);
        let mut store = WorldStore::open(root.path()).unwrap();
        assert!(store.threads()[&id].is_truncated(4));
        assert!(store
            .continue_reply(id, "Début", "Début et fin", false)
            .is_err());
        assert_eq!(
            store.threads()[&id].web_sources(4).unwrap(),
            ["https://example.org/b"]
        );
        store.archive(id).unwrap();
        store.delete_archived(id).unwrap();
        assert_eq!(version(), 1);
    }

    #[test]
    fn dropping_store_releases_lock_even_with_inherited_descriptor() {
        let root = tempfile::tempdir().unwrap();
        let store = WorldStore::open(root.path()).unwrap();
        // A concurrent fork retains the open file description until exec.
        let inherited = store.lock.try_clone().unwrap();
        assert!(
            matches!(WorldStore::open(root.path()), Err(e) if e.kind() == io::ErrorKind::WouldBlock)
        );
        drop(store);
        let reopened = WorldStore::open(root.path()).unwrap();
        drop(inherited);
        assert!(
            matches!(WorldStore::open(root.path()), Err(e) if e.kind() == io::ErrorKind::WouldBlock)
        );
        drop(reopened);
    }

    #[test]
    fn restart_preserves_history_archives_blocks_and_ids() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let first = store.create("rook").unwrap();
        let second = store.create("rook").unwrap();
        store.commit_pair(first, "Hello", "Hi").unwrap();
        store.commit_pair(second, "Tea?", "Yes").unwrap();
        store.archive(second).unwrap();
        assert!(store.commit_pair(second, "late", "reply").is_err());
        assert!(store.delete_archived(first).is_err());
        store.block("rook").unwrap();
        drop(store);

        let mut store = WorldStore::open(root.path()).unwrap();
        assert_eq!(store.threads().len(), 2);
        assert_eq!(store.threads()[&first].history()[1].content, "Hi");
        assert_eq!(store.threads()[&second].history()[0].content, "Tea?");
        assert!(store.threads()[&second].is_archived());
        assert!(store.blocked_personas().contains("rook"));
        store.restore(second).unwrap();
        assert!(store.commit_pair(second, "still", "blocked").is_err());
        assert!(store.commit_pair(first, "also", "blocked").is_err());
        store.unblock("rook").unwrap();
        store.commit_pair(second, "again", "allowed").unwrap();
        store.archive(second).unwrap();
        store.delete_archived(second).unwrap();
        drop(store);

        let mut store = WorldStore::open(root.path()).unwrap();
        assert_eq!(store.threads().keys().copied().collect::<Vec<_>>(), [first]);
        store.block("rook").unwrap();
        store.archive(first).unwrap();
        store.reset().unwrap();
        assert!(store.commit_pair(first, "late", "reply").is_err());
        assert!(WorldStore::open(root.path()).is_err());
        drop(store);
        let mut store = WorldStore::open(root.path()).unwrap();
        assert!(store.threads().is_empty());
        assert!(store.blocked_personas().is_empty());
        assert!(store.create("rook").unwrap() > second);
    }

    #[test]
    fn session_lock_survives_snapshot_replacement_and_files_are_private() {
        use std::os::unix::fs::MetadataExt;

        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let dir = root.path().join("community");
        let lock = dir.join("world.lock");
        let inode = fs::metadata(&lock).unwrap().ino();
        assert_eq!(
            WorldStore::open(root.path()).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        store.create("rook").unwrap();
        store.reset().unwrap();
        assert_eq!(fs::metadata(&lock).unwrap().ino(), inode);
        assert!(WorldStore::open(root.path()).is_err());
        for path in [lock, dir.join("world.json")] {
            assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, 0o600);
        }
        drop(store);
        assert!(WorldStore::open(root.path()).is_ok());
    }

    fn summary(through: usize, text: &str) -> Summary {
        Summary {
            through,
            text: text.into(),
        }
    }

    #[test]
    fn summary_survives_restart_and_is_removed_with_its_thread() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let first = store.create("rook").unwrap();
        let second = store.create("rook").unwrap();
        store.commit_pair(first, "one", "reply").unwrap();
        drop(store);

        let mut store = WorldStore::open(root.path()).unwrap();
        assert_eq!(store.threads()[&first].summary(), None);
        let original = summary(1, &"é".repeat(1536));
        store
            .commit_pair_with_summary(first, "two", "reply", Some(original.clone()))
            .unwrap();
        store.commit_pair(first, "three", "reply").unwrap();
        store
            .commit_pair_with_summary(first, "four", "reply", None)
            .unwrap();
        store.archive(first).unwrap();
        drop(store);

        let mut store = WorldStore::open(root.path()).unwrap();
        assert_eq!(store.threads()[&first].summary(), Some(&original));
        assert_eq!(store.threads()[&first].history().len(), 8);
        assert_eq!(store.threads()[&second].summary(), None);
        store.delete_archived(first).unwrap();
        store.commit_pair(second, "one", "reply").unwrap();
        store
            .commit_pair_with_summary(second, "two", "reply", Some(summary(1, "old")))
            .unwrap();
        store
            .commit_pair_with_summary(second, "three", "reply", Some(summary(2, "updated")))
            .unwrap();
        drop(store);

        let mut store = WorldStore::open(root.path()).unwrap();
        assert!(!store.threads().contains_key(&first));
        assert_eq!(
            store.threads()[&second].summary(),
            Some(&summary(2, "updated"))
        );
        store.reset().unwrap();
        drop(store);
        assert!(WorldStore::open(root.path()).unwrap().threads().is_empty());
    }

    #[test]
    fn invalid_summary_rejects_the_entire_pair() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        store.commit_pair(id, "first", "reply").unwrap();
        let path = root.path().join("community/world.json");
        let before = fs::read(&path).unwrap();
        for invalid in [
            summary(0, "empty prefix"),
            summary(2, "pending pair"),
            summary(1, ""),
            summary(1, "a\0b"),
            summary(1, &"é".repeat(1537)),
        ] {
            let error = store
                .commit_pair_with_summary(id, "next", "reply", Some(invalid))
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(store.threads()[&id].history().len(), 2);
            assert_eq!(store.threads()[&id].summary(), None);
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn continuation_preserves_prior_markers_and_summary_across_restarts() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        let saved = summary(1, "first pair");
        store.commit_reply(id, "one", "a", None, true).unwrap();
        store
            .commit_reply(id, "two", "b", Some(saved.clone()), true)
            .unwrap();
        drop(store);

        let mut store = WorldStore::open(root.path()).unwrap();
        assert!(!store.threads()[&id].is_truncated(0));
        assert!(store.threads()[&id].is_truncated(2));
        assert!(store.continue_reply(id, "a", "abc", false).is_err());
        store.continue_reply(id, "b", "bc", true).unwrap();
        drop(store);

        let mut store = WorldStore::open(root.path()).unwrap();
        assert!(store.continue_reply(id, "b", "bcd", false).is_err());
        store.continue_reply(id, "bc", "bcd", false).unwrap();
        drop(store);

        let mut store = WorldStore::open(root.path()).unwrap();
        let thread = &store.threads()[&id];
        assert!(thread.is_truncated(1));
        assert!(!thread.is_truncated(2));
        assert_eq!(thread.summary(), Some(&saved));
        assert_eq!(thread.history().len(), 4);
        assert_eq!(thread.history()[1].content, "a");
        assert_eq!(thread.history()[2].content, "two");
        assert_eq!(thread.history()[3].content, "bcd");
        assert!(store.continue_reply(id, "bcd", "bcde", false).is_err());
    }

    #[test]
    fn continuation_requires_a_writable_unsummarized_reply_and_nonblank_extension() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        assert!(store.continue_reply(id, "", "x", false).is_err());
        store.commit_reply(id, "one", "é", None, true).unwrap();
        store.archive(id).unwrap();
        assert!(store.continue_reply(id, "é", "é!", false).is_err());
        store.restore(id).unwrap();
        store.block("rook").unwrap();
        assert!(store.continue_reply(id, "é", "é!", false).is_err());
        store.unblock("rook").unwrap();
        let path = root.path().join("community/world.json");
        let before = fs::read(&path).unwrap();
        let limit = "é".repeat(8192);
        for combined in ["é", "é \n", "é\0", "other", &format!("{limit}!")] {
            assert!(store.continue_reply(id, "é", combined, false).is_err());
        }
        assert_eq!(fs::read(&path).unwrap(), before);
        store.continue_reply(id, "é", &limit, false).unwrap();
        drop(store);

        let mut snapshot: serde_json::Value = serde_json::from_slice(&before).unwrap();
        snapshot["threads"][id.to_string()]["summary"] = serde_json::json!(summary(1, "covered"));
        fs::write(&path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        assert!(store.continue_reply(id, "é", "é!", false).is_err());
    }

    #[test]
    fn legacy_snapshots_omit_markers_and_only_unique_completed_pairs_are_valid() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        store.commit_pair(id, "first", "reply").unwrap();
        drop(store);
        let path = root.path().join("community/world.json");
        let mut snapshot: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(snapshot["threads"][id.to_string()]
            .get("truncated")
            .is_none());
        let mut legacy = WorldStore::open(root.path()).unwrap();
        assert!(!legacy.threads()[&id].is_truncated(1));
        assert!(legacy.continue_reply(id, "reply", "reply!", false).is_err());
        drop(legacy);
        for markers in [vec![1], vec![0], vec![2], vec![1, 1]] {
            snapshot["threads"][id.to_string()]["truncated"] = serde_json::json!(markers);
            let bytes = serde_json::to_vec(&snapshot).unwrap();
            fs::write(&path, &bytes).unwrap();
            let result = WorldStore::open(root.path());
            if markers == [1] {
                drop(result.unwrap());
            } else {
                assert_eq!(result.err().unwrap().kind(), io::ErrorKind::InvalidData);
            }
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn summary_snapshot_requires_a_valid_completed_prefix() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        store.commit_pair(id, "first", "reply").unwrap();
        store.commit_pair(id, "second", "reply").unwrap();
        drop(store);
        let path = root.path().join("community/world.json");
        let mut snapshot: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let thread = &mut snapshot["threads"][id.to_string()];
        assert!(thread.get("summary").is_none());
        thread["summary"] = serde_json::json!({"through": 1, "text": "first pair"});
        fs::write(&path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        drop(WorldStore::open(root.path()).unwrap());

        for invalid in [
            serde_json::json!({"through": 0, "text": "empty prefix"}),
            serde_json::json!({"through": 3, "text": "future"}),
            serde_json::json!({"through": 1, "text": ""}),
            serde_json::json!({"through": 1, "text": "a\0b"}),
            serde_json::json!({"through": 1, "text": "é".repeat(1537)}),
            serde_json::json!({"through": 1, "text": "ok", "extra": true}),
        ] {
            snapshot["threads"][id.to_string()]["summary"] = invalid;
            let bytes = serde_json::to_vec(&snapshot).unwrap();
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                WorldStore::open(root.path()).err().unwrap().kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn invalid_snapshots_are_not_replaced() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        store.reset().unwrap();
        drop(store);
        let path = root.path().join("community/world.json");
        for data in [
            b"{".to_vec(),
            br#"{"version":2,"next_id":1,"threads":{},"blocked":[]}"#.to_vec(),
            br#"{"version":1,"next_id":0,"threads":{},"blocked":[]}"#.to_vec(),
            br#"{"version":1,"next_id":1,"threads":{},"blocked":["rook","rook"]}"#.to_vec(),
            br#"{"version":1,"next_id":2,"threads":{"1":{"persona_id":"rook","archived":false,"history":[{"role":"User","content":"unfinished"}]}},"blocked":[]}"#.to_vec(),
            br#"{"version":1,"next_id":2,"threads":{"1":{"persona_id":"rook","archived":false,"history":[]},"1":{"persona_id":"rook","archived":false,"history":[]}},"blocked":[]}"#.to_vec(),
            vec![b' '; MAX_SNAPSHOT_BYTES + 1],
        ] {
            fs::write(&path, &data).unwrap();
            assert_eq!(WorldStore::open(root.path()).err().unwrap().kind(), io::ErrorKind::InvalidData);
            assert_eq!(fs::read(&path).unwrap(), data);
        }
    }

    #[test]
    fn invalid_inputs_leave_snapshot_unchanged() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        let path = root.path().join("community/world.json");
        let before = fs::read(&path).unwrap();
        assert!(store.create("").is_err());
        assert!(store.block(&"x".repeat(MAX_PERSONA_BYTES + 1)).is_err());
        assert!(store.commit_pair(id, " ", "reply").is_err());
        assert!(store
            .commit_pair(id, "user", &"x".repeat(MAX_ASSISTANT_BYTES + 1))
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(store.threads()[&id].history().is_empty());
    }

    #[test]
    fn snapshot_budget_failure_preserves_previous_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        let path = root.path().join("community/world.json");
        let user = "u".repeat(MAX_USER_BYTES);
        let assistant = "a".repeat(MAX_ASSISTANT_BYTES);
        let mut fixture = store.state.clone();
        let empty_len = fs::metadata(&path).unwrap().len() as usize;
        store.commit_pair(id, &user, &assistant).unwrap();
        let pair_len = fs::metadata(&path).unwrap().len() as usize - empty_len + 1;
        let blocks: BTreeSet<_> = (0..MAX_BLOCKS)
            .map(|i| format!("{i:0width$}", width = MAX_PERSONA_BYTES))
            .collect();
        fixture.blocked.clone_from(&blocks);
        let metadata_len = serde_json::to_vec(&fixture).unwrap().len() - empty_len;
        let count = (MAX_SNAPSHOT_BYTES - empty_len - metadata_len + 1) / pair_len;
        assert!(count < MAX_PAIRS_PER_THREAD);
        let pair = store.threads()[&id].history().to_vec();
        fixture.threads.get_mut(&id).unwrap().history =
            pair.iter().cycle().take(count * 2).cloned().collect();
        let remaining = MAX_SNAPSHOT_BYTES - serde_json::to_vec(&fixture).unwrap().len();
        let history = &mut fixture.threads.get_mut(&id).unwrap().history;
        if remaining > 80 {
            // Add a partial pair so the remaining history budget is smaller than a new thread.
            let overhead = pair_len - user.len() - assistant.len();
            let content = remaining - overhead;
            let user_len = (content - 1).min(MAX_USER_BYTES);
            history.push(Message {
                role: Role::User,
                content: "u".repeat(user_len),
            });
            history.push(Message {
                role: Role::Assistant,
                content: "a".repeat(content - user_len),
            });
        }
        let turn_count = history.len();
        fixture.blocked.clear();
        fixture.threads.get_mut(&id).unwrap().archived = true;
        store.persist(fixture).unwrap();
        store.restore(id).unwrap();
        let before = fs::read(&path).unwrap();
        assert!(store.create(&"z".repeat(MAX_PERSONA_BYTES)).is_err());
        assert_eq!(
            store.commit_pair(id, &user, &assistant).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(store.threads()[&id].history().len(), turn_count);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 2);
        drop(store);
        let mut reopened = WorldStore::open(root.path()).unwrap();
        let last = blocks.last().unwrap();
        reopened.block(last).unwrap();
        let mut fixture = reopened.state.clone();
        fixture.blocked.clone_from(&blocks);
        fixture.blocked.remove(last);
        reopened.persist(fixture).unwrap();
        reopened.block(last).unwrap();
        assert!(reopened.block("one-too-many").is_err());
        reopened.archive(id).unwrap();
        reopened.restore(id).unwrap();
        assert_eq!(reopened.blocked_personas(), &blocks);
        assert_eq!(reopened.threads()[&id].history().len(), turn_count);
    }

    #[test]
    fn crash_residue_is_removed_only_by_lock_holder() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        store.commit_pair(id, "hello", "old history").unwrap();
        let dir = root.path().join("community");
        let snapshot = dir.join("world.json");
        let stale = dir.join(".world-staging-crashed.tmp");
        let legacy = dir.join(".tmpabcdef");
        let unrelated = dir.join(".world-staging-not-a-temp.txt");
        fs::copy(&snapshot, &stale).unwrap();
        fs::write(&legacy, b"legacy or unrelated").unwrap();
        fs::write(&unrelated, b"unrelated").unwrap();

        assert_eq!(
            WorldStore::open(root.path()).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&stale).unwrap(), fs::read(&snapshot).unwrap());
        drop(store);
        let mut store = WorldStore::open(root.path()).unwrap();
        assert!(!stale.exists());
        assert_eq!(store.threads()[&id].history()[1].content, "old history");
        store.archive(id).unwrap();
        store.delete_archived(id).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 4);
        assert!(!fs::read_to_string(&snapshot)
            .unwrap()
            .contains("old history"));
        let id = store.create("rook").unwrap();
        store.commit_pair(id, "hello", "reset history").unwrap();
        store.reset().unwrap();
        assert_eq!(fs::read(&legacy).unwrap(), b"legacy or unrelated");
        assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated");
        fs::remove_file(legacy).unwrap();
        fs::remove_file(unrelated).unwrap();
        let files = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<BTreeSet<_>>();
        assert_eq!(files, ["world.json".into(), "world.lock".into()].into());
        let text = fs::read_to_string(snapshot).unwrap();
        assert!(!text.contains("old history") && !text.contains("reset history"));
    }

    #[test]
    fn empty_staging_created_before_chmod_is_removed_but_unsafe_modes_are_not() {
        for (contents, mode, removable) in [
            (b"".as_slice(), 0o000, true),
            (b"".as_slice(), 0o200, true),
            (b"".as_slice(), 0o400, true),
            (b"nonempty".as_slice(), 0o400, false),
            (b"".as_slice(), 0o100, false),
            (b"".as_slice(), 0o644, false),
        ] {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path().join("community");
            DirBuilder::new().mode(0o700).create(&dir).unwrap();
            let snapshot = dir.join("world.json");
            let before = br#"{"version":1,"next_id":1,"threads":{},"blocked":[]}"#;
            fs::write(&snapshot, before).unwrap();
            fs::set_permissions(&snapshot, fs::Permissions::from_mode(0o600)).unwrap();
            let staging = dir.join(".world-staging-before-chmod.tmp");
            fs::write(&staging, contents).unwrap();
            fs::set_permissions(&staging, fs::Permissions::from_mode(mode)).unwrap();
            let opened = WorldStore::open(root.path());
            if removable {
                drop(opened.unwrap());
                assert_eq!(
                    fs::symlink_metadata(&staging).unwrap_err().kind(),
                    io::ErrorKind::NotFound
                );
            } else {
                assert_eq!(
                    opened.err().unwrap().kind(),
                    io::ErrorKind::PermissionDenied
                );
                let metadata = fs::symlink_metadata(&staging).unwrap();
                assert_eq!(metadata.len(), contents.len() as u64);
                assert_eq!(metadata.mode() & 0o7777, mode);
            }
            assert_eq!(fs::read(snapshot).unwrap(), before);
        }
    }

    #[test]
    fn suspicious_staging_names_fail_closed_without_removal() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        store.reset().unwrap();
        drop(store);
        let dir = root.path().join("community");
        let target = dir.join("world.json");
        let before = fs::read(&target).unwrap();
        let managed = dir.join(".world-staging-suspicious.tmp");
        symlink(&target, &managed).unwrap();
        assert_eq!(
            WorldStore::open(root.path()).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(fs::symlink_metadata(&managed).unwrap().is_symlink());
        assert_eq!(fs::read(&target).unwrap(), before);
        fs::remove_file(&managed).unwrap();
        fs::hard_link(&target, &managed).unwrap();
        assert_eq!(
            WorldStore::open(root.path()).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&managed).unwrap(), before);
        fs::remove_file(&managed).unwrap();
        fs::write(&managed, b"not private").unwrap();
        fs::set_permissions(&managed, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            WorldStore::open(root.path()).err().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&managed).unwrap(), b"not private");
        fs::remove_file(managed).unwrap();
        assert!(WorldStore::open(root.path()).is_ok());
    }

    #[test]
    fn restrictive_umask_still_creates_private_usable_storage() {
        const CHILD_ROOT: &str = "CARNET_ECHO_UMASK_TEST_CHILD_ROOT";
        if let Some(root) = std::env::var_os(CHILD_ROOT) {
            let root = PathBuf::from(root);
            let dir = root.join("community");
            let mut store = WorldStore::open(&root).expect("new store under umask 0777");
            store.create("rook").unwrap();
            drop(store);
            for (path, mode) in [
                (dir.clone(), 0o700),
                (dir.join("world.lock"), 0o600),
                (dir.join("world.json"), 0o600),
            ] {
                assert_eq!(fs::metadata(path).unwrap().mode() & 0o7777, mode);
            }
            let store = WorldStore::open(&root).unwrap();
            assert_eq!(store.threads().len(), 1);
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", "umask 777 && exec \"$@\"", "sh"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "community_memory::tests::restrictive_umask_still_creates_private_usable_storage",
                "--nocapture",
            ])
            .env(CHILD_ROOT, root.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    }

    #[test]
    fn unsafe_modes_are_rejected_without_repairing_them() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        store.reset().unwrap();
        drop(store);
        let dir = root.path().join("community");
        for (path, unsafe_mode, safe_mode) in [
            (root.path().to_path_buf(), 0o770, 0o700),
            (dir.clone(), 0o750, 0o700),
            (dir.join("world.lock"), 0o644, 0o600),
            (dir.join("world.json"), 0o644, 0o600),
        ] {
            fs::set_permissions(&path, fs::Permissions::from_mode(unsafe_mode)).unwrap();
            assert_eq!(
                WorldStore::open(root.path()).err().unwrap().kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o7777,
                unsafe_mode
            );
            fs::set_permissions(&path, fs::Permissions::from_mode(safe_mode)).unwrap();
        }
        assert!(WorldStore::open(root.path()).is_ok());
    }

    #[test]
    fn snapshot_owner_must_match_trusted_parent() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        store.reset().unwrap();
        let path = root.path().join("community/world.json");
        let before = fs::read(&path).unwrap();
        // Simulate a different expected UID without requiring chown privileges.
        store.owner ^= 1;
        assert_eq!(
            check_private_file(&path, store.owner).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            store.create("rook").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(store.threads().is_empty());
        assert_eq!(fs::read(path).unwrap(), before);
    }

    #[test]
    fn symlinks_are_rejected_even_when_their_targets_are_private() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let alias = root.path().join("alias");
        symlink(target.path(), &alias).unwrap();
        assert!(WorldStore::open(&alias.join("")).is_err());
        let dir = root.path().join("community");
        symlink(target.path(), &dir).unwrap();
        assert!(WorldStore::open(root.path()).is_err());
        assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
        fs::remove_file(&dir).unwrap();
        drop(WorldStore::open(root.path()).unwrap());
        let target_file = target.path().join("private");
        fs::write(&target_file, b"untouched").unwrap();
        fs::set_permissions(&target_file, fs::Permissions::from_mode(0o600)).unwrap();
        fs::remove_file(dir.join("world.lock")).unwrap();
        for name in ["world.lock", "world.json"] {
            let path = dir.join(name);
            symlink(&target_file, &path).unwrap();
            assert!(WorldStore::open(root.path()).is_err());
            assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
            assert_eq!(fs::read(&target_file).unwrap(), b"untouched");
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn failed_replacement_preserves_memory_and_cleans_up_temporary_file() {
        let root = tempfile::tempdir().unwrap();
        let mut store = WorldStore::open(root.path()).unwrap();
        let id = store.create("rook").unwrap();
        let dir = root.path().join("community");
        let path = dir.join("world.json");
        store.commit_pair(id, "first", "reply").unwrap();
        let original = summary(1, "original");
        store
            .commit_reply(id, "second", "reply", Some(original.clone()), true)
            .unwrap();
        let before = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(store
            .commit_reply(id, "user", "reply", Some(summary(2, "replacement")), true)
            .is_err());
        assert!(!store.threads()[&id].is_truncated(3));
        assert!(store.continue_reply(id, "reply", "reply!", false).is_err());
        assert!(store.threads()[&id].is_truncated(2));
        assert_eq!(store.threads()[&id].history()[3].content, "reply");
        assert_eq!(store.threads()[&id].history().len(), 4);
        assert_eq!(store.threads()[&id].summary(), Some(&original));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir(&path).unwrap();
        fs::write(&path, before).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        store.commit_pair(id, "user", "reply").unwrap();
        drop(store);
        let store = WorldStore::open(root.path()).unwrap();
        assert_eq!(store.threads()[&id].history().len(), 6);
        assert_eq!(store.threads()[&id].summary(), Some(&original));
    }
}
