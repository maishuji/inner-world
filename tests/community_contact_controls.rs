use carnet_echo::community::{
    actions::{
        self, apply_contact_control, inspect_contact_controls, ContactControl, SyntheticNickname,
    },
    introductions::{self, IntroductionState, KIT_ID, ROOK_ID},
    permissions::{PersonaBlock, PersonaPolicy, Policy, SharedInterest},
    queue::{self, ContactRight, SyntheticContact},
    thread::SuppliedReply,
    ContactBlocks,
};
use std::{
    fs,
    io::ErrorKind,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

fn setup(path: &Path) {
    let mut policy = Policy::load(path).unwrap();
    for (id, nickname) in [(ROOK_ID, "Rook"), (KIT_ID, "Kit")] {
        policy.set(
            id,
            PersonaPolicy {
                nickname: nickname.into(),
                admitted: true,
                may_post: true,
                may_interrupt: false,
                block: PersonaBlock::None,
            },
        );
    }
    policy.set_interest_enabled(SharedInterest::DailyRituals, true);
    policy.save().unwrap();
}

#[test]
fn owner_sets_independent_rights_and_fixed_nicknames_without_rewriting_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    let thread = dir.path().join("thread.json");
    setup(&path);
    actions::open(&path, &thread, UNIX_EPOCH).unwrap();
    actions::reply(&path, &thread, SuppliedReply::Agree, UNIX_EPOCH).unwrap();
    let history = fs::read(&thread).unwrap();
    let kit = Policy::load(&path).unwrap().get(KIT_ID).unwrap().clone();
    let mut view = inspect_contact_controls(&path).unwrap();
    assert_eq!(view.persona_id(), "persona:synthetic-01");
    assert_eq!(view.policy().unwrap().nickname, "Rook");
    for (control, nickname, post, interrupt) in [
        (
            ContactControl::SetNickname(SyntheticNickname::Rowan),
            "Rowan",
            true,
            false,
        ),
        (ContactControl::SetInterruption(true), "Rowan", true, true),
        (ContactControl::SetPosting(false), "Rowan", false, true),
        (
            ContactControl::SetInterruption(false),
            "Rowan",
            false,
            false,
        ),
        (ContactControl::SetPosting(true), "Rowan", true, false),
        (
            ContactControl::SetNickname(SyntheticNickname::Rook),
            "Rook",
            true,
            false,
        ),
    ] {
        view = apply_contact_control(&path, &view, control, UNIX_EPOCH).unwrap();
        assert_eq!(view.persona_id(), ROOK_ID);
        let settings = view.policy().unwrap();
        assert_eq!(settings.nickname, nickname);
        assert_eq!(settings.block, PersonaBlock::None);
        assert!(settings.admitted);
        let saved = Policy::load(&path).unwrap();
        assert_eq!(saved.get(ROOK_ID), Some(settings));
        assert_eq!(saved.get(KIT_ID), Some(&kit));
        assert_eq!(
            saved.allows_post(ROOK_ID, UNIX_EPOCH, &ContactBlocks::default()),
            post
        );
        assert_eq!(
            saved.allows_interruption(ROOK_ID, UNIX_EPOCH, &ContactBlocks::default()),
            interrupt
        );
        assert!(saved.interest_enabled(SharedInterest::DailyRituals));
        assert_eq!(fs::read(&thread).unwrap(), history);
    }
}

