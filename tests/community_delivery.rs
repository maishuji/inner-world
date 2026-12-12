use carnet_echo::community::{permissions::Policy, thread};
use std::fs;

#[test]
fn v5_policy_reads_without_rewriting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DAILY_RITUALS_POLICY_BASENAME);
    let mut policy = Policy::load(&path).unwrap();
    policy.save().unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    value["version"] = 5.into();
    let bytes = value.to_string();
    fs::write(&path, &bytes).unwrap();
    assert!(Policy::load(&path).is_ok(), "valid v5 policy should load");
    assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
}

#[test]
fn v2_thread_reads_without_rewriting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("community-demo-thread.json");
    let original = thread::open(&path).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    value["schema"] = 2.into();
    value["follow_up"] = serde_json::json!({"queue_id": 0, "route": "direct_rook"});
    let bytes = value.to_string();
    fs::write(&path, &bytes).unwrap();
    let reopened = thread::open(&path).unwrap();
    assert_eq!(reopened.opening_turn_id, original.opening_turn_id);
    assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
}

use carnet_echo::community::{
    actions::{
        self, deliver_daily_rituals_post, enqueue_daily_rituals_post, inspect_daily_rituals_post,
        DailyRitualsDeliveryOutcome as Outcome, DAILY_RITUALS_POLICY_BASENAME,
        DAILY_RITUALS_THREAD_BASENAME,
    },
    permissions::{PersonaBlock, PersonaPolicy, SharedInterest},
    queue::{self, ContactRight, SyntheticContact},
    scripted::{self, ScenarioCommand, ScenarioPaths},
    thread::SuppliedReply,
};
use std::{
    io::ErrorKind,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

const ROOK: &str = "persona:synthetic-01";

fn setup() -> (tempfile::TempDir, ScenarioPaths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ScenarioPaths {
        policy: dir.path().join(DAILY_RITUALS_POLICY_BASENAME),
        thread: dir.path().join(DAILY_RITUALS_THREAD_BASENAME),
        scenario: dir.path().join("community-scripted.json"),
    };
    let mut policy = Policy::load(&paths.policy).unwrap();
    for id in [ROOK, "other"] {
        policy.set(
            id,
            PersonaPolicy {
                nickname: "Synthetic".into(),
                admitted: true,
                may_post: true,
                may_interrupt: true,
                block: PersonaBlock::None,
            },
        );
    }
    policy.set_interest_enabled(SharedInterest::DailyRituals, true);
    policy.save().unwrap();
    (dir, paths)
}

fn direct() -> SyntheticContact {
    SyntheticContact::Direct {
        sender: ROOK.into(),
    }
}

fn enqueue(p: &ScenarioPaths) -> u64 {
    enqueue_daily_rituals_post(&p.policy, &p.thread, UNIX_EPOCH).unwrap()
}

fn deliver(p: &ScenarioPaths, id: u64) -> Outcome {
    deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH).unwrap()
}

