//! Per-operation SearXNG lifetime. Explicit ports never touch Docker.
use super::{check_cancel, curl_command, AtomicBool, Duration, Instant, Value};
use std::{
    io::{self, Read},
    process::{Command, Stdio},
    thread,
};

const IMAGE: &str =
    "searxng/searxng@sha256:56b2e6d3c3d1ba7dc91d85404a84fadf9138e7ccb88bdd55571f2840390354e6";
const DOCKER: &str = "Docker local indisponible. Vérifiez /usr/bin/docker, le démon et les droits sur /var/run/docker.sock.";
const START: &str =
    "Démarrage de SearXNG impossible. Vérifiez les ressources et le réseau Docker local.";
const HEALTH: &str = "SearXNG ne répond pas. Vérifiez le port local et /healthz.";
const JSON: &str = "SearXNG : activez le format JSON dans search.formats et vérifiez /search.";
const TIMEOUT: &str = "Délai dépassé. Vérifiez Docker ou le service SearXNG local.";
const INIT: &str = r#"import os, secrets, pathlib
os.umask(0o077)
pathlib.Path('/etc/searxng/settings.yml').write_text('''use_default_settings: true
server:
  secret_key: "''' + secrets.token_hex(32) + '''"
  method: POST
  image_proxy: false
search:
  formats: [html, json]
  autocomplete: ''
''')
os.execl('/usr/local/searxng/entrypoint.sh', 'entrypoint.sh')"#;

/// Check readiness and JSON support without submitting any search terms.
pub fn probe(port: Option<u16>, cancel: &AtomicBool) -> Result<(), String> {
    with_service(port, cancel, |_| Ok(()))
}

pub(super) fn with_service<T>(
    port: Option<u16>,
    cancel: &AtomicBool,
    action: impl FnOnce(u16) -> Result<T, String>,
) -> Result<T, String> {
    check_cancel(cancel)?;
    let deadline = Instant::now() + Duration::from_secs(if port.is_some() { 5 } else { 30 });
    let mut owned = None;
    let result = (|| {
        let port = match port {
            Some(0) => return Err("Choisissez un port SearXNG entre 1 et 65535.".into()),
            Some(port) => port,
            None => {
                docker(
                    &["image", "inspect", "--format", "{{.Id}}", IMAGE],
                    cancel,
                    deadline,
                    DOCKER,
                )?;
                owned
                    .insert(Container::new(docker)?)
                    .start(cancel, deadline)?
            }
        };
        loop {
            let mut cmd = curl_command(&format!("http://127.0.0.1:{port}/healthz"), false, "2");
            cmd.args(["--output", "/dev/null"]);
            let health = output(cmd, cancel, deadline, HEALTH);
            check_cancel(cancel)?;
            if health.as_deref() == Ok("200") {
                break;
            }
            if owned.is_none() || Instant::now() >= deadline {
                return Err(HEALTH.into());
            }
            thread::sleep(Duration::from_millis(100));
        }
        // SearXNG checks format support before rejecting the empty query.
        let mut cmd = curl_command(&format!("http://127.0.0.1:{port}/search"), false, "3");
        cmd.args(["--no-fail", "--data", "format=json&q="]);
        if !empty_response(&output(cmd, cancel, deadline, JSON)?) {
            return Err(JSON.into());
        }
        check_cancel(cancel)?;
        action(port)
    })();
    if let Some(mut container) = owned {
        container.cleanup()?;
    }
    check_cancel(cancel)?;
    result
}

fn empty_response(reply: &str) -> bool {
    reply
        .strip_suffix("400")
        .and_then(|body| serde_json::from_str::<Value>(body).ok())
        .is_some_and(|v| {
            v["error"]
                .as_str()
                .is_some_and(|error| !error.trim().is_empty())
        })
}

fn binding(text: &str) -> Result<u16, String> {
    text.trim()
        .strip_prefix("127.0.0.1:")
        .and_then(|s| s.parse().ok())
        .filter(|p| *p != 0)
        .ok_or_else(|| {
            "Port Docker invalide. Vérifiez la publication sur 127.0.0.1 uniquement.".into()
        })
}

struct Container<F: FnMut(&[&str], &AtomicBool, Instant, &str) -> Result<String, String>> {
    run: F,
    name: String,
    id: Option<String>,
    armed: bool,
    create_timed_out: bool,
}

