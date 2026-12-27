# 并行验证链实测与验收（2026-12-27）

本报告记录 `docs/plans/2026-12-27-1424-test-parallel-verification-chain-plan.md`
第一阶段的实现与实测结果。产品行为、CP 证据 schema
`nvim-pilot-cockpit-evidence/v1` 与首次失败保留语义未改变。

## 环境与工具版本

- 候选提交：`a60d77d8e021c9e114fd81376a0bce95b101f7ab`（`main`；验证在包含本次未提交实现的
  dirty working tree 上进行，`nvim-pilot --version` 带 `[dirty]` 标记）
- 平台：macos（darwin，8 逻辑核）
- Neovim：0.13.0
- Lux：0.55.10
- uv：0.6.9
- Python：3.14.7（CI 支持 3.12+）
- cargo/rustc：1.100.1
- cargo-nextest：0.9.140（最小支持版本 0.9.140，本地已验证）
- nix：本机不可用；`scripts/check-skills-package.sh` 的 Nix 二进制段按脚本约定
  记录为未验证，其余安装/隔离/打包检查执行。

## 实现摘要

- `.config/nextest.toml`：`joint` 与 `accept` profile，`fail-fast = false`、
  `retries = 0`；13 个集成/Skills 目标各自独立 test group，`max-threads = 1`
  保持目标内串行，目标间由 nextest 并发调度；`flake.nix` 开发 shell 加入
  `cargo-nextest`。
- `scripts/run-parallel-jobs.py`：受限并发调度器，独立日志、等待全部 job、
  保留每个退出码、固定顺序汇总并突出首个失败、SIGINT/SIGTERM 终止子进程组；
  `--self-test` 覆盖失败注入与中断清理。
- `scripts/test-plugin-development.sh`：Stage 1 一次性构建候选二进制并
  `cargo nextest list --locked --tests --message-format json` 预编译全部测试二进制，
  Stage 2 并发池运行 `joint:rust`（一条 nextest 覆盖 6 个目标）、Forge、原生 all/smoke、
  evidence self-test、Trace Viewer；结束核对候选二进制摘要未被替换。
- `scripts/run-verification-chain.sh`：覆盖 Stage 0–4（fmt/clippy、联合验证、
  skills 目标、CP 矩阵、静态/打包检查、validate-dir、残留检查与汇总），
  支持 `--jobs`/`NVIM_PILOT_JOBS` 与单并发复现；Stage 3 先隔离运行 CP 矩阵，
  再并发运行 skills 目标与轻量静态检查及独立 `CARGO_TARGET_DIR` 的打包检查，
  避免 release 构建负载与 CP 时序敏感样本重叠。
- `tests/accept_cockpit.py`：默认 nextest 精确 filterset
  `test(=name)` + `--profile accept --message-format libtest-json --no-fail-fast --retries 0`
  （子进程设置 `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1`）；
  新增 libtest-json 解析器（JSON 损坏/未知事件/汇总缺失/计数不一致显式失败，
  ignored 与零匹配失败，失败文本从 JSON/日志提取）、`--jobs N` 并发与同
  `(scenario, variant)` 串行、中断清理、每样本独立 stdout/stderr 日志、
  `cargo-nextest` 版本记录、按 manifest 顺序聚合分片；保留 `--runner cargo-test`
  诊断回退。`--dry-run` 输出保持原结构。
- `tests/common/forge_lab.rs`：`record_j_evidence` 改为同目录临时文件写入后原子 rename，
  证据文件名与结构不变。
- 文档/Skills/CI：更新 `docs/development.md`、`docs/development/acceptance.md`、
  `docs/release.md`、`skills/shared/managed-development.md`、
  `skills/nvim-plugin-dev/SKILL.md`；CI/Nightly/Release CP 命令显式传 `--jobs 2`；
  静态断言更新为精确 filterset、`VARIANT_TESTS`、`external_observation`、nextest 配置。

## 耗时与并发参数

基线来自计划记录：串行 `scripts/test-plugin-development.sh` 约 7m07s，
串行 CP 矩阵（PR 模式）约 3m19s，整链约 11 分钟以上。

| 运行 | 并发参数 | 结果 | 耗时 |
| --- | --- | --- | --- |
| 联合验证并行第 1 轮 | 默认（8 核 → 4） | 全部通过；Rust 44、Forge 41、Trace 52、evidence 39 | 223s（3m43s） |
| 联合验证并行第 2 轮 | 默认 4 | 全部通过；同分母 | 198s（3m18s） |
| 联合验证并行第 3 轮（完整链内） | 默认 4 | 全部通过；同分母 | 199s（3m19s） |
| 联合验证单并发对照 | `NVIM_PILOT_JOBS=1` | 全部通过；同分母 | 254s（4m14s） |
| CP 矩阵并行第 1 轮 | `--jobs 4` | 71/71 通过，validate `ok: true` | 52s |
| CP 矩阵并行第 2 轮 | `--jobs 4` | 71/71 通过，validate `ok: true` | 53s |
| CP 矩阵并行第 3 轮 | `--jobs 4` | 71/71 通过，validate `ok: true` | 51s |
| CP 矩阵单并发对照 | `--jobs 1` | 71/71 通过，validate `ok: true` | 188s（3m08s） |
| 完整验证链（并行，含隔离 CP 与检查池） | `--jobs 4` | 全部通过，`overall_status=0` | 432s（7m12s） |

