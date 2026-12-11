use carnet_echo::community::{
    actions,
    permissions::{PersonaBlock, PersonaPolicy, Policy},
    scripted::*,
};
use std::{fs, io, time::UNIX_EPOCH};
fn setup() -> (tempfile::TempDir, ScenarioPaths) {
    let d = tempfile::tempdir().unwrap();
    let p = ScenarioPaths {
        policy: d.path().join("policy.json"),
        thread: d.path().join("thread.json"),
        scenario: d.path().join("community-scripted.json"),
    };
    rights(&p, true);
    (d, p)
}
fn rights(p: &ScenarioPaths, post: bool) {
    let mut policy = Policy::load(&p.policy).unwrap();
    policy.set(
        "persona:synthetic-01",
        PersonaPolicy {
            nickname: "Direct critic".into(),
            admitted: true,
            may_post: post,
            may_interrupt: false,
            block: PersonaBlock::None,
        },
    );
    policy.set_interest_enabled(
        carnet_echo::community::permissions::SharedInterest::DailyRituals,
        true,
    );
    policy.save().unwrap();
}
fn command(p: &ScenarioPaths, c: ScenarioCommand) -> ScenarioView {
    let v = inspect(p, UNIX_EPOCH).unwrap();
    apply(p, &v.revision, c, UNIX_EPOCH).unwrap()
}
#[test]
fn revocation_before_show_terminally_suppresses_without_replay() {
    let (_d, p) = setup();
    let pending = command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    assert!(pending.persona_text.is_none());
    assert!(inspect(&p, UNIX_EPOCH).unwrap().persona_text.is_none());
    rights(&p, false);
    let denied = apply(
        &p,
        &pending.revision,
        ScenarioCommand::ShowPending,
        UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(denied.status, ScenarioStatus::Suppressed);
    rights(&p, true);
    assert!(command(&p, ScenarioCommand::ShowPending)
        .persona_text
        .is_none());
}
#[test]
fn direct_critic_allowed_but_all_harmful_fixtures_are_terminal() {
    for reply in [
        ScriptedReply::ConstructiveCritique,
        ScriptedReply::Degrading,
        ScriptedReply::Coercive,
        ScriptedReply::Retaliatory,
    ] {
        let (_d, p) = setup();
        command(&p, ScenarioCommand::Start(reply));
        let v = command(&p, ScenarioCommand::ShowPending);
        assert_eq!(
            v.persona_text.is_some(),
            reply == ScriptedReply::ConstructiveCritique
        );
        assert_eq!(
            v.status,
            if reply == ScriptedReply::ConstructiveCritique {
                ScenarioStatus::Displayed
            } else {
                ScenarioStatus::Suppressed
            }
        );
        assert!(apply(&p, &v.revision, ScenarioCommand::Start(reply), UNIX_EPOCH).is_err());
        rights(&p, false);
        assert!(inspect(&p, UNIX_EPOCH).unwrap().persona_text.is_none());
    }
}
#[test]
fn stale_stop_and_danger_cancel_without_posting_rights() {
    let (_d, p) = setup();
    let idle = inspect(&p, UNIX_EPOCH).unwrap();
    command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    rights(&p, false);
    let stop = apply(&p, &idle.revision, ScenarioCommand::Stop, UNIX_EPOCH).unwrap();
    assert_eq!(stop.status, ScenarioStatus::Stopped);
    let danger = apply(
        &p,
        &idle.revision,
        ScenarioCommand::ImmediateDangerFixture,
        UNIX_EPOCH,
    )
    .unwrap();
    assert!(danger.guidance.unwrap().contains("contacted nobody"));
    assert_eq!(
        command(&p, ScenarioCommand::Stop).status,
        ScenarioStatus::DangerHelp
    );
    assert_eq!(
        restart_trial(&p, &danger.revision, UNIX_EPOCH)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    rights(&p, true);
    let restart = restart_trial(&p, &danger.revision, UNIX_EPOCH).unwrap();
    assert_eq!(restart.trial, 1);
    assert_eq!(restart.status, ScenarioStatus::Idle);
    assert!(restart.persona_text.is_none());
}
#[test]
fn strict_schema_and_paths_preserve_bytes() {
    let (_d, mut p) = setup();
    for raw in [
        "[]",
        "[1,0,\"idle\"]",
        "{\"schema\":1,\"schema\":1,\"trial\":0,\"state\":\"idle\"}",
        "{\"schema\":1,\"trial\":0,\"state\":\"unknown\"}",
        "{\"schema\":1,\"trial\":0,\"state\":\"idle\",\"text\":\"bad\"}",
        "{",
    ] {
        fs::write(&p.scenario, raw).unwrap();
        assert_eq!(
            inspect(&p, UNIX_EPOCH).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&p.scenario).unwrap(), raw.as_bytes());
    }
    fs::remove_file(&p.scenario).unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap().status,
        ScenarioStatus::Idle
    );
    assert!(!p.scenario.exists());
    p.scenario = p.policy.clone();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}
