use carnet_echo::community::{
    actions,
    permissions::{PersonaBlock, PersonaPolicy, Policy},
};
use std::{fs, io, time::UNIX_EPOCH};

#[test]
fn admitted_posting_alone_cannot_create_daily_rituals_thread() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    let target = dir.path().join("thread.json");
    let mut policy = Policy::load(&path).unwrap();
    policy.set(
        "persona:synthetic-01",
        PersonaPolicy {
            nickname: "Rook".into(),
            admitted: true,
            may_post: true,
            may_interrupt: false,
            block: PersonaBlock::None,
        },
    );
    policy.save().unwrap();
    let before = fs::read(&path).unwrap();
    assert_eq!(
        actions::open(&path, &target, UNIX_EPOCH)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(!target.exists());
    assert_eq!(fs::read(path).unwrap(), before);
}

use carnet_echo::community::{
    disclosure::{StubOutcome, StubTrial},
    introductions::{self, IntroductionDecision},
    permissions::SharedInterest,
    queue::{self, ContactRight, SyntheticContact},
    scripted::{self, ScenarioCommand, ScenarioPaths, ScenarioStatus, ScriptedReply},
    thread::SuppliedReply,
    Contact, ContactBlocks,
};

fn setup() -> (tempfile::TempDir, ScenarioPaths) {
    let dir = tempfile::tempdir().unwrap();
    let p = ScenarioPaths {
        policy: dir.path().join("policy.json"),
        thread: dir.path().join("thread.json"),
        scenario: dir.path().join("community-scripted.json"),
    };
    let mut policy = Policy::load(&p.policy).unwrap();
    policy.set(
        "persona:synthetic-01",
        PersonaPolicy {
            nickname: "Rook".into(),
            admitted: true,
            may_post: true,
            may_interrupt: false,
            block: PersonaBlock::None,
        },
    );
    policy.save().unwrap();
    (dir, p)
}
fn approve(p: &ScenarioPaths, enabled: bool) {
    let displayed = actions::inspect_interest(&p.policy).unwrap();
    let saved = actions::set_daily_rituals_approval(&p.policy, &displayed, enabled).unwrap();
    assert_eq!(saved.enabled(), enabled);
}
fn denied<T>(result: io::Result<T>) {
    assert_eq!(
        result.err().unwrap().kind(),
        io::ErrorKind::PermissionDenied
    );
}
fn command(p: &ScenarioPaths, command: ScenarioCommand) -> scripted::ScenarioView {
    let view = scripted::inspect(p, UNIX_EPOCH).unwrap();
    scripted::apply(p, &view.revision, command, UNIX_EPOCH).unwrap()
}

#[test]
fn approval_only_changes_policy_and_restart_reenable_retains_exact_thread_v1() {
    let (dir, p) = setup();
    assert!(!actions::inspect_interest(&p.policy).unwrap().enabled());
    let before: serde_json::Value = serde_json::from_slice(&fs::read(&p.policy).unwrap()).unwrap();
    approve(&p, true);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    let after: serde_json::Value = serde_json::from_slice(&fs::read(&p.policy).unwrap()).unwrap();
    for key in ["personas", "pending", "next_contact_id", "introduction"] {
        assert_eq!(before[key], after[key]);
    }
    let opening = actions::open(&p.policy, &p.thread, UNIX_EPOCH).unwrap();
    assert_eq!(
        opening.opening_text(),
        "I have been thinking about how small daily rituals shape a place."
    );
    actions::reply(&p.policy, &p.thread, SuppliedReply::Disagree, UNIX_EPOCH).unwrap();
    let bytes = fs::read(&p.thread).unwrap();
    approve(&p, false);
    denied(actions::open(&p.policy, &p.thread, UNIX_EPOCH));
    denied(actions::reply(
        &p.policy,
        &p.thread,
        SuppliedReply::Agree,
        UNIX_EPOCH,
    ));
    denied(actions::reset(
        &p.policy,
        &p.thread,
        PersonaBlock::None,
        UNIX_EPOCH,
    ));
    assert_eq!(fs::read(&p.thread).unwrap(), bytes);
    approve(&p, true);
    assert_eq!(
        actions::open(&p.policy, &p.thread, UNIX_EPOCH)
            .unwrap()
            .reply,
        Some(SuppliedReply::Disagree)
    );
    assert_eq!(fs::read(&p.thread).unwrap(), bytes);
}

