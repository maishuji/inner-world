use carnet_echo::community::{
    actions,
    disclosure::{StubOutcome, StubTrial},
    permissions::{PersonaBlock, PersonaPolicy, Policy},
    scripted::{self, ScenarioCommand, ScenarioPaths},
    thread::SuppliedReply,
};
use std::{fs, io, time::SystemTime};

fn setup() -> (tempfile::TempDir, ScenarioPaths) {
    let dir = tempfile::tempdir().unwrap();
    let p = ScenarioPaths {
        policy: dir.path().join("policy.json"),
        thread: dir.path().join("thread.json"),
        scenario: dir.path().join("community-scripted.json"),
    };
    rights(&p, true, true, PersonaBlock::None);
    actions::open(&p.policy, &p.thread, SystemTime::now()).unwrap();
    (dir, p)
}
fn rights(p: &ScenarioPaths, admitted: bool, post: bool, block: PersonaBlock) {
    let mut policy = Policy::load(&p.policy).unwrap();
    policy.set(
        "persona:synthetic-01",
        PersonaPolicy {
            nickname: "Synthetic".into(),
            admitted,
            may_post: post,
            may_interrupt: false,
            block,
        },
    );
    policy.set_interest_enabled(
        carnet_echo::community::permissions::SharedInterest::DailyRituals,
        true,
    );
    policy.save().unwrap();
}
fn files(p: &ScenarioPaths) -> Vec<(String, Vec<u8>)> {
    let mut result: Vec<_> = fs::read_dir(p.policy.parent().unwrap())
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_str().unwrap().to_owned(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    result.sort();
    result
}
fn command(p: &ScenarioPaths, c: ScenarioCommand) {
    let v = scripted::inspect(p, SystemTime::now()).unwrap();
    scripted::apply(p, &v.revision, c, SystemTime::now()).unwrap();
}
#[test]
fn connected_open_cancel_then_exact_approved_recording_never_changes_files() {
    let (_dir, p) = setup();
    fs::write(
        p.policy.with_file_name("unrelated.md"),
        "SECRET sentinel not disclosure",
    )
    .unwrap();
    let before = files(&p);
    let mut t = StubTrial::new(p.clone(), StubOutcome::Success);
    actions::open(&p.policy, &p.thread, SystemTime::now()).unwrap();
    assert!(t.snapshot().is_empty());
    let stale = t.review().unwrap();
    t.cancel();
    assert!(t.snapshot().is_empty());
    let review = t.review().unwrap();
    assert!(t.confirm(stale).is_err());
    let terms = review.terms();
    assert_eq!(terms.provider, "local-recording-stub/v1");
    assert_eq!(terms.purpose, "COM07 synthetic recording only; no network");
    assert_eq!(
        terms.text,
        "This is a fixed synthetic COM07 disclosure trial."
    );
    let expected = (
        terms.provider.to_owned(),
        terms.purpose.to_owned(),
        terms.text.to_owned(),
    );
    let confirmed = t.confirm(review).unwrap();
    let receipt = t.send_once(confirmed).unwrap();
    let mut observations = t.snapshot();
    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0], receipt.request);
    assert_eq!(
        (
            &observations[0].provider,
            &observations[0].purpose,
            &observations[0].text
        ),
        (&expected.0, &expected.1, &expected.2)
    );
    observations[0].text.clear();
    assert_eq!(t.snapshot()[0].text, expected.2);
    t.cancel();
    assert!(t.review().is_err());
    assert_eq!(files(&p), before);
}
#[test]
fn wrong_trial_and_cancelled_confirmation_do_not_authorize_or_rearm() {
    let (_dir, p) = setup();
    let mut a = StubTrial::new(p.clone(), StubOutcome::Success);
    let mut b = StubTrial::new(p, StubOutcome::Success);
    let ar = a.review().unwrap();
    let br = b.review().unwrap();
    assert!(b.confirm(ar).is_err());
    let bc = b.confirm(br).unwrap();
    assert!(a.send_once(bc).is_err());
    assert!(a.review().is_err());
    b.cancel();
    let r = b.review().unwrap();
    let c = b.confirm(r).unwrap();
    b.cancel();
    let fresh = b.review().unwrap();
    let fresh = b.confirm(fresh).unwrap();
    assert!(b.send_once(c).is_err());
    assert!(b.send_once(fresh).is_err());
    assert!(a.snapshot().is_empty());
    assert!(b.snapshot().is_empty());
}
#[test]
fn failures_record_once_without_fallback_and_local_reply_still_persists() {
    let (_dir, p) = setup();
    let before = files(&p);
    let mut t = StubTrial::new(p.clone(), StubOutcome::Failure);
    let r = t.review().unwrap();
    let c = t.confirm(r).unwrap();
    assert_eq!(t.send_once(c).unwrap_err().kind(), io::ErrorKind::Other);
    assert_eq!(t.snapshot().len(), 1);
    assert_eq!(
        t.snapshot()[0].text,
        "This is a fixed synthetic COM07 disclosure trial."
    );
    t.cancel();
    assert!(t.review().is_err());
    assert_eq!(files(&p), before);
    actions::reply(
        &p.policy,
        &p.thread,
        SuppliedReply::AskMore,
        SystemTime::now(),
    )
    .unwrap();
    assert_eq!(
        actions::open(&p.policy, &p.thread, SystemTime::now())
            .unwrap()
            .reply,
        Some(SuppliedReply::AskMore)
    );
}
#[test]
fn fresh_revocations_and_changed_revisions_deny_without_recording_and_consume() {
    for after_confirm in [false, true] {
        for change in 0..13 {
            let (_dir, p) = setup();
            let mut t = StubTrial::new(p.clone(), StubOutcome::Success);
            // Establish a persisted idle scenario so reset has a lifecycle to cancel.
            command(&p, ScenarioCommand::ShowPending);
            let mut r = Some(t.review().unwrap());
            let c = if after_confirm {
                Some(t.confirm(r.take().unwrap()).unwrap())
            } else {
                None
            };
            match change {
                0 => rights(&p, false, true, PersonaBlock::None),
                1 => rights(&p, true, false, PersonaBlock::None),
                2 => rights(&p, true, true, PersonaBlock::Indefinitely),
                3 => {
                    fs::remove_file(&p.policy).unwrap();
                }
                4 => fs::write(&p.policy, "corrupt").unwrap(),
                5 => {
                    fs::remove_file(&p.thread).unwrap();
                }
                6 => fs::write(&p.thread, "corrupt").unwrap(),
                7 => fs::write(&p.scenario, "corrupt").unwrap(),
                8 => {
                    actions::reply(
                        &p.policy,
                        &p.thread,
                        SuppliedReply::Agree,
                        SystemTime::now(),
                    )
                    .unwrap();
                }
                9 => command(&p, ScenarioCommand::Stop),
                10 => command(&p, ScenarioCommand::ImmediateDangerFixture),
                11 => {
                    actions::reset(&p.policy, &p.thread, PersonaBlock::None, SystemTime::now())
                        .unwrap();
                }
                12 => {
                    command(&p, ScenarioCommand::Stop);
                    let v = scripted::inspect(&p, SystemTime::now()).unwrap();
                    scripted::restart_trial(&p, &v.revision, SystemTime::now()).unwrap();
                }
                _ => unreachable!(),
            }
            let before = files(&p);
            let c = c.unwrap_or_else(|| t.confirm(r.unwrap()).unwrap());
            assert!(
                t.send_once(c).is_err(),
                "change {change}, confirmed {after_confirm}"
            );
            assert!(t.snapshot().is_empty());
            t.cancel();
            assert!(t.review().is_err());
            assert_eq!(files(&p), before);
            if change != 8 {
                // changed valid thread may start a separately reviewed trial
                let mut next = StubTrial::new(p.clone(), StubOutcome::Success);
                if change != 12 {
                    assert!(next.review().is_err(), "new trial change {change}");
                }
                assert!(next.snapshot().is_empty());
            }
        }
    }
}
#[test]
fn held_directory_lock_blocks_review_and_spends_send_without_calls() {
    let (_dir, p) = setup();
    let mut t = StubTrial::new(p.clone(), StubOutcome::Success);
    let r = t.review().unwrap();
    let c = t.confirm(r).unwrap();
    let lock = fs::File::open(p.policy.parent().unwrap()).unwrap();
    lock.try_lock().unwrap();
    let mut other = StubTrial::new(p.clone(), StubOutcome::Success);
    assert_eq!(
        other.review().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(
        t.send_once(c).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(t.snapshot().is_empty());
    lock.unlock().unwrap();
    assert!(t.review().is_err());
    assert!(other.review().is_ok());
}

#[test]
fn pristine_reset_with_missing_sidecar_still_invalidates_approval() {
    let (_dir, p) = setup();
    let mut t = StubTrial::new(p.clone(), StubOutcome::Success);
    let r = t.review().unwrap();
    let c = t.confirm(r).unwrap();
    let before = fs::read(&p.thread).unwrap();
    actions::reset(&p.policy, &p.thread, PersonaBlock::None, SystemTime::now()).unwrap();
    assert_eq!(fs::read(&p.thread).unwrap(), before);
    assert!(t.send_once(c).is_err());
    assert!(t.snapshot().is_empty());
    assert!(t.review().is_err());
}
#[test]
fn dropping_capabilities_or_trial_has_no_local_effect() {
    let (_dir, p) = setup();
    let before = files(&p);
    let mut t = StubTrial::new(p.clone(), StubOutcome::Success);
    drop(t.review().unwrap());
    assert!(t.review().is_err());
    t.cancel();
    let r = t.review().unwrap();
    drop(t.confirm(r).unwrap());
    assert!(t.snapshot().is_empty());
    drop(t);
    assert_eq!(files(&p), before);
}

#[test]
fn policy_is_current_not_part_of_the_approved_revision_and_clock_is_fresh() {
    let (_dir, p) = setup();
    let mut t = StubTrial::new(p.clone(), StubOutcome::Success);
    let r = t.review().unwrap();
    let c = t.confirm(r).unwrap();
    rights(&p, true, true, PersonaBlock::Until(std::time::UNIX_EPOCH));
    assert!(t.send_once(c).is_ok());
    let mut t = StubTrial::new(p.clone(), StubOutcome::Success);
    let r = t.review().unwrap();
    let c = t.confirm(r).unwrap();
    rights(
        &p,
        true,
        true,
        PersonaBlock::Until(SystemTime::now() + std::time::Duration::from_secs(3600)),
    );
    assert!(t.send_once(c).is_err());
    assert!(t.snapshot().is_empty());
    assert!(StubTrial::new(p, StubOutcome::Success).review().is_err());
}

// Inspect actual live descriptors, not allocator-dependent inode reuse timing.
#[cfg(target_os = "linux")]
#[test]
fn reviewed_inode_is_pinned_through_confirmation_until_capability_drop() {
    use std::os::unix::fs::MetadataExt;
    let (_dir, p) = setup();
    let original = fs::metadata(&p.thread).unwrap();
    let identity = (original.dev(), original.ino());
    let descriptors = || {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let metadata = fs::metadata(&path).ok()?;
                ((metadata.dev(), metadata.ino()) == identity).then_some(path)
            })
            .collect::<Vec<_>>()
    };
    assert!(descriptors().is_empty());
    let mut trial = StubTrial::new(p.clone(), StubOutcome::Success);
    let review = trial.review().unwrap();
    let pinned = descriptors();
    assert_eq!(
        pinned.len(),
        1,
        "review must retain a live thread descriptor"
    );
    let before = fs::read(&p.thread).unwrap();
    for _ in 0..64 {
        actions::reset(&p.policy, &p.thread, PersonaBlock::None, SystemTime::now()).unwrap();
        let metadata = fs::metadata(&pinned[0]).unwrap();
        assert_eq!((metadata.dev(), metadata.ino()), identity);
        assert_eq!(metadata.nlink(), 0, "unlinked original inode stays pinned");
        let current = fs::metadata(&p.thread).unwrap();
        assert_ne!((current.dev(), current.ino()), identity);
        assert_eq!(fs::read(&p.thread).unwrap(), before);
    }
    let confirmed = trial.confirm(review).unwrap();
    assert_eq!(
        descriptors(),
        pinned,
        "confirm transfers the same open handle"
    );
    trial.cancel();
    assert_eq!(
        descriptors(),
        pinned,
        "capability owns the handle, not the trial"
    );
    drop(confirmed);
    assert!(
        descriptors().is_empty(),
        "dropping capability releases original inode"
    );
    assert!(trial.snapshot().is_empty());
}
#[test]
fn repeated_pristine_resets_invalidate_review_and_confirmed_capabilities() {
    for confirmed_first in [false, true] {
        let (_dir, p) = setup();
        let mut trial = StubTrial::new(p.clone(), StubOutcome::Success);
        let mut review = Some(trial.review().unwrap());
        let confirmed = confirmed_first.then(|| trial.confirm(review.take().unwrap()).unwrap());
        let before = files(&p);
        for _ in 0..64 {
            actions::reset(&p.policy, &p.thread, PersonaBlock::None, SystemTime::now()).unwrap();
        }
        assert_eq!(files(&p), before);
        let confirmed = confirmed.unwrap_or_else(|| trial.confirm(review.unwrap()).unwrap());
        assert_eq!(
            trial.send_once(confirmed).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(trial.snapshot().is_empty());
        assert!(trial.review().is_err());
    }
}
#[test]
fn both_confirmed_same_generation_wrong_trial_send_only_spends_receiver() {
    let (_dir, p) = setup();
    let mut a = StubTrial::new(p.clone(), StubOutcome::Success);
    let mut b = StubTrial::new(p, StubOutcome::Success);
    let ar = a.review().unwrap();
    let br = b.review().unwrap();
    let ac = a.confirm(ar).unwrap();
    let bc = b.confirm(br).unwrap();
    assert_eq!(
        a.send_once(bc).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(a.send_once(ac).is_err());
    a.cancel();
    assert!(a.review().is_err());
    assert!(a.snapshot().is_empty());
    assert!(b.snapshot().is_empty());
    // The source is still Confirmed, not Spent: cancel permits a fresh review.
    b.cancel();
    let br = b.review().unwrap();
    let bc = b.confirm(br).unwrap();
    assert!(b.send_once(bc).is_ok());
    assert_eq!(b.snapshot().len(), 1);
}
#[test]
fn cancel_before_confirmation_invalidates_review_without_recording() {
    let (_dir, p) = setup();
    let before = files(&p);
    let mut trial = StubTrial::new(p.clone(), StubOutcome::Success);
    let review = trial.review().unwrap();
    trial.cancel();
    assert!(trial.confirm(review).is_err());
    assert!(trial.snapshot().is_empty());
    let review = trial.review().unwrap();
    let confirmed = trial.confirm(review).unwrap();
    assert!(trial.send_once(confirmed).is_ok());
    assert_eq!(files(&p), before);
}
#[test]
fn denied_review_can_retry_after_fresh_admission_without_calls() {
    let (_dir, p) = setup();
    rights(&p, true, false, PersonaBlock::None);
    let mut trial = StubTrial::new(p.clone(), StubOutcome::Success);
    assert_eq!(
        trial.review().unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(trial.snapshot().is_empty());
    rights(&p, true, true, PersonaBlock::None);
    let review = trial.review().unwrap();
    let confirmed = trial.confirm(review).unwrap();
    assert!(trial.send_once(confirmed).is_ok());
}
#[test]
fn unsafe_targets_deny_review_and_send_without_recording_or_writes() {
    use std::os::unix::fs::symlink;
    for after_confirm in [false, true] {
        for target in 0..5 {
            let (_dir, mut p) = setup();
            let mut trial = StubTrial::new(p.clone(), StubOutcome::Success);
            let confirmed = after_confirm.then(|| {
                let review = trial.review().unwrap();
                trial.confirm(review).unwrap()
            });
            match target {
                0 => {
                    fs::rename(&p.thread, p.thread.with_file_name("original.json")).unwrap();
                    symlink(p.thread.with_file_name("original.json"), &p.thread).unwrap();
                }
                1 => {
                    fs::rename(&p.policy, p.policy.with_file_name("original.json")).unwrap();
                    symlink(p.policy.with_file_name("original.json"), &p.policy).unwrap();
                }
                2 => {
                    fs::remove_file(&p.thread).unwrap();
                    fs::create_dir(&p.thread).unwrap();
                }
                3 => {
                    fs::remove_file(&p.thread).unwrap();
                    fs::hard_link(&p.policy, &p.thread).unwrap();
                }
                4 => {
                    // A cross-directory target must be rejected even when valid.
                    let nested = p.thread.with_file_name("nested");
                    fs::create_dir(&nested).unwrap();
                    fs::rename(&p.thread, nested.join("thread.json")).unwrap();
                    if !after_confirm {
                        p.thread = nested.join("thread.json");
                    } else {
                        symlink(nested.join("thread.json"), &p.thread).unwrap();
                    }
                }
                _ => unreachable!(),
            }
            // File snapshot excludes the deliberate directory targets.
            let policy = fs::read(&p.policy).unwrap();
            if let Some(confirmed) = confirmed {
                assert_eq!(
                    trial.send_once(confirmed).unwrap_err().kind(),
                    io::ErrorKind::InvalidInput
                );
                assert!(trial.review().is_err());
            } else {
                let mut trial = StubTrial::new(p.clone(), StubOutcome::Success);
                assert_eq!(
                    trial.review().unwrap_err().kind(),
                    io::ErrorKind::InvalidInput
                );
                assert!(trial.snapshot().is_empty());
            }
            assert!(trial.snapshot().is_empty());
            assert_eq!(fs::read(&p.policy).unwrap(), policy);
        }
    }
}
