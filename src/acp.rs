//! Transport-independent, single-use ACP v1 text turn. This module never starts an
//! agent. A future driver must enforce isolation, entitlement and I/O deadlines.

use serde::Deserialize;
use serde_json::{json, Value};

/// Maximum size of one newline-terminated frame, including the delimiter.
pub const MAX_FRAME: usize = 64 * 1024;
const MAX_INPUT: usize = 1024 * 1024;
const MAX_FRAMES: usize = 4096;
const MAX_REPLY: usize = 4096;

/// The next action after processing one complete agent frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// A complete outbound frame. Recheck cancellation before writing it.
    Send(Vec<u8>),
    /// Read another frame. Partial content is never exposed as a reply.
    Wait,
    /// The matching prompt finished successfully. No more frames are accepted.
    Complete(String),
}

/// Terminal failures, deliberately excluding raw peer messages and prompt text.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidInput,
    InvalidFrame,
    Unsupported,
    Limit,
    Remote,
    Closed,
}

enum Phase {
    Initialize,
    NewSession,
    Prompt { session: String, reply: String },
    Closed,
}

/// One isolated exchange, with no session resumption or automatic retries.
pub struct Turn {
    model: String,
    prompt: String,
    phase: Phase,
    remaining_bytes: usize,
    remaining_frames: usize,
}

fn frame(value: Value) -> Result<Vec<u8>, Error> {
    let mut bytes = serde_json::to_vec(&value).map_err(|_| Error::InvalidFrame)?;
    bytes.push(10);
    if bytes.len() > MAX_FRAME {
        return Err(Error::Limit);
    }
    Ok(bytes)
}

impl Turn {
    /// Prepare initialization only. The caller supplies an already scoped, bounded
    /// prompt and a reviewed model ID, not arbitrary conversation history.
    pub fn begin(model: &str, prompt: &str) -> Result<(Self, Vec<u8>), Error> {
        if model.len() > 256
            || model.trim().is_empty()
            || model.contains(char::is_control)
            || prompt.len() > 16384
            || prompt.trim().is_empty()
            || prompt.contains(char::from(0))
        {
            return Err(Error::InvalidInput);
        }
        let init = frame(
            json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{
                "protocolVersion":1, "clientCapabilities":{},
                "clientInfo":{"name":"inner-world","version":env!("CARGO_PKG_VERSION")}
            }}),
        )?;
        Ok((
            Self {
                model: model.into(),
                prompt: prompt.into(),
                phase: Phase::Initialize,
                remaining_bytes: MAX_INPUT,
                remaining_frames: MAX_FRAMES,
            },
            init,
        ))
    }

    /// Consume exactly one bounded stdio line. Any failure closes the turn, even
    /// when a subsequent frame would otherwise have completed a partial answer.
    pub fn receive(&mut self, line: &[u8]) -> Result<Step, Error> {
        let phase = std::mem::replace(&mut self.phase, Phase::Closed);
        if matches!(phase, Phase::Closed) {
            return Err(Error::Closed);
        }
        self.remaining_frames = self.remaining_frames.checked_sub(1).ok_or(Error::Limit)?;
        self.remaining_bytes = self
            .remaining_bytes
            .checked_sub(line.len())
            .ok_or(Error::Limit)?;
        if line.len() > MAX_FRAME {
            return Err(Error::Limit);
        }
        let body = line.strip_suffix(&[10]).ok_or(Error::InvalidFrame)?;
        if body.contains(&10) {
            return Err(Error::InvalidFrame);
        }
        match phase {
            Phase::Initialize => {
                let hello: Hello = response(body, 1)?;
                if hello.protocol_version != 1 || !hello.agent_capabilities.is_object() {
                    return Err(Error::Unsupported);
                }
                // The driver must mount an empty working directory at this sandbox path.
                let new = frame(json!({"jsonrpc":"2.0", "id":2, "method":"session/new",
                    "params":{"cwd":"/work", "mcpServers":[]}}))?;
                self.phase = Phase::NewSession;
                Ok(Step::Send(new))
            }
            Phase::NewSession => {
                let session: Session = response(body, 2)?;
                if !session.matches(&self.model) {
                    return Err(Error::Unsupported);
                }
                let prompt = frame(json!({"jsonrpc":"2.0", "id":3, "method":"session/prompt",
                    "params":{"sessionId":session.session_id, "prompt":[{"type":"text", "text":self.prompt}]}}))?;
                self.prompt.clear();
                self.phase = Phase::Prompt {
                    session: session.session_id,
                    reply: String::new(),
                };
                Ok(Step::Send(prompt))
            }
            Phase::Prompt { session, mut reply } => {
                if let Ok(Object(event)) = serde_json::from_slice::<Object<Notification>>(body) {
                    event.append(&session, &mut reply)?;
                    self.phase = Phase::Prompt { session, reply };
                    return Ok(Step::Wait);
                }
                let end: End = response(body, 3)?;
                if end.stop_reason != "end_turn" || reply.trim().is_empty() {
                    return Err(Error::Remote);
                }
                Ok(Step::Complete(reply))
            }
            Phase::Closed => Err(Error::Closed),
        }
    }

    /// Invalidate the turn immediately. Only an outstanding prompt needs an
    /// ACP cancellation notification. The driver still owns process cleanup.
    pub fn cancel(&mut self) -> Option<Vec<u8>> {
        let Phase::Prompt { session, .. } = std::mem::replace(&mut self.phase, Phase::Closed)
        else {
            return None;
        };
        frame(json!({"jsonrpc":"2.0", "method":"session/cancel", "params":{"sessionId":session}}))
            .ok()
    }
}

