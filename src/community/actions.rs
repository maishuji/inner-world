//! Atomic admission boundary for the fixed synthetic fixture only.
//! Callers must explicitly select an existing, caller-owned directory containing
//! distinct regular policy/thread files (a missing file is allowed). Symlinks and
//! cross-directory targets are rejected. No directory is created by actions.
//!
//! One nonblocking directory lock covers the fresh policy read through fixture
//! mutation. Only cooperating processes participate: this is not a production
//! provider, queue, arbitrary-filesystem CAS, or power-loss durability guarantee.
//! Existing low-level thread helpers remain policy-free fixture APIs.
//!
//! Denial (including absent policy or a stale reset block) is `PermissionDenied`;
//! corrupt data is `InvalidData`, contention is `WouldBlock`, and unsafe targets
//! are `InvalidInput`. Other filesystem errors are preserved without logging.

use super::storage::DirectoryLock;
use super::{
    permissions::{PersonaBlock, Policy},
    thread::{self, SuppliedReply, Thread, ThreadError},
    ContactBlocks,
};
use std::{io, path::Path, time::SystemTime};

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
    let guard = DirectoryLock::acquire(policy_path)?;
    guard.check_pair(policy_path, thread_path)?;
    let policy = Policy::load_locked(policy_path, &guard)?;
    if !policy.allows_post(thread::PERSONA_ID, at, &ContactBlocks::default()) {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    operation(&policy, &guard)
}

/// Open or initialize the admitted fixed synthetic thread.
pub fn open(policy_path: &Path, thread_path: &Path, at: SystemTime) -> io::Result<Thread> {
    admitted(policy_path, thread_path, at, |_, guard| {
        thread::open_locked(thread_path, guard).map_err(thread_error)
    })
}

/// Record one supplied reply after fresh admission.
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

/// Replace the validated fixture, retaining policy and requiring the displayed block.
pub fn reset(
    policy_path: &Path,
    thread_path: &Path,
    expected_block: PersonaBlock,
    at: SystemTime,
) -> io::Result<Thread> {
    admitted(policy_path, thread_path, at, |policy, guard| {
        if policy
            .get(thread::PERSONA_ID)
            .is_none_or(|p| p.block != expected_block)
        {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        thread::reset_locked(thread_path, guard).map_err(thread_error)
    })
}

#[cfg(test)]
mod tests {
    use super::super::permissions::PersonaPolicy;
    use super::*;
    use std::{
        fs,
        time::{Duration, UNIX_EPOCH},
    };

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

    #[test]
    fn cooperative_policy_child() {
        use std::io::{BufRead, Write};
        let Some(path) = std::env::var_os("CARNET_ATOMIC_POLICY_CHILD") else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        let mut policy = Policy::load(&path).unwrap();
        let mut settings = policy.get(thread::PERSONA_ID).unwrap().clone();
        settings.admitted = false;
        policy.set(thread::PERSONA_ID, settings);
        println!("ATOMIC_READY");
        io::stdout().flush().unwrap();
        let mut input = io::stdin().lock();
        let mut line = String::new();
        assert_ne!(input.read_line(&mut line).unwrap(), 0);
        assert_eq!(kind(policy.save()), io::ErrorKind::WouldBlock);
        println!("ATOMIC_BLOCKED");
        io::stdout().flush().unwrap();
        line.clear();
        assert_ne!(input.read_line(&mut line).unwrap(), 0);
        policy.save().unwrap();
    }

    #[test]
    fn cooperative_process_cannot_revoke_during_action_but_can_after_release() {
        use std::{
            io::{BufRead, Write},
            process::{Command, Stdio},
        };
        let (_dir, policy, path) = setup();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "community::actions::tests::cooperative_policy_child",
                "--nocapture",
            ])
            .env("CARNET_ATOMIC_POLICY_CHILD", &policy)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = io::BufReader::new(child.stdout.take().unwrap());
        // Test harness output surrounds the explicit child synchronization lines.
        let wait_for = |output: &mut io::BufReader<std::process::ChildStdout>, marker: &str| loop {
            let mut line = String::new();
            assert_ne!(
                output.read_line(&mut line).unwrap(),
                0,
                "child exited before {marker}"
            );
            if line.trim() == marker {
                break;
            }
        };
        wait_for(&mut output, "ATOMIC_READY");
        admitted(&policy, &path, UNIX_EPOCH, |_, guard| {
            input.write_all(b"attempt save\n").unwrap();
            input.flush().unwrap();
            wait_for(&mut output, "ATOMIC_BLOCKED");
            thread::open_locked(&path, guard).map_err(thread_error)?;
            Ok(())
        })
        .unwrap();
        input.write_all(b"retry save\n").unwrap();
        input.flush().unwrap();
        drop(input);
        assert!(child.wait().unwrap().success());
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            kind(reply(&policy, &path, SuppliedReply::Agree, UNIX_EPOCH)),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}
