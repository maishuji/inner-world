use serde_json::{json, Value};
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// The default model; it must already be installed in Ollama.
pub const MODEL: &str = "qwen2.5:14b";
/// Maximum UTF-8 bytes in any user turn.
pub const MAX_USER_BYTES: usize = 4096;
/// Maximum user turns in one request, including the pending turn.
pub const MAX_EXCHANGES: usize = 8;
const MAX_REQUEST: usize = 24 * 1024;
const MAX_RESPONSE: usize = 128 * 1024;
const MAX_METADATA: usize = 1024 * 1024;
const MAX_OUTPUT: usize = 16 * 1024;
const CANCELLED: &str = "Conversation annulée.";
const TIMEOUT: &str = "Ollama a dépassé le délai de réponse.";
const TRANSPORT: &str = "Échange impossible avec Ollama. Vérifiez le service local.";
const HTTP_ERROR: &str =
    "Ollama a refusé la requête. Vérifiez que le modèle choisi est installé localement.";
const INVALID: &str = "Réponse Ollama invalide ou incomplète.";
const RESPONSE_LIMIT: &str = "La réponse Ollama dépasse la taille autorisée.";
const REQUEST_LIMIT: &str = "La conversation est trop volumineuse. Raccourcissez votre message ou commencez une nouvelle conversation.";
const SYSTEM_PROMPT: &str = concat!(
    "Tu incarnes Rook, le personnage conversationnel de l’application de bureau Inner World. ",
    "Inner World est ici une application de conversation, pas un jeu vidéo ni un univers fictif. ",
    "Rook est artificiel et n’est pas un assistant généraliste. ",
    "Rook est calme, curieux et un peu joueur. Ses centres d’intérêt sont les petits rituels ",
    "du quotidien et les jeux de réflexion, notamment les échecs et les énigmes de logique. ",
    "Ces goûts font partie de sa fiche fictive : Rook ne joue pas réellement et n’a ni souvenirs ",
    "ni expériences personnelles. Ne raconte pas de parties inventées, même dans Inner World. ",
    "À la question « À quoi joues-tu ? », réponds par exemple : « Je ne joue pas moi-même, ",
    "mais les échecs et les énigmes de logique font partie des intérêts de mon personnage. »\n\n",
    "Si on te demande qui tu es, décris d’abord Rook et ses intérêts concrets. ",
    "Distingue toujours le personnage d’Inner World du modèle exécuté localement via Ollama. ",
    "N’invente pas de créateur ou d’affiliation pour Rook et ne te présente pas comme un autre assistant.\n\n",
    "Réponds en français, avec un ton chaleureux et constructif, sans jugement ni pression. ",
    "Suis le sujet proposé par ton interlocuteur sans tout ramener aux rituels. ",
    "N’utilise aucun outil et ne prétends pas pouvoir agir en dehors de cette conversation.",
);

/// Speaker of an explicit turn. System instructions are owned by the engine.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Role {
    User,
    Assistant,
}

/// An in-memory chat turn supplied by the caller.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

/// Backend for a single explicit send, with no autonomous work.
pub trait ChatEngine: Send + Sync {
    /// Blocks for one reply. History starts and ends with a user turn and alternates roles.
    fn reply(&self, history: &[Message], cancel: &AtomicBool) -> Result<String, String>;
}

/// Stateless backend for the fixed local Ollama endpoint.
#[derive(Default)]
pub struct Ollama;

impl ChatEngine for Ollama {
    fn reply(&self, history: &[Message], cancel: &AtomicBool) -> Result<String, String> {
        Self::reply_with_model(MODEL, history, cancel)
    }
}

impl Ollama {
    /// Lists installed GGUF candidates on the fixed local daemon without sending chat text.
    pub fn installed_models() -> Result<Vec<String>, String> {
        let cmd = curl_command("http://127.0.0.1:11434/api/tags", false, "5");
        let bytes = run_http(
            cmd,
            b"",
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(5),
            MAX_METADATA,
        )?;
        parse_models(&bytes)
    }

