//! Explicit owner-triggered, fixed simulated Rook → Kit introduction.
//!
//! No messages or provider calls are made. All writes share the permissions/queue
//! directory lock and atomic document. Intents bind the exact original bytes;
//! these cooperative filesystem checks are not protection from arbitrary writers.
//!
//! Denial/staleness is `PermissionDenied`, malformed data is `InvalidData`, lock
//! contention is `WouldBlock`, and unsafe targets are `InvalidInput`. Other I/O
//! errors are preserved. No directory is created, and no offer is automatic.

use super::{
    permissions::{PersonaBlock, PersonaPolicy, Policy},
    storage::DirectoryLock,
    ContactBlocks,
};
use serde::{Deserialize, Serialize};
use std::{io, path::Path, time::SystemTime};

/// Stable simulated introducer (Rook), never a real contact.
pub const ROOK_ID: &str = "persona:synthetic-01";
/// Stable simulated subject (Kit), never a real contact.
pub const KIT_ID: &str = "persona:synthetic-02";
/// The only supported proposal.
pub const PROPOSAL_ID: &str = "introduction:synthetic-rook-kit-01";
/// Version of the fixed consent terms.
pub const TERMS_VERSION: u64 = 1;

/// Durable lifecycle; the last three states cannot be reoffered or readmitted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IntroductionState {
    #[default]
    /// No explicit owner-triggered presentation has occurred.
    NotOffered,
    /// Presented and awaiting an explicit owner decision.
    Pending,
    /// Accepted once; never automatically admits the subject again.
    Accepted,
    /// Refused once; never reoffered.
    Declined,
    /// Blocked or already admitted; no introduction may be acted on.
    Suppressed,
}

impl IntroductionState {
    pub(crate) fn suppress(&mut self) {
        if matches!(self, Self::NotOffered | Self::Pending) {
            *self = Self::Suppressed;
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IntroductionRecord {
    proposal_id: String,
    introducer: String,
    subject: String,
    terms_version: u64,
    #[serde(deserialize_with = "deserialize_state")]
    pub(crate) state: IntroductionState,
}

fn deserialize_state<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<IntroductionState, D::Error> {
    let state = String::deserialize(deserializer)?;
    match state.as_str() {
        "NotOffered" => Ok(IntroductionState::NotOffered),
        "Pending" => Ok(IntroductionState::Pending),
        "Accepted" => Ok(IntroductionState::Accepted),
        "Declined" => Ok(IntroductionState::Declined),
        "Suppressed" => Ok(IntroductionState::Suppressed),
        _ => Err(serde::de::Error::custom("unknown introduction state")),
    }
}

impl IntroductionRecord {
    pub(crate) fn new(state: IntroductionState) -> Self {
        Self {
            proposal_id: PROPOSAL_ID.into(),
            introducer: ROOK_ID.into(),
            subject: KIT_ID.into(),
            terms_version: TERMS_VERSION,
            state,
        }
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        if self.proposal_id != PROPOSAL_ID
            || self.introducer != ROOK_ID
            || self.subject != KIT_ID
            || self.terms_version != TERMS_VERSION
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown introduction terms or identity",
            ));
        }
        Ok(())
    }
}

pub(crate) fn is_participant(id: &str) -> bool {
    matches!(id, ROOK_ID | KIT_ID)
}

/// Opaque exact-byte consent snapshot; obtain it from a pending view.
/// Debug deliberately omits policy bytes. There is no constructor or deserializer.
#[derive(Clone, PartialEq, Eq)]
pub struct IntroductionIntent {
    snapshot: Option<Vec<u8>>,
}

impl std::fmt::Debug for IntroductionIntent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IntroductionIntent { .. }")
    }
}

/// Explicit owner decision for the currently displayed terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntroductionDecision {
    /// Admit Kit and record acceptance atomically.
    Accept,
    /// Refuse permanently without admitting Kit.
    Decline,
}

