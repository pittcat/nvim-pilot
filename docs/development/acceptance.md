# 联合验证和验收

准备 Python 3.12+、uv、Rust、Git、Lux 和 Neovim 0.13+，在项目目录运行以下命令。
只改模板或 Lua 时可先单跑对应模块的原生测试，联合验收使用同一次构建。

```bash
lx sync --lua-version 5.1
bash scripts/test-plugin-development.sh
```

- **模块联调**。脚本构建候选 Pilot，运行 Forge 受管模板和六模板端到端测试、
  Cockpit all 与 smoke、CLI/MCP、沙箱、Trace 及 Viewer 验证。必测 pytest 跳过即失败。
  同一生成项目必须经历错误注入、修复、一次重载、销毁和独立冷启动，完整业务快照一致。
- **行为验收**。改动 UI 需用本轮新帧验证交互和焦点。改动权限需验证拒绝无副作用。
  library 保持纯 Lua，agent 和 rpc 核对本地模拟交互和取消，tui 保留 Git-only 限制，
  cli 核对一次调用结果、缺失工具启动失败和直接子进程回收。
  发生错误记录预期、实际、首个差异和清理情况。重试不能抹去首次失败。
- **交付验收**。PR、Nightly 和正式发布在 CP 矩阵前运行上述同一脚本。
  按[发布指南](../release.md)另查双平台重复、授权 CP24、最低版本、安装包与回退。
  记录候选提交、实际工具版本、通过分母、跳过与阻塞项。单机联调通过只证明本机结果。
  [三份计划的复核](../reports/2026-12-27-pilot-integration.md)记录验收缺口。

## 定位单项失败

```bash
python3 tests/plugin_dev_eval.py --json
cargo test --test cockpit_iteration -- --test-threads=1
cargo test --test debug_trace_record -- --test-threads=1
```

The `forge_generated_target_matches_clean_neovim_after_managed_edit` test
in `cockpit_iteration` generates a real basic project with the candidate
Pilot CLI, checks a rejected edit, repairs the module, verifies one reload and compares its
snapshot with a fresh Neovim process. It needs uv, Python 3.12+, Neovim
0.13+ and the synced root Lux profile. Run the Forge build and install
checks separately with `(cd forge && uv run pytest tests/e2e/test_pilot.py)`.