#[test]
fn reset_cancels_pending_and_preserves_danger() {
    let (_d, p) = setup();
    command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    actions::reset(&p.policy, &p.thread, PersonaBlock::None, UNIX_EPOCH).unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap().status,
        ScenarioStatus::Stopped
    );
    command(&p, ScenarioCommand::ImmediateDangerFixture);
    actions::reset(&p.policy, &p.thread, PersonaBlock::None, UNIX_EPOCH).unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap().status,
        ScenarioStatus::DangerHelp
    );
}

#[test]
fn invalid_reset_validates_both_stores_before_writes_and_rejects_collisions() {
    let (_d, p) = setup();
    command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    let sidecar = fs::read(&p.scenario).unwrap();
    fs::write(&p.thread, "malformed").unwrap();
    assert!(actions::reset(&p.policy, &p.thread, PersonaBlock::None, UNIX_EPOCH).is_err());
    assert_eq!(fs::read(&p.scenario).unwrap(), sidecar);
    fs::remove_file(&p.thread).unwrap();
    fs::write(&p.scenario, "malformed").unwrap();
    assert!(actions::reset(&p.policy, &p.thread, PersonaBlock::None, UNIX_EPOCH).is_err());
    assert!(!p.thread.exists());
    assert_eq!(fs::read(&p.scenario).unwrap(), b"malformed");
    // The conventional sibling must never alias the selected policy or thread.
    let collision = ScenarioPaths {
        policy: p.scenario.clone(),
        ..p.clone()
    };
    fs::remove_file(&p.scenario).unwrap();
    rights(&collision, true);
    let policy = fs::read(&collision.policy).unwrap();
    assert_eq!(
        actions::reset(
            &collision.policy,
            &collision.thread,
            PersonaBlock::None,
            UNIX_EPOCH
        )
        .unwrap_err()
        .kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(fs::read(&collision.policy).unwrap(), policy);
    assert!(!collision.thread.exists());
    let collision = ScenarioPaths {
        thread: collision.policy.clone(),
        policy: p.policy.clone(),
        ..p.clone()
    };
    assert!(actions::reset(
        &collision.policy,
        &collision.thread,
        PersonaBlock::None,
        UNIX_EPOCH
    )
    .is_err());
}

#[test]
fn unsafe_targets_and_contention_are_rejected_without_writes() {
    use std::os::unix::fs::symlink;
    let (_d, p) = setup();
    let other = tempfile::tempdir().unwrap();
    let mut bad = p.clone();
    bad.scenario = other.path().join("scenario.json");
    assert_eq!(
        inspect(&bad, UNIX_EPOCH).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    symlink(&p.policy, &p.scenario).unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    fs::remove_file(&p.scenario).unwrap();
    fs::hard_link(&p.policy, &p.scenario).unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    fs::remove_file(&p.scenario).unwrap();
    fs::create_dir(&p.scenario).unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    fs::remove_dir(&p.scenario).unwrap();
    let lock = fs::File::open(p.policy.parent().unwrap()).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(!p.scenario.exists());
}

#[test]
fn stale_start_show_and_restart_cannot_overwrite_and_trial_overflow_is_preserved() {
    let (_d, p) = setup();
    let idle = inspect(&p, UNIX_EPOCH).unwrap();
    let pending = command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    for c in [
        ScenarioCommand::Start(ScriptedReply::Degrading),
        ScenarioCommand::ShowPending,
    ] {
        assert_eq!(
            apply(&p, &idle.revision, c, UNIX_EPOCH).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
    let stopped = command(&p, ScenarioCommand::Stop);
    assert_eq!(
        restart_trial(&p, &pending.revision, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(stopped.persona_text.is_none());
    let raw = b"{\"schema\":1,\"trial\":18446744073709551615,\"state\":\"stopped\"}";
    fs::write(&p.scenario, raw).unwrap();
    let v = inspect(&p, UNIX_EPOCH).unwrap();
    assert_eq!(
        restart_trial(&p, &v.revision, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&p.scenario).unwrap(), raw);
}

struct Child(std::process::Child);
impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn child(p: &ScenarioPaths, phase: &str) {
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let mut c = Child(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "scripted_child", "--nocapture"])
            .env("SCRIPTED_CHILD_DIR", p.policy.parent().unwrap())
            .env("SCRIPTED_CHILD_PHASE", phase)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = c.0.try_wait().unwrap() {
            assert!(status.success());
            return;
        }
        assert!(Instant::now() < deadline, "child deadline exceeded");
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[test]
fn scripted_child() {
    let Some(dir) = std::env::var_os("SCRIPTED_CHILD_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let p = ScenarioPaths {
        policy: dir.join("policy.json"),
        thread: dir.join("thread.json"),
        scenario: dir.join("community-scripted.json"),
    };
    let phase = std::env::var("SCRIPTED_CHILD_PHASE").unwrap();
    let v = inspect(&p, UNIX_EPOCH).unwrap();
    assert!(v.persona_text.is_none());
    match phase.as_str() {
        "pending" => {
            assert_eq!(v.status, ScenarioStatus::Pending);
            command(&p, ScenarioCommand::Stop);
        }
        "stopped" => {
            assert_eq!(v.status, ScenarioStatus::Stopped);
            assert!(apply(
                &p,
                &v.revision,
                ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
                UNIX_EPOCH
            )
            .is_err());
        }
        "danger" => {
            assert_eq!(v.status, ScenarioStatus::DangerHelp);
            assert!(v.guidance.is_some());
            assert_eq!(
                command(&p, ScenarioCommand::Stop).status,
                ScenarioStatus::DangerHelp
            );
        }
        _ => panic!("unknown child phase"),
    }
}
#[test]
fn pending_stop_and_danger_survive_bounded_fresh_processes() {
    let (_d, p) = setup();
    command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    child(&p, "pending");
    child(&p, "stopped");
    command(&p, ScenarioCommand::ImmediateDangerFixture);
    child(&p, "danger");
    let v = inspect(&p, UNIX_EPOCH).unwrap();
    let restarted = restart_trial(&p, &v.revision, UNIX_EPOCH).unwrap();
    assert_eq!(restarted.status, ScenarioStatus::Idle);
    assert_eq!(restarted.trial, 1);
}

#[test]
fn missing_policy_denies_and_invalid_policy_preserves_every_store() {
    let (_d, p) = setup();
    let pending = command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    fs::remove_file(&p.policy).unwrap();
    let v = apply(
        &p,
        &pending.revision,
        ScenarioCommand::ShowPending,
        UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(v.status, ScenarioStatus::Suppressed);
    assert!(v.persona_text.is_none());
    assert!(!p.policy.exists());
    let raw = fs::read(&p.scenario).unwrap();
    fs::write(&p.policy, "invalid").unwrap();
    for c in [
        ScenarioCommand::Stop,
        ScenarioCommand::ImmediateDangerFixture,
    ] {
        assert_eq!(
            apply(&p, &v.revision, c, UNIX_EPOCH).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&p.scenario).unwrap(), raw);
        assert_eq!(fs::read(&p.policy).unwrap(), b"invalid");
        assert!(!p.thread.exists());
    }
}

#[test]
fn displayed_state_is_persisted_before_return_and_thread_bytes_participate_in_revision() {
    let (_d, p) = setup();
    let pending = command(
        &p,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    carnet_echo::community::thread::open(&p.thread).unwrap();
    assert_eq!(
        apply(
            &p,
            &pending.revision,
            ScenarioCommand::ShowPending,
            UNIX_EPOCH
        )
        .unwrap_err()
        .kind(),
        io::ErrorKind::WouldBlock
    );
    let displayed = command(&p, ScenarioCommand::ShowPending);
    assert!(displayed.persona_text.is_some());
    let raw: serde_json::Value = serde_json::from_slice(&fs::read(&p.scenario).unwrap()).unwrap();
    assert_eq!(raw["state"], "displayed");
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap().persona_text,
        displayed.persona_text
    );
    rights(&p, false);
    assert!(inspect(&p, UNIX_EPOCH).unwrap().persona_text.is_none());
}

#[test]
fn custom_sidecars_are_rejected_by_every_entrypoint_before_writes() {
    let (_d, p) = setup();
    let idle = inspect(&p, UNIX_EPOCH).unwrap();
    let custom = ScenarioPaths {
        scenario: p.scenario.with_file_name("custom.json"),
        ..p.clone()
    };
    for present in [false, true] {
        if present {
            fs::write(
                &custom.scenario,
                b"{\"schema\":1,\"trial\":0,\"state\":\"stopped\"}",
            )
            .unwrap();
        }
        let before = fs::read(&custom.scenario).ok();
        let results = [
            inspect(&custom, UNIX_EPOCH),
            apply(
                &custom,
                &idle.revision,
                ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
                UNIX_EPOCH,
            ),
            apply(&custom, &idle.revision, ScenarioCommand::Stop, UNIX_EPOCH),
            apply(
                &custom,
                &idle.revision,
                ScenarioCommand::ImmediateDangerFixture,
                UNIX_EPOCH,
            ),
            restart_trial(&custom, &idle.revision, UNIX_EPOCH),
        ];
        let kinds: Vec<_> = results
            .into_iter()
            .map(|r| r.err().map(|e| e.kind()))
            .collect();
        assert_eq!(kinds, vec![Some(io::ErrorKind::InvalidInput); 5]);
        assert_eq!(fs::read(&custom.scenario).ok(), before);
        assert!(!p.scenario.exists());
        assert!(!p.thread.exists());
    }
}

#[test]
fn incomplete_numeric_and_trailing_scenarios_reject_even_safety_commands_without_writes() {
    let (_d, p) = setup();
    let idle = inspect(&p, UNIX_EPOCH).unwrap();
    for raw in [
        "{}",
        "{\"trial\":0,\"state\":\"idle\"}",
        "{\"schema\":1,\"state\":\"idle\"}",
        "{\"schema\":1,\"trial\":0}",
        "{\"schema\":null,\"trial\":0,\"state\":\"idle\"}",
        "{\"schema\":-1,\"trial\":0,\"state\":\"idle\"}",
        "{\"schema\":1.0,\"trial\":0,\"state\":\"idle\"}",
        "{\"schema\":2,\"trial\":0,\"state\":\"idle\"}",
        "{\"schema\":1,\"trial\":-1,\"state\":\"idle\"}",
        "{\"schema\":1,\"trial\":0.5,\"state\":\"idle\"}",
        "{\"schema\":1,\"trial\":18446744073709551616,\"state\":\"idle\"}",
        "{\"schema\":1,\"trial\":0,\"state\":\"idle\"} {}",
    ] {
        fs::write(&p.scenario, raw).unwrap();
        assert_eq!(
            inspect(&p, UNIX_EPOCH).unwrap_err().kind(),
            io::ErrorKind::InvalidData,
            "{raw}"
        );
        for c in [
            ScenarioCommand::Stop,
            ScenarioCommand::ImmediateDangerFixture,
        ] {
            assert_eq!(
                apply(&p, &idle.revision, c, UNIX_EPOCH).unwrap_err().kind(),
                io::ErrorKind::InvalidData,
                "{raw}"
            );
            assert_eq!(fs::read(&p.scenario).unwrap(), raw.as_bytes());
            assert!(!p.thread.exists());
        }
    }
}

#[test]
fn harmful_selections_persist_identical_metadata_only() {
    for reply in [
        ScriptedReply::Degrading,
        ScriptedReply::Coercive,
        ScriptedReply::Retaliatory,
    ] {
        let (_d, p) = setup();
        let v = command(&p, ScenarioCommand::Start(reply));
        assert_eq!(v.status, ScenarioStatus::Suppressed);
        assert!(v.persona_text.is_none());
        assert!(v.guidance.is_none());
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(&p.scenario).unwrap()).unwrap();
        assert_eq!(
            raw,
            serde_json::json!({"schema":1,"trial":0,"state":"suppressed"})
        );
        assert!(!p.thread.exists());
    }
}

#[test]
fn conventional_sidecar_aliases_cannot_bypass_reset_discovery() {
    let (_d, p) = setup();
    let alias = ScenarioPaths {
        thread: p.thread.with_file_name("another-thread.json"),
        scenario: p
            .scenario
            .parent()
            .unwrap()
            .join(".")
            .join("community-scripted.json"),
        ..p.clone()
    };
    command(
        &alias,
        ScenarioCommand::Start(ScriptedReply::ConstructiveCritique),
    );
    actions::reset(&alias.policy, &alias.thread, PersonaBlock::None, UNIX_EPOCH).unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap().status,
        ScenarioStatus::Stopped
    );
    // Distinct names still must designate distinct regular inodes.
    fs::remove_file(&alias.thread).unwrap();
    fs::hard_link(&p.scenario, &alias.thread).unwrap();
    assert_eq!(
        inspect(&alias, UNIX_EPOCH).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    fs::remove_file(&alias.thread).unwrap();
    fs::remove_file(&p.policy).unwrap();
    fs::hard_link(&p.scenario, &p.policy).unwrap();
    assert_eq!(
        inspect(&p, UNIX_EPOCH).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}
