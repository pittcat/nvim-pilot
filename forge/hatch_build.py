"""Hatch build hook: bundle the nvim-forge skill from the nvim-pilot tree.

When Forge is developed inside nvim-pilot the skill lives at
``../skills/nvim-forge``; source distributions created from that tree carry it
as ``skills/nvim-forge``. Resolve whichever location exists so wheels built
from either a checkout or an sdist contain the same skill files.
"""

from __future__ import annotations

from pathlib import Path

from hatchling.builders.hooks.plugin.interface import BuildHookInterface


class CustomBuildHook(BuildHookInterface):
    """Force-include the nvim-forge skill tree into built artifacts."""

    PLUGIN_NAME = "custom"

    def initialize(self, version: str, build_data: dict) -> None:
        root = Path(self.root)
        for candidate in (root / "skills" / "nvim-forge", root.parent / "skills" / "nvim-forge"):
            if candidate.is_dir():
                destination = (
                    "skills/nvim-forge"
                    if self.target_name == "sdist"
                    else "nvim_forge/skills/nvim-forge"
                )
                build_data.setdefault("force_include", {})[str(candidate)] = destination
                return
        raise RuntimeError(
            "nvim-forge skill not found at skills/nvim-forge or ../skills/nvim-forge"
        )
