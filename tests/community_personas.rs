use carnet_echo::community_memory::{Summary, Thread, WorldStore};
use std::io;

fn check_thread(thread: &Thread, persona: &str, tag: &str, markers: [bool; 2]) {
    assert_eq!(thread.persona_id(), persona);
    let turns: Vec<_> = thread
        .history()
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(turns, ["topic?", tag, "repeat?", tag]);
    assert_eq!(thread.summary(), Some(&summary(tag)));
    assert_eq!([thread.is_truncated(1), thread.is_truncated(2)], markers);
}

fn summary(tag: &str) -> Summary {
    Summary {
        through: 1,
        text: format!("Topic: {tag}"),
    }
}

#[test]
fn blocks_follow_personas_but_memory_follows_threads() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let mut store = WorldStore::open(root.path())?;
    let first = store.create("rook")?;
    let second = store.create("rook")?;
    let kit = store.create("kit")?;
    store.commit_reply(first, "topic?", "fern", None, true)?;
    store.commit_pair(second, "topic?", "oak")?;
    store.commit_pair(kit, "topic?", "pine")?;
    store.commit_pair_with_summary(first, "repeat?", "fern", Some(summary("fern")))?;
    store.commit_reply(second, "repeat?", "oak", Some(summary("oak")), true)?;
    store.archive(second)?;
    store.block("rook")?;
    drop(store);

    let mut store = WorldStore::open(root.path())?;
    store.restore(second)?;
    for id in [first, second] {
        assert!(store.commit_pair(id, "draft", "late reply").is_err());
    }
    store.commit_pair_with_summary(kit, "repeat?", "pine", Some(summary("pine")))?;
    check_thread(&store.threads()[&second], "rook", "oak", [false, true]);
    store.archive(second)?;
    store.delete_archived(second)?;
    drop(store);

    let mut store = WorldStore::open(root.path())?;
    assert_eq!(store.threads().len(), 2);
    assert!(store.blocked_personas().contains("rook"));
    check_thread(&store.threads()[&first], "rook", "fern", [true, false]);
    check_thread(&store.threads()[&kit], "kit", "pine", [false, false]);
    store.reset()?;
    drop(store);

    let store = WorldStore::open(root.path())?;
    assert!(store.threads().is_empty());
    assert!(store.blocked_personas().is_empty());
    Ok(())
}
