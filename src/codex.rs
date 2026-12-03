use std::sync::atomic::{AtomicBool, Ordering};

const UNAVAILABLE: &str = "Codex suggestions unavailable: tool isolation and ChatGPT-only authentication are not verified";

/// Returns an error without transmitting text until a Codex execution profile is verified.
///
/// In CLI 0.173.0, `--ignore-user-config` skips the user config file, not all
/// configuration. Read-only sandboxing is not a prohibition on running tools,
/// and `login status` is not an authentication constraint on a later request.
/// Do not probe a PATH executable or send a prompt to discover its capabilities.
pub fn suggest(text: &str, cancel: &AtomicBool) -> Result<Vec<String>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Codex suggestion cancelled".into());
    }
    if text.is_empty() {
        return Err("No text to suggest from".into());
    }
    Err(UNAVAILABLE.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_precedes_input_validation() {
        assert_eq!(
            suggest("", &AtomicBool::new(true)).unwrap_err(),
            "Codex suggestion cancelled"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unverified_cli_is_never_invoked() {
        use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};
        const CHILD: &str = "CARNET_CODEX_DENIAL_TEST_CHILD";
        if env::var_os(CHILD).is_some() {
            assert_eq!(
                suggest("synthetic fixture", &AtomicBool::new(false)).unwrap_err(),
                UNAVAILABLE
            );
            return;
        }
        // Isolate PATH from other tests without mutating process-global state.
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("codex");
        fs::write(&fake, "#!/bin/sh\n: > \"$MARKER\"\nexit 1\n").unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
        let marker = dir.path().join("invoked");
        let output = Command::new(env::current_exe().unwrap())
            .args(["unverified_cli_is_never_invoked", "--test-threads=1"])
            .env_clear()
            .env(CHILD, "1")
            .env("PATH", dir.path())
            .env("MARKER", &marker)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        assert!(!marker.try_exists().unwrap());
    }
}
