# 联合验证和验收

准备 Python 3.12+、uv、Rust、Git、Lux、Neovim 0.13+ 与 `cargo-nextest` 0.9.140+，
在项目目录运行以下命令。只改模板或 Lua 时可先单跑对应模块的原生测试，联合验收使用同一次构建。

```bash
lx sync --lua-version 5.1
# 在授权的固定环境（NVIM_PILOT_CP24_AUTHORIZED=1）运行含 CP24 的完整链；
# 未授权时 CP24 记 blocked 并阻止全绿放行。
NVIM_PILOT_CP24_AUTHORIZED=1 bash scripts/run-verification-chain.sh --platform macos
```

`scripts/run-verification-chain.sh` 串行执行 fmt/clippy，然后调用
`bash scripts/test-plugin-development.sh` 完成一次性构建、测试二进制预编译与联合验证，
先隔离运行 Cockpit CP 矩阵，再在独立并发池运行技能目标测试、轻量静态检查与
打包检查（避免 release 构建抢占 CP 时序敏感样本），最后串行执行
`--validate-dir` 与残留进程/临时目录检查。所有并行入口共享保守并发策略
`min(4, max(1, cpu_count / 2))`，可用 `--jobs N` 或 `NVIM_PILOT_JOBS=N` 覆盖；
失败复现与对照使用 `NVIM_PILOT_JOBS=1`、`tests/accept_cockpit.py --jobs 1`。
任一作业失败仍等待其余作业并输出固定顺序汇总，保留全部日志、退出码和首次失败。
构建、预编译、clippy、fmt 不与测试阶段并发；Stage 1 记录候选二进制摘要并在测试阶段
结束后复核未被替换。

- **模块联调**。脚本构建候选 Pilot（并把 `target/debug` 放在 `PATH` 最前保证 Forge 调用同一候选），
  在并行池中运行 Forge 受管模板、六模板端到端测试与 `test_scaffold_basic.py` 回滚/暂存测试、
  Cockpit all 与 smoke、一条 `cargo nextest --profile joint` 覆盖六个 Rust 集成目标、
  Trace 及 Viewer 验证、`python3 tests/accept_cockpit.py --self-test`。必测 pytest 跳过即失败。
  每个 Rust 目标的 test group 保持 `max-threads = 1`，不同目标由 nextest 并发调度。
  同一生成项目必须经历错误注入、修复、一次重载、销毁和独立冷启动，完整业务快照一致；
  J1–J15 对抗与交接回归分别位于 `cockpit_iteration`、`cockpit_faults`、`forge_mcp`、
  `sandbox_lifecycle`、`resources_cli` 与原生 Cockpit/Forge pytest 测试中。
- **行为验收**。改动 UI 需用本轮新帧验证交互和焦点。改动权限需验证拒绝无副作用。
  library 保持纯 Lua，agent 和 rpc 核对本地模拟交互和取消，tui 保留 Git-only 限制，
  cli 核对一次调用结果、缺失工具启动失败和直接子进程回收。
  发生错误记录预期、实际、首个差异和清理情况。重试不能抹去首次失败。
- **交付验收**。PR、Nightly 和正式发布在 CP 矩阵前运行上述同一联合脚本。
  按[发布指南](../release.md)另查双平台重复、授权 CP24、最低版本、安装包与回退。
  记录候选提交、实际工具版本、通过分母、跳过与阻塞项。单机联调通过只证明本机结果。
  [三份计划的复核](../reports/2026-12-27-pilot-integration.md)记录验收缺口。
- **并行链实测**。基线与并发参数、各阶段耗时、通过分母、`NVIM_PILOT_JOBS=1` 对照和
  并发安全检查记录在[并行验证链报告](../reports/parallel-verification-chain.md)。

## 定位单项失败

```bash
# 与联合脚本相同的 nextest 配置先单独复现
NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1 cargo nextest run --locked --profile accept \
  --test cockpit_iteration \
  -E 'test(=forge_generated_target_matches_clean_neovim_after_managed_edit)' \
  --message-format libtest-json --no-fail-fast --retries 0
python3 tests/accept_cockpit.py --dry-run --mode pr --platform macos
python3 tests/plugin_dev_eval.py --json
# cargo test 诊断回退路径
python3 tests/accept_cockpit.py --run --mode pr --platform macos --runner cargo-test --jobs 1
cargo test --test cockpit_iteration -- --test-threads=1
cargo test --test debug_trace_record -- --test-threads=1
```

`cargo-nextest` 的最小支持版本为 0.9.140（开发 shell 与 `flake.nix` 提供，
本地已验证 0.9.140）；脚本启动时检查版本并记录实际版本。`libtest-json` 为实验格式，
解析器在 `tests/fixtures/nextest/` 固定样例上校验通过、失败、ignored、零匹配、无汇总、
JSON 损坏和乱序完成聚合；格式不符、汇总缺失或计数不一致都会显式失败。
`tests/accept_cockpit.py --run` 先执行
`cargo nextest list --locked --tests --message-format json` 预编译测试二进制，
构建失败直接报错且不写误导性样本分片。

The `forge_generated_target_matches_clean_neovim_after_managed_edit` test
in `cockpit_iteration` generates a real basic project with the candidate
Pilot CLI, checks a rejected edit, repairs the module, verifies one reload and compares its
snapshot with a fresh Neovim process. It needs uv, Python 3.12+, Neovim
0.13+ and the synced root Lux profile. Run the Forge build and install
checks separately with `(cd forge && uv run pytest tests/e2e/test_pilot.py)`.

## CP 证据门禁（`tests/accept_cockpit.py`）

执行器按 `VARIANT_TESTS` 为每个变体绑定精确 Rust 测试名，并默认用
`cargo nextest run --locked --profile accept --test <target> -E 'test(=name)'
--message-format libtest-json --no-fail-fast --retries 0` 在独立进程执行
（`--runner cargo-test` 保留旧的 `--exact` 诊断回退路径），记录 `executed_tests`、
实际命令、`cargo-nextest` 版本与唯一 `execution_id`，并把每样本 stdout/stderr 独立保存到
`<out-dir>/logs/`。`--jobs N` 控制有限并发，相同 `(scenario, variant)` 的重复样本
按 key 串行，结果分片按 `expected_samples` 原始顺序聚合，不依赖完成顺序；
中断时终止所有活动样本进程组并清理私有临时目录。每个样本使用短路径私有 TMPDIR 与独立
XDG 目录；在 runner 兜底清理前做外部进程与目录首次观察
（`cleanup.source = "external_observation"`），且观察先于 runner fallback cleanup；
只有业务精确通过且外部清理三项全为真才记 `passed`。零匹配、ignored、失败、超时、
JSON 损坏、汇总缺失或清理失败都不能通过。
`--validate-dir` 校验候选提交、平台、非空 `neovim_version`、`executed_tests` 精确匹配、
`execution_id` 不复用及授权条件：`NVIM_PILOT_CP24_AUTHORIZED != "1"` 时不执行 CP24
而记 `blocked`（仍阻止全量放行）。命令行未传 `--neovim-version` 时本机执行会自动探测。
具体反例与首差规则见 `python3 tests/accept_cockpit.py --self-test` 和
[对抗审查报告](../reports/forge-cockpit-adversarial.md)。