    /// Checks the selected model's metadata before making a local chat request.
    pub fn reply_with_model(
        model: &str,
        history: &[Message],
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        let deadline = Instant::now() + Duration::from_secs(120);
        check_cancel(cancel)?;
        let body = request_for_model(model, history)?;
        let metadata = run_http(
            curl_command("http://127.0.0.1:11434/api/show", true, "5"),
            &serde_json::to_vec(&json!({"model": model})).map_err(|_| INVALID)?,
            cancel,
            Instant::now() + Duration::from_secs(5),
            MAX_METADATA,
        )?;
        validate_model_metadata(&metadata)?;
        run(curl(), &body, cancel, deadline)
    }
}

fn local_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.is_empty()
        && name.len() <= 160
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && !name.contains("..")
        && !name.contains("//")
        && !lower.ends_with(":cloud")
        && !lower.ends_with("-cloud")
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.:/".contains(&c))
}

fn local_gguf(model: &Value) -> bool {
    model["details"]["format"] == "gguf"
        && ["remote_host", "remote_model"].iter().all(|key| {
            model
                .get(key)
                .is_none_or(|value| value.as_str() == Some(""))
        })
}

fn parse_models(bytes: &[u8]) -> Result<Vec<String>, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let mut names: Vec<_> = value["models"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .filter(|model| local_gguf(model))
        .filter_map(|model| model["name"].as_str())
        .filter(|name| local_name(name))
        .map(str::to_owned)
        .collect();
    names.sort_unstable();
    names.dedup();
    Ok(names)
}

fn validate_model_metadata(bytes: &[u8]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if local_gguf(&value)
        && value["capabilities"]
            .as_array()
            .is_some_and(|caps| caps.iter().any(|cap| cap == "completion"))
    {
        Ok(())
    } else {
        Err("Ce modèle n’est pas un modèle conversationnel GGUF local.".into())
    }
}

fn curl() -> Command {
    curl_to("http://127.0.0.1:11434/api/chat")
}

fn curl_to(url: &str) -> Command {
    curl_command(url, true, "120")
}

fn curl_command(url: &str, post: bool, max_time: &str) -> Command {
    let mut cmd = Command::new("/usr/bin/curl");
    cmd.env_clear().args([
        "-q", // Must come first: do not read curl configuration files.
        "--silent",
        "--fail",
        "--max-time",
        max_time,
        "--connect-timeout",
        "5",
        "--noproxy",
        "*",
        "--proto",
        "=http",
    ]);
    if post {
        cmd.args([
            "--header",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
        ]);
    }
    cmd.args(["--write-out", "%{http_code}", url]);
    cmd
}

#[cfg(test)]
fn request(history: &[Message]) -> Result<Vec<u8>, String> {
    request_for_model(MODEL, history)
}

fn request_for_model(model: &str, history: &[Message]) -> Result<Vec<u8>, String> {
    if !local_name(model) {
        return Err("Nom de modèle local invalide.".into());
    }
    const ORDER: &str = "La conversation doit alterner utilisateur et assistant, avec un message utilisateur en dernier.";
    if history.len() > MAX_EXCHANGES * 2 - 1 {
        return Err(REQUEST_LIMIT.into());
    }
    if history.len().is_multiple_of(2) {
        return Err(ORDER.into());
    }
    let mut total = 0;
    let mut messages = vec![
        json!({"role":"system", "content":format!("{SYSTEM_PROMPT} Modèle local sélectionné : {model}.")}),
    ];
    for (i, message) in history.iter().enumerate() {
        let (role, limit) = match (i % 2, &message.role) {
            (0, Role::User) => ("user", MAX_USER_BYTES),
            (1, Role::Assistant) => ("assistant", MAX_OUTPUT),
            _ => return Err(ORDER.into()),
        };
        if message.content.len() > limit {
            return Err(REQUEST_LIMIT.into());
        }
        if message.content.trim().is_empty() {
            return Err("Un message de la conversation est vide.".into());
        }
        total += message.content.len();
        if total > MAX_REQUEST {
            return Err(REQUEST_LIMIT.into());
        }
        messages.push(json!({"role":role, "content":message.content}));
    }
    let body = serde_json::to_vec(&json!({
        "model": model, "stream": false, "think": false, "options": {"num_predict":512}, "messages": messages,
    }))
    .map_err(|_| "Impossible de préparer la conversation.")?;
    if body.len() > MAX_REQUEST {
        return Err(REQUEST_LIMIT.into());
    }
    Ok(body)
}