#[test]
fn expired_block_edits_preserve_pending_records_and_exact_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    setup(&path);
    let at = UNIX_EPOCH + Duration::new(1_000, 321);
    let deadline = at + Duration::from_secs(900);
    let old = inspect_contact_controls(&path).unwrap();
    let blocked =
        apply_contact_control(&path, &old, ContactControl::BlockFor15Minutes, at).unwrap();
    assert_eq!(
        blocked.policy().unwrap().block,
        PersonaBlock::Until(deadline)
    );
    let saved = Policy::load(&path).unwrap();
    let blocks = ContactBlocks::default();
    let just_before = deadline - Duration::from_nanos(1);
    assert!(!saved.allows_post(ROOK_ID, just_before, &blocks));
    assert!(saved.allows_post(ROOK_ID, deadline, &blocks));
    let sender = SyntheticContact::Direct {
        sender: ROOK_ID.into(),
    };
    assert_eq!(
        queue::enqueue(&path, sender.clone(), ContactRight::Post, just_before)
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    let id = queue::enqueue(&path, sender.clone(), ContactRight::Post, deadline).unwrap();
    let mut current = inspect_contact_controls(&path).unwrap();
    assert_eq!(
        current.policy().unwrap().block,
        PersonaBlock::Until(deadline)
    );
    let before = document(&path);
    for control in [
        ContactControl::SetNickname(SyntheticNickname::Rowan),
        ContactControl::SetPosting(false),
        ContactControl::SetInterruption(true),
        ContactControl::SetPosting(true),
    ] {
        current = apply_contact_control(&path, &current, control, deadline).unwrap();
        assert_eq!(
            current.policy().unwrap().block,
            PersonaBlock::Until(deadline)
        );
        let after = document(&path);
        for field in [
            "pending",
            "next_contact_id",
            "introduction",
            "shared_interests",
            "version",
        ] {
            assert_eq!(after[field], before[field], "changed {field}");
        }
        assert_eq!(after["personas"][KIT_ID], before["personas"][KIT_ID]);
    }
    let taken = queue::drain(&path, deadline).unwrap();
    assert_eq!(taken.len(), 1);
    assert_eq!((taken[0].id, &taken[0].contact), (id, &sender));
}