/// Fixed named simulated identity and its current, independently evaluated rights.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntroductionIdentity {
    /// Stable synthetic identity key, independent of nickname.
    pub persona_id: &'static str,
    /// Fixed fixture name, not a mutable nickname.
    pub name: &'static str,
    /// Always true: these identities do not represent real people.
    pub simulated: bool,
    /// Existing settings (including nickname), or None for a missing persona.
    pub policy: Option<PersonaPolicy>,
    /// Whether the persisted block is active at the supplied time.
    pub blocked: bool,
    /// Effective admission, posting right, and block evaluation.
    pub may_post: bool,
    /// Effective admission, interruption right, and block evaluation.
    pub may_interrupt: bool,
}

/// UI-ready snapshot. Suppression caused by current eligibility can be a read-only
/// projection, not a persisted transition. Only eligible Pending views carry intents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntroductionView {
    /// Fixed proposal key for these terms.
    pub proposal_id: &'static str,
    /// Fixed consent terms version.
    pub terms_version: u64,
    /// Current lifecycle state (possibly a read-only suppression projection).
    pub state: IntroductionState,
    /// Rook and current effective rights.
    pub introducer: IntroductionIdentity,
    /// Kit and current effective rights.
    pub subject: IntroductionIdentity,
    /// Exact-byte token, present only for an eligible Pending proposal.
    pub intent: Option<IntroductionIntent>,
}

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "introduction denied or stale",
    )
}

fn blocked(policy: &Policy, id: &str, at: SystemTime) -> bool {
    policy.get(id).is_some_and(|p| match p.block {
        PersonaBlock::None => false,
        PersonaBlock::Until(deadline) => at < deadline,
        PersonaBlock::Indefinitely => true,
    })
}

fn suppressed(policy: &Policy, at: SystemTime) -> bool {
    blocked(policy, ROOK_ID, at)
        || blocked(policy, KIT_ID, at)
        || policy.get(KIT_ID).is_some_and(|p| p.admitted)
}

fn eligible(policy: &Policy, at: SystemTime) -> bool {
    !suppressed(policy, at) && policy.allows_post(ROOK_ID, at, &ContactBlocks::default())
}

fn view(policy: &Policy, at: SystemTime) -> IntroductionView {
    let mut state = policy.introduction;
    if suppressed(policy, at) {
        state.suppress();
    }
    let identity = |id, name| IntroductionIdentity {
        persona_id: id,
        name,
        simulated: true,
        policy: policy.get(id).cloned(),
        blocked: blocked(policy, id, at),
        may_post: policy.allows_post(id, at, &ContactBlocks::default()),
        may_interrupt: policy.allows_interruption(id, at, &ContactBlocks::default()),
    };
    IntroductionView {
        proposal_id: PROPOSAL_ID,
        terms_version: TERMS_VERSION,
        state,
        introducer: identity(ROOK_ID, "Rook"),
        subject: identity(KIT_ID, "Kit"),
        intent: (state == IntroductionState::Pending && eligible(policy, at)).then(|| {
            IntroductionIntent {
                snapshot: policy.snapshot.clone(),
            }
        }),
    }
}

/// Read without creating directories/files or offering anything. Requires an
/// existing directory and a regular, non-symlink target (a missing file is fine).
pub fn inspect(path: impl AsRef<Path>, at: SystemTime) -> io::Result<IntroductionView> {
    let path = path.as_ref();
    let guard = DirectoryLock::acquire(path)?;
    let policy = Policy::load_locked(path, &guard)?;
    Ok(view(&policy, at))
}

