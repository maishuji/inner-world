use carnet_echo::{
    community_local::{prepare_reply, ChatEngine, Message, Role},
    community_memory::{Summary, WorldStore},
};
use std::sync::{atomic::AtomicBool, Mutex};

#[derive(Default)]
struct SyntheticEngine {
    calls: Mutex<Vec<Vec<Message>>>,
    fail_compaction: bool,
}

// Keep only tagged details, including those carried forward in the previous summary.
fn details(messages: &[Message]) -> String {
    messages
        .iter()
        .flat_map(|m| m.content.split_whitespace())
        .filter(|word| word.starts_with('@'))
        .collect::<Vec<_>>()
        .join(" ")
}

impl ChatEngine for SyntheticEngine {
    fn reply(&self, history: &[Message], _: &AtomicBool) -> Result<String, String> {
        self.calls.lock().unwrap().push(history.to_vec());
        let (pending, prior) = history.split_last().unwrap();
        assert_eq!(pending.role, Role::User);
        if let Some(turn) = pending.content.strip_prefix("send ") {
            let number = turn.split_whitespace().next().unwrap();
            return Ok(format!("@blue-{number} {}", "b".repeat(240)));
        }
        if self.fail_compaction {
            return Err("synthetic compaction failure".into());
        }
        Ok(details(prior))
    }
}

fn user(n: usize) -> Message {
    Message {
        role: Role::User,
        content: format!("send {n} @café-{n} {}", "é".repeat(120)),
    }
}

fn raw_context<'a>(call: &'a [Message], summary: Option<&Summary>) -> &'a [Message] {
    if let Some(summary) = summary {
        assert_eq!(call[0].role, Role::User);
        assert_eq!(call[1].role, Role::Assistant);
        assert_eq!(call[1].content, summary.text);
        &call[2..]
    } else {
        call
    }
}

#[test]
fn successive_sends_compact_contiguous_pairs_and_survive_restarts() {
    let root = tempfile::tempdir().unwrap();
    let mut store = WorldStore::open(root.path()).unwrap();
    let id = store.create("rook").unwrap();
    let other = store.create("rook").unwrap();
    store.commit_pair(other, "@private", "@unrelated").unwrap();
    let isolated = store.threads()[&other].history().to_vec();
    let mut original = Vec::new();
    let mut advances = 0;

    for n in 1..=100 {
        let thread = &store.threads()[&id];
        let previous = thread.summary();
        let mut history = thread.history().to_vec();
        let pending = user(n);
        history.push(pending.clone());
        original.push(pending.clone());
        let engine = SyntheticEngine::default();
        let mut compacted = false;
        let reply = prepare_reply(&engine, &history, previous, &AtomicBool::new(false), || {
            compacted = true;
        })
        .unwrap();
        let calls = engine.calls.into_inner().unwrap();
        assert_eq!(calls.len(), 1 + usize::from(compacted));
        let summary = reply.summary.as_ref();
        let through = summary.map_or(0, |s| s.through);
        if compacted {
            let start = previous.map_or(0, |s| s.through);
            assert!(start < through && through < n);
            let (_, source) = calls[0].split_last().unwrap();
            assert_eq!(
                raw_context(source, previous),
                &original[2 * start..2 * through]
            );
            assert_eq!(summary.unwrap().text, details(&original[..2 * through]));
            advances += 1;
        } else {
            assert_eq!(summary, previous);
        }
        assert_eq!(reply.omitted, 0);
        assert_eq!(through + reply.recent, n - 1);
        let final_call = calls.last().unwrap();
        assert_eq!(raw_context(final_call, summary), &original[2 * through..]);
        assert_eq!(details(final_call), details(&original));
        let answer = format!("@blue-{n} {}", "b".repeat(240));
        assert_eq!(reply.text, answer);
        store
            .commit_pair_with_summary(id, &pending.content, &reply.text, reply.summary.clone())
            .unwrap();
        original.push(Message {
            role: Role::Assistant,
            content: answer,
        });

        if n == 50 || n == 100 {
            drop(store);
            store = WorldStore::open(root.path()).unwrap();
            assert_eq!(store.threads()[&id].history(), original);
            assert!(summary.is_some());
            assert_eq!(store.threads()[&id].summary(), summary);
            assert_eq!(store.threads()[&other].history(), isolated);
            assert_eq!(store.threads()[&other].summary(), None);
        }
    }
    assert!(advances > 1);
}

#[test]
fn failed_compaction_replies_with_previous_summary_and_recent_pairs() {
    let root = tempfile::tempdir().unwrap();
    let mut store = WorldStore::open(root.path()).unwrap();
    let id = store.create("rook").unwrap();
    store.commit_pair(id, "@first", "@answer").unwrap();
    let previous = Summary {
        through: 1,
        text: "@first @answer".into(),
    };
    store
        .commit_pair_with_summary(id, "second", "reply", Some(previous.clone()))
        .unwrap();
    for n in 3..=50 {
        store
            .commit_pair(id, &user(n).content, &"x".repeat(240))
            .unwrap();
    }
    let thread = &store.threads()[&id];
    let mut history = thread.history().to_vec();
    history.push(user(51));
    let engine = SyntheticEngine {
        fail_compaction: true,
        ..Default::default()
    };
    let reply = prepare_reply(
        &engine,
        &history,
        thread.summary(),
        &AtomicBool::new(false),
        || {},
    )
    .unwrap();
    let calls = engine.calls.into_inner().unwrap();
    assert_eq!(calls.len(), 2);
    assert_ne!(calls[0].last(), history.last());
    assert_eq!(reply.summary.as_ref(), Some(&previous));
    assert!(reply.omitted > 0 && reply.recent > 0);
    assert_eq!(previous.through + reply.omitted + reply.recent, 50);
    assert_eq!(
        raw_context(&calls[1], Some(&previous)),
        &history[2 * (50 - reply.recent)..]
    );
    assert!(reply.text.starts_with("@blue-51 "));
    store
        .commit_pair_with_summary(id, &user(51).content, &reply.text, reply.summary)
        .unwrap();
    history.push(Message {
        role: Role::Assistant,
        content: reply.text,
    });
    drop(store);
    let reopened = WorldStore::open(root.path()).unwrap();
    assert_eq!(reopened.threads()[&id].history(), history);
    assert_eq!(reopened.threads()[&id].summary(), Some(&previous));
}