fn document(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn block_and_unblock_persist_suppression_without_admitting_kit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    setup(&path);
    let mut policy = Policy::load(&path).unwrap();
    let mut kit = policy.get(KIT_ID).unwrap().clone();
    kit.admitted = false;
    policy.set(KIT_ID, kit.clone());
    policy.save().unwrap();
    assert_eq!(
        introductions::present(&path, UNIX_EPOCH).unwrap().state,
        IntroductionState::Pending
    );
    queue::enqueue(
        &path,
        SyntheticContact::Direct {
            sender: ROOK_ID.into(),
        },
        ContactRight::Post,
        UNIX_EPOCH,
    )
    .unwrap();
    let displayed = inspect_contact_controls(&path).unwrap();
    let blocked = apply_contact_control(
        &path,
        &displayed,
        ContactControl::BlockIndefinitely,
        UNIX_EPOCH,
    )
    .unwrap();
    let blocked_bytes = fs::read(&path).unwrap();
    assert_eq!(blocked.policy().unwrap().block, PersonaBlock::Indefinitely);
    assert_eq!(document(&path)["introduction"]["state"], "Suppressed");
    assert_eq!(document(&path)["pending"], serde_json::json!([]));
    assert_eq!(
        apply_contact_control(&path, &displayed, ContactControl::Unblock, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::WouldBlock
    );
    assert_eq!(fs::read(&path).unwrap(), blocked_bytes);
    let unblocked =
        apply_contact_control(&path, &blocked, ContactControl::Unblock, UNIX_EPOCH).unwrap();
    assert_eq!(unblocked.policy().unwrap().block, PersonaBlock::None);
    assert_eq!(
        introductions::inspect(&path, UNIX_EPOCH).unwrap().state,
        IntroductionState::Suppressed
    );
    assert!(queue::drain(&path, UNIX_EPOCH).unwrap().is_empty());
    assert_eq!(Policy::load(&path).unwrap().get(KIT_ID), Some(&kit));
}

#[test]
fn invalid_or_stale_controls_leave_authoritative_bytes_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    let apply = |path: &Path, view: &_| {
        apply_contact_control(path, view, ContactControl::SetPosting(false), UNIX_EPOCH)
            .unwrap_err()
            .kind()
    };
    let absent = inspect_contact_controls(&path).unwrap();
    assert!(absent.policy().is_none());
    assert_eq!(apply(&path, &absent), ErrorKind::PermissionDenied);
    assert!(!path.exists());

    let mut empty = Policy::load(&path).unwrap();
    empty.save().unwrap();
    let bytes = fs::read(&path).unwrap();
    assert_eq!(
        apply(&path, &inspect_contact_controls(&path).unwrap()),
        ErrorKind::PermissionDenied
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    setup(&path);
    let displayed = inspect_contact_controls(&path).unwrap();
    let original = fs::read(&path).unwrap();
    let other = dir.path().join("other.json");
    fs::write(&other, &original).unwrap();
    assert_eq!(apply(&other, &displayed), ErrorKind::WouldBlock);
    assert_eq!(fs::read(&other).unwrap(), original);

    let replacement = [&original[..], b"\n"].concat();
    fs::write(&path, &replacement).unwrap();
    assert_eq!(apply(&path, &displayed), ErrorKind::WouldBlock);
    assert_eq!(fs::read(&path).unwrap(), replacement);
    fs::write(&path, b"corrupt").unwrap();
    assert_eq!(apply(&path, &displayed), ErrorKind::InvalidData);
    assert_eq!(fs::read(&path).unwrap(), b"corrupt");
    fs::remove_file(&path).unwrap();
    assert_eq!(apply(&path, &displayed), ErrorKind::WouldBlock);
    assert!(!path.exists());

    fs::write(&path, original).unwrap();
    let mut policy = Policy::load(&path).unwrap();
    let mut rook = policy.get(ROOK_ID).unwrap().clone();
    rook.admitted = false;
    policy.set(ROOK_ID, rook);
    policy.save().unwrap();
    let bytes = fs::read(&path).unwrap();
    assert_eq!(apply(&path, &displayed), ErrorKind::WouldBlock);
    assert_eq!(
        apply(&path, &inspect_contact_controls(&path).unwrap()),
        ErrorKind::PermissionDenied
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn unsafe_targets_and_contention_do_not_write_or_create_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    setup(&path);
    let view = inspect_contact_controls(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let apply = |path: &Path| {
        apply_contact_control(path, &view, ContactControl::BlockIndefinitely, UNIX_EPOCH)
            .unwrap_err()
            .kind()
    };
    let lock = fs::File::open(dir.path()).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(
        inspect_contact_controls(&path).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    assert_eq!(apply(&path), ErrorKind::WouldBlock);
    lock.unlock().unwrap();
    let symlink = dir.path().join("alias");
    std::os::unix::fs::symlink(&path, &symlink).unwrap();
    assert_eq!(apply(&symlink), ErrorKind::InvalidInput);
    assert_eq!(
        inspect_contact_controls(&symlink).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    let alias_dir = dir.path().join("alias-dir");
    std::os::unix::fs::symlink(dir.path(), &alias_dir).unwrap();
    assert_eq!(
        apply(&alias_dir.join("policy.json")),
        ErrorKind::InvalidInput
    );
    let directory = dir.path().join("not-a-policy");
    fs::create_dir(&directory).unwrap();
    assert_eq!(apply(&directory), ErrorKind::InvalidInput);
    let missing = dir.path().join("absent");
    assert_eq!(apply(&missing.join("policy.json")), ErrorKind::NotFound);
    assert!(!missing.exists());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn timed_blocks_reject_overflow_and_pre_epoch_deadlines_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    setup(&path);
    queue::enqueue(
        &path,
        SyntheticContact::Direct {
            sender: ROOK_ID.into(),
        },
        ContactRight::Post,
        UNIX_EPOCH,
    )
    .unwrap();
    let view = inspect_contact_controls(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let near_max = UNIX_EPOCH
        .checked_add(Duration::from_secs(i64::MAX as u64))
        .unwrap();
    assert!(near_max.checked_add(Duration::from_secs(900)).is_none());
    for at in [near_max, UNIX_EPOCH - Duration::from_secs(901)] {
        assert_eq!(
            apply_contact_control(&path, &view, ContactControl::BlockFor15Minutes, at)
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn literal_path_alias_cannot_apply_a_displayed_intent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    setup(&path);
    let original = fs::read(&path).unwrap();
    let displayed = inspect_contact_controls(&path).unwrap();
    let alias = dir.path().join("./policy.json");
    assert_ne!(alias.as_os_str(), path.as_os_str());
    assert_eq!(fs::read(&alias).unwrap(), original);
    let result = apply_contact_control(
        &alias,
        &displayed,
        ContactControl::SetPosting(false),
        UNIX_EPOCH,
    );
    assert_eq!(
        (
            result.err().map(|error| error.kind()),
            fs::read(&path).unwrap()
        ),
        (Some(ErrorKind::WouldBlock), original)
    );
}

#[test]
fn relative_intent_cannot_be_retargeted_by_changing_cwd() {
    const CHILD: &str = "CARNET_CONTACT_CONTROLS_CWD_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let path = Path::new("store/policy.json");
        let original = fs::read(path).unwrap();
        let displayed = inspect_contact_controls(path).unwrap();
        std::env::set_current_dir("../second").unwrap();
        assert_eq!(fs::read(path).unwrap(), original);
        let result = apply_contact_control(
            path,
            &displayed,
            ContactControl::SetPosting(false),
            UNIX_EPOCH,
        );
        assert_eq!(
            (
                result.err().map(|error| error.kind()),
                fs::read(path).unwrap()
            ),
            (Some(ErrorKind::WouldBlock), original)
        );
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first/store/policy.json");
    let second = dir.path().join("second/store/policy.json");
    setup(&first);
    let original = fs::read(&first).unwrap();
    fs::create_dir_all(second.parent().unwrap()).unwrap();
    fs::write(&second, &original).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "relative_intent_cannot_be_retargeted_by_changing_cwd",
        ])
        .env(CHILD, "1")
        .current_dir(dir.path().join("first"))
        .spawn()
        .unwrap();
    let timeout = std::time::Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            panic!("working-directory regression child timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        status.success(),
        "working-directory regression child: {status}"
    );
    assert_eq!(fs::read(&first).unwrap(), original);
    assert_eq!(fs::read(&second).unwrap(), original);
}

#[test]
fn expired_block_preferences_preserve_a_live_pending_introduction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    setup(&path);
    let mut policy = Policy::load(&path).unwrap();
    let mut kit = policy.get(KIT_ID).unwrap().clone();
    kit.admitted = false;
    policy.set(KIT_ID, kit);
    policy.save().unwrap();
    let at = UNIX_EPOCH + Duration::new(1_000, 321);
    assert_eq!(
        introductions::present(&path, at).unwrap().state,
        IntroductionState::Pending
    );
    // Strict v4 fixture with a retained expired deadline. Policy::set would
    // suppress this proposal while setting up the fixture, hiding a regression.
    let mut fixture = document(&path);
    fixture["personas"][ROOK_ID]["block"] =
        serde_json::json!({"until_seconds": 1000, "until_nanos": 320});
    fs::write(&path, serde_json::to_vec(&fixture).unwrap()).unwrap();
    let original_intro = introductions::inspect(&path, at).unwrap();
    assert_eq!(original_intro.state, IntroductionState::Pending);
    assert!(original_intro.intent.is_some());
    let mut view = inspect_contact_controls(&path).unwrap();
    for (control, may_act) in [
        (ContactControl::SetNickname(SyntheticNickname::Rowan), true),
        (ContactControl::SetInterruption(true), true),
        (ContactControl::SetPosting(false), false),
        (ContactControl::SetPosting(true), true),
    ] {
        view = apply_contact_control(&path, &view, control, at).unwrap();
        assert_eq!(
            view.policy().unwrap().block,
            PersonaBlock::Until(at - Duration::from_nanos(1))
        );
        assert_eq!(document(&path)["introduction"], fixture["introduction"]);
        let intro = introductions::inspect(&path, at).unwrap();
        assert_eq!(intro.state, IntroductionState::Pending);
        assert_eq!(intro.intent.is_some(), may_act);
    }
}

#[test]
fn replacing_parent_at_the_same_canonical_path_invalidates_intent() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("store");
    let path = parent.join("policy.json");
    setup(&path);
    let original = fs::read(&path).unwrap();
    let displayed = inspect_contact_controls(&path).unwrap();
    let moved = dir.path().join("moved");
    fs::rename(&parent, &moved).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::write(&path, &original).unwrap();
    let error = apply_contact_control(
        &path,
        &displayed,
        ContactControl::SetPosting(false),
        UNIX_EPOCH,
    )
    .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(moved.join("policy.json")).unwrap(), original);
}
