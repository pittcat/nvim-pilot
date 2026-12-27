# Cockpit 生命周期与原生测试

The embedded Cockpit lives at `lua/nvim-pilot/cockpit/` (namespace
`nvim-pilot.cockpit`). Sync the locked Lua 5.1 dependencies in the repository
root first (`lx sync --lua-version 5.1`), then run the migrated native suites:

```bash
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite unit
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite all
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite smoke
```

Keep Cockpit opt-in. Default startup must leave RxLua, timers and watchers
unloaded. Managed mode requires Neovim 0.13+ and the locked RxLua dependency.
Keep mini.nvim test-only. Exercise setup, teardown and recovery without
touching the working editor. Check that no old generation owns active resources.

For changes to target configuration or reload results, check the
[consumers](integration.md). For a live experiment use the
[managed workflow](managed.md).
