//! Linux filesystem boundary, not a network filter. Shared networking includes
//! loopback and abstract Unix sockets. Do not pass sensitive data on stdio.
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path, process::Command};

// @openai/codex@0.173.0-linux-x64, package/vendor/.../bin/codex,
// independently hashed from the registry.npmjs.org tarball. Fail closed on upgrade.
const NATIVE: &str = ".local/lib/node_modules/@openai/codex/node_modules/@openai/codex-linux-x64/vendor/x86_64-unknown-linux-musl/bin/codex";
const PIN: &str = "fd23df981d9e8453e0ce40dd40017ea0d171bc46d78e47dde3ce793ee31d9d63";

/// Prepare a command; append `--`, `/codex`, and arguments. The trusted caller
/// must keep the private auth copy and local installation stable through spawn.
/// Credential changes inside `/auth` are not persisted to the original profile.
pub fn sandbox(auth_dir: &Path) -> Result<Command, String> {
    let home = std::env::var_os("HOME").ok_or("missing HOME")?;
    let native = Path::new(&home)
        .join(NATIVE)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let mut file = fs::File::open(&native).map_err(|e| e.to_string())?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest).map_err(|e| e.to_string())?;
    if format!("{:x}", digest.finalize()) != PIN {
        return Err("unrecognized native Codex binary".into());
    }
    boundary(&native, auth_dir).map_err(|e| e.to_string())
}

fn boundary(executable: &Path, auth_dir: &Path) -> io::Result<Command> {
    use std::os::unix::fs::MetadataExt;
    let dir = auth_dir.symlink_metadata()?;
    let auth = auth_dir.canonicalize()?.join("auth.json");
    let meta = auth.symlink_metadata()?;
    let uid = fs::metadata("/proc/self")?.uid();
    if !dir.is_dir()
        || !meta.is_file()
        || dir.uid() != uid
        || meta.uid() != uid
        || dir.mode() & 0o077 != 0
        || meta.nlink() != 1
    {
        return Err(io::Error::other(
            "expected owned private directory and regular auth copy",
        ));
    }
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.env_clear()
        .current_dir("/")
        .args([
            "--unshare-all",
            "--unshare-user",
            "--share-net",
            "--disable-userns",
            "--new-session",
            "--die-with-parent",
            "--cap-drop",
            "ALL",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--tmpfs",
            "/home",
            "--tmpfs",
            "/auth",
            "--ro-bind",
        ])
        .arg(auth)
        .args(["/auth/auth.json", "--ro-bind"])
        .arg(executable)
        .arg("/codex");
    for path in ["/etc/resolv.conf", "/etc/ssl/certs/ca-certificates.crt"] {
        cmd.arg("--ro-bind").arg(path).arg(path);
    }
    cmd.args([
        "--chdir",
        "/home",
        "--clearenv",
        "--setenv",
        "HOME",
        "/home",
        "--setenv",
        "CODEX_HOME",
        "/auth",
        "--setenv",
        "SSL_CERT_FILE",
        "/etc/ssl/certs/ca-certificates.crt",
    ]);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_boundary_hides_host_canaries() {
        use std::os::unix::{fs::PermissionsExt, net::UnixListener};
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(p.join("auth.json"), "fixture").unwrap();
        fs::write(p.join("notes"), "private").unwrap();
        let socket = p.join("socket");
        let _listener = UnixListener::bind(&socket).unwrap();
        let src = p.join("probe.c");
        let bin = p.join("probe");
        fs::write(&src,r#"#include <unistd.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <errno.h>
int main(int argc,char **v){char s[16]={0}; FILE *f=fopen("/auth/auth.json","r");
if(!f || !fgets(s,sizeof s,f) || strcmp(s,"fixture")) return 1;
for(int i=1;i<argc;i++) if(access(v[i],F_OK)==0 || errno!=ENOENT) return 2;
return getenv("CANARY") || strcmp(getenv("HOME"),"/home") || !fopen("/home/scratch","w") || !fopen("/tmp/scratch","w");}"#).unwrap();
        assert!(Command::new("cc")
            .arg("-static")
            .arg(src)
            .arg("-o")
            .arg(&bin)
            .status()
            .unwrap()
            .success());
        let out = boundary(&bin, p)
            .unwrap()
            .env("CANARY", "secret")
            .args(["--", "/codex", "/auth/notes", "/bin/sh"])
            .arg(p.join("notes"))
            .arg(socket)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{:?}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