联合并行池逐 job 实测（第 1 轮 / 第 2 轮 / 完整链第 3 轮）：`joint:rust`
197.2s / 195.9s / 196.5s，`joint:forge` 74.4s / 76.6s / 74.4s，
`joint:native_all` 5.0s / 4.9s / 4.9s，`joint:native_smoke` 0.07s / 0.06s /
0.06s，`joint:evidence_self` 0.16s / 0.16s / 0.15s，`joint:trace_viewer`
4.5s / 4.3s / 4.4s；并行池关键路径为 `joint:rust`，其余 job 均在其结束前完成。
包含一次构建与测试二进制预编译的脚本总耗时为 223s / 198s / 199s，
相对计划基线 427s（7m07s）缩短约 48%–54%。

单并发联合对照（`NVIM_PILOT_JOBS=1`，254s）逐 job：`joint:rust` 186.0s、
`joint:forge` 59.0s、`joint:native_all` 4.5s、`joint:native_smoke` 0.05s、
`joint:evidence_self` 0.17s、`joint:trace_viewer` 2.5s；结果计数与并行一致。
CP 矩阵并行轮次 51–53s，相对计划基线 199s（3m19s）缩短约 73%–74%；
单并发 188s 与并行 52s 的分片结构、样本顺序和非易变字段一致。
完整链 432s（计划基线整链约 11 分钟以上），其中 Stage 0 2s、Stage 1+2 199s、
隔离 CP 阶段 52s、检查池 178s（`check-skills-package.sh` 的独立 crate release
构建占主导，本机无 Nix 跳过 Nix 二进制段）、Stage 4 与残留/摘要检查通过。

## 验证矩阵

### 自测、格式与静态检查

- `python3 tests/accept_cockpit.py --self-test`：39/39 通过。新增 nextest
  `libtest-json` 夹具（通过、失败、ignored、零匹配、缺失汇总、JSON 损坏）、
  超时判定、乱序完成后的原始顺序聚合、同 `(scenario, variant)` 串行化。
- `python3 scripts/run-parallel-jobs.py --self-test`：失败注入时等待其余 job、
  保留各自退出码与日志、固定顺序汇总并突出首个失败；SIGINT 返回 130 并终止
  子进程组。
- `cargo fmt --check` 与
  `cargo clippy --locked --all-targets --all-features -- -D warnings`：
  完整链 Stage 0 `status=0`（增量 2s；首次冷态 9–10s）。
- `bash tests/workflow_checks.sh`、`bash tests/release_checks.sh`、
  `python3 tests/plugin_dev_eval.py`、`bash tests/install_migration.sh`：
  静态检查通过（`plugin_dev_eval.py` 30/30，完整链检查池中亦通过）。
- `bash scripts/check-skills-package.sh`：完整链检查池 `status=0`（178s；
  输出 `check-skills-package: OK`）；本机无 `nix`，按脚本约定输出
  `nix not found; Nix binary skipped (record as unverified)`。
- `skills:nextest`（完整链检查池）：43/43 通过（`skills_catalog`、
  `skills_cli`、`skills_install`）。

### 联合验证

- 并行模式与 `NVIM_PILOT_JOBS=1`：
  - Rust 集成目标一条 `cargo nextest run --profile joint` 覆盖 6 个二进制、
    44 项测试全部通过（0 skipped）；目标内 `max-threads = 1`，不同目标并发。
  - Forge 必测 pytest 41 passed；JUnit 门禁 41 tests / 0 failures / 0 errors /
    0 skipped。
  - 原生 Cockpit `--suite all`：90 cases / 16 groups / 0 fails；
    `--suite smoke`：ok。
  - Trace Viewer：52 passed / 0 failed；evidence `--self-test`：39/39。
  - 候选二进制摘要：完整链 Stage 2 记录
    `4ff81b15e371e0501b1a317438b05995f1de80ab68fe1c03c854e59c2038beea`，
    Stage 4 结束时复核为同一值（Stage 2–4 未重编译或替换）。
  - 并行轮次与单并发结果分子/分母一致（3 轮并行 + 1 轮单并发）。

### CP 证据矩阵

- 并行 `--mode pr --platform macos --jobs 4` 连续 3 轮：
  - 每轮 71/71 样本 `passed`（非 CP24 70/70 + 授权 CP24 1/1），29 个分片、
    142 个独立 stdout/stderr 日志；`validate-dir` 全部 `ok: true`，
    `conflicts`、`cleanup_failures`、`wrong_context`、`missing`、
    `first_failures` 为空，`normal_success_samples` 71。
  - 3 轮耗时 52s / 53s / 51s，无时序 flake；样本清理来源均为
    `external_observation`，`runner_fallback.used` 全部为 false。
  - 3 轮分片结构、样本顺序、非易变字段一致。
