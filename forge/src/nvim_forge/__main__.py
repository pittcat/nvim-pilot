"""Allow running the CLI with ``python -m nvim_forge``."""

from __future__ import annotations

from nvim_forge.cli import main

if __name__ == "__main__":
    raise SystemExit(main())
