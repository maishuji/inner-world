"""Package the native release build for local Debian testing without root."""

from datetime import datetime, timezone
from hashlib import sha256
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
APP_ID = "org.carnetecho.CarnetEcho"


def install(source, destination, mode=0o644):
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    destination.chmod(mode)


def main():
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    version = manifest["package"]["version"].replace("-", "~", 1)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%d%H%M%S")
    version = f"{version}+local{stamp}"
    arch = subprocess.check_output(["dpkg", "--print-architecture"], text=True).strip()
    output = ROOT / "target/debian"
    output.mkdir(parents=True, exist_ok=True)
    package = output / f"inner-world_{version}_{arch}.deb"
    with tempfile.TemporaryDirectory(dir=output) as temp:
        work = Path(temp)
        tree = work / "debian/inner-world"
        binary = tree / "usr/bin/carnet-echo"
        install(ROOT / "target/release/carnet-echo", binary, 0o755)
        subprocess.run(["strip", "--strip-unneeded", binary], check=True)
        install(ROOT / "LICENSE", tree / "usr/share/doc/inner-world/copyright")
        for suffix, directory in [("desktop", "applications"), ("svg", "icons/hicolor/scalable/apps")]:
            name = f"{APP_ID}.{suffix}"
            install(ROOT / "packaging" / name, tree / "usr/share" / directory / name)

        # dpkg-shlibdeps reads the source control file and the host's ABI metadata.
        fields = "Section: utils\nPriority: optional\nMaintainer: Inner World local build <local@localhost.invalid>\n"
        description = ("Description: Inner World desktop preview (local build)\n"
                       " Chat with Rook using a separately installed local Ollama service,\n"
                       " or open the Markdown Library from the launcher menu.\n")
        (work / "debian/control").write_text(
            f"Source: inner-world\n{fields}\nPackage: inner-world\nArchitecture: any\n{description}"
        )
        (tree / "DEBIAN").mkdir()
        deps = subprocess.check_output(
            ["dpkg-shlibdeps", "-O", "debian/inner-world/usr/bin/carnet-echo"],
            cwd=work, text=True,
        ).strip()
        if not deps.startswith("shlibs:Depends=") or "\n" in deps:
            raise RuntimeError(f"Unexpected dependency output: {deps}")
        (tree / "DEBIAN/control").write_text(
            f"Package: inner-world\nVersion: {version}\nArchitecture: {arch}\n{fields}"
            f"Depends: curl, {deps.removeprefix('shlibs:Depends=')}\n{description}"
        )
        subprocess.run(["dpkg-deb", "--root-owner-group", "--build", tree, package], check=True)
    digest = sha256(package.read_bytes()).hexdigest()
    package.with_suffix(".deb.sha256").write_text(f"{digest}  {package.name}\n")
    print(f"Install: sudo apt install ./{package.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
