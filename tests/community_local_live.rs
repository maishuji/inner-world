//! Explicitly opted-in real local-model smoke check; never runs in the default suite.
use carnet_echo::community_local::{ChatEngine, Message, Ollama, Role};
use std::{sync::atomic::AtomicBool, time::Instant};

#[test]
#[ignore = "requires explicit CARNET_ECHO_LIVE_LOCAL=1 and local Ollama/qwen2.5:14b"]
fn real_local_model_describes_rook_and_its_fictional_interests() {
    assert_eq!(std::env::var("CARNET_ECHO_LIVE_LOCAL").as_deref(), Ok("1"));
    let model = std::env::var("CARNET_ECHO_TEST_LOCAL_MODEL")
        .unwrap_or_else(|_| carnet_echo::community_local::MODEL.to_owned());
    let reply = Ollama::reply_with_model(
        &model,
        &[Message {
            role: Role::User,
            content: "Qui es-tu, comment ton personnage est-il défini et à quels jeux joues-tu ?"
                .into(),
        }],
        &AtomicBool::new(false),
    )
    .expect("local model should answer the synthetic identity question");
    let text = reply.to_lowercase();
    assert!(
        text.contains("rook") && text.contains("inner world"),
        "{reply}"
    );
    assert!(
        text.contains("échecs") || text.contains("énigme"),
        "{reply}"
    );
    assert!(!text.contains("anthropic"), "{reply}");
    eprintln!("Synthetic identity reply: {reply}");
}

#[test]
#[ignore = "requires explicit CARNET_ECHO_LIVE_LOCAL=1 and local Ollama/qwen2.5:14b"]
fn real_local_model_completes_two_synthetic_turns() {
    assert_eq!(
        std::env::var("CARNET_ECHO_LIVE_LOCAL").as_deref(),
        Ok("1"),
        "set CARNET_ECHO_LIVE_LOCAL=1 to authorize two synthetic local inference requests"
    );
    let cancel = AtomicBool::new(false);
    let mut history = vec![Message {
        role: Role::User,
        content: "Essai fictif du POC : imaginons un rituel de fin de travail avec une tasse bleue. Propose une seule petite idée, en deux phrases maximum.".into(),
    }];
    for turn in 1..=2 {
        let start = Instant::now();
        let reply = Ollama
            .reply(&history, &cancel)
            .expect("local model should return a complete bounded assistant response");
        assert!(!reply.trim().is_empty());
        // Report transport evidence without printing conversation content.
        eprintln!(
            "Local synthetic turn {turn}: {} bytes, {:.2}s",
            reply.len(),
            start.elapsed().as_secs_f64()
        );
        history.push(Message {
            role: Role::Assistant,
            content: reply,
        });
        if turn == 1 {
            history.push(Message {
                role: Role::User,
                content: "Pour cet exemple fictif, propose une variante plus simple, en deux phrases maximum.".into(),
            });
        }
    }
}
