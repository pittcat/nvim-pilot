# CLAUDE.md

@AGENTS.md

## Post-change CLI and skill updates

After completing changes, update the CLI tool and global skills to the latest build, overwriting old versions:

```bash
uv tool install --force --reinstall --from . nvim-forge
nvim-forge skill install --target-dir ~/.claude/skills
nvim-forge skill install --target-dir ~/.agents/skills
```

If `skill install` fails with `skill_conflict` (locally modified files) or stale files remain, remove `<target-dir>/nvim-forge` first and run `skill install` again. Verify with `nvim-forge --version` and confirm the installed `SKILL.md` files match `skills/nvim-forge/SKILL.md`.
