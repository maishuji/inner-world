/// Explicit opt-in: sends only this synthetic note and uses subscription quota.
#[test]
#[ignore]
fn synthetic_subscription_request() {
    let tags = carnet_echo::codex::suggest(
        "Dans mon potager fictif, je plante du basilic et je récolte des tomates.",
        &std::sync::atomic::AtomicBool::new(false),
    )
    .expect("isolated subscription request");
    assert!(!tags.is_empty());
}