fn json(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn exact_id_upgrades_existing_reply_and_leaves_generic_ledger_alone() {
    let (_dir, p) = setup();
    let old_policy = fs::read(&p.policy).unwrap();
    assert_eq!(
        enqueue_daily_rituals_post(&p.policy, &p.thread, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert!(!p.thread.exists());
    assert_eq!(fs::read(&p.policy).unwrap(), old_policy);
    actions::open(&p.policy, &p.thread, UNIX_EPOCH).unwrap();
    let original =
        actions::reply(&p.policy, &p.thread, SuppliedReply::Disagree, UNIX_EPOCH).unwrap();
    let old_thread = fs::read(&p.thread).unwrap();
    let mut generic = Vec::new();
    for (contact, right) in [
        (direct(), ContactRight::Post),
        (direct(), ContactRight::Interrupt),
        (
            SyntheticContact::Introduction {
                introducer: ROOK.into(),
                subject: "other".into(),
            },
            ContactRight::Post,
        ),
    ] {
        generic.push(queue::enqueue(&p.policy, contact, right, UNIX_EPOCH).unwrap());
    }
    let id = enqueue(&p);
    assert_eq!(id, 3);
    let before = fs::read(&p.policy).unwrap();
    assert_eq!(inspect_daily_rituals_post(&p.policy).unwrap(), Some(id));
    assert!(matches!(deliver(&p, generic[0]), Outcome::NotPending));
    assert_eq!(
        enqueue_daily_rituals_post(&p.policy, &p.thread, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&p.policy).unwrap(), before);
    assert_eq!(fs::read(&p.thread).unwrap(), old_thread);
    let Outcome::Delivered(delivered) = deliver(&p, id) else {
        panic!("expected delivery")
    };
    assert_eq!(delivered.persona_id, original.persona_id);
    assert_eq!(delivered.thread_id, original.thread_id);
    assert_eq!(delivered.opening_turn_id, original.opening_turn_id);
    assert_eq!(delivered.reply_turn_id, original.reply_turn_id);
    assert_eq!(delivered.reply, original.reply);
    let post = delivered.follow_up().unwrap();
    assert_eq!(post.queue_id(), id);
    assert_eq!(post.author_id(), ROOK);
    assert!(!post.text().is_empty());
    let persisted = json(&p.thread);
    assert_eq!(persisted["schema"], 2);
    assert_eq!(
        persisted["follow_up"],
        serde_json::json!({"queue_id":id,"route":"direct_rook"})
    );
    assert_eq!(thread::open(&p.thread).unwrap(), delivered);
    assert!(matches!(deliver(&p, id), Outcome::NotPending));
    assert_eq!(inspect_daily_rituals_post(&p.policy).unwrap(), None);
    assert_eq!(
        queue::drain(&p.policy, UNIX_EPOCH)
            .unwrap()
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        generic
    );
    assert_eq!(json(&p.thread), persisted);
    assert_eq!(
        enqueue_daily_rituals_post(&p.policy, &p.thread, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert!(
        actions::reset(&p.policy, &p.thread, PersonaBlock::None, UNIX_EPOCH)
            .unwrap()
            .follow_up()
            .is_none()
    );
}

#[test]
fn generic_drain_and_preference_edits_preserve_marked_item_at_expiry() {
    use actions::{
        apply_contact_control, inspect_contact_controls, ContactControl, SyntheticNickname,
    };
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let stale = enqueue(&p);
    let deadline = UNIX_EPOCH + Duration::new(1, 123);
    let mut policy = Policy::load(&p.policy).unwrap();
    let mut rook = policy.get(ROOK).unwrap().clone();
    rook.block = PersonaBlock::Until(deadline);
    policy.set(ROOK, rook);
    policy.save().unwrap();
    let before = fs::read(&p.policy).unwrap();
    let thread_before = fs::read(&p.thread).unwrap();
    assert_eq!(
        enqueue_daily_rituals_post(&p.policy, &p.thread, deadline - Duration::from_nanos(1))
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(fs::read(&p.policy).unwrap(), before);
    assert!(matches!(
        deliver_daily_rituals_post(&p.policy, &p.thread, stale, deadline).unwrap(),
        Outcome::NotPending
    ));
    let id = enqueue_daily_rituals_post(&p.policy, &p.thread, deadline).unwrap();
    assert!(id > stale);
    let pending = json(&p.policy)["pending"].clone();
    assert!(queue::drain(&p.policy, UNIX_EPOCH).unwrap().is_empty());
    let displayed = inspect_contact_controls(&p.policy).unwrap();
    apply_contact_control(
        &p.policy,
        &displayed,
        ContactControl::SetNickname(SyntheticNickname::Rowan),
        deadline,
    )
    .unwrap();
    assert_eq!(json(&p.policy)["pending"], pending);
    assert_eq!(fs::read(&p.thread).unwrap(), thread_before);
    assert!(matches!(
        deliver_daily_rituals_post(&p.policy, &p.thread, id, deadline).unwrap(),
        Outcome::Delivered(_)
    ));
    let replied = actions::reply(&p.policy, &p.thread, SuppliedReply::Agree, deadline).unwrap();
    assert_eq!(replied.follow_up().unwrap().queue_id(), id);
}

#[test]
fn revocations_consume_without_appending() {
    for mode in ["interest", "posting", "admission"] {
        let (_dir, p) = setup();
        thread::open(&p.thread).unwrap();
        let original = fs::read(&p.thread).unwrap();
        let id = enqueue(&p);
        let mut policy = Policy::load(&p.policy).unwrap();
        if mode == "interest" {
            policy.set_interest_enabled(SharedInterest::DailyRituals, false);
        } else {
            let mut rook = policy.get(ROOK).unwrap().clone();
            rook.may_post = mode != "posting";
            rook.admitted = mode != "admission";
            policy.set(ROOK, rook);
        }
        policy.save().unwrap();
        assert_eq!(inspect_daily_rituals_post(&p.policy).unwrap(), Some(id));
        assert!(matches!(deliver(&p, id), Outcome::Suppressed), "{mode}");
        assert!(matches!(deliver(&p, id), Outcome::NotPending));
        assert_eq!(fs::read(&p.thread).unwrap(), original);
    }
}

#[test]
fn reset_and_transient_block_never_replay_old_ids() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let id = enqueue(&p);
    let generic = queue::enqueue(&p.policy, direct(), ContactRight::Post, UNIX_EPOCH).unwrap();
    actions::reset(&p.policy, &p.thread, PersonaBlock::None, UNIX_EPOCH).unwrap();
    assert!(matches!(deliver(&p, id), Outcome::NotPending));
    assert_eq!(queue::drain(&p.policy, UNIX_EPOCH).unwrap()[0].id, generic);
    let id = enqueue(&p);
    let mut policy = Policy::load(&p.policy).unwrap();
    let rook = policy.get(ROOK).unwrap().clone();
    policy.set(
        ROOK,
        PersonaPolicy {
            block: PersonaBlock::Indefinitely,
            ..rook.clone()
        },
    );
    policy.set(ROOK, rook);
    policy.save().unwrap();
    assert!(matches!(deliver(&p, id), Outcome::NotPending));
    assert!(enqueue(&p) > id);
}

#[test]
fn v4_generic_ledger_and_consent_migrate_without_promoting_posts() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let id = queue::enqueue(&p.policy, direct(), ContactRight::Post, UNIX_EPOCH).unwrap();
    let mut v = json(&p.policy);
    v["version"] = 4.into();
    v["pending"][0].as_object_mut().unwrap().remove("purpose");
    let old = v.to_string();
    fs::write(&p.policy, &old).unwrap();
    assert!(actions::inspect_interest(&p.policy).unwrap().enabled());
    assert!(matches!(deliver(&p, id), Outcome::NotPending));
    assert_eq!(fs::read(&p.policy).unwrap(), old.as_bytes());
    let next = enqueue(&p);
    assert_eq!(next, id + 1);
    let saved = json(&p.policy);
    assert_eq!(saved["version"], 5);
    assert_eq!(saved["pending"][0]["purpose"], "generic");
    assert_eq!(saved["shared_interests"], v["shared_interests"]);
    assert_eq!(saved["introduction"], v["introduction"]);
}

#[test]
fn malformed_policy_and_thread_are_not_rewritten_or_consumed() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let id = enqueue(&p);
    let policy = fs::read(&p.policy).unwrap();
    let thread = fs::read(&p.thread).unwrap();
    let v = json(&p.policy);
    let item = &v["pending"][0];
    let mut missing = item.clone();
    missing.as_object_mut().unwrap().remove("purpose");
    let mut wrong = item.clone();
    wrong["right"] = "Interrupt".into();
    for bad in [
        missing.to_string(),
        wrong.to_string(),
        item.to_string().replace("daily_rituals_post", "unknown"),
        item.to_string()
            .replace("\"purpose\":", "\"purpose\":\"generic\",\"purpose\":"),
        format!("[0,{},\"Post\",\"daily_rituals_post\"]", item["contact"]),
    ] {
        let bytes = v.to_string().replace(&item.to_string(), &bad);
        fs::write(&p.policy, &bytes).unwrap();
        assert_eq!(
            inspect_daily_rituals_post(&p.policy).unwrap_err().kind(),
            ErrorKind::InvalidData,
            "{bytes}"
        );
        assert_eq!(
            deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&p.policy).unwrap(), bytes.as_bytes());
        assert_eq!(fs::read(&p.thread).unwrap(), thread);
    }
    fs::write(&p.policy, &policy).unwrap();
    let mut v = json(&p.thread);
    v["schema"] = 2.into();
    let absent = v.to_string();
    for post in [
        "[0,\"direct_rook\"]",
        "{\"route\":\"direct_rook\"}",
        "{\"queue_id\":0}",
        "{\"queue_id\":0,\"route\":\"relay\"}",
        "{\"queue_id\":0,\"queue_id\":0,\"route\":\"direct_rook\"}",
        "{\"queue_id\":0,\"route\":\"direct_rook\",\"text\":\"raw\"}",
    ] {
        let bytes = format!("{{\"follow_up\":{post},{}", &absent[1..]);
        fs::write(&p.thread, &bytes).unwrap();
        assert_eq!(
            deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidData,
            "{bytes}"
        );
        assert_eq!(fs::read(&p.policy).unwrap(), policy);
        assert_eq!(fs::read(&p.thread).unwrap(), bytes.as_bytes());
    }
    fs::write(&p.thread, &absent).unwrap();
    assert_eq!(
        deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&p.thread).unwrap(), absent.as_bytes());
    fs::remove_file(&p.thread).unwrap();
    assert_eq!(
        deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(fs::read(&p.policy).unwrap(), policy);
    assert!(!p.thread.exists());
}

#[test]
fn occupied_slot_and_unsafe_targets_leave_pending_intact() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let id = enqueue(&p);
    let policy = fs::read(&p.policy).unwrap();
    let mut occupied = json(&p.thread);
    occupied["schema"] = 2.into();
    occupied["follow_up"] = serde_json::json!({"queue_id": 42, "route":"direct_rook"});
    let bytes = occupied.to_string();
    fs::write(&p.thread, &bytes).unwrap();
    assert_eq!(
        deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&p.thread).unwrap(), bytes.as_bytes());
    let wrong = p.thread.with_file_name("other.json");
    fs::rename(&p.thread, &wrong).unwrap();
    assert_eq!(
        deliver_daily_rituals_post(&p.policy, &wrong, id, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    std::os::unix::fs::symlink(&wrong, &p.thread).unwrap();
    assert_eq!(
        deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    fs::remove_file(&p.thread).unwrap();
    fs::hard_link(&p.policy, &p.thread).unwrap();
    assert_eq!(
        deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(fs::read(&p.policy).unwrap(), policy);
    assert_eq!(fs::read(&wrong).unwrap(), bytes.as_bytes());
}

#[test]
fn delivery_restart_child() {
    let Some(root) = std::env::var_os("CARNET_DELIVERY_TEST_ROOT") else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let policy = root.join(DAILY_RITUALS_POLICY_BASENAME);
    let thread = root.join(DAILY_RITUALS_THREAD_BASENAME);
    assert!(matches!(
        deliver_daily_rituals_post(&policy, &thread, 0, UNIX_EPOCH).unwrap(),
        Outcome::NotPending
    ));
    let at = UNIX_EPOCH + Duration::from_secs(2);
    assert!(matches!(
        deliver_daily_rituals_post(&policy, &thread, 1, at).unwrap(),
        Outcome::Delivered(_)
    ));
}

#[test]
fn only_new_id_delivers_across_process_restart() {
    let (dir, p) = setup();
    thread::open(&p.thread).unwrap();
    assert_eq!(enqueue(&p), 0);
    let mut policy = Policy::load(&p.policy).unwrap();
    let rook = policy.get(ROOK).unwrap().clone();
    policy.set(
        ROOK,
        PersonaPolicy {
            block: PersonaBlock::Indefinitely,
            ..rook.clone()
        },
    );
    policy.save().unwrap();
    let mut policy = Policy::load(&p.policy).unwrap();
    policy.set(ROOK, rook);
    policy.save().unwrap();
    assert_eq!(enqueue(&p), 1);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "delivery_restart_child"])
        .env("CARNET_DELIVERY_TEST_ROOT", dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    let bytes = fs::read(&p.thread).unwrap();
    assert_eq!(
        thread::open(&p.thread)
            .unwrap()
            .follow_up()
            .unwrap()
            .queue_id(),
        1
    );
    assert!(matches!(deliver(&p, 1), Outcome::NotPending));
    assert_eq!(fs::read(&p.thread).unwrap(), bytes);
}

#[test]
fn queue_capacity_is_shared_with_generic_records() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    assert_eq!(enqueue(&p), 0);
    for id in 1..128 {
        assert_eq!(
            queue::enqueue(&p.policy, direct(), ContactRight::Post, UNIX_EPOCH).unwrap(),
            id
        );
    }
    let full = fs::read(&p.policy).unwrap();
    assert!(queue::enqueue(&p.policy, direct(), ContactRight::Post, UNIX_EPOCH).is_err());
    assert_eq!(fs::read(&p.policy).unwrap(), full);
    assert!(matches!(deliver(&p, 0), Outcome::Delivered(_)));
    assert_eq!(
        queue::enqueue(&p.policy, direct(), ContactRight::Post, UNIX_EPOCH).unwrap(),
        128
    );
}

#[test]
fn corrupt_or_aliased_safety_sidecar_prevents_all_mutation() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let id = enqueue(&p);
    let old_policy = fs::read(&p.policy).unwrap();
    let old_thread = fs::read(&p.thread).unwrap();
    fs::write(&p.scenario, br#"{"schema":1,"state":"idle"}"#).unwrap();
    for expected in [ErrorKind::InvalidData, ErrorKind::InvalidInput] {
        assert_eq!(
            enqueue_daily_rituals_post(&p.policy, &p.thread, UNIX_EPOCH)
                .unwrap_err()
                .kind(),
            expected
        );
        assert_eq!(
            deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
                .unwrap_err()
                .kind(),
            expected
        );
        assert_eq!(fs::read(&p.policy).unwrap(), old_policy);
        assert_eq!(fs::read(&p.thread).unwrap(), old_thread);
        if expected == ErrorKind::InvalidData {
            assert_eq!(
                fs::read(&p.scenario).unwrap(),
                br#"{"schema":1,"state":"idle"}"#
            );
            fs::remove_file(&p.scenario).unwrap();
            fs::hard_link(&p.policy, &p.scenario).unwrap();
        }
    }
}

#[test]
fn persisted_enum_tokens_are_strings_only() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let id = enqueue(&p);
    let policy = fs::read(&p.policy).unwrap();
    let thread = fs::read(&p.thread).unwrap();
    let valid = String::from_utf8(policy.clone()).unwrap();
    let mut invalid_policy = Vec::new();
    for (field, token) in [("purpose", "daily_rituals_post"), ("right", "Post")] {
        let key = format!("\"{field}\":");
        let prefix = format!("{key}\"{token}\"");
        for bad in malformed_enum_tokens(token) {
            invalid_policy.push(valid.replace(&prefix, &format!("{key}{bad}")));
        }
        invalid_policy.push(valid.replace(&prefix, &format!("{prefix},{prefix}")));
    }
    // Even a well-formed v5 purpose is illegal in a v4 document.
    for purpose in ["daily_rituals_post", "generic"] {
        invalid_policy.push(
            valid
                .replace("\"version\":5", "\"version\":4")
                .replace("daily_rituals_post", purpose),
        );
    }
    for bytes in invalid_policy {
        assert_ne!(bytes, valid);
        fs::write(&p.policy, &bytes).unwrap();
        let errors = [
            Policy::load(&p.policy).err().map(|e| e.kind()),
            enqueue_daily_rituals_post(&p.policy, &p.thread, UNIX_EPOCH)
                .err()
                .map(|e| e.kind()),
            deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH)
                .err()
                .map(|e| e.kind()),
            actions::open(&p.policy, &p.thread, UNIX_EPOCH)
                .err()
                .map(|e| e.kind()),
        ];
        assert_eq!(errors, [Some(ErrorKind::InvalidData); 4], "{bytes}");
        assert_eq!(fs::read(&p.policy).unwrap(), bytes.as_bytes());
        assert_eq!(fs::read(&p.thread).unwrap(), thread);
    }
    fs::write(&p.policy, &policy).unwrap();
    let mut bad = json(&p.thread);
    bad["schema"] = 2.into();
    bad["follow_up"] = serde_json::json!({"queue_id":0,"route":"direct_rook"});
    let valid = bad.to_string();
    let mut routes = malformed_enum_tokens("direct_rook");
    routes.push(r#""direct_rook","route":"direct_rook""#.into());
    for route in routes {
        let bytes = valid.replace(r#""direct_rook""#, &route);
        fs::write(&p.thread, &bytes).unwrap();
        assert!(matches!(
            thread::open(&p.thread),
            Err(thread::ThreadError::InvalidStore)
        ));
        for error in [
            enqueue_daily_rituals_post(&p.policy, &p.thread, UNIX_EPOCH).unwrap_err(),
            deliver_daily_rituals_post(&p.policy, &p.thread, id, UNIX_EPOCH).unwrap_err(),
            actions::open(&p.policy, &p.thread, UNIX_EPOCH).unwrap_err(),
        ] {
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{bytes}");
        }
        assert_eq!(fs::read(&p.policy).unwrap(), policy);
        assert_eq!(fs::read(&p.thread).unwrap(), bytes.as_bytes());
    }
}

fn malformed_enum_tokens(token: &str) -> Vec<String> {
    vec![
        format!(r#"{{"{token}":null}}"#),
        format!(r#"{{"{token}":null,"{token}":null}}"#),
        format!(r#"["{token}"]"#),
        "null".into(),
        "0".into(),
        "true".into(),
        r#""unknown""#.into(),
    ]
}

#[test]
fn denied_post_is_consumed_even_when_slot_is_occupied() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let id = enqueue(&p);
    let mut occupied = json(&p.thread);
    occupied["schema"] = 2.into();
    occupied["follow_up"] = serde_json::json!({"queue_id":42,"route":"direct_rook"});
    let bytes = occupied.to_string();
    fs::write(&p.thread, &bytes).unwrap();
    let mut policy = Policy::load(&p.policy).unwrap();
    policy.set_interest_enabled(SharedInterest::DailyRituals, false);
    policy.save().unwrap();
    assert!(matches!(deliver(&p, id), Outcome::Suppressed));
    assert_eq!(inspect_daily_rituals_post(&p.policy).unwrap(), None);
    assert_eq!(fs::read(&p.thread).unwrap(), bytes.as_bytes());
}

#[test]
fn alternate_policy_cannot_reset_authoritative_thread() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let alternate = p.policy.with_file_name("alternate.json");
    fs::copy(&p.policy, &alternate).unwrap();
    let id = enqueue(&p);
    let policy = fs::read(&p.policy).unwrap();
    let other = fs::read(&alternate).unwrap();
    let thread = fs::read(&p.thread).unwrap();
    for error in [
        actions::reset(&alternate, &p.thread, PersonaBlock::None, UNIX_EPOCH).unwrap_err(),
        actions::open(&alternate, &p.thread, UNIX_EPOCH).unwrap_err(),
        actions::reply(&alternate, &p.thread, SuppliedReply::Agree, UNIX_EPOCH).unwrap_err(),
        enqueue_daily_rituals_post(&alternate, &p.thread, UNIX_EPOCH).unwrap_err(),
        deliver_daily_rituals_post(&alternate, &p.thread, id, UNIX_EPOCH).unwrap_err(),
        inspect_daily_rituals_post(&alternate).unwrap_err(),
        actions::open(&p.thread, &p.policy, UNIX_EPOCH).unwrap_err(),
        actions::open(&alternate, &p.policy, UNIX_EPOCH).unwrap_err(),
        enqueue_daily_rituals_post(&p.thread, &p.thread, UNIX_EPOCH).unwrap_err(),
    ] {
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
    assert_eq!(fs::read(&p.policy).unwrap(), policy);
    assert_eq!(fs::read(&alternate).unwrap(), other);
    assert_eq!(fs::read(&p.thread).unwrap(), thread);
    assert_eq!(inspect_daily_rituals_post(&p.policy).unwrap(), Some(id));
}

#[test]
fn stale_stop_and_danger_cancel_old_id_across_restart() {
    for (command, status) in [
        (ScenarioCommand::Stop, scripted::ScenarioStatus::Stopped),
        (
            ScenarioCommand::ImmediateDangerFixture,
            scripted::ScenarioStatus::DangerHelp,
        ),
    ] {
        let (_dir, p) = setup();
        thread::open(&p.thread).unwrap();
        let original = fs::read(&p.thread).unwrap();
        let old = enqueue(&p);
        let generic =
            queue::enqueue(&p.policy, direct(), ContactRight::Interrupt, UNIX_EPOCH).unwrap();
        let generic_before = json(&p.policy)["pending"][1].clone();
        let stale = scripted::inspect(&p, UNIX_EPOCH).unwrap();
        let pending = scripted::apply(
            &p,
            &stale.revision,
            ScenarioCommand::Start(scripted::ScriptedReply::ConstructiveCritique),
            UNIX_EPOCH,
        )
        .unwrap();
        assert_ne!(stale.revision, pending.revision);
        let cancelled = scripted::apply(&p, &stale.revision, command, UNIX_EPOCH).unwrap();
        assert_eq!(cancelled.status, status);
        assert_eq!(inspect_daily_rituals_post(&p.policy).unwrap(), None);
        assert_eq!(
            enqueue_daily_rituals_post(&p.policy, &p.thread, UNIX_EPOCH)
                .unwrap_err()
                .kind(),
            ErrorKind::PermissionDenied
        );
        let restarted = scripted::restart_trial(&p, &cancelled.revision, UNIX_EPOCH).unwrap();
        assert_eq!(restarted.status, scripted::ScenarioStatus::Idle);
        assert!(matches!(deliver(&p, old), Outcome::NotPending));
        assert_eq!(inspect_daily_rituals_post(&p.policy).unwrap(), None);
        assert_eq!(
            json(&p.policy)["pending"],
            serde_json::json!([generic_before])
        );
        assert_eq!(fs::read(&p.thread).unwrap(), original);
        assert!(enqueue(&p) > generic);
    }
}

#[test]
fn safety_command_using_custom_sibling_still_cancels_authoritative_follow_up() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let old = enqueue(&p);
    let alternate = ScenarioPaths {
        policy: p.policy.with_file_name("alternate.json"),
        thread: p.thread.with_file_name("thread.json"),
        scenario: p.scenario.clone(),
    };
    let stale = scripted::inspect(&alternate, UNIX_EPOCH).unwrap();
    scripted::apply(
        &alternate,
        &stale.revision,
        ScenarioCommand::Stop,
        UNIX_EPOCH,
    )
    .unwrap();
    let stopped = scripted::inspect(&p, UNIX_EPOCH).unwrap();
    scripted::restart_trial(&p, &stopped.revision, UNIX_EPOCH).unwrap();
    assert!(matches!(deliver(&p, old), Outcome::NotPending));
    assert!(!alternate.policy.exists());
    assert!(!alternate.thread.exists());
}

#[test]
fn restart_after_custom_sibling_reset_cancels_authoritative_follow_up() {
    let (_dir, p) = setup();
    thread::open(&p.thread).unwrap();
    let original = fs::read(&p.thread).unwrap();
    let id = enqueue(&p);
    let generic = queue::enqueue(&p.policy, direct(), ContactRight::Post, UNIX_EPOCH).unwrap();
    let mut sibling = p.clone();
    sibling.thread = p.thread.with_file_name("thread.json");
    thread::open(&sibling.thread).unwrap();
    let idle = scripted::inspect(&sibling, UNIX_EPOCH).unwrap();
    scripted::apply(
        &sibling,
        &idle.revision,
        ScenarioCommand::Start(scripted::ScriptedReply::ConstructiveCritique),
        UNIX_EPOCH,
    )
    .unwrap();
    actions::reset(&p.policy, &sibling.thread, PersonaBlock::None, UNIX_EPOCH).unwrap();
    assert_eq!(inspect_daily_rituals_post(&p.policy).unwrap(), Some(id));
    // Restart through a different selected policy too: the shared sidecar still
    // must not reopen delivery while the authoritative policy holds the old ID.
    sibling.policy = p.policy.with_file_name("alternate.json");
    fs::copy(&p.policy, &sibling.policy).unwrap();
    let alternate = fs::read(&sibling.policy).unwrap();
    let stopped = scripted::inspect(&sibling, UNIX_EPOCH).unwrap();
    assert_eq!(stopped.status, scripted::ScenarioStatus::Stopped);
    scripted::restart_trial(&sibling, &stopped.revision, UNIX_EPOCH).unwrap();
    assert!(matches!(deliver(&p, id), Outcome::NotPending));
    assert_eq!(fs::read(&p.thread).unwrap(), original);
    assert_eq!(fs::read(&sibling.policy).unwrap(), alternate);
    assert_eq!(queue::drain(&p.policy, UNIX_EPOCH).unwrap()[0].id, generic);
}
