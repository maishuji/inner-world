//! Closed COM-07 recording experiment: no transport, network, or supplied text.
//! Capabilities bind one runtime trial and review generation, not a persisted grant.
//! Cancellation and drop only affect memory. All sends, including invalid ones,
//! spend the receiving trial before validation; the originating trial is untouched.

use super::{
    scripted::{self, ScenarioPaths, ScenarioRevision},
    storage::DirectoryLock,
};
use std::{fs::File, io, os::unix::fs::MetadataExt, sync::Arc};

/// Immutable terms for the built-in synthetic recording only.
#[derive(Debug, PartialEq, Eq)]
pub struct ReviewTerms {
    /// Fixed local provider identifier.
    pub provider: &'static str,
    /// Fixed purpose, explicitly excluding network activity.
    pub purpose: &'static str,
    /// Exact authored synthetic text; never extracted from a thread or note.
    pub text: &'static str,
}
const TERMS: ReviewTerms = ReviewTerms {
    provider: "local-recording-stub/v1",
    purpose: "COM07 synthetic recording only; no network",
    text: "This is a fixed synthetic COM07 disclosure trial.",
};
/// An owned observation, detached from the recorder's memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Exact reviewed provider.
    pub provider: String,
    /// Exact reviewed purpose.
    pub purpose: String,
    /// Exact reviewed text.
    pub text: String,
}
/// Selected result of the single built-in recording attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StubOutcome {
    /// Recording succeeds.
    Success,
    /// Recording occurs, then returns an error without fallback.
    Failure,
}
/// Receipt for a successful in-memory recording only.
#[derive(Debug, PartialEq, Eq)]
pub struct StubReceipt {
    /// The fixed request that was recorded.
    pub request: Request,
}
/// Opaque, non-cloneable review capability.
/// Owns an open thread handle, pinning its inode until consumed or dropped.
pub struct DisclosureReview {
    identity: Arc<()>,
    generation: u64,
    revision: ScenarioRevision,
    thread_file: File,
}
impl std::fmt::Debug for DisclosureReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DisclosureReview").finish_non_exhaustive()
    }
}
impl DisclosureReview {
    /// The immutable, exact terms this capability can approve.
    pub fn terms(&self) -> &ReviewTerms {
        &TERMS
    }
}
/// Opaque, non-cloneable approval for one reviewed turn.
#[derive(Debug)]
pub struct ConfirmedDisclosure {
    review: DisclosureReview,
}
#[derive(PartialEq, Eq)]
enum Phase {
    Idle,
    Reviewing,
    Confirmed,
    Spent,
}
/// One closed recording trial. There is no provider extension point.
pub struct StubTrial {
    paths: ScenarioPaths,
    outcome: StubOutcome,
    identity: Arc<()>,
    generation: u64,
    phase: Phase,
    requests: Vec<Request>,
}
// Keep the reviewed inode alive for the capability's lifetime: identity numbers
// alone permit ABA if repeated pristine resets free and then reuse that inode.
// Both the validated target and held descriptor are inspected under the guard.
fn file_identity(metadata: &std::fs::Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}
fn denied() -> io::Error {
    io::Error::from(io::ErrorKind::PermissionDenied)
}
impl StubTrial {
    /// Construct an inert trial; no filesystem access or recording occurs.
    pub fn new(paths: ScenarioPaths, outcome: StubOutcome) -> Self {
        Self {
            paths,
            outcome,
            identity: Arc::new(()),
            generation: 0,
            phase: Phase::Idle,
            requests: Vec::new(),
        }
    }
    /// Freshly validate the local fixture before offering fixed disclosure terms.
    pub fn review(&mut self) -> io::Result<DisclosureReview> {
        if self.phase != Phase::Idle {
            return Err(denied());
        }
        let guard = DirectoryLock::acquire(&self.paths.policy)?;
        let (view, eligible) = scripted::disclosure_snapshot(&self.paths, &guard)?;
        if !eligible {
            return Err(denied());
        }
        let thread_file = File::open(&self.paths.thread)?;
        self.generation = self.generation.checked_add(1).ok_or_else(denied)?;
        self.phase = Phase::Reviewing;
        Ok(DisclosureReview {
            identity: Arc::clone(&self.identity),
            generation: self.generation,
            revision: view.revision,
            thread_file,
        })
    }
    fn matches(&self, review: &DisclosureReview) -> bool {
        Arc::ptr_eq(&self.identity, &review.identity) && self.generation == review.generation
    }
    /// Explicitly approve exactly the immutable terms of this current review.
    pub fn confirm(&mut self, review: DisclosureReview) -> io::Result<ConfirmedDisclosure> {
        if self.phase != Phase::Reviewing || !self.matches(&review) {
            return Err(denied());
        }
        self.phase = Phase::Confirmed;
        Ok(ConfirmedDisclosure { review })
    }
    /// Spend before validation or attempt; retain one directory lock through recording.
    pub fn send_once(&mut self, confirmed: ConfirmedDisclosure) -> io::Result<StubReceipt> {
        let previous = std::mem::replace(&mut self.phase, Phase::Spent);
        if previous != Phase::Confirmed || !self.matches(&confirmed.review) {
            return Err(denied());
        }
        let guard = DirectoryLock::acquire(&self.paths.policy)?;
        let (view, eligible) = scripted::disclosure_snapshot(&self.paths, &guard)?;
        if !eligible {
            return Err(denied());
        }
        if view.revision != confirmed.review.revision
            || file_identity(&std::fs::metadata(&self.paths.thread)?)
                != file_identity(&confirmed.review.thread_file.metadata()?)
        {
            return Err(io::Error::from(io::ErrorKind::WouldBlock));
        }
        let request = Request {
            provider: TERMS.provider.into(),
            purpose: TERMS.purpose.into(),
            text: TERMS.text.into(),
        };
        self.requests.push(request.clone());
        if self.outcome == StubOutcome::Failure {
            return Err(io::Error::other("local recording stub failed; no fallback"));
        }
        Ok(StubReceipt { request })
    }
    /// Cancel only in memory. A spent trial can never be rearmed.
    pub fn cancel(&mut self) {
        if self.phase != Phase::Spent {
            self.phase = Phase::Idle;
        }
    }
    /// Return owned read-only observations, never a handle to mutable recording state.
    pub fn snapshot(&self) -> Vec<Request> {
        self.requests.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::{
        actions,
        permissions::{PersonaBlock, PersonaPolicy, Policy},
    };
    use std::time::SystemTime;

    #[test]
    fn runtime_phase_rejects_even_an_internally_duplicated_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ScenarioPaths {
            policy: dir.path().join("policy.json"),
            thread: dir.path().join("thread.json"),
            scenario: dir.path().join("community-scripted.json"),
        };
        let mut policy = Policy::load(&paths.policy).unwrap();
        policy.set(
            "persona:synthetic-01",
            PersonaPolicy {
                nickname: "Synthetic".into(),
                admitted: true,
                may_post: true,
                may_interrupt: false,
                block: PersonaBlock::None,
            },
        );
        policy.set_interest_enabled(
            crate::community::permissions::SharedInterest::DailyRituals,
            true,
        );
        policy.save().unwrap();
        actions::open(&paths.policy, &paths.thread, SystemTime::now()).unwrap();
        for outcome in [StubOutcome::Success, StubOutcome::Failure] {
            let mut trial = StubTrial::new(paths.clone(), outcome);
            let review = trial.review().unwrap();
            assert!(trial.review().is_err());
            // Deliberately bypass public linear ownership to test runtime defense.
            let duplicate = DisclosureReview {
                identity: Arc::clone(&review.identity),
                generation: review.generation,
                revision: review.revision.clone(),
                thread_file: review.thread_file.try_clone().unwrap(),
            };
            let confirmed = trial.confirm(review).unwrap();
            assert!(trial.confirm(duplicate).is_err());
            let duplicate = ConfirmedDisclosure {
                review: DisclosureReview {
                    identity: Arc::clone(&confirmed.review.identity),
                    generation: confirmed.review.generation,
                    revision: confirmed.review.revision.clone(),
                    thread_file: confirmed.review.thread_file.try_clone().unwrap(),
                },
            };
            assert_eq!(
                trial.send_once(confirmed).is_ok(),
                outcome == StubOutcome::Success
            );
            assert_eq!(
                trial.send_once(duplicate).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(trial.snapshot().len(), 1);
        }
    }
}