// Serde also accepts positional arrays for derived structs. ACP requires
// objects, including inside the result and nested notification payloads.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OnlyMap<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for OnlyMap<T> {
            type Value = Object<T>;

            fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                out.write_str("an ACP object")
            }

            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                map: M,
            ) -> Result<Self::Value, M::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Object)
            }
        }
        deserializer.deserialize_map(OnlyMap(std::marker::PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Response<T> {
    Success {
        jsonrpc: String,
        id: u32,
        result: Object<T>,
    },
    Failure {
        jsonrpc: String,
        id: u32,
        #[serde(rename = "error")]
        _error: serde::de::IgnoredAny,
    },
}

fn response<T: serde::de::DeserializeOwned>(body: &[u8], expected: u32) -> Result<T, Error> {
    let Object(message): Object<Response<T>> =
        serde_json::from_slice(body).map_err(|_| Error::InvalidFrame)?;
    match message {
        Response::Success {
            jsonrpc,
            id,
            result,
        } if jsonrpc == "2.0" && id == expected => Ok(result.0),
        Response::Failure { jsonrpc, id, .. } if jsonrpc == "2.0" && id == expected => {
            Err(Error::Remote)
        }
        _ => Err(Error::InvalidFrame),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hello {
    protocol_version: u32,
    agent_capabilities: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    session_id: String,
    #[serde(default)]
    config_options: Vec<Object<ConfigOption>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigOption {
    category: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    current_value: Value,
}

impl Session {
    fn matches(&self, model: &str) -> bool {
        let mut models = self
            .config_options
            .iter()
            .map(|Object(option)| option)
            .filter(|o| o.category.as_deref() == Some("model"));
        !self.session_id.trim().is_empty()
            && self.session_id.len() <= 256
            && !self.session_id.contains(char::is_control)
            && models
                .next()
                .is_some_and(|o| o.kind == "select" && o.current_value == model)
            && models.next().is_none()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notification {
    jsonrpc: String,
    method: String,
    params: Object<Update>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    session_id: String,
    update: Object<Chunk>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chunk {
    session_update: String,
    content: Object<Content>,
}

#[derive(Deserialize)]
struct Content {
    #[serde(rename = "type")]
    kind: String,
    text: String,
}

impl Notification {
    fn append(self, session: &str, reply: &mut String) -> Result<(), Error> {
        if self.jsonrpc != "2.0"
            || self.method != "session/update"
            || self.params.0.session_id != session
        {
            return Err(Error::InvalidFrame);
        }
        let Object(chunk) = self.params.0.update;
        let Object(content) = chunk.content;
        if content.kind != "text" || content.text.contains(char::from(0)) {
            return Err(Error::Unsupported);
        }
        match chunk.session_update.as_str() {
            "agent_thought_chunk" => Ok(()),
            "agent_message_chunk" => {
                if reply.len() + content.text.len() > MAX_REPLY {
                    return Err(Error::Limit);
                }
                reply.push_str(&content.text);
                Ok(())
            }
            _ => Err(Error::Unsupported),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct End {
    stop_reason: String,
}
