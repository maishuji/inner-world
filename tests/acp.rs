use carnet_echo::acp::{Error, Step, Turn};
use serde_json::{json, Value};

fn frame(value: Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(&value).unwrap();
    bytes.push(10);
    bytes
}

fn decode(bytes: &[u8]) -> Value {
    assert_eq!(bytes.last(), Some(&10));
    assert!(!bytes[..bytes.len() - 1].contains(&10));
    serde_json::from_slice(bytes).unwrap()
}

fn response(id: u32, result: Value) -> Vec<u8> {
    frame(json!({"jsonrpc":"2.0", "id":id, "result":result}))
}

fn update(id: &str, kind: &str, text: &str) -> Vec<u8> {
    frame(
        json!({"jsonrpc":"2.0", "method":"session/update", "params":{
            "sessionId":id, "update":{"sessionUpdate":kind, "content":{"type":"text", "text":text}}
        }}),
    )
}

fn option(model: &str) -> Value {
    json!({"id":"model", "name":"Model", "category":"model", "type":"select",
        "currentValue":model, "options":[{"value":model,"name":"Synthetic"}]})
}

fn initialized(model: &str) -> Turn {
    let (mut turn, init) = Turn::begin(model, "private\nquestion").unwrap();
    let init = decode(&init);
    assert_eq!(init["method"], "initialize");
    assert_eq!(init["id"], 1);
    assert_eq!(init["params"]["protocolVersion"], 1);
    assert_eq!(init["params"]["clientCapabilities"], json!({}));
    assert!(!init.to_string().contains("private"));
    let hello = response(1, json!({"protocolVersion":1, "agentCapabilities":{}}));
    let Step::Send(new) = turn.receive(&hello).unwrap() else {
        panic!()
    };
    assert_eq!(
        decode(&new),
        json!({"jsonrpc":"2.0","method":"session/new","id":2,
        "params":{"cwd":"/work", "mcpServers":[]}})
    );
    turn
}

fn prompting(model: &str) -> Turn {
    let mut turn = initialized(model);
    let session = response(
        2,
        json!({"sessionId":"fresh", "configOptions":[option(model)]}),
    );
    let Step::Send(prompt) = turn.receive(&session).unwrap() else {
        panic!()
    };
    assert_eq!(
        decode(&prompt),
        json!({"jsonrpc":"2.0","method":"session/prompt","id":3,
        "params":{"sessionId":"fresh", "prompt":[{"type":"text", "text":"private\nquestion"}]}})
    );
    turn
}

#[test]
fn one_prompt_after_model_confirmation_and_only_completed_assistant_text() {
    for model in ["fixture-a", "fixture-b"] {
        let mut turn = prompting(model);
        for (kind, text) in [
            ("agent_thought_chunk", "hidden"),
            ("agent_message_chunk", "Café"),
            ("agent_message_chunk", " !"),
        ] {
            assert_eq!(turn.receive(&update("fresh", kind, text)), Ok(Step::Wait));
        }
        let done = response(3, json!({"stopReason":"end_turn"}));
        assert_eq!(turn.receive(&done), Ok(Step::Complete("Café !".into())));
        assert_eq!(turn.receive(&done), Err(Error::Closed));
        assert_eq!(turn.cancel(), None);
    }
}

#[test]
fn missing_different_or_ambiguous_model_never_releases_the_prompt() {
    for options in [
        json!([]),
        json!([option("other")]),
        json!([option("a"), option("a")]),
    ] {
        let mut turn = initialized("a");
        let session = response(2, json!({"sessionId":"fresh","configOptions":options}));
        assert_eq!(turn.receive(&session), Err(Error::Unsupported));
        assert_eq!(turn.receive(&session), Err(Error::Closed));
    }
}

#[test]
fn cancellation_is_terminal_even_if_success_arrives_late() {
    let mut early = initialized("a");
    assert_eq!(early.cancel(), None);
    assert_eq!(early.receive(&[]), Err(Error::Closed));
    let mut turn = prompting("a");
    turn.receive(&update("fresh", "agent_message_chunk", "partial"))
        .unwrap();
    assert_eq!(
        decode(&turn.cancel().unwrap()),
        json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"fresh"}})
    );
    assert_eq!(turn.cancel(), None);
    assert_eq!(
        turn.receive(&response(3, json!({"stopReason":"end_turn"}))),
        Err(Error::Closed)
    );
}