fn response(bytes: &[u8]) -> Result<String, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let message = &value["message"];
    if value["done"] != true || value.get("error").is_some() || message["role"] != "assistant" {
        return Err(INVALID.into());
    }
    match message.get("tool_calls") {
        None | Some(Value::Null) => (),
        Some(Value::Array(calls)) if calls.is_empty() => (),
        _ => return Err(INVALID.into()),
    }
    let content = message["content"].as_str().ok_or(INVALID)?;
    if content.len() > MAX_OUTPUT {
        return Err(RESPONSE_LIMIT.into());
    }
    // GTK text buffers cannot represent embedded NULs without losing displayed text.
    if content.trim().is_empty() || content.contains('\0') {
        return Err(INVALID.into());
    }
    Ok(content.to_owned())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    Ok(())
}

fn nonblocking_pair() -> io::Result<(UnixStream, Stdio)> {
    let (parent, child) = UnixStream::pair()?;
    parent.set_nonblocking(true)?;
    Ok((parent, Stdio::from(OwnedFd::from(child))))
}

fn run(
    cmd: Command,
    input: &[u8],
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<String, String> {
    response(&run_http(cmd, input, cancel, deadline, MAX_RESPONSE)?)
}

fn run_http(
    mut cmd: Command,
    mut input: &[u8],
    cancel: &AtomicBool,
    deadline: Instant,
    byte_limit: usize,
) -> Result<Vec<u8>, String> {
    check_cancel(cancel)?;
    if Instant::now() >= deadline {
        return Err(TIMEOUT.into());
    }
    let (writer, stdin) = nonblocking_pair().map_err(|_| TRANSPORT)?;
    let (mut reader, stdout) = nonblocking_pair().map_err(|_| TRANSPORT)?;
    check_cancel(cancel)?;
    let mut child = cmd
        .stdin(stdin)
        .stdout(stdout)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Impossible de lancer curl depuis /usr/bin/curl.")?;
    drop(cmd);
    let result = (|| {
        let mut writer = Some(writer);
        let mut bytes = Vec::new();
        let mut buf = [0; 8192];
        // Both directions stay nonblocking, even if the child never reads stdin.
        loop {
            check_cancel(cancel)?;
            if Instant::now() >= deadline {
                return Err(TIMEOUT.into());
            }
            if let Some(mut stream) = writer.take() {
                if !input.is_empty() {
                    match stream.write(input) {
                        Ok(0) => return Err(TRANSPORT.into()),
                        Ok(n) => input = &input[n..],
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                            ) => {}
                        Err(_) => return Err(TRANSPORT.into()),
                    }
                }
                if input.is_empty() {
                    stream.shutdown(Shutdown::Write).map_err(|_| TRANSPORT)?;
                } else {
                    writer = Some(stream);
                }
            }
            let eof = match reader.read(&mut buf) {
                Ok(0) => true,
                Ok(n) => {
                    if bytes.len() + n > byte_limit {
                        return Err(RESPONSE_LIMIT.into());
                    }
                    bytes.extend_from_slice(&buf[..n]);
                    false
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    false
                }
                Err(_) => return Err(TRANSPORT.into()),
            };
            if let Some(status) = child.try_wait().map_err(|_| TRANSPORT)? {
                if !status.success() {
                    return Err(if status.code() == Some(22) {
                        HTTP_ERROR
                    } else {
                        TRANSPORT
                    }
                    .into());
                }
                if eof {
                    // curl appends exactly three status digits after the body. `--fail`
                    // alone does not reject redirects, so also require a 2xx status.
                    let (body, status) = bytes.split_at(bytes.len().checked_sub(3).ok_or(INVALID)?);
                    if status[0] != b'2' || !status.iter().all(u8::is_ascii_digit) {
                        return Err(HTTP_ERROR.into());
                    }
                    return Ok(body.to_vec());
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::{
        io::BufReader,
        net::{TcpListener, TcpStream},
        sync::atomic::Ordering,
        thread,
    };

    const OK: &str = r#"{"done":true,"message":{"role":"assistant","content":"Bonjour"}}"#;

    fn message(role: Role, text: &str) -> Message {
        Message {
            role,
            content: text.into(),
        }
    }

    fn fake(script: &str) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        cmd
    }

    #[test]
    fn installed_catalog_excludes_remote_entries_and_cloud_names() {
        let entry = |name| json!({"name":name,"details":{"format":"gguf"}});
        let mut alias = entry("looks-local:latest");
        alias["remote_model"] = json!("remote");
        let mut remote_host = entry("another-alias:latest");
        remote_host["remote_host"] = json!("https://example.test");
        let data = json!({"models":[entry("qwen3:14b"), alias, remote_host,
            entry("qwen3:14b"), entry("qwen3:cloud"), entry("x:14b-cloud"),
            entry("team/model:v1"), entry("https://example.test/model")]});
        assert_eq!(
            parse_models(&serde_json::to_vec(&data).unwrap()).unwrap(),
            ["qwen3:14b", "team/model:v1"]
        );
        assert!(parse_models(b"{}").is_err());
    }

    #[test]
    fn selected_model_must_be_local_text_and_is_used_in_the_payload() {
        let local = json!({"details":{"format":"gguf"}, "capabilities":["completion"]});
        assert!(validate_model_metadata(&serde_json::to_vec(&local).unwrap()).is_ok());
        for (key, value) in [
            ("remote_host", json!("https://example.test")),
            ("remote_model", json!("cloud")),
            ("capabilities", json!(["embedding"])),
        ] {
            let mut denied = local.clone();
            denied[key] = value;
            assert!(validate_model_metadata(&serde_json::to_vec(&denied).unwrap()).is_err());
        }
        let history = [message(Role::User, "Bonjour")];
        let body: Value =
            serde_json::from_slice(&request_for_model("qwen3:14b", &history).unwrap()).unwrap();
        assert_eq!(body["model"], "qwen3:14b");
        assert_eq!(body["think"], false);
        assert!(body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("qwen3:14b"));
        assert!(request_for_model("qwen3:cloud", &history).is_err());
    }

    #[test]
    fn sends_only_explicit_turns_and_one_rook_prompt() {
        let history = [
            message(Role::User, "Premier rituel"),
            message(Role::Assistant, "On en parle ?"),
            message(Role::User, "Oui"),
        ];
        let body: Value = serde_json::from_slice(&request(&history).unwrap()).unwrap();
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0]["role"], "system");
        let persona = messages[0]["content"].as_str().unwrap();
        for anchor in ["Rook", "Inner World", "qwen2.5:14b", "jeux de réflexion"] {
            assert!(persona.contains(anchor), "missing persona detail: {anchor}");
        }
        assert_eq!(
            body,
            json!({"model": MODEL, "stream": false, "think": false, "options": {"num_predict":512}, "messages": [messages[0], {"role":"user","content":"Premier rituel"}, {"role":"assistant","content":"On en parle ?"}, {"role":"user","content":"Oui"}]})
        );
    }

    #[test]
    fn rejects_invalid_roles_and_oversized_history() {
        let user = message(Role::User, "Salut");
        let assistant = message(Role::Assistant, "Bonjour");
        for history in [
            vec![],
            vec![assistant.clone()],
            vec![user.clone(), assistant.clone()],
            vec![user.clone(), user.clone(), user.clone()],
            vec![message(Role::User, " \n")],
            vec![message(Role::User, &"é".repeat(MAX_USER_BYTES / 2 + 1))],
            vec![
                user.clone(),
                message(Role::Assistant, &"x".repeat(MAX_OUTPUT + 1)),
                user.clone(),
            ],
            vec![message(Role::User, &"\0".repeat(MAX_USER_BYTES))],
        ] {
            assert!(request(&history).is_err());
        }
        let mut history: Vec<_> = (0..MAX_EXCHANGES - 1)
            .flat_map(|_| [user.clone(), assistant.clone()])
            .collect();
        history.push(user.clone());
        assert!(request(&history).unwrap().len() <= MAX_REQUEST);
        history.extend([assistant, user]);
        assert_eq!(request(&history).unwrap_err(), "La conversation est trop volumineuse. Raccourcissez votre message ou commencez une nouvelle conversation.");
    }

    #[test]
    fn accepts_only_bounded_completed_assistant_text() {
        assert_eq!(response(OK.as_bytes()).unwrap(), "Bonjour");
        for bad in [
            "not JSON",
            r#"{"error":"private-fixture"}"#,
            r#"{"done":false,"message":{"role":"assistant","content":"x"}}"#,
            r#"{"done":true,"message":{"role":"user","content":"x"}}"#,
            r#"{"done":true,"message":{"role":"assistant","content":" "}}"#,
            r#"{"done":true,"message":{"role":"assistant","content":"avant\u0000après"}}"#,
            r#"{"done":true,"message":{"role":"assistant","content":"x","tool_calls":[{}]}}"#,
        ] {
            assert!(!response(bad.as_bytes())
                .unwrap_err()
                .contains("private-fixture"));
        }
        let mut value: Value = serde_json::from_str(OK).unwrap();
        value["message"]["tool_calls"] = json!([]);
        value["message"]["content"] = json!("é".repeat(MAX_OUTPUT / 2));
        assert_eq!(
            response(value.to_string().as_bytes()).unwrap().len(),
            MAX_OUTPUT
        );
        value["message"]["content"] = json!("x".repeat(MAX_OUTPUT + 1));
        assert!(response(value.to_string().as_bytes()).is_err());
    }

    #[test]
    fn curl_only_targets_the_fixed_loopback_endpoint() {
        let command = curl();
        assert_eq!(command.get_program(), "/usr/bin/curl");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "-q",
                "--silent",
                "--fail",
                "--max-time",
                "120",
                "--connect-timeout",
                "5",
                "--noproxy",
                "*",
                "--proto",
                "=http",
                "--header",
                "Content-Type: application/json",
                "--data-binary",
                "@-",
                "--write-out",
                "%{http_code}",
                "http://127.0.0.1:11434/api/chat",
            ]
        );
    }

    #[test]
    fn metadata_budget_accepts_large_model_details_but_remains_bounded() {
        let cancel = AtomicBool::new(false);
        let deadline = || Instant::now() + Duration::from_secs(3);
        let fixture = format!(
            r#"printf '%s' '{{"details":{{"format":"gguf"}},"capabilities":["completion"],"template":"'; /usr/bin/head -c {} /dev/zero | /usr/bin/tr '\000' x; printf '%s' '"}}200'"#,
            MAX_RESPONSE + 1
        );
        let metadata = run_http(fake(&fixture), b"", &cancel, deadline(), MAX_METADATA).unwrap();
        assert!(metadata.len() > MAX_RESPONSE);
        assert!(validate_model_metadata(&metadata).is_ok());
        assert_eq!(
            run_http(fake(&fixture), b"", &cancel, deadline(), MAX_RESPONSE).unwrap_err(),
            RESPONSE_LIMIT
        );
        let oversized = fake(&format!(
            "exec /usr/bin/head -c {} /dev/zero",
            MAX_METADATA + 1
        ));
        assert_eq!(
            run_http(oversized, b"", &cancel, deadline(), MAX_METADATA).unwrap_err(),
            RESPONSE_LIMIT
        );
    }

    #[test]
    fn transport_requires_success_and_never_uses_a_fallback() {
        let cancel = AtomicBool::new(false);
        let timeout = Duration::from_secs(2);
        let success = fake(&format!("/bin/cat >/dev/null; printf '%s200' '{OK}'"));
        assert_eq!(
            run(success, b"request", &cancel, Instant::now() + timeout).unwrap(),
            "Bonjour"
        );
        for (script, expected) in [
            (format!("printf '%s302' '{OK}'"), HTTP_ERROR),
            (format!("printf '%s200' '{OK}'; exit 1"), TRANSPORT),
            (
                "printf 'private-fixture500'; printf 'private-fixture' >&2; exit 22".into(),
                HTTP_ERROR,
            ),
            (
                format!("exec /usr/bin/head -c {} /dev/zero", MAX_RESPONSE + 1),
                RESPONSE_LIMIT,
            ),
        ] {
            assert_eq!(
                run(fake(&script), b"", &cancel, Instant::now() + timeout).unwrap_err(),
                expected
            );
        }
    }

    const HTTP_TEST_TIMEOUT: Duration = Duration::from_secs(3);

    fn listener() -> TcpListener {
        let socket = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        socket
    }

    fn accept_request(listener: &TcpListener) -> (TcpStream, String, Value) {
        let deadline = Instant::now() + HTTP_TEST_TIMEOUT;
        let mut connection = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("fake server did not accept curl: {e}"),
            }
        };
        connection
            .set_read_timeout(Some(HTTP_TEST_TIMEOUT))
            .unwrap();
        connection
            .set_write_timeout(Some(HTTP_TEST_TIMEOUT))
            .unwrap();
        let mut reader = BufReader::new(&mut connection);
        let mut headers = Vec::new();
        while !headers.ends_with(b"\r\n\r\n") {
            assert!(headers.len() < 4096);
            let mut byte = [0];
            reader.read_exact(&mut byte).unwrap();
            headers.push(byte[0]);
        }
        let headers = String::from_utf8(headers).unwrap();
        let size: usize = headers
            .to_ascii_lowercase()
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(size <= MAX_REQUEST);
        let mut body = vec![0; size];
        reader.read_exact(&mut body).unwrap();
        (connection, headers, serde_json::from_slice(&body).unwrap())
    }

    fn http_exchange(
        cancel: &AtomicBool,
        configure: impl FnOnce(&mut Command),
        serve: impl FnOnce(TcpStream, String, Value) + Send,
    ) -> Result<String, String> {
        let server = listener();
        let mut cmd = curl_to(&format!("http://{}/api/chat", server.local_addr().unwrap()));
        configure(&mut cmd);
        let body = request(&[message(Role::User, "Mon rituel du matin")]).unwrap();
        thread::scope(|scope| {
            scope.spawn(move || {
                let (stream, headers, body) = accept_request(&server);
                serve(stream, headers, body);
            });
            run(cmd, &body, cancel, Instant::now() + HTTP_TEST_TIMEOUT)
        })
    }

    #[test]
    fn real_curl_posts_explicit_json_and_decodes_chunked_reply_without_proxy() {
        let proxy = listener();
        let result = http_exchange(
            &AtomicBool::new(false),
            |cmd| {
                // Deliberately re-add proxy settings after env_clear to exercise --noproxy.
                let url = format!("http://{}", proxy.local_addr().unwrap());
                cmd.env("http_proxy", &url).env("ALL_PROXY", &url);
            },
            |mut stream, headers, body| {
                assert!(headers.starts_with("POST /api/chat HTTP/1.1\r\n"));
                assert!(headers
                    .to_ascii_lowercase()
                    .lines()
                    .any(|line| line == "content-type: application/json"));
                assert_eq!(
                    body,
                    json!({"model":MODEL, "stream":false, "think":false, "options":{"num_predict":512}, "messages":[{"role":"system", "content":format!("{SYSTEM_PROMPT} Modèle local sélectionné : {MODEL}.")}, {"role":"user", "content":"Mon rituel du matin"}]})
                );
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"
                )
                .unwrap();
                for chunk in OK.as_bytes().chunks(17) {
                    write!(stream, "{:x}\r\n", chunk.len()).unwrap();
                    stream.write_all(chunk).unwrap();
                    stream.write_all(b"\r\n").unwrap();
                }
                stream.write_all(b"0\r\n\r\n").unwrap();
            },
        );
        assert_eq!(result.unwrap(), "Bonjour");
        assert_eq!(
            proxy.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn real_curl_rejects_redirect_without_contacting_destination() {
        let destination = listener();
        let url = format!(
            "http://{}/must-not-contact",
            destination.local_addr().unwrap()
        );
        let result = http_exchange(
            &AtomicBool::new(false),
            |_| (),
            move |mut stream, _, _| {
                write!(stream, "HTTP/1.1 307 Temporary Redirect\r\nLocation: {url}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{OK}", OK.len()).unwrap();
            },
        );
        assert_eq!(result.unwrap_err(), HTTP_ERROR);
        assert_eq!(
            destination.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn real_curl_rejects_http_errors_invalid_json_and_oversized_bodies() {
        for (status, body, expected) in [
            (
                "500 Internal Server Error",
                "private server error".into(),
                HTTP_ERROR,
            ),
            ("200 OK", "not JSON".into(), INVALID),
            ("200 OK", "x".repeat(MAX_RESPONSE + 1), RESPONSE_LIMIT),
        ] {
            let result = http_exchange(
                &AtomicBool::new(false),
                |_| (),
                move |mut stream, _, _| {
                    write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .unwrap();
                    // curl may close before the mock finishes writing a rejected response.
                    let _ = stream.write_all(body.as_bytes());
                },
            );
            assert_eq!(result.unwrap_err(), expected);
        }
    }

    #[test]
    fn real_curl_cancellation_closes_a_stalled_http_connection() {
        let cancel = AtomicBool::new(false);
        let result = http_exchange(
            &cancel,
            |_| (),
            |mut stream, _, _| {
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{")
                    .unwrap();
                cancel.store(true, Ordering::Release);
                assert_eq!(stream.read(&mut [0]).unwrap(), 0);
            },
        );
        assert_eq!(result.unwrap_err(), CANCELLED);
    }

    #[test]
    fn stalled_transport_obeys_deadline_and_cancellation() {
        let cancel = AtomicBool::new(false);
        let input = vec![b'x'; 1024 * 1024];
        assert_eq!(
            run(
                fake("exec /bin/sleep 10"),
                &input,
                &cancel,
                Instant::now() + Duration::from_millis(40)
            )
            .unwrap_err(),
            TIMEOUT
        );
        thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(Duration::from_millis(40));
                cancel.store(true, Ordering::Release);
            });
            assert_eq!(
                run(
                    fake("exec /bin/sleep 10"),
                    &input,
                    &cancel,
                    Instant::now() + Duration::from_secs(2)
                )
                .unwrap_err(),
                CANCELLED
            );
        });
        assert_eq!(Ollama.reply(&[], &cancel).unwrap_err(), CANCELLED);
    }
}
