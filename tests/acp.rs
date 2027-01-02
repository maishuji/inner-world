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

#[test]
fn reject_wrong_version_id_and_remote_errors_before_session_setup() {
    for (bytes, error) in [
        (
            response(1, json!({"protocolVersion":2,"agentCapabilities":{}})),
            Error::Unsupported,
        ),
        (
            response(2, json!({"protocolVersion":1,"agentCapabilities":{}})),
            Error::InvalidFrame,
        ),
        (
            frame(json!({"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"sensitive"}})),
            Error::Remote,
        ),
    ] {
        let (mut turn, _) = Turn::begin("a", "hello").unwrap();
        assert_eq!(turn.receive(&bytes), Err(error));
        assert_eq!(turn.receive(&bytes), Err(Error::Closed));
    }
}

#[test]
fn unexpected_requests_events_or_bad_frames_discard_partial_output() {
    let done = response(3, json!({"stopReason":"end_turn"}));
    for bytes in [
        update("elsewhere", "agent_message_chunk", "foreign"),
        update("fresh", "tool_call", ""),
        update("fresh", "config_option_update", ""),
        frame(json!({"jsonrpc":"2.0","id":88,"method":"session/request_permission","params":{}})),
        response(3, json!({"stopReason":"max_tokens"})),
        frame(json!({"jsonrpc":"2.0","id":3,"error":{},"result":{"stopReason":"end_turn"}})),
        [done.clone(), done.clone()].concat(),
        done[..done.len() - 1].to_vec(),
        vec![0xff, 10],
        vec![32; 65537],
    ] {
        let mut turn = prompting("a");
        turn.receive(&update("fresh", "agent_message_chunk", "partial"))
            .unwrap();
        assert!(turn.receive(&bytes).is_err());
        assert_eq!(turn.receive(&done), Err(Error::Closed));
    }
}

#[test]
fn enforce_utf8_byte_limits_and_reject_empty_or_nul_text() {
    for invalid in [" ", "hi\0", &"é".repeat(8193)] {
        assert!(Turn::begin("a", invalid).is_err());
    }
    let done = response(3, json!({"stopReason":"end_turn"}));
    assert!(prompting("a").receive(&done).is_err());
    let mut turn = prompting("a");
    let full = "é".repeat(2048);
    turn.receive(&update("fresh", "agent_message_chunk", &full))
        .unwrap();
    assert_eq!(
        turn.receive(&update("fresh", "agent_message_chunk", "!")),
        Err(Error::Limit)
    );
    let mut turn = prompting("a");
    turn.receive(&update("fresh", "agent_message_chunk", &full))
        .unwrap();
    assert_eq!(turn.receive(&done), Ok(Step::Complete(full)));
}

#[test]
fn positional_session_data_never_releases_the_prompt() {
    for result in [
        json!(["fresh", [["model", "select", "a"]]]),
        json!({"sessionId":"fresh","configOptions":[["model","select","a"]]}),
    ] {
        let mut turn = initialized("a");
        assert_eq!(turn.receive(&response(2, result)), Err(Error::InvalidFrame));
        assert_eq!(
            turn.receive(&response(
                2,
                json!({"sessionId":"fresh","configOptions":[option("a")]})
            )),
            Err(Error::Closed)
        );
    }
}

#[test]
fn positional_notifications_cannot_contribute_text() {
    for event in [
        json!([
            "2.0",
            "session/update",
            ["fresh", ["agent_message_chunk", ["text", "injected"]]]
        ]),
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fresh","update":{"sessionUpdate":"agent_message_chunk","content":["text","injected"]}}}),
    ] {
        let mut turn = prompting("a");
        assert_eq!(turn.receive(&frame(event)), Err(Error::InvalidFrame));
        assert_eq!(
            turn.receive(&response(3, json!({"stopReason":"end_turn"}))),
            Err(Error::Closed)
        );
    }
}

#[test]
fn explicit_null_error_is_not_a_valid_success() {
    let mut turn = prompting("a");
    turn.receive(&update("fresh", "agent_message_chunk", "partial"))
        .unwrap();
    let mixed =
        frame(json!({"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"},"error":null}));
    assert_eq!(turn.receive(&mixed), Err(Error::InvalidFrame));
    assert_eq!(
        turn.receive(&response(3, json!({"stopReason":"end_turn"}))),
        Err(Error::Closed)
    );
}

#[test]
fn non_displayed_thoughts_also_consume_the_turn_budget() {
    let mut turn = prompting("a");
    let chunk = update("fresh", "agent_thought_chunk", &"x".repeat(60_000));
    for _ in 0..17 {
        assert_eq!(turn.receive(&chunk), Ok(Step::Wait));
    }
    assert_eq!(turn.receive(&chunk), Err(Error::Limit));
    assert_eq!(turn.receive(&chunk), Err(Error::Closed));
}
