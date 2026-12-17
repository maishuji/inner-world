//! Explicitly opted-in real local-model smoke check; never runs in the default suite.
use carnet_echo::community_local::{
    prepare_reply, ChatEngine, Message, Ollama, Role, SelectedOllama,
};
use std::{sync::atomic::AtomicBool, time::Instant};

#[test]
#[ignore = "requires explicit CARNET_ECHO_LIVE_LOCAL=1 and an installed local model"]
fn real_local_model_recalls_a_synthetic_decision_after_compaction() {
    assert_eq!(std::env::var("CARNET_ECHO_LIVE_LOCAL").as_deref(), Ok("1"));
    let model = std::env::var("CARNET_ECHO_TEST_LOCAL_MODEL")
        .unwrap_or_else(|_| carnet_echo::community_local::MODEL.to_owned());
    let mut history = vec![Message {
        role: Role::User,
        content: "Décision importante pour notre atelier fictif : son nom exact est Tulipe-483. Garde ce nom pour la suite.".into(),
    }, Message { role: Role::Assistant, content: "D’accord pour ce nom.".into() }];
    for i in 1..=48 {
        history.push(Message { role: Role::User, content: format!("Exercice fictif {i} : imaginons une promenade au bord de la rivière. Quel petit détail observer pour un croquis ?") });
        history.push(Message { role: Role::Assistant, content: format!("Pour le croquis {i}, observe la lumière qui traverse les feuilles et les reflets des arbres sur la surface de l’eau.") });
    }
    history.push(Message {role: Role::User, content: "Quel nom exact avons-nous décidé de donner à notre atelier ? Réponds uniquement par le nom.".into()});
    let start = Instant::now();
    let reply = prepare_reply(
        &SelectedOllama(&model),
        &history,
        None,
        &AtomicBool::new(false),
        || {},
    )
    .expect("synthetic local memory request");
    let summary = reply.summary.expect("successful compaction");
    eprintln!(
        "{model}: {:.2}s, summarized {}, recent {}, omitted {}, summary bytes {}",
        start.elapsed().as_secs_f64(),
        summary.through,
        reply.recent,
        reply.omitted,
        summary.text.len()
    );
    assert!(summary.text.contains("Tulipe-483"));
    assert!(reply.text.contains("Tulipe-483"));
}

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
