#!/usr/bin/env bash
set -euo pipefail

if [[ "${GITHUB_ACTIONS:-}" != "true" || "${RUNNER_ENVIRONMENT:-}" != "github-hosted" ]]; then
  printf '%s\n' "Refusing to build or install Bubblewrap: this script is restricted to GitHub-hosted Actions runners." >&2
  exit 1
fi

readonly version="0.12.0"
readonly url="https://github.com/containers/bubblewrap/releases/download/v${version}/bubblewrap-${version}.tar.xz"
readonly sha256="9760d007363e3abba7c747489910f9f82d9fca53ba3bd3282e396fa3c97a3314"
readonly destination="/usr/bin/bwrap"

tmp_dir="$(mktemp -d)"
trap 'rm -rf -- "$tmp_dir"' EXIT

archive="${tmp_dir}/bubblewrap-${version}.tar.xz"
source_dir="${tmp_dir}/source"
build_dir="${tmp_dir}/build"
mkdir -p "$source_dir"

curl --fail --location --silent --show-error \
  --retry 3 --retry-delay 2 --connect-timeout 15 --max-time 120 \
  "$url" --output "$archive"
printf '%s  %s\n' "$sha256" "$archive" | sha256sum --check --status

tar -xJf "$archive" --directory "$source_dir" --strip-components=1
meson setup "$build_dir" "$source_dir" \
  --prefix=/usr \
  -Dman=disabled \
  -Dtests=false \
  -Dselinux=disabled \
  -Dbash_completion=disabled \
  -Dzsh_completion=disabled
meson compile -C "$build_dir"
sudo install -D -m 0755 "${build_dir}/bwrap" "$destination"

"$destination" --version
"$destination" --help > "${tmp_dir}/bwrap-help.txt"
if ! grep -Fq -- '--disable-userns' "${tmp_dir}/bwrap-help.txt"; then
  printf 'Installed %s does not provide required --disable-userns support.\n' "$destination" >&2
  exit 1
fi
