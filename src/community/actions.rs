//! Atomic admission and owner controls for the fixed synthetic fixture only.
//! Callers must explicitly select an existing, caller-owned directory containing
//! distinct regular policy/thread files (a missing file is allowed). Symlinks and
//! cross-directory targets are rejected. No directory is created by actions.
//!
//! One nonblocking directory lock covers the fresh policy read through fixture
//! mutation. Only cooperating processes participate: this is not a production
//! provider, queue, arbitrary-filesystem CAS, or power-loss durability guarantee.
//! The fixed demo thread uses only its authoritative sibling policy. Other guarded
//! fixture names keep the existing custom-path behavior. Low-level thread helpers
//! remain policy-free and are not part of the queued delivery contract.
//!
//! Denial (including absent policy or a stale reset block) is `PermissionDenied`;
//! corrupt data is `InvalidData`, contention is `WouldBlock`, and unsafe targets
//! are `InvalidInput`. Other filesystem errors are preserved without logging.

use super::storage::{self, DirectoryLock};
use super::{
    permissions::{PersonaBlock, PersonaPolicy, Policy, SharedInterest},
    queue::{self, ContactRight, Purpose, SyntheticContact},
    scripted::{self, ScenarioPaths, ScenarioStatus},
    thread::{self, SuppliedReply, Thread, ThreadError},
    ContactBlocks,
};
use std::{
    ffi::OsString,
    fmt, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Opaque exact policy snapshot and the approval value displayed to the owner.
/// Obtain afresh at startup; never synthesize an implicit approval.
#[derive(Debug)]
pub struct InterestSelection {
    snapshot: Option<Vec<u8>>,
    path: std::path::PathBuf,
    enabled: bool,
}

impl InterestSelection {
    /// The explicit daily-rituals approval to display, not a posting grant.
    pub fn enabled(&self) -> bool {
        self.enabled
    }
}

fn interest_selection(path: &Path, policy: &Policy) -> InterestSelection {
    InterestSelection {
        snapshot: policy.snapshot.clone(),
        path: path.to_owned(),
        enabled: policy.interest_enabled(SharedInterest::DailyRituals),
    }
}

/// Inspect approval without creating directories, policy, thread or other state.
pub fn inspect_interest(policy_path: &Path) -> io::Result<InterestSelection> {
    let guard = DirectoryLock::acquire(policy_path)?;
    let policy = Policy::load_locked(policy_path, &guard)?;
    Ok(interest_selection(policy_path, &policy))
}

/// Save an explicit target only if the displayed exact policy snapshot is current.
/// Stale intent (including deletion) is WouldBlock. No thread or rights are changed.
pub fn set_daily_rituals_approval(
    policy_path: &Path,
    displayed: &InterestSelection,
    enabled: bool,
) -> io::Result<InterestSelection> {
    let guard = DirectoryLock::acquire(policy_path)?;
    let mut policy = Policy::load_locked(policy_path, &guard)?;
    if displayed.path != policy_path || displayed.snapshot != policy.snapshot {
        return Err(io::Error::from(io::ErrorKind::WouldBlock));
    }
    policy.set_interest_enabled(SharedInterest::DailyRituals, enabled);
    policy.save_locked(&guard)?;
    Ok(interest_selection(policy_path, &policy))
}

fn thread_error(error: ThreadError) -> io::Error {
    match error {
        ThreadError::Io(error) => error,
        ThreadError::InvalidStore => {
            io::Error::new(io::ErrorKind::InvalidData, "invalid synthetic thread")
        }
        ThreadError::ConcurrentChange => io::Error::from(io::ErrorKind::WouldBlock),
    }
}

fn admitted<T>(
    policy_path: &Path,
    thread_path: &Path,
    at: SystemTime,
    operation: impl FnOnce(&Policy, &DirectoryLock) -> io::Result<T>,
) -> io::Result<T> {
    check_guarded_roles(policy_path, thread_path)?;
    let guard = DirectoryLock::acquire(policy_path)?;
    guard.check_pair(policy_path, thread_path)?;
    let policy = Policy::load_locked(policy_path, &guard)?;
    if !policy.allows_daily_rituals_thread(at, &ContactBlocks::default()) {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    operation(&policy, &guard)
}

/// The only thread basename accepted by queued daily-rituals actions.
pub const DAILY_RITUALS_THREAD_BASENAME: &str = "community-demo-thread.json";
/// The authoritative policy basename for the fixed queued daily-rituals thread.
pub const DAILY_RITUALS_POLICY_BASENAME: &str = "community-demo-permissions.json";

/// The result of attempting an exact-ID delivery to the fixed thread.
#[derive(Debug)]
pub enum DailyRitualsDeliveryOutcome {
    /// The marked item was consumed and its post appended.
    Delivered(Thread),
    /// The marked item was consumed without appending because current checks denied it.
    Suppressed,
    /// The ID is not a pending daily-rituals post (generic IDs never qualify).
    NotPending,
    /// The item was consumed, but the thread replacement failed. Do not retry the ID.
    ConsumedNotDelivered(io::Error),
}

fn is_daily_rituals_target(path: &Path) -> bool {
    path.file_name() == Some(DAILY_RITUALS_THREAD_BASENAME.as_ref())
}

fn check_delivery_policy(path: &Path) -> io::Result<()> {
    if path.file_name() != Some(DAILY_RITUALS_POLICY_BASENAME.as_ref()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

fn check_guarded_roles(policy: &Path, thread: &Path) -> io::Result<()> {
    if is_daily_rituals_target(policy)
        || thread.file_name() == Some(DAILY_RITUALS_POLICY_BASENAME.as_ref())
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if is_daily_rituals_target(thread) {
        check_delivery_policy(policy)?;
    }
    Ok(())
}

fn delivery_inputs(
    policy_path: &Path,
    thread_path: &Path,
    guard: &DirectoryLock,
) -> io::Result<(Policy, Vec<u8>, Thread, bool)> {
    if !is_daily_rituals_target(thread_path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    check_delivery_policy(policy_path)?;
    guard.check_pair(policy_path, thread_path)?;
    let policy = Policy::load_locked(policy_path, guard)?;
    let bytes = fs::read(thread_path)?;
    let thread = thread::decode(&bytes).map_err(thread_error)?;
    let paths = ScenarioPaths {
        policy: policy_path.to_owned(),
        thread: thread_path.to_owned(),
        scenario: thread_path.with_file_name("community-scripted.json"),
    };
    // Use only the persisted safety state, not the disclosure helper's wall-clock
    // admission projection. Delivery evaluates policy at the caller's supplied time.
    let (view, _) = scripted::disclosure_snapshot(&paths, guard)?;
    let safe = !matches!(
        view.status,
        ScenarioStatus::Stopped | ScenarioStatus::DangerHelp
    );
    Ok((policy, bytes, thread, safe))
}

/// Inspect the pending fixed post ID in the authoritative policy without changing state.
pub fn inspect_daily_rituals_post(policy_path: &Path) -> io::Result<Option<u64>> {
    check_delivery_policy(policy_path)?;
    let guard = DirectoryLock::acquire(policy_path)?;
    let policy = Policy::load_locked(policy_path, &guard)?;
    Ok(queue::daily_rituals_id(&policy))
}

/// Queue one fixed Rook post for an existing, empty daily-rituals slot.
/// Requires the fixed thread and authoritative policy basenames.
/// Does not open a thread or deliver a post. `AlreadyExists` means the slot
/// is filled or there is already a marked item pending.
pub fn enqueue_daily_rituals_post(
    policy_path: &Path,
    thread_path: &Path,
    at: SystemTime,
) -> io::Result<u64> {
    let guard = DirectoryLock::acquire(policy_path)?;
    let (mut policy, _, thread, safe) = delivery_inputs(policy_path, thread_path, &guard)?;
    if !safe || !policy.allows_daily_rituals_thread(at, &ContactBlocks::default()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if thread.follow_up().is_some() || queue::daily_rituals_id(&policy).is_some() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let id = queue::push(
        &mut policy,
        SyntheticContact::Direct {
            sender: thread::PERSONA_ID.into(),
        },
        ContactRight::Post,
        Purpose::DailyRitualsPost,
    )?;
    policy.save_locked(&guard)?;
    Ok(id)
}

/// Attempt only the specified marked post under the shared directory lock.
/// Policy save errors never append; a save error after replacement may already
/// have consumed the ID. This is not a two-file power-loss transaction.
/// An occupied slot returns `AlreadyExists` without consuming a matching eligible item.
pub fn deliver_daily_rituals_post(
    policy_path: &Path,
    thread_path: &Path,
    id: u64,
    at: SystemTime,
) -> io::Result<DailyRitualsDeliveryOutcome> {
    deliver_with(
        policy_path,
        thread_path,
        id,
        at,
        Policy::save_locked,
        |path, old, bytes, guard| {
            thread::replace_snapshot(path, Some(old), bytes, guard).map_err(thread_error)
        },
    )
}

fn deliver_with(
    policy_path: &Path,
    thread_path: &Path,
    id: u64,
    at: SystemTime,
    save: impl FnOnce(&mut Policy, &DirectoryLock) -> io::Result<()>,
    replace: impl FnOnce(&Path, &[u8], &[u8], &DirectoryLock) -> io::Result<()>,
) -> io::Result<DailyRitualsDeliveryOutcome> {
    use DailyRitualsDeliveryOutcome::*;
    let guard = DirectoryLock::acquire(policy_path)?;
    let (mut policy, old, mut thread, safe) = delivery_inputs(policy_path, thread_path, &guard)?;
    let Some(index) = policy
        .pending
        .iter()
        .position(|item| item.record.id == id && item.purpose == Purpose::DailyRitualsPost)
    else {
        return Ok(NotPending);
    };
    let eligible = safe && policy.allows_daily_rituals_thread(at, &ContactBlocks::default());
    if eligible && thread.follow_up().is_some() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let bytes = eligible
        .then(|| thread.prepare_follow_up(id))
        .transpose()
        .map_err(thread_error)?;
    policy.pending.remove(index);
    save(&mut policy, &guard)?;
    Ok(match bytes {
        None => Suppressed,
        Some(bytes) => match replace(thread_path, &old, &bytes, &guard) {
            Ok(()) => Delivered(thread),
            Err(error) => ConsumedNotDelivered(error),
        },
    })
}

/// Open or initialize the approved daily-rituals thread after fresh posting checks.
pub fn open(policy_path: &Path, thread_path: &Path, at: SystemTime) -> io::Result<Thread> {
    admitted(policy_path, thread_path, at, |_, guard| {
        thread::open_locked(thread_path, guard).map_err(thread_error)
    })
}

/// Read an existing daily-rituals thread after fresh approval and posting checks.
/// Unlike [`open`], this never initializes a missing thread; an admitted missing
/// thread returns `NotFound`. No policy, thread, or scenario state is written.
pub fn inspect_existing_thread(
    policy_path: &Path,
    thread_path: &Path,
    at: SystemTime,
) -> io::Result<Thread> {
    admitted(policy_path, thread_path, at, |_, _| {
        thread::decode(&fs::read(thread_path)?).map_err(thread_error)
    })
}

/// Record one supplied reply after fresh daily-rituals approval and posting checks.
pub fn reply(
    policy_path: &Path,
    thread_path: &Path,
    selection: SuppliedReply,
    at: SystemTime,
) -> io::Result<Thread> {
    admitted(policy_path, thread_path, at, |_, guard| {
        thread::reply_locked(thread_path, selection, guard).map_err(thread_error)
    })
}

/// Replace the validated fixture, retaining policy settings and requiring the displayed block.
/// If present, the fixed sibling `community-scripted.json` is validated and cancelled
/// under the same lock first. Danger help is preserved. This is not a multi-file
/// transaction: scenario and queued-post cancellations can persist even if the
/// later policy save or thread replacement fails.
pub fn reset(
    policy_path: &Path,
    thread_path: &Path,
    expected_block: PersonaBlock,
    at: SystemTime,
) -> io::Result<Thread> {
    reset_with_replacement(
        policy_path,
        thread_path,
        expected_block,
        at,
        Policy::save_locked,
        |path, guard| thread::reset_locked(path, guard).map_err(thread_error),
    )
}

// Keep cancellation and replacement ordered under the same guard. The private
// replacement boundary permits deterministic failure tests without filesystem races.
fn reset_with_replacement(
    policy_path: &Path,
    thread_path: &Path,
    expected_block: PersonaBlock,
    at: SystemTime,
    save: impl FnOnce(&mut Policy, &DirectoryLock) -> io::Result<()>,
    replace: impl FnOnce(&Path, &DirectoryLock) -> io::Result<Thread>,
) -> io::Result<Thread> {
    admitted(policy_path, thread_path, at, |policy, guard| {
        if policy
            .get(thread::PERSONA_ID)
            .is_none_or(|p| p.block != expected_block)
        {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let mut pending =
            if is_daily_rituals_target(thread_path) && queue::daily_rituals_id(policy).is_some() {
                // Validate before cancelling; reset still permits an absent fixture.
                match fs::read(thread_path) {
                    Ok(bytes) => {
                        thread::decode(&bytes).map_err(thread_error)?;
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                Some(Policy::load_locked(policy_path, guard)?)
            } else {
                None
            };
        scripted::cancel_for_reset(policy_path, thread_path, guard)?;
        if let Some(policy) = &mut pending {
            queue::cancel_daily_rituals(policy);
            save(policy, guard)?;
        }
        replace(thread_path, guard)
    })
}

/// Fixed display names for the synthetic contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticNickname {
    /// The original display name.
    Rook,
    /// The alternate display name.
    Rowan,
}

/// Explicit owner-selected targets for Rook's contact settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactControl {
    /// Select a fixed display name.
    SetNickname(SyntheticNickname),
    /// Grant or revoke posting independently of interruption.
    SetPosting(bool),
    /// Grant or revoke interruption independently of posting.
    SetInterruption(bool),
    /// Block until fifteen minutes after the supplied action time.
    BlockFor15Minutes,
    /// Block without an expiry.
    BlockIndefinitely,
    /// Clear the block without restoring suppressed items.
    Unblock,
}

/// Rook's displayed policy and an opaque exact snapshot of its source.
pub struct ContactControlsView {
    literal_path: OsString,
    parent: ContactPolicyParent,
    snapshot: Option<Vec<u8>>,
    policy: Option<PersonaPolicy>,
}

#[derive(PartialEq, Eq)]
struct ContactPolicyParent {
    canonical_path: PathBuf,
    device: u64,
    inode: u64,
}

impl ContactPolicyParent {
    fn resolve(path: &Path, guard: &DirectoryLock) -> io::Result<Self> {
        let canonical_path = fs::canonicalize(storage::parent(path))?;
        let metadata = fs::metadata(&canonical_path)?;
        guard.check(path)?;
        Ok(Self {
            canonical_path,
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }
}

impl fmt::Debug for ContactControlsView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContactControlsView")
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

impl ContactControlsView {
    /// Stable synthetic identity, independent of the nickname.
    pub fn persona_id(&self) -> &'static str {
        thread::PERSONA_ID
    }

    /// Current stored settings, if the policy contains this persona.
    pub fn policy(&self) -> Option<&PersonaPolicy> {
        self.policy.as_ref()
    }
}

/// Inspect the fixed synthetic contact without creating state.
pub fn inspect_contact_controls(policy_path: &Path) -> io::Result<ContactControlsView> {
    let guard = DirectoryLock::acquire(policy_path)?;
    let policy = Policy::load_locked(policy_path, &guard)?;
    let parent = ContactPolicyParent::resolve(policy_path, &guard)?;
    Ok(contact_controls_view(policy_path, parent, policy))
}

fn contact_controls_view(
    path: &Path,
    parent: ContactPolicyParent,
    mut policy: Policy,
) -> ContactControlsView {
    ContactControlsView {
        literal_path: path.as_os_str().to_owned(),
        parent,
        snapshot: policy.snapshot.take(),
        policy: policy.get(thread::PERSONA_ID).cloned(),
    }
}

/// Save an explicit target only if the literal path, resolved parent directory,
/// and exact policy bytes still match the displayed snapshot.
/// Stale intent returns `WouldBlock`; an absent or unadmitted contact returns
/// `PermissionDenied`. This does not admit a persona or change thread history.
pub fn apply_contact_control(
    policy_path: &Path,
    displayed: &ContactControlsView,
    control: ContactControl,
    at: SystemTime,
) -> io::Result<ContactControlsView> {
    let guard = DirectoryLock::acquire(policy_path)?;
    let mut policy = Policy::load_locked(policy_path, &guard)?;
    let parent = ContactPolicyParent::resolve(policy_path, &guard)?;
    if displayed.literal_path != policy_path.as_os_str()
        || displayed.parent != parent
        || displayed.snapshot != policy.snapshot
    {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    let id = thread::PERSONA_ID;
    let mut settings = policy
        .get(id)
        .filter(|settings| settings.admitted)
        .cloned()
        .ok_or(io::ErrorKind::PermissionDenied)?;
    match control {
        ContactControl::SetNickname(nickname) => {
            settings.nickname = match nickname {
                SyntheticNickname::Rook => "Rook",
                SyntheticNickname::Rowan => "Rowan",
            }
            .into();
        }
        ContactControl::SetPosting(enabled) => settings.may_post = enabled,
        ContactControl::SetInterruption(enabled) => settings.may_interrupt = enabled,
        ContactControl::BlockFor15Minutes => {
            let deadline = at
                .checked_add(Duration::from_secs(15 * 60))
                .filter(|deadline| *deadline >= UNIX_EPOCH)
                .ok_or(io::ErrorKind::InvalidInput)?;
            settings.block = PersonaBlock::Until(deadline);
        }
        ContactControl::BlockIndefinitely => settings.block = PersonaBlock::Indefinitely,
        ContactControl::Unblock => settings.block = PersonaBlock::None,
    }
    match control {
        ContactControl::SetNickname(_)
        | ContactControl::SetPosting(_)
        | ContactControl::SetInterruption(_) => policy.update_contact_preferences(
            id,
            settings.nickname,
            settings.may_post,
            settings.may_interrupt,
        )?,
        ContactControl::BlockFor15Minutes
        | ContactControl::BlockIndefinitely
        | ContactControl::Unblock => policy.set(id, settings),
    }
    policy.save_locked(&guard)?;
    Ok(contact_controls_view(policy_path, parent, policy))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, UNIX_EPOCH},
    };

    #[test]
    fn inspect_existing_thread_never_initializes_or_rewrites_state() {
        let (_dir, previous_policy, path) = setup();
        let policy = previous_policy.with_file_name(DAILY_RITUALS_POLICY_BASENAME);
        let path = path.with_file_name(DAILY_RITUALS_THREAD_BASENAME);
        let scenario = path.with_file_name("community-scripted.json");
        // Both policies are valid; only the authoritative one can inspect this thread.
        fs::copy(&previous_policy, &policy).unwrap();
        let policy_bytes = fs::read(&policy).unwrap();
        assert_eq!(
            kind(inspect_existing_thread(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            kind(inspect_existing_thread(&previous_policy, &path, UNIX_EPOCH)),
            io::ErrorKind::InvalidInput
        );
        assert!(!path.exists());
        assert!(!scenario.exists());
        assert_eq!(fs::read(&policy).unwrap(), policy_bytes);

        open(&policy, &path, UNIX_EPOCH).unwrap();
        let expected = reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH).unwrap();
        let mut noncanonical = fs::read(&path).unwrap();
        noncanonical.extend_from_slice(b"\n\n");
        fs::write(&path, &noncanonical).unwrap();
        assert_eq!(
            inspect_existing_thread(&policy, &path, UNIX_EPOCH).unwrap(),
            expected
        );
        assert_eq!(fs::read(&path).unwrap(), noncanonical);
        assert_eq!(fs::read(&policy).unwrap(), policy_bytes);

        let guard = DirectoryLock::acquire(&policy).unwrap();
        assert_eq!(
            kind(inspect_existing_thread(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::WouldBlock
        );
        drop(guard);
        fs::write(&path, b"corrupt thread").unwrap();
        assert_eq!(
            kind(inspect_existing_thread(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&path).unwrap(), b"corrupt thread");
        assert_eq!(fs::read(&policy).unwrap(), policy_bytes);

        fs::write(&path, &noncanonical).unwrap();
        configure(&policy, true, PersonaBlock::Indefinitely);
        let blocked_policy = fs::read(&policy).unwrap();
        assert_eq!(
            kind(inspect_existing_thread(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&path).unwrap(), noncanonical);
        assert_eq!(fs::read(&policy).unwrap(), blocked_policy);
        assert_eq!(fs::read(&previous_policy).unwrap(), policy_bytes);
        assert!(!scenario.exists());
    }

    #[test]
    fn held_lock_and_failed_reset_preserve_thread_without_rearming_cancelled_post() {
        let (_dir, previous_policy, path) = setup();
        let path = path.with_file_name(DAILY_RITUALS_THREAD_BASENAME);
        let policy = previous_policy.with_file_name(DAILY_RITUALS_POLICY_BASENAME);
        fs::rename(previous_policy, &policy).unwrap();
        open(&policy, &path, UNIX_EPOCH).unwrap();
        let id = enqueue_daily_rituals_post(&policy, &path, UNIX_EPOCH).unwrap();
        let old = fs::read(&path).unwrap();
        let old_policy = fs::read(&policy).unwrap();
        let guard = DirectoryLock::acquire(&policy).unwrap();
        assert_eq!(
            kind(enqueue_daily_rituals_post(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            kind(deliver_daily_rituals_post(&policy, &path, id, UNIX_EPOCH)),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&path).unwrap(), old);
        assert_eq!(fs::read(&policy).unwrap(), old_policy);
        drop(guard);
        let error = reset_with_replacement(
            &policy,
            &path,
            PersonaBlock::None,
            UNIX_EPOCH,
            Policy::save_locked,
            |_, guard| {
                assert_eq!(
                    queue::daily_rituals_id(&Policy::load_locked(&policy, guard)?),
                    None
                );
                Err(io::Error::other("injected reset failure"))
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "injected reset failure");
        assert_eq!(fs::read(&path).unwrap(), old);
        assert!(matches!(
            deliver_daily_rituals_post(&policy, &path, id, UNIX_EPOCH).unwrap(),
            DailyRitualsDeliveryOutcome::NotPending
        ));
    }

    #[test]
    fn delivery_write_failures_preserve_order_and_never_replay_consumed_ids() {
        for phase in [
            "before save",
            "directory sync after rename",
            "thread replacement",
        ] {
            let (_dir, previous_policy, path) = setup();
            let path = path.with_file_name(DAILY_RITUALS_THREAD_BASENAME);
            let policy = previous_policy.with_file_name(DAILY_RITUALS_POLICY_BASENAME);
            fs::rename(previous_policy, &policy).unwrap();
            open(&policy, &path, UNIX_EPOCH).unwrap();
            let id = enqueue_daily_rituals_post(&policy, &path, UNIX_EPOCH).unwrap();
            let old = fs::read(&path).unwrap();
            let old_policy = fs::read(&policy).unwrap();
            let injected = || io::Error::other(phase);
            let result = deliver_with(
                &policy,
                &path,
                id,
                UNIX_EPOCH,
                |policy, guard| {
                    assert_eq!(
                        kind(DirectoryLock::acquire(&path)),
                        io::ErrorKind::WouldBlock
                    );
                    assert_eq!(fs::read(&path)?, old);
                    if phase == "before save" {
                        return Err(injected());
                    }
                    if phase == "directory sync after rename" {
                        return policy.save_with_test_directory_sync(guard, |_| {
                            let persisted: serde_json::Value = serde_json::from_slice(&fs::read(
                                path.with_file_name(DAILY_RITUALS_POLICY_BASENAME),
                            )?)
                            .unwrap();
                            assert_eq!(persisted["pending"], serde_json::json!([]));
                            assert_eq!(fs::read(&path)?, old);
                            Err(injected())
                        });
                    }
                    policy.save_locked(guard)
                },
                |path, snapshot, replacement, guard| {
                    assert_eq!(phase, "thread replacement");
                    assert_eq!(
                        kind(DirectoryLock::acquire(path)),
                        io::ErrorKind::WouldBlock
                    );
                    assert_eq!(snapshot, old);
                    assert_eq!(
                        thread::decode(replacement)
                            .unwrap()
                            .follow_up()
                            .unwrap()
                            .queue_id(),
                        id
                    );
                    assert_eq!(
                        queue::daily_rituals_id(&Policy::load_locked(&policy, guard)?),
                        None
                    );
                    Err(injected())
                },
            );
            assert_eq!(fs::read(&path).unwrap(), old);
            if phase == "before save" {
                assert_eq!(result.unwrap_err().to_string(), phase);
                assert_eq!(fs::read(&policy).unwrap(), old_policy);
                assert_eq!(inspect_daily_rituals_post(&policy).unwrap(), Some(id));
                assert!(matches!(
                    deliver_daily_rituals_post(&policy, &path, id, UNIX_EPOCH).unwrap(),
                    DailyRitualsDeliveryOutcome::Delivered(_)
                ));
            } else {
                let error = if phase == "directory sync after rename" {
                    result.unwrap_err()
                } else {
                    let DailyRitualsDeliveryOutcome::ConsumedNotDelivered(error) = result.unwrap()
                    else {
                        panic!("expected consumed outcome")
                    };
                    error
                };
                assert_eq!(error.to_string(), phase);
                assert_eq!(inspect_daily_rituals_post(&policy).unwrap(), None);
                assert!(matches!(
                    deliver_daily_rituals_post(&policy, &path, id, UNIX_EPOCH).unwrap(),
                    DailyRitualsDeliveryOutcome::NotPending
                ));
                assert_eq!(fs::read(&path).unwrap(), old);
            }
        }
    }

    #[test]
    fn reset_policy_sync_failure_keeps_scenario_cancelled_and_old_thread() {
        let (_dir, previous_policy, path) = setup();
        let policy = previous_policy.with_file_name(DAILY_RITUALS_POLICY_BASENAME);
        let path = path.with_file_name(DAILY_RITUALS_THREAD_BASENAME);
        fs::rename(previous_policy, &policy).unwrap();
        open(&policy, &path, UNIX_EPOCH).unwrap();
        reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH).unwrap();
        let old = fs::read(&path).unwrap();
        let id = enqueue_daily_rituals_post(&policy, &path, UNIX_EPOCH).unwrap();
        let paths = ScenarioPaths {
            policy: policy.clone(),
            thread: path.clone(),
            scenario: path.with_file_name("community-scripted.json"),
        };
        let view = scripted::inspect(&paths, UNIX_EPOCH).unwrap();
        scripted::apply(
            &paths,
            &view.revision,
            scripted::ScenarioCommand::Start(scripted::ScriptedReply::ConstructiveCritique),
            UNIX_EPOCH,
        )
        .unwrap();
        let error = reset_with_replacement(
            &policy,
            &path,
            PersonaBlock::None,
            UNIX_EPOCH,
            |policy, guard| {
                let (view, _) = scripted::disclosure_snapshot(&paths, guard)?;
                assert_eq!(view.status, ScenarioStatus::Stopped);
                assert_eq!(
                    queue::daily_rituals_id(&Policy::load_locked(&paths.policy, guard)?),
                    Some(id)
                );
                policy.save_with_test_directory_sync(guard, |_| {
                    assert_eq!(
                        queue::daily_rituals_id(&Policy::load_locked(&paths.policy, guard)?),
                        None
                    );
                    assert_eq!(fs::read(&path)?, old);
                    Err(io::Error::other(
                        "injected reset policy directory sync failure",
                    ))
                })
            },
            |_, _| panic!("must not replace thread after save error"),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "injected reset policy directory sync failure"
        );
        assert_eq!(
            scripted::inspect(&paths, UNIX_EPOCH).unwrap().status,
            ScenarioStatus::Stopped
        );
        assert_eq!(fs::read(&path).unwrap(), old);
        assert!(matches!(
            deliver_daily_rituals_post(&policy, &path, id, UNIX_EPOCH).unwrap(),
            DailyRitualsDeliveryOutcome::NotPending
        ));
    }

    #[test]
    fn restart_after_reset_policy_failure_before_rename_does_not_rearm_post() {
        let (_dir, previous_policy, path) = setup();
        let policy = previous_policy.with_file_name(DAILY_RITUALS_POLICY_BASENAME);
        let path = path.with_file_name(DAILY_RITUALS_THREAD_BASENAME);
        fs::rename(previous_policy, &policy).unwrap();
        open(&policy, &path, UNIX_EPOCH).unwrap();
        let id = enqueue_daily_rituals_post(&policy, &path, UNIX_EPOCH).unwrap();
        let generic = queue::enqueue(
            &policy,
            SyntheticContact::Direct {
                sender: thread::PERSONA_ID.into(),
            },
            ContactRight::Post,
            UNIX_EPOCH,
        )
        .unwrap();
        let old_policy = fs::read(&policy).unwrap();
        let old_thread = fs::read(&path).unwrap();
        let paths = ScenarioPaths {
            policy: policy.clone(),
            thread: path.clone(),
            scenario: path.with_file_name("community-scripted.json"),
        };
        let idle = scripted::inspect(&paths, UNIX_EPOCH).unwrap();
        scripted::apply(
            &paths,
            &idle.revision,
            scripted::ScenarioCommand::Start(scripted::ScriptedReply::ConstructiveCritique),
            UNIX_EPOCH,
        )
        .unwrap();
        let error = reset_with_replacement(
            &policy,
            &path,
            PersonaBlock::None,
            UNIX_EPOCH,
            |policy, guard| {
                assert_eq!(queue::daily_rituals_id(policy), None);
                let (view, _) = scripted::disclosure_snapshot(&paths, guard)?;
                assert_eq!(view.status, ScenarioStatus::Stopped);
                assert_eq!(fs::read(&paths.policy)?, old_policy);
                Err(io::Error::other("policy write failed before rename"))
            },
            |_, _| panic!("must not replace thread after save error"),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "policy write failed before rename");
        assert_eq!(inspect_daily_rituals_post(&policy).unwrap(), Some(id));
        let stopped = scripted::inspect(&paths, UNIX_EPOCH).unwrap();
        scripted::restart_trial(&paths, &stopped.revision, UNIX_EPOCH).unwrap();
        assert!(matches!(
            deliver_daily_rituals_post(&policy, &path, id, UNIX_EPOCH).unwrap(),
            DailyRitualsDeliveryOutcome::NotPending
        ));
        assert_eq!(fs::read(&path).unwrap(), old_thread);
        assert_eq!(queue::drain(&policy, UNIX_EPOCH).unwrap()[0].id, generic);
    }

    #[test]
    fn interest_selection_uses_existing_directory_guard_and_rejects_unsafe_targets() {
        let (dir, policy, _) = setup();
        let selection = inspect_interest(&policy).unwrap();
        let bytes = fs::read(&policy).unwrap();
        let guard = DirectoryLock::acquire(&policy).unwrap();
        assert_eq!(kind(inspect_interest(&policy)), io::ErrorKind::WouldBlock);
        assert_eq!(
            kind(set_daily_rituals_approval(&policy, &selection, false)),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&policy).unwrap(), bytes);
        drop(guard);
        let alias = dir.path().join("alias.json");
        std::os::unix::fs::symlink(&policy, &alias).unwrap();
        assert_eq!(kind(inspect_interest(&alias)), io::ErrorKind::InvalidInput);
        assert_eq!(
            kind(set_daily_rituals_approval(&alias, &selection, true)),
            io::ErrorKind::InvalidInput
        );
        let other = dir.path().join("other.json");
        fs::write(&other, &bytes).unwrap();
        assert_eq!(
            kind(set_daily_rituals_approval(&other, &selection, false)),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&policy).unwrap(), bytes);
        assert_eq!(fs::read(&other).unwrap(), bytes);
    }

    #[test]
    fn replacement_failure_keeps_cancelled_scenario_and_old_thread_retry_never_rearms() {
        use super::super::scripted::{
            self, ScenarioCommand, ScenarioPaths, ScenarioStatus, ScriptedReply,
        };
        let (_dir, policy, thread_path) = setup();
        open(&policy, &thread_path, UNIX_EPOCH).unwrap();
        reply(&policy, &thread_path, SuppliedReply::Disagree, UNIX_EPOCH).unwrap();
        let old_thread = fs::read(&thread_path).unwrap();
        let paths = ScenarioPaths {
            policy: policy.clone(),
            thread: thread_path.clone(),
            scenario: thread_path.with_file_name("community-scripted.json"),
        };
        let idle = scripted::inspect(&paths, UNIX_EPOCH).unwrap();
        scripted::apply(
            &paths,
            &idle.revision,
            ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
            UNIX_EPOCH,
        )
        .unwrap();
        let error = reset_with_replacement(
            &policy,
            &thread_path,
            PersonaBlock::None,
            UNIX_EPOCH,
            Policy::save_locked,
            |path, guard| {
                guard.check(path)?;
                assert_eq!(fs::read(path)?, old_thread);
                let persisted: serde_json::Value =
                    serde_json::from_slice(&fs::read(&paths.scenario)?).unwrap();
                assert_eq!(
                    persisted["state"], "stopped",
                    "cancellation precedes replacement"
                );
                assert_eq!(
                    DirectoryLock::acquire(path).err().unwrap().kind(),
                    io::ErrorKind::WouldBlock
                );
                Err(io::Error::other("injected thread replacement failure"))
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert_eq!(fs::read(&thread_path).unwrap(), old_thread);
        let cancelled = fs::read(&paths.scenario).unwrap();
        let view = scripted::inspect(&paths, UNIX_EPOCH).unwrap();
        assert_eq!(view.status, ScenarioStatus::Stopped);
        assert!(view.persona_text.is_none());
        assert!(scripted::apply(
            &paths,
            &view.revision,
            ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
            UNIX_EPOCH
        )
        .is_err());
        let reset_thread = reset(&policy, &thread_path, PersonaBlock::None, UNIX_EPOCH).unwrap();
        assert_eq!(reset_thread.reply, None);
        assert_ne!(fs::read(&thread_path).unwrap(), old_thread);
        assert_eq!(fs::read(&paths.scenario).unwrap(), cancelled);
        let view = scripted::inspect(&paths, UNIX_EPOCH).unwrap();
        assert_eq!(view.status, ScenarioStatus::Stopped);
        assert!(scripted::apply(
            &paths,
            &view.revision,
            ScenarioCommand::ShowPending,
            UNIX_EPOCH
        )
        .unwrap()
        .persona_text
        .is_none());
    }

    fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let policy = dir.path().join("policy.json");
        let thread = dir.path().join("thread.json");
        configure(&policy, true, PersonaBlock::None);
        (dir, policy, thread)
    }

    fn configure(path: &Path, admitted: bool, block: PersonaBlock) {
        let mut policy = Policy::load(path).unwrap();
        policy.set(
            thread::PERSONA_ID,
            PersonaPolicy {
                nickname: "Synthetic".into(),
                admitted,
                may_post: true,
                may_interrupt: false,
                block,
            },
        );
        policy.set_interest_enabled(
            crate::community::permissions::SharedInterest::DailyRituals,
            true,
        );
        policy.save().unwrap();
    }

    fn kind<T>(result: io::Result<T>) -> io::ErrorKind {
        result.err().expect("must fail").kind()
    }

    #[test]
    fn revocation_before_action_preserves_thread_and_missing_policy_creates_nothing() {
        let (_dir, policy, path) = setup();
        fs::remove_file(&policy).unwrap();
        assert_eq!(
            kind(open(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::PermissionDenied
        );
        assert!(!path.exists());
        configure(&policy, true, PersonaBlock::None);
        open(&policy, &path, UNIX_EPOCH).unwrap();
        let bytes = fs::read(&path).unwrap();
        configure(&policy, false, PersonaBlock::None);
        assert_eq!(
            kind(reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH)),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            kind(reset(&policy, &path, PersonaBlock::None, UNIX_EPOCH)),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn admission_holds_shared_lock_until_mutation_finishes() {
        let (_dir, policy, path) = setup();
        let mut competing = Policy::load(&policy).unwrap();
        admitted(&policy, &path, UNIX_EPOCH, |_, guard| {
            assert_eq!(kind(competing.save()), io::ErrorKind::WouldBlock);
            assert_eq!(kind(Policy::load(&policy)), io::ErrorKind::WouldBlock);
            thread::open_locked(&path, guard).map_err(thread_error)?;
            assert_eq!(kind(competing.save()), io::ErrorKind::WouldBlock);
            Ok(())
        })
        .unwrap();
        competing.save().unwrap();
    }

    #[test]
    fn reset_rejects_corruption_without_deleting_it() {
        let (_dir, policy, path) = setup();
        fs::write(&path, b"corrupt fixture").unwrap();
        assert_eq!(
            kind(reset(&policy, &path, PersonaBlock::None, UNIX_EPOCH)),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&path).unwrap(), b"corrupt fixture");
    }

    #[test]
    fn exact_nanosecond_deadline_and_stale_reset_block() {
        let (_dir, policy, path) = setup();
        let deadline = UNIX_EPOCH + Duration::new(10, 123);
        configure(&policy, true, PersonaBlock::Until(deadline));
        assert_eq!(
            kind(open(&policy, &path, deadline - Duration::from_nanos(1))),
            io::ErrorKind::PermissionDenied
        );
        assert!(!path.exists());
        open(&policy, &path, deadline).unwrap();
        reply(&policy, &path, SuppliedReply::Agree, deadline).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            kind(reset(&policy, &path, PersonaBlock::None, deadline)),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let policy_bytes = fs::read(&policy).unwrap();
        assert_eq!(
            reset(&policy, &path, PersonaBlock::Until(deadline), deadline)
                .unwrap()
                .reply,
            None
        );
        assert_eq!(fs::read(&policy).unwrap(), policy_bytes);
    }

    #[test]
    fn cross_parent_and_symlink_targets_are_rejected_before_access() {
        let (dir, policy, path) = setup();
        let other = tempfile::tempdir().unwrap();
        let outside = other.path().join("thread.json");
        assert_eq!(
            kind(open(&policy, &outside, UNIX_EPOCH)),
            io::ErrorKind::InvalidInput
        );
        assert!(!outside.exists());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, &path).unwrap();
            assert_eq!(
                kind(open(&policy, &path, UNIX_EPOCH)),
                io::ErrorKind::InvalidInput
            );
            assert!(!outside.exists());
            fs::remove_file(&path).unwrap();
            let alias = dir.path().join("policy-link.json");
            std::os::unix::fs::symlink(&policy, &alias).unwrap();
            assert_eq!(
                kind(open(&alias, &path, UNIX_EPOCH)),
                io::ErrorKind::InvalidInput
            );
            assert!(!path.exists());
        }
    }
    #[test]
    fn corrupt_policy_preserves_thread_and_actions_never_create_directories() {
        let (dir, policy, path) = setup();
        open(&policy, &path, UNIX_EPOCH).unwrap();
        let bytes = fs::read(&path).unwrap();
        fs::write(&policy, b"corrupt policy").unwrap();
        assert_eq!(
            kind(open(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            kind(reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH)),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            kind(reset(&policy, &path, PersonaBlock::None, UNIX_EPOCH)),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&policy).unwrap(), b"corrupt policy");
        let missing = dir.path().join("absent");
        assert_eq!(
            kind(open(
                &missing.join("policy"),
                &missing.join("thread"),
                UNIX_EPOCH
            )),
            io::ErrorKind::NotFound
        );
        assert!(!missing.exists());
        // Unlike actions, the existing Policy API still creates its parent.
        Policy::load(missing.join("policy")).unwrap();
        assert!(missing.is_dir());
    }

    #[test]
    fn guard_rejects_unrelated_locked_entrypoints_and_aliased_targets() {
        let (_dir, policy, path) = setup();
        let (other, other_policy, other_thread) = setup();
        let guard = DirectoryLock::acquire(&policy).unwrap();
        assert_eq!(
            kind(Policy::load_locked(&other_policy, &guard)),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            kind(thread::open_locked(&other_thread, &guard).map_err(thread_error)),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            kind(
                thread::reply_locked(&other_thread, SuppliedReply::Agree, &guard)
                    .map_err(thread_error)
            ),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            kind(thread::reset_locked(&other_thread, &guard).map_err(thread_error)),
            io::ErrorKind::InvalidInput
        );
        assert!(!other_thread.exists());
        drop(other);
        drop(guard);
        assert_eq!(
            kind(open(&policy, &policy, UNIX_EPOCH)),
            io::ErrorKind::InvalidInput
        );
        fs::hard_link(&policy, &path).unwrap();
        assert_eq!(
            kind(open(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::InvalidInput
        );
    }

    fn rejects_ambiguous_fixture(field: &str, duplicate: &str) {
        let (_dir, policy, path) = setup();
        open(&policy, &path, UNIX_EPOCH).unwrap();
        let valid = String::from_utf8(fs::read(&path).unwrap()).unwrap();
        let bytes = valid
            .replacen(&format!("\"{field}\":"), duplicate, 1)
            .into_bytes();
        let mut failures = Vec::new();
        for action in ["open", "reply", "reset"] {
            fs::write(&path, &bytes).unwrap();
            let result = match action {
                "open" => open(&policy, &path, UNIX_EPOCH),
                "reply" => reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH),
                "reset" => reset(&policy, &path, PersonaBlock::None, UNIX_EPOCH),
                _ => unreachable!(),
            };
            let error = result.err().map(|error| error.kind());
            let preserved = fs::read(&path).unwrap() == bytes;
            if error != Some(io::ErrorKind::InvalidData) || !preserved {
                failures.push(format!(
                    "{action}: error={error:?}, bytes preserved={preserved}"
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("; "));
    }

    #[test]
    fn duplicate_schema_is_invalid_for_all_actions_and_preserved() {
        rejects_ambiguous_fixture("schema", "\"schema\":99,\"schema\":");
    }

    #[test]
    fn duplicate_reply_is_invalid_for_all_actions_and_preserved() {
        rejects_ambiguous_fixture("reply", "\"reply\":\"agree\",\"reply\":");
    }

    #[test]
    fn duplicate_reply_turn_id_is_invalid_for_all_actions_and_preserved() {
        rejects_ambiguous_fixture(
            "reply_turn_id",
            "\"reply_turn_id\":\"unexpected\",\"reply_turn_id\":",
        );
    }

    #[test]
    fn nullable_thread_fields_are_required_for_all_actions() {
        for field in ["reply", "reply_turn_id"] {
            let (_dir, policy, path) = setup();
            open(&policy, &path, UNIX_EPOCH).unwrap();
            let mut value: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            value.as_object_mut().unwrap().remove(field);
            let bytes = serde_json::to_vec(&value).unwrap();
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                kind(open(&policy, &path, UNIX_EPOCH)),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                kind(reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH)),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                kind(reset(&policy, &path, PersonaBlock::None, UNIX_EPOCH)),
                io::ErrorKind::InvalidData
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn held_guard_blocks_all_actions_and_low_level_mutators_without_changes() {
        let (_dir, policy, path) = setup();
        open(&policy, &path, UNIX_EPOCH).unwrap();
        let policy_bytes = fs::read(&policy).unwrap();
        let thread_bytes = fs::read(&path).unwrap();
        let _guard = DirectoryLock::acquire(&policy).unwrap();
        assert_eq!(
            kind(open(&policy, &path, UNIX_EPOCH)),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            kind(reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH)),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            kind(reset(&policy, &path, PersonaBlock::None, UNIX_EPOCH)),
            io::ErrorKind::WouldBlock
        );
        assert!(matches!(
            thread::reply(&path, SuppliedReply::Agree),
            Err(ThreadError::ConcurrentChange)
        ));
        assert!(matches!(
            thread::discard(&path),
            Err(ThreadError::ConcurrentChange)
        ));
        assert_eq!(fs::read(&policy).unwrap(), policy_bytes);
        assert_eq!(fs::read(&path).unwrap(), thread_bytes);
    }

    fn read_lines(
        reader: impl io::Read + Send + 'static,
    ) -> std::sync::mpsc::Receiver<io::Result<String>> {
        use std::io::BufRead;
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in io::BufReader::new(reader).lines() {
                let failed = line.is_err();
                if sender.send(line).is_err() || failed {
                    break;
                }
            }
        });
        receiver
    }

    fn remaining(deadline: std::time::Instant) -> Duration {
        let duration = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(
            !duration.is_zero(),
            "child contention test exceeded its 10s deadline"
        );
        duration
    }

    struct ChildGuard(std::process::Child);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            // Reap even on assertion failure or timeout; closing pipes is insufficient.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn cooperative_policy_child() {
        use std::io::Write;
        let Some(path) = std::env::var_os("CARNET_ATOMIC_POLICY_CHILD") else {
            return;
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let path = std::path::PathBuf::from(path);
        let mut policy = Policy::load(&path).unwrap();
        let mut settings = policy.get(thread::PERSONA_ID).unwrap().clone();
        settings.admitted = false;
        policy.set(thread::PERSONA_ID, settings);
        let input = read_lines(io::stdin());
        println!("ATOMIC_READY");
        io::stdout().flush().unwrap();
        assert_eq!(
            input.recv_timeout(remaining(deadline)).unwrap().unwrap(),
            "attempt save"
        );
        assert_eq!(kind(policy.save()), io::ErrorKind::WouldBlock);
        println!("ATOMIC_BLOCKED");
        io::stdout().flush().unwrap();
        assert_eq!(
            input.recv_timeout(remaining(deadline)).unwrap().unwrap(),
            "retry save"
        );
        policy.save().unwrap();
        println!("ATOMIC_SAVED");
    }

    #[test]
    fn cooperative_process_cannot_revoke_during_action_but_can_after_release() {
        use std::{
            io::Write,
            process::{Command, Stdio},
            sync::mpsc::RecvTimeoutError,
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let (_dir, policy, path) = setup();
        const CHILD_TEST: &str = "community::actions::tests::cooperative_policy_child";
        let mut child = ChildGuard(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", CHILD_TEST, "--nocapture"])
                .env("CARNET_ATOMIC_POLICY_CHILD", &policy)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut input = child.0.stdin.take().unwrap();
        let output = read_lines(child.0.stdout.take().unwrap());
        let mut transcript = String::new();
        // Test harness output can share a line with a child marker.
        let wait_for = |transcript: &mut String, marker: &str| loop {
            let line = output
                .recv_timeout(remaining(deadline))
                .unwrap_or_else(|error| {
                    panic!("waiting for {marker}: {error}; output: {transcript}")
                })
                .unwrap();
            transcript.push_str(&line);
            transcript.push('\n');
            if line.ends_with(marker) {
                break;
            }
        };
        wait_for(&mut transcript, "ATOMIC_READY");
        admitted(&policy, &path, UNIX_EPOCH, |_, guard| {
            input.write_all(b"attempt save\n").unwrap();
            input.flush().unwrap();
            wait_for(&mut transcript, "ATOMIC_BLOCKED");
            thread::open_locked(&path, guard).map_err(thread_error)?;
            Ok(())
        })
        .unwrap();
        input.write_all(b"retry save\n").unwrap();
        input.flush().unwrap();
        drop(input);
        wait_for(&mut transcript, "ATOMIC_SAVED");
        loop {
            match output.recv_timeout(remaining(deadline)) {
                Ok(line) => {
                    transcript.push_str(&line.unwrap());
                    transcript.push('\n');
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(error) => {
                    panic!("waiting for child output completion: {error}; output: {transcript}")
                }
            }
        }
        let status = loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                break status;
            }
            std::thread::sleep(remaining(deadline).min(Duration::from_millis(10)));
        };
        assert!(status.success(), "{transcript}");
        assert!(transcript.contains(CHILD_TEST), "{transcript}");
        assert!(
            transcript.contains("test result: ok. 1 passed; 0 failed; 0 ignored;"),
            "{transcript}"
        );
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            kind(reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH)),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}
