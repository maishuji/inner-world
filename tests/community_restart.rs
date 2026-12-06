use carnet_echo::community::thread::{self, SuppliedReply};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread as std_thread,
    time::{Duration, Instant},
};

const CHILD_TEST: &str = "child_process_entry";
const CHILD_PHASE: &str = "CARNET_ECHO_COMMUNITY_CHILD_PHASE";
const CHILD_STORE: &str = "CARNET_ECHO_COMMUNITY_CHILD_STORE";
const REPLY_TEXT: &str = "I see it differently.";
const OPENING_TEXT: &str = "I have been thinking about how small daily rituals shape a place.";

#[test]
fn child_process_entry() {
    let Ok(phase) = std::env::var(CHILD_PHASE) else {
        return;
    };
    let path = PathBuf::from(
        std::env::var_os(CHILD_STORE).expect("isolated child store path is supplied"),
    );
    match phase.as_str() {
        "reply" => {
            let thread = thread::reply(&path, SuppliedReply::Disagree).expect("record reply");
            assert_eq!(thread.reply, Some(SuppliedReply::Disagree));
            assert_eq!(thread.reply_text(), Some(REPLY_TEXT));
        }
        "verify-reply" => verify_store(&path, true),
        "discard" => thread::discard(&path).expect("discard fixture"),
        "verify-reopened" => verify_store(&path, false),
        other => panic!("unknown child phase: {other}"),
    }
}

#[test]
fn supplied_thread_survives_fresh_processes_and_can_be_discarded() {
    let temporary = tempfile::tempdir().expect("temporary directory");
    let root = temporary
        .path()
        .canonicalize()
        .expect("canonical temp root");
    let store = root.join("thread.json");
    validate_owned_store_path(&root, &store);

    let initial = thread::open(&store).expect("initialize supplied fixture in parent");
    assert_eq!(initial.reply, None);
    assert_eq!(
        fs::read_dir(&root).expect("read fixture directory").count(),
        1
    );

    run_child(&root, &store, "reply");
    let replied_bytes = fs::read(&store).expect("read persisted reply bytes");
    let serialized: serde_json::Value =
        serde_json::from_slice(&replied_bytes).expect("reply store is valid JSON");
    assert_eq!(serialized["reply"], "disagree");
    assert_eq!(serialized["reply_turn_id"], "turn:owner-reply-01");
    run_child(&root, &store, "verify-reply");
    assert_eq!(
        fs::read(&store).expect("reply bytes remain stable"),
        replied_bytes
    );
    assert_only_store_exists(&root, &store);

    run_child(&root, &store, "discard");
    assert!(!store.exists(), "discard child removes the fixture store");
    let reopened = thread::open(&store).expect("parent reopens the supplied fixture");
    assert_eq!(reopened.persona_id, "persona:synthetic-01");
    assert_eq!(reopened.thread_id, "thread:synthetic-01");
    assert_eq!(reopened.opening_turn_id, "turn:synthetic-opening-01");
    assert_eq!(reopened.reply, None);
    run_child(&root, &store, "verify-reopened");
    assert_only_store_exists(&root, &store);
}

fn verify_store(path: &Path, expect_reply: bool) {
    let reopened = thread::open(path).expect("reopen supplied fixture");
    assert_eq!(reopened.persona_id, "persona:synthetic-01");
    assert_eq!(reopened.thread_id, "thread:synthetic-01");
    assert_eq!(reopened.opening_turn_id, "turn:synthetic-opening-01");
    assert_eq!(reopened.opening_text(), OPENING_TEXT);
    if expect_reply {
        assert_eq!(
            reopened.reply_turn_id.as_deref(),
            Some("turn:owner-reply-01")
        );
        assert_eq!(reopened.reply, Some(SuppliedReply::Disagree));
        assert_eq!(reopened.reply_text(), Some(REPLY_TEXT));
    } else {
        assert_eq!(reopened.reply_turn_id, None);
        assert_eq!(reopened.reply, None);
        assert_eq!(reopened.reply_text(), None);
    }
}

fn validate_owned_store_path(root: &Path, store: &Path) {
    let parent = store.parent().expect("store has a parent");
    assert_eq!(parent, root, "store is directly inside its owned temp root");
    assert!(
        root.is_absolute(),
        "child store root is canonical and absolute"
    );
    assert_eq!(
        store.file_name().and_then(|name| name.to_str()),
        Some("thread.json")
    );
}

fn assert_only_store_exists(root: &Path, store: &Path) {
    let entries = fs::read_dir(root)
        .expect("read fixture directory")
        .map(|entry| entry.expect("read directory entry").path())
        .collect::<Vec<_>>();
    assert_eq!(
        entries,
        [store.to_path_buf()],
        "no corpus or archive is created"
    );
}

fn run_child(root: &Path, store: &Path, phase: &str) {
    validate_owned_store_path(root, store);
    let executable = std::env::current_exe().expect("current integration-test executable");
    let mut child = Command::new(executable)
        .arg("--exact")
        .arg(CHILD_TEST)
        .arg("--nocapture")
        .env_clear()
        .env(CHILD_PHASE, phase)
        .env(CHILD_STORE, store)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn exact child test");

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait().expect("poll child process") {
            Some(status) => {
                let output = child.wait_with_output().expect("collect child output");
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    status.success(),
                    "child phase {phase} failed:\n{stdout}\n{stderr}"
                );
                assert!(
                    stdout.contains("1 passed; 0 failed") || stderr.contains("1 passed; 0 failed"),
                    "child phase {phase} did not report exactly one passing selected test:\n{stdout}\n{stderr}"
                );
                return;
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("child phase {phase} exceeded the 10-second timeout");
            }
            None => std_thread::sleep(Duration::from_millis(10)),
        }
    }
}
