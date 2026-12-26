"""Pre-landing validation of rendered projects."""

from __future__ import annotations

import json
import tempfile
import tomllib
from collections.abc import Mapping

from nvim_forge.adapters import NeovimAdapter
from nvim_forge.errors import TemplateError
from nvim_forge.paths import safe_join
from nvim_forge.scaffolding.render import RenderedProject


def validate_rendered_structure(rendered: RenderedProject) -> None:
    """Validate parseable JSON/TOML outputs in rendered files."""
    for item in rendered.files:
        if item.path.endswith(".json"):
            try:
                json.loads(item.content)
            except json.JSONDecodeError as exc:
                raise TemplateError(f"rendered JSON is invalid: {item.path}: {exc}") from exc
        if item.path.endswith(".toml"):
            try:
                tomllib.loads(item.content)
            except tomllib.TOMLDecodeError as exc:
                raise TemplateError(f"rendered TOML is invalid: {item.path}: {exc}") from exc


def validate_rendered_lua_syntax(
    adapter: NeovimAdapter,
    rendered: RenderedProject,
    *,
    env: Mapping[str, str] | None = None,
) -> None:
    """Parse all rendered Lua files with real Neovim before any files are landed."""
    lua_files = [item for item in rendered.files if item.path.endswith(".lua")]
    if not lua_files:
        raise TemplateError("template rendered no Lua files")
    if not adapter.is_available():
        raise TemplateError("Neovim unavailable for Lua syntax validation")
    with tempfile.TemporaryDirectory(prefix="nvim-forge-syntax-") as temp:
        temp_root = temp
        paths = []
        for item in lua_files:
            dest = safe_join(temp_root, item.path)
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text(item.content, encoding="utf-8", newline="\n")
            paths.append(dest)
        result = adapter.check_lua_syntax(paths, env=env)
        if not result.ok:
            detail = (result.stderr or result.stdout or result.summary()).strip()
            raise TemplateError(
                f"rendered Lua failed Neovim syntax validation: {detail[:2000]}",
                details={"validation": "lua_syntax", "stderr": detail[:4000]},
            )