impl<F: FnMut(&[&str], &AtomicBool, Instant, &str) -> Result<String, String>> Container<F> {
    fn new(run: F) -> Result<Self, String> {
        let mut bytes = [0; 16];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut bytes))
            .map_err(|_| START)?;
        Ok(Self {
            run,
            name: format!("carnet-echo-{:032x}", u128::from_be_bytes(bytes)),
            id: None,
            armed: false,
            create_timed_out: false,
        })
    }

    fn start(&mut self, cancel: &AtomicBool, deadline: Instant) -> Result<u16, String> {
        check_cancel(cancel)?;
        if Instant::now() >= deadline {
            return Err(TIMEOUT.into());
        }
        self.armed = true;
        let label = format!("carnet-echo.owner={}", self.name);
        let created = (self.run)(
            &[
                "create",
                "--pull=never",
                "--rm",
                "--name",
                &self.name,
                "--label",
                &label,
                "--user=977:977",
                "--publish=127.0.0.1::8080",
                "--read-only",
                "--cap-drop=ALL",
                "--security-opt=no-new-privileges:true",
                "--log-driver=none",
                "--tmpfs=/tmp:uid=977,gid=977,mode=0700,size=64m",
                "--tmpfs=/etc/searxng:uid=977,gid=977,mode=0700,size=1m",
                "--tmpfs=/var/cache/searxng:uid=977,gid=977,mode=0700,size=128m",
                "--env=PYTHONDONTWRITEBYTECODE=1",
                "--env=GRANIAN_WORKERS=1",
                "--entrypoint=/usr/local/searxng/.venv/bin/python",
                IMAGE,
                "-c",
                INIT,
            ],
            // Killing the CLI does not cancel the daemon's create transaction.
            &AtomicBool::new(false),
            deadline,
            START,
        )
        .inspect_err(|err| self.create_timed_out = err == TIMEOUT)?;
        let id = valid_id(&created).ok_or(START)?;
        self.id = Some(id.to_owned());
        check_cancel(cancel)?;
        (self.run)(&["start", id], cancel, deadline, START)?;
        binding(&(self.run)(
            &["port", id, "8080/tcp"],
            cancel,
            deadline,
            START,
        )?)
    }

    fn cleanup(&mut self) -> Result<(), String> {
        self.cleanup_until(Instant::now() + Duration::from_secs(5))
    }

    fn cleanup_until(&mut self, deadline: Instant) -> Result<(), String> {
        if !self.armed {
            return Ok(());
        }
        self.armed = false;
        let cancel = AtomicBool::new(false);
        let error = format!(
            "Nettoyage Docker non confirmé. Vérifiez le conteneur {}.",
            self.name
        );
        if self.id.is_none() {
            let label = format!("label=carnet-echo.owner={}", self.name);
            // Reserve the last second for removal. A timed-out create may still
            // appear after an empty listing, even after the final poll.
            let lookup_deadline = deadline - Duration::from_secs(1);
            loop {
                if Instant::now() >= lookup_deadline {
                    return Err(error);
                }
                let ids = (self.run)(
                    &["ps", "--all", "--quiet", "--no-trunc", "--filter", &label],
                    &cancel,
                    lookup_deadline,
                    DOCKER,
                );
                match ids {
                    Ok(ids) if !ids.trim().is_empty() => {
                        self.id = Some(valid_id(&ids).ok_or_else(|| error.clone())?.to_owned());
                        break;
                    }
                    Ok(_) if !self.create_timed_out => return Ok(()),
                    Err(_) if !self.create_timed_out => return Err(error),
                    _ => thread::sleep(
                        Duration::from_millis(100)
                            .min(lookup_deadline.saturating_duration_since(Instant::now())),
                    ),
                }
            }
        }
        if let Some(id) = &self.id {
            (self.run)(&["rm", "--force", id], &cancel, deadline, DOCKER).map_err(|_| error)?;
        }
        Ok(())
    }
}

impl<F: FnMut(&[&str], &AtomicBool, Instant, &str) -> Result<String, String>> Drop
    for Container<F>
{
    fn drop(&mut self) {
        if self.armed {
            let _ = self.cleanup();
        }
    }
}