- 单并发 `--jobs 1` 对照：71/71 通过，`validate-dir` `ok: true`，
  清空同上；耗时 188s；与并行第 1 轮 `/tmp/compare_cp.py` 比较输出
  `CP evidence structure/order identical across 29 shards, 71 samples`。
- 完整链 Stage 3a 隔离 CP 矩阵：52s，71/71 通过，validate `ok: true`。
- `--runner cargo-test` 回退：CP01 3/3 通过，validate `ok: true`。
- `--dry-run`：输出字段与样本清单结构保持；PR 模式展开 71 样本（70 非 CP24 +
  1 CP24）。
- CP 运行后 `/tmp/cp-*`、`/tmp/cpxdg-*` 与 nvim/cargo 残留检查：
  完整链 Stage 4 `residual status=0`（`no new cp-*/cpxdg-* temp entries and no
  leftover nvim/cargo processes`）；最终独立检查未发现新增临时目录或残留进程
  （`/tmp` 中原有的 `cp-e2e.sock`、`cp-md-test`、`cp-tmux-attach-21158.log`、
  `cp-9sh9clqj` 早于本次运行，未触碰）。

## 完整链验证过程中发现并修复的集成问题

- 第一次完整链运行中 stage0/1/2 与 stage4（validate/残留/摘要）通过，但 stage3
  暴露两处集成缺陷：
  1. `skills/shared/managed-development.md` 编辑换行把测试要求的连续短语
     `original first failure` 拆断，`skills:nextest` 的
     `installed_skills_document_acceptance_evidence_flow` 失败（1/43）。调整为
     保持短语连续后单测通过。
  2. 完整链为联合/CP 作业导出的 `NVIM_PILOT_BIN`、`NVIM_PILOT_FORGE_DIR` 和外部传入的
     `NVIM_PILOT_CP24_AUTHORIZED=1` 泄漏到 `checks:plugin_dev` 子进程，触发 G23
     “environment still exposes an MCP/Neovim connection” 断言。链中该作业改为在
     移除全部 `NVIM_PILOT*` 环境变量后调用 `tests/plugin_dev_eval.py`。
- 修复后的第二次完整链中 skills/plugin_dev 通过，但 CP08
  `recovery_health_fail` 在 `accept:cockpit` 与 `check-skills-package.sh` 的独立
  `cargo build --release` 同时争用 CPU 时失败（1/71，业务 panic，清理观察正常）。
  按计划风险表的“CP 矩阵不与重负载套件重叠”缓解策略，将 Stage 3 拆为：
  Stage 3a 隔离运行 CP 矩阵；Stage 3b 再并发运行 skills 目标、轻量静态检查与
  独立 `CARGO_TARGET_DIR` 的打包检查。第三次完整链 `overall_status=0`（432s），
  CP 71/71 与检查池全部通过。

## 并发安全与回退

- 阶段隔离：Stage 0（工具检查、fmt、clippy）串行；Stage 1 一次性构建与
  `cargo nextest list` 预编译；Stage 2 才进入并发池；Stage 3 不与 Stage 2 重叠；
  Stage 4 串行校验与残留检查。
- 目标内保持串行：所有集成与 Skills 目标各自归属独立 test group，`max-threads = 1`；
  第一阶段不放开目标内并发。第二阶段审计项（独立 TMPDIR/XDG、固定路径/端口、
  共享证据文件、时序敏感断言、顺序/全局状态依赖）保持为后续工作，未在无压力
  证据下提升 `max-threads`。
- 证据写竞争：同 `(scenario, variant)` 样本由调度分组串行执行；
  `record_j_evidence` 同目录临时文件写入后原子 rename，文件名与 JSON 结构不变。
- 无自动重试/flaky 放过：nextest `retries = 0`、`fail-fast = false`，解析器与
  `_business_ok` 要求退出码 0、汇总存在、零失败、零 ignored、零匹配失败、
  `executed_tests` 精确匹配；超时记 `incomplete`；失败作业日志独立保存，调度器按
  声明顺序输出全部日志、全部退出码、首个失败，并返回非零退出码。
- 回退与复现：`NVIM_PILOT_JOBS=1`、`test-plugin-development.sh --jobs 1`、
  `run-verification-chain.sh --jobs 1`、`accept_cockpit.py --jobs 1`；
  `accept_cockpit.py --runner cargo-test` 保留旧 `cargo test --exact` 路径。
- Skills 同步：`skills/shared/managed-development.md`（内嵌 catalog）与
  `skills/nvim-plugin-dev/SKILL.md` 更新 nextest/精确 filterset/并发回退说明；
  安装与打包一致性由 `tests/skills_*`、`scripts/check-skills-package.sh` 与
  `tests/plugin_dev_eval.py` 校验。
