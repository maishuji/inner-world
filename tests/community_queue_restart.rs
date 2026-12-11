use carnet_echo::community::{
    actions::{apply_contact_control, inspect_contact_controls, ContactControl},
    introductions::ROOK_ID,
    permissions::{PersonaBlock, PersonaPolicy, Policy},
    queue::{self, ContactRight, SyntheticContact, TakenSyntheticContact},
};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD_TEST: &str = "community_queue_restart_child";
const CHILD_PHASE: &str = "CARNET_ECHO_QUEUE_RESTART_PHASE";
const CHILD_STORE: &str = "CARNET_ECHO_QUEUE_RESTART_STORE";
const OUTPUT_LIMIT: u64 = 64 * 1024;
const CHILD_TIMEOUT: Duration = Duration::from_secs(10);

#[test]
fn community_queue_restart_child() {
    let (Ok(phase), Some(store)) = (
        std::env::var(CHILD_PHASE),
        std::env::var_os(CHILD_STORE).map(PathBuf::from),
    ) else {
        return;
    };
    match phase.as_str() {
        "suppress" => {
            let view = inspect_contact_controls(&store).unwrap();
            let blocked =
                apply_contact_control(&store, &view, ContactControl::BlockIndefinitely, UNIX_EPOCH)
                    .unwrap();
            apply_contact_control(&store, &blocked, ContactControl::Unblock, UNIX_EPOCH).unwrap();
        }
        "drain-survivor" => {
            let taken = queue::drain(&store, UNIX_EPOCH).expect("drain queue");
            assert_eq!(taken, [contact(3, "b")]);
        }
        "drain-empty" => {
            assert!(queue::drain(&store, UNIX_EPOCH)
                .expect("drain queue")
                .is_empty());
        }
        "timed-expiry" => {
            let deadline = expiry();
            let id = queue::enqueue(
                &store,
                SyntheticContact::Direct {
                    sender: ROOK_ID.into(),
                },
                ContactRight::Post,
                deadline,
            )
            .expect("enqueue new contact at exact expiry");
            assert_eq!(id, 5);
            let taken = queue::drain(&store, deadline).expect("drain at exact expiry");
            assert_eq!(taken, [contact(id, ROOK_ID)]);
        }
        other => panic!("unknown child phase: {other}"),
    }
}

#[test]
fn saved_unblock_does_not_replay_suppressed_contacts_across_restarts() {
    let temporary = tempfile::tempdir().expect("temporary queue store");
    let root = temporary
        .path()
        .canonicalize()
        .expect("canonical temp root");
    let store = root.join("policy.json");
    let mut policy = Policy::load(&store).expect("create synthetic queue policy");
    for id in [ROOK_ID, "b", "relay", "introduced"] {
        policy.set(id, persona(PersonaBlock::None));
    }
    policy.save().expect("save synthetic policy");

    enqueue(
        &store,
        SyntheticContact::Direct {
            sender: ROOK_ID.into(),
        },
    );
    enqueue(
        &store,
        SyntheticContact::Relay {
            sender: ROOK_ID.into(),
            via: "relay".into(),
        },
    );
    enqueue(
        &store,
        SyntheticContact::Introduction {
            introducer: ROOK_ID.into(),
            subject: "introduced".into(),
        },
    );
    enqueue(&store, SyntheticContact::Direct { sender: "b".into() });
    run_child(&root, &store, "suppress");
    run_child(&root, &store, "drain-survivor");
    run_child(&root, &store, "drain-empty");

    // Saving the timed block suppresses the old pending contact. A fresh
    // process at the exact exclusive deadline may enqueue and drain a new one.
    enqueue(
        &store,
        SyntheticContact::Direct {
            sender: ROOK_ID.into(),
        },
    );
    let view = inspect_contact_controls(&store).unwrap();
    let blocked = apply_contact_control(
        &store,
        &view,
        ContactControl::BlockFor15Minutes,
        block_start(),
    )
    .unwrap();
    assert_eq!(
        blocked.policy().unwrap().block,
        PersonaBlock::Until(expiry())
    );
    run_child(&root, &store, "timed-expiry");
    run_child(&root, &store, "drain-empty");
}

fn persona(block: PersonaBlock) -> PersonaPolicy {
    PersonaPolicy {
        nickname: "Synthetic".into(),
        admitted: true,
        may_post: true,
        may_interrupt: true,
        block,
    }
}

fn enqueue(path: &Path, contact: SyntheticContact) {
    queue::enqueue(path, contact, ContactRight::Post, UNIX_EPOCH)
        .expect("enqueue synthetic contact");
}

fn contact(id: u64, sender: &str) -> TakenSyntheticContact {
    TakenSyntheticContact {
        id,
        contact: SyntheticContact::Direct {
            sender: sender.to_owned(),
        },
        right: ContactRight::Post,
    }
}

fn expiry() -> SystemTime {
    block_start() + Duration::from_secs(900)
}

fn block_start() -> SystemTime {
    UNIX_EPOCH + Duration::from_nanos(123)
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn run_child(root: &Path, store: &Path, phase: &str) {
    assert_eq!(store.parent(), Some(root));
    let stdout_path = root.join(format!("child-{phase}.stdout"));
    let stderr_path = root.join(format!("child-{phase}.stderr"));
    let stdout_file = fs::File::create(&stdout_path).expect("create bounded stdout capture");
    let stderr_file = fs::File::create(&stderr_path).expect("create bounded stderr capture");
    let executable = std::env::current_exe().expect("integration test executable");
    let child = Command::new(executable)
        .arg("--exact")
        .arg(CHILD_TEST)
        .arg("--nocapture")
        .env_clear()
        .env(CHILD_PHASE, phase)
        .env(CHILD_STORE, store)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .expect("spawn exact child test");
    let mut child = ChildGuard(child);
    let deadline = Instant::now() + CHILD_TIMEOUT;
    let status = loop {
        match child.0.try_wait().expect("poll child process") {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.0.kill();
                let _ = child.0.wait();
                panic!("child phase {phase} exceeded {CHILD_TIMEOUT:?}");
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    };
    let stdout = read_bounded(&stdout_path);
    let stderr = read_bounded(&stderr_path);
    assert!(
        status.success(),
        "child phase {phase} exited with {status}:\n{stdout}\n{stderr}"
    );
    let output = format!("{stdout}\n{stderr}");
    assert!(
        output.lines().any(|line| line.contains("running 1 test")),
        "child phase {phase} did not run exactly one selected test: {output}"
    );
    assert!(
        output
            .lines()
            .any(|line| line.contains("1 passed; 0 failed")),
        "child phase {phase} did not report exactly one passing test: {output}"
    );
    fs::remove_file(stdout_path).expect("remove child stdout capture");
    fs::remove_file(stderr_path).expect("remove child stderr capture");
}

fn read_bounded(path: &Path) -> String {
    let file = fs::File::open(path).expect("open child output");
    let size = file.metadata().expect("stat child output").len();
    assert!(
        size <= OUTPUT_LIMIT,
        "child output exceeded {OUTPUT_LIMIT} bytes"
    );
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(OUTPUT_LIMIT + 1)
        .read_to_end(&mut bytes)
        .expect("read child output");
    assert!(
        bytes.len() as u64 <= OUTPUT_LIMIT,
        "child output exceeded limit"
    );
    String::from_utf8_lossy(&bytes).into_owned()
}