/// Explicit owner-triggered presentation. Only an eligible NotOffered proposal
/// becomes Pending. Suppression and terminal views never write; missing Rook
/// admission/posting rights deny with PermissionDenied.
pub fn present(path: impl AsRef<Path>, at: SystemTime) -> io::Result<IntroductionView> {
    let path = path.as_ref();
    let guard = DirectoryLock::acquire(path)?;
    let mut policy = Policy::load_locked(path, &guard)?;
    let current = view(&policy, at);
    if !matches!(
        current.state,
        IntroductionState::NotOffered | IntroductionState::Pending
    ) {
        return Ok(current);
    }
    if !eligible(&policy, at) {
        return Err(denied());
    }
    if policy.introduction == IntroductionState::NotOffered {
        policy.introduction = IntroductionState::Pending;
        policy.save_locked(&guard)?;
    }
    Ok(view(&policy, at))
}

/// Decide once, comparing the original bytes under the shared lock before any
/// mutation. Accept atomically admits Kit with the terminal state; existing Kit
/// settings are preserved except admission. Decline never admits Kit.
pub fn decide(
    path: impl AsRef<Path>,
    intent: &IntroductionIntent,
    decision: IntroductionDecision,
    at: SystemTime,
) -> io::Result<IntroductionView> {
    let path = path.as_ref();
    let guard = DirectoryLock::acquire(path)?;
    let mut policy = Policy::load_locked(path, &guard)?;
    if policy.snapshot != intent.snapshot
        || policy.introduction != IntroductionState::Pending
        || !eligible(&policy, at)
    {
        return Err(denied());
    }
    policy.introduction = match decision {
        IntroductionDecision::Accept => {
            policy.admit_introduction_subject();
            IntroductionState::Accepted
        }
        IntroductionDecision::Decline => IntroductionState::Declined,
    };
    policy.save_locked(&guard)?;
    Ok(view(&policy, at))
}