fn valid_id(text: &str) -> Option<&str> {
    let id = text.trim();
    (id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
}

fn docker(
    args: &[&str],
    cancel: &AtomicBool,
    deadline: Instant,
    failure: &str,
) -> Result<String, String> {
    let mut cmd = Command::new("/usr/bin/docker");
    cmd.env_clear()
        .args([
            "--host=unix:///var/run/docker.sock",
            "--config=/proc/self/no-docker-config",
        ])
        .args(args);
    output(cmd, cancel, deadline, failure)
}

// Only small control responses are expected. Never wait on a pipe or expose raw stderr.
fn output(
    mut cmd: Command,
    cancel: &AtomicBool,
    deadline: Instant,
    failure: &str,
) -> Result<String, String> {
    check_cancel(cancel)?;
    if Instant::now() >= deadline {
        return Err(TIMEOUT.into());
    }
    let (mut stdout, out) = super::super::nonblocking_pair().map_err(|_| failure)?;
    let (mut stderr, err) = super::super::nonblocking_pair().map_err(|_| failure)?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|_| failure)?;
    drop(cmd);
    let result = (|| {
        let mut body = Vec::new();
        let mut errors = Vec::new();
        loop {
            check_cancel(cancel)?;
            if Instant::now() >= deadline {
                return Err(TIMEOUT.into());
            }
            let status = child.try_wait().map_err(|_| failure)?;
            for (stream, bytes) in [(&mut stdout, &mut body), (&mut stderr, &mut errors)] {
                match stream.take(16385).read_to_end(bytes) {
                    Err(e) if e.kind() != io::ErrorKind::WouldBlock => return Err(failure.into()),
                    _ if bytes.len() > 16384 => return Err(failure.into()),
                    _ => {}
                }
            }
            if let Some(status) = status {
                if status.success() {
                    return String::from_utf8(body).map_err(|_| failure.into());
                }
                let message = String::from_utf8_lossy(&errors);
                if message.contains("No such image") || message.contains("No such object") {
                    return Err(format!(
                        "Image SearXNG absente. Installez localement {IMAGE}."
                    ));
                }
                if message.contains("docker.sock") {
                    return Err(DOCKER.into());
                }
                return Err(failure.into());
            }
            thread::sleep(Duration::from_millis(20));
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

    #[test]
    fn cancellation_during_create_records_id_before_stopping() {
        let cancel = AtomicBool::new(false);
        let id = "a".repeat(64);
        let mut calls = Vec::new();
        let mut container = Container::new(|args, flag, _, _| {
            calls.push(args[0].to_owned());
            if args[0] == "create" {
                cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                check_cancel(flag)?;
                return Ok(id.clone());
            }
            check_cancel(flag)?;
            if args == ["rm", "--force", &id] {
                Ok(String::new())
            } else {
                Err(START.into())
            }
        })
        .unwrap();
        let result = container.start(&cancel, Instant::now() + Duration::from_secs(1));
        let cleanup = container.cleanup();
        drop(container);
        assert_eq!(result.unwrap_err(), check_cancel(&cancel).unwrap_err());
        assert_eq!(cleanup, Ok(()));
        assert_eq!(calls, ["create", "rm"]);
    }

    #[test]
    fn timeout_reconciles_late_ownership_before_removal() {
        let id = "b".repeat(64);
        let mut polls = 0;
        let mut removed = false;
        let mut container = Container::new(|args, _, _, _| match args[0] {
            "create" => Err(TIMEOUT.into()),
            "ps" => {
                polls += 1;
                Ok(if polls == 1 {
                    String::new()
                } else {
                    id.clone()
                })
            }
            "rm" => {
                removed = args == ["rm", "--force", &id];
                Ok(String::new())
            }
            _ => Err(START.into()),
        })
        .unwrap();
        let result = container.start(
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(1),
        );
        let cleanup = container.cleanup();
        drop(container);
        assert_eq!(result.unwrap_err(), TIMEOUT);
        assert_eq!(cleanup, Ok(()));
        assert_eq!(polls, 2);
        assert!(removed);
    }

    #[test]
    fn unresolved_timeout_reports_unconfirmed_cleanup() {
        let mut container = Container::new(|args, _, _, _| match args[0] {
            "create" => Err(TIMEOUT.into()),
            "ps" => Ok(String::new()),
            _ => panic!("must not remove without ownership"),
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        assert_eq!(
            container
                .start(&AtomicBool::new(false), deadline)
                .unwrap_err(),
            TIMEOUT
        );
        let error = container
            .cleanup_until(Instant::now() + Duration::from_millis(1020))
            .unwrap_err();
        assert!(error.starts_with("Nettoyage Docker non confirmé"));
        assert!(error.contains(&container.name));
    }

    #[test]
    fn require_single_loopback_binding() {
        assert_eq!(binding("127.0.0.1:49153\n").unwrap(), 49153);
        for bad in [
            "0.0.0.0:8080",
            "127.0.0.1:0",
            "127.0.0.1:1\n[::]:1",
            "127.0.0.1:65536",
        ] {
            assert!(binding(bad).is_err());
        }
    }

    #[test]
    fn require_empty_query_rejection_in_json() {
        assert!(empty_response(r#"{"error":"No query"}400"#));
        for bad in [
            "400",
            "<html>400",
            "{}400",
            r#"{"error":""}400"#,
            r#"{"error":"denied"}403"#,
        ] {
            assert!(!empty_response(bad));
        }
    }

    #[test]
    fn cancelled_before_start() {
        let cancel = AtomicBool::new(true);
        for port in [None, Some(8080)] {
            assert_eq!(probe(port, &cancel), check_cancel(&cancel));
        }
    }

    #[test]
    #[ignore = "requires local Docker and the pinned image; no search terms"]
    fn local_smoke() {
        probe(None, &AtomicBool::new(false)).unwrap();
    }
}
