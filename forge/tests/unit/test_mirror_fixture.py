from __future__ import annotations

import subprocess
import sys
from pathlib import Path

from tests import conftest


def test_mirror_cold_cache_prepared_once_then_reused(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.setattr(conftest.tempfile, "gettempdir", lambda: str(tmp_path))
    monkeypatch.setattr(
        conftest,
        "MIRROR_TAGS",
        {"fake": ("https://example.invalid/fake.git", ["v1"])},
    )
    calls: list[str] = []

    def fake_ensure(root: Path, name: str, _url: str, _tags: list[str]) -> Path:
        calls.append(name)
        repo = root / name
        repo.mkdir()
        (repo / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
        tag_dir = repo / "refs" / "tags"
        tag_dir.mkdir(parents=True)
        (tag_dir / "v1").write_text("sha\n", encoding="utf-8")
        return repo

    monkeypatch.setattr(conftest, "ensure_bare_repo", fake_ensure)
    first = conftest._prepare_mirror_root()
    assert calls == ["fake"]
    second = conftest._prepare_mirror_root()
    assert second == first
    assert calls == ["fake"]


def test_mirror_lock_serializes_concurrent_processes(tmp_path: Path) -> None:
    repo_root = Path(__file__).resolve().parents[2]
    script = (
        "import sys, time\n"
        "from pathlib import Path\n"
        "from tests.conftest import _mirror_lock\n"
        "root = Path(sys.argv[1])\n"
        "with _mirror_lock(root):\n"
        "    with open(root / 'log.txt', 'a', encoding='utf-8') as f:\n"
        "        f.write('start\\n')\n"
        "        f.flush()\n"
        "    time.sleep(0.2)\n"
        "    with open(root / 'log.txt', 'a', encoding='utf-8') as f:\n"
        "        f.write('end\\n')\n"
        "        f.flush()\n"
    )
    procs = [
        subprocess.Popen(
            [sys.executable, "-c", script, str(tmp_path)],
            cwd=repo_root,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        for _ in range(2)
    ]
    for proc in procs:
        out, err = proc.communicate(timeout=30)
        assert proc.returncode == 0, out + err
    lines = (tmp_path / "log.txt").read_text(encoding="utf-8").splitlines()
    assert lines == ["start", "end", "start", "end"]
