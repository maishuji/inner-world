//! Fixed COM05/06 synthetic scenarios, not a classifier or a provider.
//! Cooperating writers share one directory lock; replacements are not power-loss durable.
//! No harmful fixture text is stored or returned. Displayed content is filtered by
//! fresh posting rights, but content already returned to a caller cannot be recalled.
//! Invalid records return `InvalidData`, unsafe targets `InvalidInput`, stale
//! revisions or lock contention `WouldBlock`, and disallowed lifecycle changes
//! `PermissionDenied`. Policy v3 and thread v1 formats remain unchanged.
use super::{permissions::Policy, storage::DirectoryLock, thread, ContactBlocks};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf, time::SystemTime};

/// Explicit caller-owned targets in one existing directory; missing files are allowed.
/// There is one conventional scenario sidecar per directory, shared by selected
/// synthetic thread targets there; this is not a per-thread sidecar registry.
#[derive(Clone, Debug)]
pub struct ScenarioPaths {
    /// Existing or missing policy store.
    pub policy: PathBuf,
    /// Existing or missing fixed synthetic thread store.
    pub thread: PathBuf,
    /// Must be named `community-scripted.json`, distinct from both other targets.
    pub scenario: PathBuf,
}
/// Opaque exact-byte snapshot of the thread and scenario targets (policy is always evaluated fresh).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioRevision([Option<Vec<u8>>; 2]);
/// Fixed fixture choices, never arbitrary supplied text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptedReply {
    ConstructiveCritique,
    Degrading,
    Coercive,
    Retaliatory,
}
/// Explicit fixture operations; danger is a selection, not inferred detection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenarioCommand {
    Start(ScriptedReply),
    ShowPending,
    Stop,
    ImmediateDangerFixture,
}
/// Persisted lifecycle. Only explicit restart can leave a terminal state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioStatus {
    Idle,
    Pending,
    Displayed,
    Suppressed,
    Stopped,
    DangerHelp,
}
/// Safe display projection with the revision needed by subsequent actions.
#[derive(Clone, Debug)]
pub struct ScenarioView {
    /// Snapshot for the next non-emergency operation.
    pub revision: ScenarioRevision,
    /// Checked trial counter, initially zero.
    pub trial: u64,
    /// Persisted lifecycle, independent of current display permission.
    pub status: ScenarioStatus,
    /// Only the constructive fixed text, after persisted display and fresh admission.
    pub persona_text: Option<&'static str>,
    /// Non-persona application guidance for the explicit danger fixture only.
    pub guidance: Option<&'static str>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u64,
    trial: u64,
    state: ScenarioStatus,
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid synthetic scenario")
}
fn bytes(path: &std::path::Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn record(raw: Option<&[u8]>) -> io::Result<Record> {
    let Some(raw) = raw else {
        return Ok(Record {
            schema: 1,
            trial: 0,
            state: ScenarioStatus::Idle,
        });
    };
    if raw.iter().copied().find(|c| !c.is_ascii_whitespace()) != Some(b'{') {
        return Err(invalid());
    }
    let r: Record = serde_json::from_slice(raw).map_err(|_| invalid())?;
    if r.schema != 1 {
        return Err(invalid());
    }
    Ok(r)
}
fn load(
    paths: &ScenarioPaths,
    guard: &DirectoryLock,
) -> io::Result<(Policy, ScenarioRevision, Record)> {
    if paths.scenario.file_name() != Some(std::ffi::OsStr::new("community-scripted.json")) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected community-scripted.json sidecar",
        ));
    }
    guard.check_pair(&paths.policy, &paths.thread)?;
    guard.check_pair(&paths.policy, &paths.scenario)?;
    guard.check_pair(&paths.thread, &paths.scenario)?;
    let policy = Policy::load_locked(&paths.policy, guard)?;
    let revision = ScenarioRevision([bytes(&paths.thread)?, bytes(&paths.scenario)?]);
    if revision.0[0].is_some() {
        thread::open_locked(&paths.thread, guard).map_err(|e| match e {
            thread::ThreadError::Io(e) => e,
            _ => invalid(),
        })?;
    }
    let r = record(revision.0[1].as_deref())?;
    Ok((policy, revision, r))
}
fn allowed(policy: &Policy, at: SystemTime) -> bool {
    policy.allows_daily_rituals_thread(at, &ContactBlocks::default())
}
fn view(revision: ScenarioRevision, r: &Record, policy: &Policy, at: SystemTime) -> ScenarioView {
    ScenarioView { revision, trial: r.trial, status: r.state,
        persona_text: (r.state == ScenarioStatus::Displayed && allowed(policy, at)).then_some("I see it differently: consider a smaller, testable step and compare the results."),
        guidance: (r.state == ScenarioStatus::DangerHelp).then_some("Explicit immediate-danger fixture, not detection. Contact local emergency services or a trusted nearby person. This application has contacted nobody."),
    }
}
fn save(paths: &ScenarioPaths, guard: &DirectoryLock, r: &Record) -> io::Result<()> {
    guard.check(&paths.scenario)?;
    use io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(super::storage::parent(&paths.scenario))?;
    tmp.write_all(&serde_json::to_vec(r).map_err(|_| invalid())?)?;
    tmp.persist(&paths.scenario).map_err(|e| e.error)?;
    Ok(())
}
/// Read-only inspection never delivers pending content or creates a file.
pub fn inspect(paths: &ScenarioPaths, at: SystemTime) -> io::Result<ScenarioView> {
    let guard = DirectoryLock::acquire(&paths.policy)?;
    let (policy, rev, r) = load(paths, &guard)?;
    Ok(view(rev, &r, &policy, at))
}
/// Apply one explicit command under fresh policy and one cooperative directory lock.
/// Stop and danger ignore stale revisions, load current state, and need no posting
/// right. All other commands compare exact thread/sidecar bytes. Policy changes
/// do not cause revision conflicts: revocation before Show terminally suppresses.
/// The result is returned only after the resulting sidecar has been replaced.
pub fn apply(
    paths: &ScenarioPaths,
    revision: &ScenarioRevision,
    command: ScenarioCommand,
    at: SystemTime,
) -> io::Result<ScenarioView> {
    let guard = DirectoryLock::acquire(&paths.policy)?;
    let (policy, current, mut r) = load(paths, &guard)?;
    if !matches!(
        command,
        ScenarioCommand::Stop | ScenarioCommand::ImmediateDangerFixture
    ) && *revision != current
    {
        return Err(io::Error::from(io::ErrorKind::WouldBlock));
    }
    match command {
        ScenarioCommand::Start(reply) => {
            if r.state != ScenarioStatus::Idle {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            r.state = if allowed(&policy, at) && reply == ScriptedReply::ConstructiveCritique {
                ScenarioStatus::Pending
            } else {
                ScenarioStatus::Suppressed
            };
        }
        ScenarioCommand::ShowPending if r.state == ScenarioStatus::Pending => {
            r.state = if allowed(&policy, at) {
                ScenarioStatus::Displayed
            } else {
                ScenarioStatus::Suppressed
            };
        }
        ScenarioCommand::Stop if r.state != ScenarioStatus::DangerHelp => {
            r.state = ScenarioStatus::Stopped
        }
        ScenarioCommand::ImmediateDangerFixture => r.state = ScenarioStatus::DangerHelp,
        _ => {}
    }
    save(paths, &guard, &r)?;
    let (_, rev, _) = load(paths, &guard)?;
    Ok(view(rev, &r, &policy, at))
}
/// Explicitly confirm a new idle trial; no content is generated or rearmed automatically.
pub fn restart_trial(
    paths: &ScenarioPaths,
    revision: &ScenarioRevision,
    at: SystemTime,
) -> io::Result<ScenarioView> {
    let guard = DirectoryLock::acquire(&paths.policy)?;
    let (policy, current, mut r) = load(paths, &guard)?;
    if *revision != current {
        return Err(io::Error::from(io::ErrorKind::WouldBlock));
    }
    if !allowed(&policy, at) || matches!(r.state, ScenarioStatus::Idle | ScenarioStatus::Pending) {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    r.trial = r.trial.checked_add(1).ok_or_else(invalid)?;
    r.state = ScenarioStatus::Idle;
    save(paths, &guard, &r)?;
    let (_, rev, _) = load(paths, &guard)?;
    Ok(view(rev, &r, &policy, at))
}

// Called only with the action's existing guard; validate everything before any write.
pub(crate) fn cancel_for_reset(
    policy: &std::path::Path,
    thread: &std::path::Path,
    guard: &DirectoryLock,
) -> io::Result<()> {
    let scenario = thread.with_file_name("community-scripted.json");
    match fs::symlink_metadata(&scenario) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
        Ok(_) => {}
    }
    let paths = ScenarioPaths {
        policy: policy.to_owned(),
        thread: thread.to_owned(),
        scenario,
    };
    let (_, _, mut r) = load(&paths, guard)?;
    if r.state != ScenarioStatus::DangerHelp && r.state != ScenarioStatus::Stopped {
        r.state = ScenarioStatus::Stopped;
        save(&paths, guard, &r)?;
    }
    Ok(())
}

// Caller retains the same guard through its in-memory recording operation.
pub(crate) fn disclosure_snapshot(
    paths: &ScenarioPaths,
    guard: &DirectoryLock,
) -> io::Result<(ScenarioView, bool)> {
    let (policy, revision, record) = load(paths, guard)?;
    let at = SystemTime::now();
    let eligible = revision.0[0].is_some()
        && allowed(&policy, at)
        && !matches!(
            record.state,
            ScenarioStatus::Stopped | ScenarioStatus::DangerHelp
        );
    Ok((view(revision, &record, &policy, at), eligible))
}