#[test]
fn stale_explicit_targets_and_deleted_or_corrupt_policy_never_resurrect() {
    let (_dir, p) = setup();
    let off = actions::inspect_interest(&p.policy).unwrap();
    let on = actions::set_daily_rituals_approval(&p.policy, &off, true).unwrap();
    let newer = fs::read(&p.policy).unwrap();
    for target in [false, true] {
        assert_eq!(
            actions::set_daily_rituals_approval(&p.policy, &off, target)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&p.policy).unwrap(), newer);
    }
    fs::remove_file(&p.policy).unwrap();
    assert_eq!(
        actions::set_daily_rituals_approval(&p.policy, &on, true)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(!p.policy.exists());
    fs::write(&p.policy, b"corrupt").unwrap();
    assert_eq!(
        actions::set_daily_rituals_approval(&p.policy, &on, false)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&p.policy).unwrap(), b"corrupt");
    let absent = p.policy.with_file_name("absent").join("policy.json");
    assert!(actions::inspect_interest(&absent).is_err());
    assert!(actions::set_daily_rituals_approval(&absent, &on, true).is_err());
    assert!(!absent.parent().unwrap().exists());
}

#[test]
fn v4_interests_are_required_strict_objects_without_salvage() {
    let (_dir, p) = setup();
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(&p.policy).unwrap()).unwrap();
    value["version"] = 4.into();
    let valid = value.to_string();
    fs::write(&p.policy, &valid).unwrap();
    let mut cases = vec![];
    for interest in [
        serde_json::json!([]),
        serde_json::json!([false]),
        serde_json::json!({}),
        serde_json::json!({"daily_rituals":false,"unknown":true}),
        serde_json::json!({"daily_rituals":null}),
        serde_json::json!({"daily_rituals":0}),
    ] {
        let mut v = value.clone();
        v["shared_interests"] = interest;
        cases.push(v.to_string());
    }
    let mut missing = value.clone();
    missing.as_object_mut().unwrap().remove("shared_interests");
    cases.push(missing.to_string());
    cases.push(valid.replace(
        "\"daily_rituals\":false",
        "\"daily_rituals\":false,\"daily_rituals\":true",
    ));
    cases.push(valid.replace(
        "\"shared_interests\":",
        "\"shared_interests\":{},\"shared_interests\":",
    ));
    let displayed = actions::inspect_interest(&p.policy).unwrap();
    for bytes in cases {
        fs::write(&p.policy, &bytes).unwrap();
        assert_eq!(
            actions::inspect_interest(&p.policy).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            actions::set_daily_rituals_approval(&p.policy, &displayed, true)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&p.policy).unwrap(), bytes.as_bytes());
    }
}

#[test]
fn legacy_policies_load_off_without_rewriting_and_next_save_preserves_all_other_state() {
    for version in [1, 2, 3] {
        let (_dir, p) = setup();
        let mut policy = Policy::load(&p.policy).unwrap();
        let mut rook = policy.get("persona:synthetic-01").unwrap().clone();
        rook.block = PersonaBlock::Until(UNIX_EPOCH + std::time::Duration::new(0, 123));
        policy.set("persona:synthetic-01", rook);
        policy.save().unwrap();
        for _ in 0..3 {
            queue::enqueue(
                &p.policy,
                SyntheticContact::Direct {
                    sender: "persona:synthetic-01".into(),
                },
                ContactRight::Post,
                UNIX_EPOCH + std::time::Duration::from_secs(1),
            )
            .unwrap();
        }
        let intro =
            introductions::present(&p.policy, UNIX_EPOCH + std::time::Duration::from_secs(1))
                .unwrap();
        assert_eq!(intro.state, introductions::IntroductionState::Suppressed);
        // Pre-existing low-level thread is not evidence of owner approval.
        carnet_echo::community::thread::open(&p.thread).unwrap();
        carnet_echo::community::thread::reply(&p.thread, SuppliedReply::Agree).unwrap();
        let thread_bytes = fs::read(&p.thread).unwrap();
        let mut v: serde_json::Value =
            serde_json::from_slice(&fs::read(&p.policy).unwrap()).unwrap();
        v["version"] = version.into();
        v.as_object_mut().unwrap().remove("shared_interests");
        if version < 3 {
            v.as_object_mut().unwrap().remove("introduction");
        }
        if version == 1 {
            v.as_object_mut().unwrap().remove("pending");
            v.as_object_mut().unwrap().remove("next_contact_id");
        }
        if let Some(items) = v
            .get_mut("pending")
            .and_then(serde_json::Value::as_array_mut)
        {
            for item in items {
                item.as_object_mut().unwrap().remove("purpose");
            }
        }
        let bytes = serde_json::to_vec_pretty(&v).unwrap();
        fs::write(&p.policy, &bytes).unwrap();
        assert!(!actions::inspect_interest(&p.policy).unwrap().enabled());
        denied(actions::open(
            &p.policy,
            &p.thread,
            UNIX_EPOCH + std::time::Duration::from_secs(1),
        ));
        assert_eq!(fs::read(&p.policy).unwrap(), bytes);
        let mut loaded = Policy::load(&p.policy).unwrap();
        loaded.save().unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&p.policy).unwrap()).unwrap();
        assert_eq!(saved["version"], 5);
        assert_eq!(
            saved["shared_interests"],
            serde_json::json!({"daily_rituals":false})
        );
        if let Some(items) = v
            .get_mut("pending")
            .and_then(serde_json::Value::as_array_mut)
        {
            for item in items {
                item["purpose"] = "generic".into();
            }
        }
        for key in ["personas", "pending", "next_contact_id", "introduction"] {
            if let Some(old) = v.get(key) {
                assert_eq!(&saved[key], old);
            }
        }
        assert_eq!(fs::read(&p.thread).unwrap(), thread_bytes);
    }
}

