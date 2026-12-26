"""External tool adapters."""

from nvim_forge.adapters.base import Adapter, CommandResult
from nvim_forge.adapters.git import GitAdapter
from nvim_forge.adapters.lux import LuxAdapter
from nvim_forge.adapters.neovim import NeovimAdapter, NeovimProbe
from nvim_forge.adapters.nvim_pilot import NvimPilotAdapter
from nvim_forge.adapters.runner import CommandRunner, minimal_env

__all__ = [
    "Adapter",
    "CommandResult",
    "CommandRunner",
    "GitAdapter",
    "LuxAdapter",
    "NeovimAdapter",
    "NeovimProbe",
    "NvimPilotAdapter",
    "minimal_env",
]