#[cfg(test)]
mod tests {
    use super::super::queue::{self, ContactRight, SyntheticContact};
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        time::{Duration, UNIX_EPOCH},
    };

    fn entry(name: &str) -> PersonaPolicy {
        PersonaPolicy {
            nickname: name.into(),
            admitted: true,
            may_post: true,
            may_interrupt: false,
            block: PersonaBlock::None,
        }
    }

    fn store() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("permissions.json");
        let mut policy = Policy::load(&path).unwrap();
        policy.set(ROOK_ID, entry("Rook"));
        policy.save().unwrap();
        (dir, path)
    }

    fn intent(path: &Path) -> IntroductionIntent {
        let v = present(path, UNIX_EPOCH).unwrap();
        assert_eq!(v.state, IntroductionState::Pending);
        v.intent.unwrap()
    }

    fn assert_denied<T: std::fmt::Debug>(result: io::Result<T>) {
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn inspect_is_read_only_and_absent_rook_cannot_solicit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("permissions.json");
        let v = inspect(&path, UNIX_EPOCH).unwrap();
        assert_eq!(v.state, IntroductionState::NotOffered);
        assert!(v.intent.is_none());
        assert_eq!(v.introducer.name, "Rook");
        assert_eq!(v.subject.name, "Kit");
        assert!(v.introducer.simulated && v.subject.simulated);
        assert!(!v.introducer.may_post && !v.subject.may_post);
        assert_denied(present(&path, UNIX_EPOCH));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        let nested = dir.path().join("absent/policy.json");
        assert!(inspect(&nested, UNIX_EPOCH).is_err());
        assert!(present(&nested, UNIX_EPOCH).is_err());
        assert!(!dir.path().join("absent").exists());
    }

    #[test]
    fn acceptance_and_decline_are_terminal_and_never_repeat_admission() {
        for decision in [IntroductionDecision::Accept, IntroductionDecision::Decline] {
            let (dir, path) = store();
            let thread = dir.path().join("thread.json");
            fs::write(&thread, b"untouched thread/archive/provider fixture").unwrap();
            let token = intent(&path);
            let pending = fs::read(&path).unwrap();
            assert_eq!(intent(&path), token);
            assert_eq!(fs::read(&path).unwrap(), pending);
            let v = decide(&path, &token, decision, UNIX_EPOCH).unwrap();
            let expected = if decision == IntroductionDecision::Accept {
                IntroductionState::Accepted
            } else {
                IntroductionState::Declined
            };
            assert_eq!(v.state, expected);
            assert!(v.intent.is_none());
            let policy = Policy::load(&path).unwrap();
            if decision == IntroductionDecision::Accept {
                assert_eq!(policy.get(KIT_ID), Some(&entry("Kit")));
                assert!(v.subject.may_post);
                assert!(!v.subject.may_interrupt);
            } else {
                assert!(policy.get(KIT_ID).is_none());
            }
            for repeated in [IntroductionDecision::Accept, IntroductionDecision::Decline] {
                assert_denied(decide(&path, &token, repeated, UNIX_EPOCH));
            }
            let mut policy = Policy::load(&path).unwrap();
            let mut kit = entry("Renamed");
            kit.admitted = false;
            kit.block = PersonaBlock::Indefinitely;
            policy.set(KIT_ID, kit);
            policy.save().unwrap();
            let bytes = fs::read(&path).unwrap();
            assert_eq!(present(&path, UNIX_EPOCH).unwrap().state, expected);
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert!(!Policy::load(&path).unwrap().get(KIT_ID).unwrap().admitted);
            assert_eq!(
                fs::read(&thread).unwrap(),
                b"untouched thread/archive/provider fixture"
            );
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        }
    }

    #[test]
    fn any_set_block_suppresses_in_same_snapshot_even_after_unblock() {
        for id in [ROOK_ID, KIT_ID] {
            for pending in [false, true] {
                for block in [PersonaBlock::Indefinitely, PersonaBlock::Until(UNIX_EPOCH)] {
                    let (_dir, path) = store();
                    let token = pending.then(|| intent(&path));
                    let mut policy = Policy::load(&path).unwrap();
                    let mut settings = entry("custom");
                    settings.admitted = id == ROOK_ID;
                    settings.block = block;
                    policy.set(id, settings.clone());
                    settings.block = PersonaBlock::None;
                    policy.set(id, settings);
                    policy.save().unwrap();
                    let bytes = fs::read(&path).unwrap();
                    assert_eq!(
                        present(&path, UNIX_EPOCH).unwrap().state,
                        IntroductionState::Suppressed
                    );
                    if let Some(token) = token {
                        assert_denied(decide(
                            &path,
                            &token,
                            IntroductionDecision::Accept,
                            UNIX_EPOCH,
                        ));
                    }
                    assert_eq!(fs::read(&path).unwrap(), bytes);
                    assert_eq!(
                        Policy::load(&path).unwrap().introduction,
                        IntroductionState::Suppressed
                    );
                }
            }
        }
    }

    // Legacy fixtures can contain blocks without an earlier v3 suppression event.
    fn legacy(path: &Path, id: &str, settings: PersonaPolicy) {
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        value["version"] = 2.into();
        value.as_object_mut().unwrap().remove("introduction");
        value.as_object_mut().unwrap().remove("shared_interests");
        value["personas"][id] = serde_json::json!({"nickname": settings.nickname,
        "admitted": settings.admitted, "may_post": settings.may_post,
        "may_interrupt": settings.may_interrupt, "block": match settings.block {
            PersonaBlock::Until(deadline) => { let d = deadline.duration_since(UNIX_EPOCH).unwrap(); serde_json::json!({"until_seconds": d.as_secs(), "until_nanos": d.subsec_nanos()}) },
            PersonaBlock::Indefinitely => serde_json::json!("indefinitely"),
            PersonaBlock::None => serde_json::json!("none"),
        }});
        fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    }

    #[test]
    fn both_participants_blocks_are_independent_of_subject_admission_and_expire_exactly() {
        let deadline = UNIX_EPOCH + Duration::new(10, 123);
        for id in [ROOK_ID, KIT_ID] {
            for block in [PersonaBlock::Until(deadline), PersonaBlock::Indefinitely] {
                let (_dir, path) = store();
                let mut settings = entry("custom");
                settings.admitted = id == ROOK_ID;
                settings.block = block;
                legacy(&path, id, settings);
                let bytes = fs::read(&path).unwrap();
                for at in [UNIX_EPOCH, deadline - Duration::from_nanos(1)] {
                    assert_eq!(
                        inspect(&path, at).unwrap().state,
                        IntroductionState::Suppressed
                    );
                    assert_eq!(
                        present(&path, at).unwrap().state,
                        IntroductionState::Suppressed
                    );
                    assert_eq!(fs::read(&path).unwrap(), bytes);
                }
                let v = present(&path, deadline).unwrap();
                assert_eq!(
                    v.state,
                    if block == PersonaBlock::Indefinitely {
                        IntroductionState::Suppressed
                    } else {
                        IntroductionState::Pending
                    }
                );
            }
        }
    }

    #[test]
    fn acceptance_changes_only_admission_and_state_even_with_subject_ledger_records() {
        let (_dir, path) = store();
        let mut kit = entry("Existing Kit");
        kit.admitted = false;
        kit.block = PersonaBlock::Until(UNIX_EPOCH);
        legacy(&path, KIT_ID, kit);
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["next_contact_id"] = 1.into();
        value["pending"] =
            serde_json::json!([{"id":0,"contact":{"Direct":{"sender":KIT_ID}},"right":"Post"}]);
        fs::write(&path, value.to_string()).unwrap();
        let token = intent(&path);
        decide(&path, &token, IntroductionDecision::Accept, UNIX_EPOCH).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["pending"][0]["purpose"] = "generic".into();
        assert_eq!(saved["pending"], value["pending"]);
        assert_eq!(saved["next_contact_id"], value["next_contact_id"]);
        value["personas"][KIT_ID]["admitted"] = true.into();
        assert_eq!(saved["personas"], value["personas"]);
    }

    #[test]
    fn accept_preserves_existing_unadmitted_kit_settings_including_expired_deadline() {
        let (_dir, path) = store();
        let mut kit = entry("Custom Kit");
        kit.admitted = false;
        kit.may_post = false;
        kit.may_interrupt = true;
        kit.block = PersonaBlock::Until(UNIX_EPOCH);
        legacy(&path, KIT_ID, kit.clone());
        let token = intent(&path);
        let v = decide(&path, &token, IntroductionDecision::Accept, UNIX_EPOCH).unwrap();
        kit.admitted = true;
        assert_eq!(v.state, IntroductionState::Accepted);
        assert_eq!(v.subject.policy, Some(kit.clone()));
        assert!(!v.subject.may_post && v.subject.may_interrupt && !v.subject.blocked);
        assert_eq!(Policy::load(&path).unwrap().get(KIT_ID), Some(&kit));
    }

    #[test]
    fn admitted_kit_suppresses_without_write_and_rook_rights_deny_without_admission() {
        let (_dir, path) = store();
        legacy(&path, KIT_ID, entry("Already here"));
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            present(&path, UNIX_EPOCH).unwrap().state,
            IntroductionState::Suppressed
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        for (admitted, post) in [(false, true), (true, false), (false, false)] {
            let (_dir, path) = store();
            let mut policy = Policy::load(&path).unwrap();
            let mut rook = entry("Rook");
            rook.admitted = admitted;
            rook.may_post = post;
            policy.set(ROOK_ID, rook);
            policy.save().unwrap();
            let bytes = fs::read(&path).unwrap();
            assert_denied(present(&path, UNIX_EPOCH));
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert!(Policy::load(&path).unwrap().get(KIT_ID).is_none());
        }
    }

    #[test]
    fn any_policy_or_queue_byte_change_stales_intent_without_mutation() {
        for change in 0..5 {
            let (_dir, path) = store();
            let token = intent(&path);
            match change {
                0 => {
                    let mut bytes = fs::read(&path).unwrap();
                    bytes.push(b' ');
                    fs::write(&path, bytes).unwrap();
                }
                1 | 2 => {
                    let mut policy = Policy::load(&path).unwrap();
                    let mut rook = policy.get(ROOK_ID).unwrap().clone();
                    if change == 1 {
                        rook.nickname = "New".into();
                    } else {
                        rook.may_interrupt = true;
                    }
                    policy.set(ROOK_ID, rook);
                    policy.save().unwrap();
                }
                3 => {
                    queue::enqueue(
                        &path,
                        SyntheticContact::Direct {
                            sender: ROOK_ID.into(),
                        },
                        ContactRight::Post,
                        UNIX_EPOCH,
                    )
                    .unwrap();
                }
                _ => {
                    queue::enqueue(
                        &path,
                        SyntheticContact::Direct {
                            sender: ROOK_ID.into(),
                        },
                        ContactRight::Post,
                        UNIX_EPOCH,
                    )
                    .unwrap();
                    queue::drain(&path, UNIX_EPOCH).unwrap();
                }
            }
            let bytes = fs::read(&path).unwrap();
            assert_denied(decide(
                &path,
                &token,
                IntroductionDecision::Accept,
                UNIX_EPOCH,
            ));
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert!(Policy::load(&path).unwrap().get(KIT_ID).is_none());
        }
    }

    #[test]
    fn strict_v3_introduction_rejects_invalid_shapes_fields_and_fixed_terms_preserving_bytes() {
        let (_dir, path) = store();
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["version"] = 3.into();
        value.as_object_mut().unwrap().remove("shared_interests");
        let valid = value.to_string();
        let mut cases = vec!["[]".to_owned()];
        for field in [
            "introduction",
            "version",
            "personas",
            "next_contact_id",
            "pending",
        ] {
            let mut v = value.clone();
            v.as_object_mut().unwrap().remove(field);
            cases.push(v.to_string());
        }
        for field in [
            "proposal_id",
            "introducer",
            "subject",
            "terms_version",
            "state",
        ] {
            let mut v = value.clone();
            v["introduction"].as_object_mut().unwrap().remove(field);
            cases.push(v.to_string());
            let original = format!("\"{field}\":{}", value["introduction"][field]);
            assert!(valid.contains(&original));
            cases.push(valid.replace(&original, &format!("{original},{original}")));
        }
        for replacement in [
            serde_json::json!([]),
            serde_json::json!([PROPOSAL_ID, ROOK_ID, KIT_ID, 1, "NotOffered"]),
            serde_json::Value::Null,
        ] {
            let mut v = value.clone();
            v["introduction"] = replacement;
            cases.push(v.to_string());
        }
        for (field, replacement) in [
            ("proposal_id", serde_json::json!("wrong")),
            ("introducer", serde_json::json!(KIT_ID)),
            ("subject", serde_json::json!(ROOK_ID)),
            ("terms_version", serde_json::json!(2)),
            ("state", serde_json::json!("Unknown")),
            ("state", serde_json::json!({"NotOffered":null})),
            ("unknown", serde_json::json!(true)),
        ] {
            let mut v = value.clone();
            v["introduction"][field] = replacement;
            cases.push(v.to_string());
        }
        cases.push(valid.replace("\"introduction\":", "\"introduction\":{},\"introduction\":"));
        for bytes in cases {
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                inspect(&path, UNIX_EPOCH).unwrap_err().kind(),
                io::ErrorKind::InvalidData,
                "{bytes}"
            );
            assert_eq!(
                present(&path, UNIX_EPOCH).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        }
    }

    #[test]
    fn malformed_policy_objects_are_never_salvaged_from_arrays() {
        let (_dir, path) = store();
        let original: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let mut cases = vec![serde_json::json!([1, {}])];
        let mut v = original.clone();
        v["personas"][ROOK_ID] = serde_json::json!(["Rook", true, true, false, "none"]);
        cases.push(v);
        let mut v = original;
        v["personas"][ROOK_ID]["block"] = serde_json::json!([10, 123]);
        cases.push(v);
        for v in cases {
            let bytes = v.to_string();
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                inspect(&path, UNIX_EPOCH).unwrap_err().kind(),
                io::ErrorKind::InvalidData,
                "{bytes}"
            );
            assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        }
    }

    #[test]
    fn competing_decisions_cannot_both_commit_and_time_is_rechecked() {
        let (_dir, path) = store();
        let mut kit = entry("Kit");
        kit.admitted = false;
        kit.block = PersonaBlock::Until(UNIX_EPOCH + Duration::from_secs(10));
        legacy(&path, KIT_ID, kit);
        let token = present(&path, UNIX_EPOCH + Duration::from_secs(10))
            .unwrap()
            .intent
            .unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_denied(decide(
            &path,
            &token,
            IntroductionDecision::Accept,
            UNIX_EPOCH,
        ));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                barrier.wait();
                decide(
                    &path,
                    &token,
                    IntroductionDecision::Accept,
                    UNIX_EPOCH + Duration::from_secs(10),
                )
            });
            let second = scope.spawn(|| {
                barrier.wait();
                decide(
                    &path,
                    &token,
                    IntroductionDecision::Decline,
                    UNIX_EPOCH + Duration::from_secs(10),
                )
            });
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        let state = inspect(&path, UNIX_EPOCH + Duration::from_secs(10))
            .unwrap()
            .state;
        assert!(matches!(
            state,
            IntroductionState::Accepted | IntroductionState::Declined
        ));
        assert_eq!(
            Policy::load(&path).unwrap().get(KIT_ID).unwrap().admitted,
            state == IntroductionState::Accepted
        );
    }

    #[test]
    fn shared_lock_and_unsafe_targets_never_mutate() {
        let (dir, path) = store();
        let token = intent(&path);
        let bytes = fs::read(&path).unwrap();
        let lock = fs::File::open(dir.path()).unwrap();
        lock.lock().unwrap();
        assert_eq!(
            inspect(&path, UNIX_EPOCH).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            present(&path, UNIX_EPOCH).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            decide(&path, &token, IntroductionDecision::Accept, UNIX_EPOCH)
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        lock.unlock().unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        for unsafe_path in [&alias, &dir.path().to_path_buf()] {
            assert_eq!(
                inspect(unsafe_path, UNIX_EPOCH).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                present(unsafe_path, UNIX_EPOCH).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                decide(
                    unsafe_path,
                    &token,
                    IntroductionDecision::Accept,
                    UNIX_EPOCH
                )
                .unwrap_err()
                .kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn migration_keeps_nonempty_queue_and_inspection_never_migrates_v1_or_v2() {
        for version in [1, 2] {
            let (_dir, path) = store();
            if version == 2 {
                queue::enqueue(
                    &path,
                    SyntheticContact::Direct {
                        sender: ROOK_ID.into(),
                    },
                    ContactRight::Post,
                    UNIX_EPOCH,
                )
                .unwrap();
            }
            let mut value: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            value["version"] = version.into();
            value.as_object_mut().unwrap().remove("introduction");
            value.as_object_mut().unwrap().remove("shared_interests");
            if version == 1 {
                value.as_object_mut().unwrap().remove("next_contact_id");
                value.as_object_mut().unwrap().remove("pending");
            } else {
                value["pending"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("purpose");
            }
            let bytes = serde_json::to_vec_pretty(&value).unwrap();
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                inspect(&path, UNIX_EPOCH).unwrap().state,
                IntroductionState::NotOffered
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
            let token = intent(&path);
            decide(&path, &token, IntroductionDecision::Accept, UNIX_EPOCH).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["version"], 5);
            if version == 2 {
                value["pending"][0]["purpose"] = "generic".into();
                assert_eq!(saved["pending"], value["pending"]);
                assert_eq!(saved["next_contact_id"], value["next_contact_id"]);
            }
        }
    }
}