#[test]
fn interest_only_revocation_denies_confirmed_disclosure_without_changing_content() {
    let (_dir, p) = setup();
    approve(&p, true);
    actions::open(&p.policy, &p.thread, UNIX_EPOCH).unwrap();
    let thread_bytes = fs::read(&p.thread).unwrap();
    assert!(!p.scenario.exists());
    let mut recorder = StubTrial::new(p.clone(), StubOutcome::Success);
    let review = recorder.review().unwrap();
    let confirmed = recorder.confirm(review).unwrap();
    approve(&p, false);
    denied(recorder.send_once(confirmed));
    assert!(recorder.snapshot().is_empty());
    assert_eq!(fs::read(&p.thread).unwrap(), thread_bytes);
    assert!(!p.scenario.exists());
    approve(&p, true);
    denied(recorder.review());
    assert!(recorder.snapshot().is_empty());
}

#[test]
fn revocation_gates_scenario_restart_and_disclosure_before_recording_but_not_safety() {
    let (_dir, p) = setup();
    approve(&p, true);
    actions::open(&p.policy, &p.thread, UNIX_EPOCH).unwrap();
    let mut recorder = StubTrial::new(p.clone(), StubOutcome::Success);
    let review = recorder.review().unwrap();
    let confirmed = recorder.confirm(review).unwrap();
    let pending = command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    approve(&p, false);
    let sidecar = fs::read(&p.scenario).unwrap();
    let thread_bytes = fs::read(&p.thread).unwrap();
    denied(actions::reset(
        &p.policy,
        &p.thread,
        PersonaBlock::None,
        UNIX_EPOCH,
    ));
    assert_eq!(fs::read(&p.scenario).unwrap(), sidecar);
    assert_eq!(fs::read(&p.thread).unwrap(), thread_bytes);
    denied(recorder.send_once(confirmed));
    assert!(recorder.snapshot().is_empty());
    let mut new_recorder = StubTrial::new(p.clone(), StubOutcome::Success);
    denied(new_recorder.review());
    let suppressed = scripted::apply(
        &p,
        &pending.revision,
        ScenarioCommand::ShowPending,
        UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(suppressed.status, ScenarioStatus::Suppressed);
    assert!(suppressed.persona_text.is_none());
    let sidecar = fs::read(&p.scenario).unwrap();
    denied(scripted::restart_trial(
        &p,
        &suppressed.revision,
        UNIX_EPOCH,
    ));
    assert_eq!(fs::read(&p.scenario).unwrap(), sidecar);
    assert_eq!(
        command(&p, ScenarioCommand::Stop).status,
        ScenarioStatus::Stopped
    );
    assert_eq!(
        command(&p, ScenarioCommand::ImmediateDangerFixture).status,
        ScenarioStatus::DangerHelp
    );
    approve(&p, true);
    let danger = scripted::inspect(&p, UNIX_EPOCH).unwrap();
    assert_eq!(
        scripted::restart_trial(&p, &danger.revision, UNIX_EPOCH)
            .unwrap()
            .status,
        ScenarioStatus::Idle
    );
    let displayed = command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    let shown = scripted::apply(
        &p,
        &displayed.revision,
        ScenarioCommand::ShowPending,
        UNIX_EPOCH,
    )
    .unwrap();
    assert!(shown.persona_text.is_some());
    approve(&p, false);
    assert!(scripted::inspect(&p, UNIX_EPOCH)
        .unwrap()
        .persona_text
        .is_none());
}

#[test]
fn topic_approval_does_not_redefine_rights_queue_or_introductions() {
    let (_dir, p) = setup();
    let policy = Policy::load(&p.policy).unwrap();
    let blocks = ContactBlocks::default();
    assert!(policy.allows_post("persona:synthetic-01", UNIX_EPOCH, &blocks));
    assert!(policy.allows_contact(
        Contact::Direct {
            sender: "persona:synthetic-01"
        },
        UNIX_EPOCH,
        &blocks
    ));
    assert!(!policy.allows_interruption("persona:synthetic-01", UNIX_EPOCH, &blocks));
    assert!(!policy.allows_daily_rituals_thread(UNIX_EPOCH, &blocks));
    queue::enqueue(
        &p.policy,
        SyntheticContact::Direct {
            sender: "persona:synthetic-01".into(),
        },
        ContactRight::Post,
        UNIX_EPOCH,
    )
    .unwrap();
    let intro = introductions::present(&p.policy, UNIX_EPOCH).unwrap();
    introductions::decide(
        &p.policy,
        &intro.intent.unwrap(),
        IntroductionDecision::Accept,
        UNIX_EPOCH,
    )
    .unwrap();
    assert!(!actions::inspect_interest(&p.policy).unwrap().enabled());
    assert_eq!(queue::drain(&p.policy, UNIX_EPOCH).unwrap().len(), 1);
    approve(&p, true);
    let mut policy = Policy::load(&p.policy).unwrap();
    let mut rook = policy.get("persona:synthetic-01").unwrap().clone();
    rook.may_post = false;
    policy.set("persona:synthetic-01", rook);
    policy.save().unwrap();
    assert!(policy.interest_enabled(SharedInterest::DailyRituals));
    denied(actions::open(&p.policy, &p.thread, UNIX_EPOCH));
}

#[test]
fn missing_policy_selection_is_read_only_and_enabling_does_not_grant_admission() {
    let dir = tempfile::tempdir().unwrap();
    let policy = dir.path().join("policy.json");
    let thread = dir.path().join("thread.json");
    let displayed = actions::inspect_interest(&policy).unwrap();
    assert!(!displayed.enabled());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    let on = actions::set_daily_rituals_approval(&policy, &displayed, true).unwrap();
    assert!(on.enabled());
    let loaded = Policy::load(&policy).unwrap();
    assert!(loaded.get("persona:synthetic-01").is_none());
    assert!(!loaded.allows_daily_rituals_thread(UNIX_EPOCH, &ContactBlocks::default()));
    denied(actions::open(&policy, &thread, UNIX_EPOCH));
    assert!(!thread.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn interest_restart_child() {
    let Ok(phase) = std::env::var("CARNET_INTEREST_PHASE") else {
        return;
    };
    let root = std::path::PathBuf::from(std::env::var_os("CARNET_INTEREST_ROOT").unwrap());
    let p = ScenarioPaths {
        policy: root.join("policy.json"),
        thread: root.join("thread.json"),
        scenario: root.join("community-scripted.json"),
    };
    match phase.as_str() {
        "disable" => {
            assert_eq!(
                actions::open(&p.policy, &p.thread, UNIX_EPOCH)
                    .unwrap()
                    .reply,
                Some(SuppliedReply::Disagree)
            );
            approve(&p, false);
        }
        "hidden" => {
            assert!(!actions::inspect_interest(&p.policy).unwrap().enabled());
            denied(actions::open(&p.policy, &p.thread, UNIX_EPOCH));
            approve(&p, true);
        }
        "restored" => {
            assert!(actions::inspect_interest(&p.policy).unwrap().enabled());
            assert_eq!(
                actions::open(&p.policy, &p.thread, UNIX_EPOCH)
                    .unwrap()
                    .reply,
                Some(SuppliedReply::Disagree)
            );
        }
        _ => panic!("unknown child phase"),
    }
}

#[test]
fn approval_reply_disable_and_reenable_survive_fresh_processes() {
    let (dir, p) = setup();
    approve(&p, true);
    // Repeating an explicit target is not a toggle.
    approve(&p, true);
    actions::open(&p.policy, &p.thread, UNIX_EPOCH).unwrap();
    actions::reply(&p.policy, &p.thread, SuppliedReply::Disagree, UNIX_EPOCH).unwrap();
    let thread_bytes = fs::read(&p.thread).unwrap();
    for phase in ["disable", "hidden", "restored"] {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "interest_restart_child", "--nocapture"])
            .env("CARNET_INTEREST_PHASE", phase)
            .env("CARNET_INTEREST_ROOT", dir.path())
            .stdin(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("interest child timed out");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(fs::read(&p.thread).unwrap(), thread_bytes);
    }
}
