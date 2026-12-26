#!/usr/bin/env bash
# Verify or restore the pre-migration source snapshots recorded in
# docs/migration/sources.json.
#
# Usage:
#   scripts/preserve-sources.sh check   --component forge|cockpit --source DIR
#   scripts/preserve-sources.sh restore --component forge|cockpit --dest DIR
#
# check   compares a live source checkout against the manifest. Any tracked
#         file change, missing file or untracked file that is not recorded and
#         classified in the manifest blocks the migration (exit 1); nothing in
#         the source checkout is modified or deleted.
# restore extracts the recorded source commit from this repository's Git
#         object database (preserved by the history import) into an empty
#         destination directory and compares every file digest with the
#         manifest.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
manifest="$repo_root/docs/migration/sources.json"

command=""
component=""
source_dir=""
dest_dir=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    check|restore)
      command="$1"
      shift
      ;;
    --component)
      component="${2:-}"
      shift 2
      ;;
    --source)
      source_dir="${2:-}"
      shift 2
      ;;
    --dest)
      dest_dir="${2:-}"
      shift 2
      ;;
    --manifest)
      manifest="${2:-}"
      shift 2
      ;;
    *)
      printf 'preserve-sources: unknown argument: %s\n' "$1" >&2
      exit 2
      ;;
  esac
done

if [ -z "$command" ] || [ -z "$component" ]; then
  printf 'usage: %s check --component NAME --source DIR | restore --component NAME --dest DIR\n' "$0" >&2
  exit 2
fi

case "$command" in
  check)
    if [ -z "$source_dir" ]; then
      printf 'preserve-sources: check requires --source DIR\n' >&2
      exit 2
    fi
    exec python3 -I - "$repo_root" "$manifest" "$component" "$source_dir" <<'PY'
import hashlib
import json
import pathlib
import subprocess
import sys

repo_root, manifest_path, component, source = sys.argv[1:5]
source_path = pathlib.Path(source)


def fail(message):
    print(f"blocked: {message}", file=sys.stderr)
    sys.exit(1)


def sha(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


data = json.loads(pathlib.Path(manifest_path).read_text(encoding="utf-8"))
entry = next((item for item in data["components"] if item["name"] == component), None)
if entry is None:
    fail(f"component {component!r} is not recorded in {manifest_path}")
if not (source_path / ".git").exists():
    fail(f"{source_path} is not a Git checkout")

head = subprocess.check_output(
    ["git", "-C", str(source_path), "rev-parse", "HEAD"], text=True
).strip()
if head != entry["source_commit"]:
    fail(
        f"{component} source HEAD {head} does not match recorded commit {entry['source_commit']}"
    )

tracked = [
    item.decode()
    for item in subprocess.check_output(
        ["git", "-C", str(source_path), "ls-files", "-z"]
    ).split(b"\0")
    if item
]
recorded = {item["path"]: item["sha256"] for item in entry["files"]}
if sorted(tracked) != sorted(recorded):
    missing = sorted(set(recorded) - set(tracked))
    extra = sorted(set(tracked) - set(recorded))
    fail(f"{component} tracked file set differs from manifest (missing={missing[:5]}, extra={extra[:5]})")
for relative in tracked:
    actual = sha(source_path / relative)
    if actual != recorded[relative]:
        dirty = relative in entry.get("dirty_tracked", [])
        fail(
            f"{component} tracked file {relative} differs from manifest "
            f"({actual[:12]} != {recorded[relative][:12]}, recorded_dirty={dirty})"
        )

classified = {item["path"]: item for item in entry.get("untracked", [])}
untracked = [
    item.decode()
    for item in subprocess.check_output(
        ["git", "-C", str(source_path), "ls-files", "--others", "--exclude-standard", "-z"]
    ).split(b"\0")
    if item
]
for relative in untracked:
    record = classified.get(relative)
    if record is None or record.get("classification") == "unaccounted":
        fail(f"{component} has unaccounted untracked file {relative}; refusing to switch sources")
    actual = sha(source_path / relative)
    if actual != record.get("sha256"):
        fail(f"{component} untracked file {relative} changed since the manifest was captured")
    print(
        f"accounted: {component} untracked {relative} classified as {record.get('classification')}"
    )

print(f"ok: {component} source matches manifest ({len(tracked)} tracked files)")
PY
    ;;
  restore)
    if [ -z "$dest_dir" ]; then
      printf 'preserve-sources: restore requires --dest DIR\n' >&2
      exit 2
    fi
    exec python3 -I - "$repo_root" "$manifest" "$component" "$dest_dir" <<'PY'
import hashlib
import io
import json
import pathlib
import subprocess
import sys
import tarfile

repo_root, manifest_path, component, dest = sys.argv[1:5]
dest_path = pathlib.Path(dest)


def fail(message):
    print(f"failed: {message}", file=sys.stderr)
    sys.exit(1)


def sha_bytes(data):
    return hashlib.sha256(data).hexdigest()


data = json.loads(pathlib.Path(manifest_path).read_text(encoding="utf-8"))
entry = next((item for item in data["components"] if item["name"] == component), None)
if entry is None:
    fail(f"component {component!r} is not recorded in {manifest_path}")
if dest_path.exists() and any(dest_path.iterdir()):
    fail(f"restore destination {dest_path} is not empty")

commit = entry["source_commit"]
probe = subprocess.run(
    ["git", "-C", repo_root, "cat-file", "-e", f"{commit}^{{commit}}"],
    capture_output=True,
    text=True,
)
if probe.returncode != 0:
    fail(f"recorded source commit {commit} is not present in this repository's Git history")
archive = subprocess.check_output(["git", "-C", repo_root, "archive", commit])
restored = {}
with tarfile.open(fileobj=io.BytesIO(archive), mode="r:") as handle:
    for member in handle.getmembers():
        if not member.isfile():
            continue
        payload = handle.extractfile(member).read()
        target = dest_path / member.name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(payload)
        restored[member.name] = sha_bytes(payload)

recorded = {item["path"]: item["sha256"] for item in entry["files"]}
missing = sorted(set(recorded) - set(restored))
extra = sorted(set(restored) - set(recorded))
mismatched = sorted(path for path in recorded if path in restored and restored[path] != recorded[path])
if missing or extra or mismatched:
    fail(
        f"{component} restored snapshot mismatch "
        f"(missing={missing[:5]}, extra={extra[:5]}, mismatched={mismatched[:5]})"
    )
print(f"ok: restored {component} from {commit[:12]} at {entry['import_prefix']} ({len(restored)} files match manifest)")
PY
    ;;
  *)
    printf 'preserve-sources: unknown command: %s\n' "$command" >&2
    exit 2
    ;;
esac
