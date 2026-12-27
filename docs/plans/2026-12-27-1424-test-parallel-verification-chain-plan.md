---
title: Parallel Verification Chain with cargo-nextest - Plan
type: test
date: 2026-12-27
status: implemented
execution: code
---

# Parallel Verification Chain with cargo-nextest - Plan

## Goal Capsule

- **目标** 将当前串行联合验证和 Cockpit CP 证据矩阵改为有限并发执行，在保持验收语义、证据 schema 和首次失败保留不变的前提下，明显缩短等待时间。
- **方法** 用 `cargo-nextest` 调度 Rust 测试；用预编译和显式并发池并发运行独立套件；`tests/accept_cockpit.py --run` 增加 `--jobs` 并用 nextest 执行每个隔离样本。
- **状态** 已实施第一阶段并完成本机验证；实测、并发参数与通过分母见
  [并行验证链报告](../reports/parallel-verification-chain.md)。
- **边界** 不改变产品行为，不改变验收契约，不引入自动重试或把 flaky 当通过。`scripts/run-test.sh`、`scripts/run-cov.sh` 与覆盖率链路暂不在本计划首轮范围内。

---

## 1. 现状与问题

### 1.1 当前串行链

当前本地验证链按顺序执行，主要耗时为：

1. `cargo fmt --check`
2. `cargo clippy --locked --all-targets --all-features -- -D warnings`
3. `bash scripts/test-plugin-development.sh`（历史实测 7m07s）
   - `cargo build --locked --bin nvim-pilot`
   - Forge 必测 pytest 与 JUnit 门禁
   - 原生 Cockpit `--suite all`、`--suite smoke`
   - 6 个 Rust 集成目标串行 `cargo test --test ... -- --test-threads=1`（合计约 333s）
     - `cockpit_iteration` 115.51s
     - `sandbox_lifecycle` 166.34s
     - `resources_cli` 21.94s
     - `forge_mcp` 14.89s
     - `forge_cli` 9.89s
     - `debug_trace_record` 4.47s
   - `accept_cockpit.py --self-test`
   - `accept_trace_viewer.py --all`
4. `cargo test --locked --test skills_catalog --test skills_cli --test skills_install`
5. `tests/workflow_checks.sh`、`tests/release_checks.sh`、`tests/plugin_dev_eval.py`
6. `tests/accept_cockpit.py --run --mode pr --platform macos`（历史实测 3m19s，70 个非 CP24 样本）
7. `tests/accept_cockpit.py --validate-dir ...`
8. `scripts/check-skills-package.sh`

整链实际耗时约 11 分钟以上，并且当前正在由外部 `kimi` 会话运行同一条串行命令。计划实施前不得在运行中的工作树直接改脚本或配置，避免影响后续检查和证据归属。

### 1.2 已知不能直接并行的原因

- **cargo 并发重编译风险**：同时运行多个会触发编译的 `cargo test` 会替换 `target/debug/nvim-pilot`，曾导致 `u5_debug_get_environment_reports_server_build_separately` 的 `startup_exe_digest != current_exe_digest` 失败。
- **共享证据文件**：`tests/common/forge_lab.rs::record_j_evidence` 写入固定路径 `target/adv-j-evidence/<scenario>-<variant>.json`，相同 `(scenario, variant)` 的重复样本并发时存在覆盖/竞争。
- **时序敏感测试**：Cockpit 的重载 debounce、超时、帧新旧判断和清理观察可能受高负载影响。
- **证据契约**：`tests/accept_cockpit.py` 当前解析 `cargo test` 文本输出中的精确测试名和 `test result` 汇总，并用 `--exact` 静态绑定测试名。

---

## 2. 验收与硬约束

1. 证据 schema 保持 `nvim-pilot-cockpit-evidence/v1`，既有校验字段不被破坏：
   - `executed_tests` 精确匹配 `VARIANT_TESTS`
   - 独立 `TMPDIR`、`XDG_DATA_HOME`
   - `cleanup.source = "external_observation"`，且外部观察发生在 runner fallback cleanup 之前
   - `business_ok` 与 `cleanup.verified` 分离
   - 零匹配测试、ignored、失败、超时、清理失败都必须使样本或证据门禁失败
2. 禁止 nextest 自动重试、禁止 `flaky = pass`；首次失败保留。
3. 并行编排不得吞掉任何 job 的非零退出码，不覆盖任何失败日志；失败后仍输出完整汇总。
4. 同一 `(scenario, variant)` 的多个重复样本默认不并发；同一 Rust 目标内部在完成隔离审计前默认 `max-threads = 1`。
5. 构建、预编译、clippy、fmt 阶段与测试阶段不并发。
6. 所有并行入口支持显式降级到单并发（`NVIM_PILOT_JOBS=1`、`accept_cockpit.py --jobs 1`）用于失败复现与对照。
7. 保持 macOS 自带 Bash 3.2 兼容性；调度辅助逻辑优先使用项目已有的 Python 3。
8. 每次变更评估 Skills 影响；共享 Skill 源文件变更需同步检查内嵌 catalog 和安装验证。

---

## 3. 目标执行图

```text
Stage 0（串行/轻量）
  - 工具版本检查（nvim/lx/uv/python3/cargo/cargo-nextest）
  - cargo fmt --check
  - cargo clippy --locked --all-targets --all-features -- -D warnings
  - 记录候选提交、平台与工具版本

Stage 1（串行构建，一次性完成）
  - cargo build --locked --bin nvim-pilot
  - "$NVIM_PILOT_BIN" --version
  - cargo nextest list --locked --tests --message-format json
      -> 预编译全部测试二进制并生成清单
  - 记录目标二进制摘要，确认后续阶段不替换二进制

Stage 2（并发池，--jobs N，失败不掩盖）
  ├─ joint:rust           -> 一条 cargo nextest run 覆盖 6 个集成目标
  ├─ joint:forge          -> uv lock --check + 必测 pytest + JUnit 门禁
  ├─ joint:native_all     -> nvim --suite all
  ├─ joint:native_smoke   -> nvim --suite smoke
  ├─ joint:evidence_self  -> accept_cockpit.py --self-test
  └─ joint:trace_viewer   -> accept_trace_viewer.py --all

Stage 3（Stage 1/2 成功后，独立并发池）
  ├─ accept_cockpit.py --run --jobs M
  │    -> 每个样本独立 nextest 调用，同上支持按 key 串行
  └─ 静态/打包检查
       ├─ tests/workflow_checks.sh
       ├─ tests/release_checks.sh
       ├─ tests/plugin_dev_eval.py
       └─ scripts/check-skills-package.sh（独立 CARGO_TARGET_DIR）

Stage 4（串行收尾）
  ├─ accept_cockpit.py --validate-dir
  ├─ 残留进程/临时目录检查
  └─ 汇总各 job 状态、日志、首次失败与工具版本
```

说明：

- Stage 3 默认不与 Stage 2 重叠，避免 CP 时序敏感测试受联合验证负载影响；如后续测量证明稳定，可在统一并发配额内有限重叠。
- 静态检查若无构建产物依赖可提前到 Stage 0 并发执行；需在实施时逐一确认依赖。
- `scripts/check-skills-package.sh` 使用独立 `CARGO_TARGET_DIR`，可放 Stage 3，但仍计入总并发上限。

---

## 4. 实施阶段与任务

### 阶段 A：工具链与 nextest 配置

**改动文件**

- `flake.nix`：在 devShell 中加入 `cargo-nextest` 包。
- `.config/nextest.toml`（新增）：
  - 显式配置 `fail-fast = false`、`retries = 0`。
  - 定义 `joint`、`accept` profile。
  - 初始为现有集成测试目标配置独立 test group，每组 `max-threads = 1`，保留原先目标内 `--test-threads=1` 语义，同时由 nextest 调度器并发执行不同二进制：
    - `forge_cli`
    - `forge_mcp`
    - `cockpit_iteration`
    - `sandbox_lifecycle`
    - `resources_cli`
    - `debug_trace_record`
    - `cockpit_e2e`
    - `cockpit_faults`
    - `cockpit_stress`
    - `cockpit_real_plugin`
    - Skills 相关目标经审计后加入
  - 添加注释说明新增集成测试目标必须评估是否加入组配置。
- `docs/development.md`：补充 `cargo-nextest` 为开发依赖，记录最小支持版本（本地已验证 0.9.140）。

**验证**

- `command -v cargo-nextest` 与版本检查通过。
- 在独立临时目录验证 `cargo nextest run --message-format libtest-json` 的实际事件格式，提取失败、通过、ignored、无测试匹配等样例，作为阶段 C 解析器夹具。

---

### 阶段 B：`scripts/test-plugin-development.sh` 并行化

**改动文件**

- `scripts/test-plugin-development.sh`
- 可选新增调度辅助文件，例如 `scripts/run-parallel-jobs.py`（或内嵌到脚本中的 Python 调度段），要求：
  - 最多 N 个并发 job；
  - 每个 job 独立日志文件；
  - 等待全部 job 并记录每个退出码；
  - 任一失败时仍收集其余 job 日志，最后固定顺序汇总并返回非零；
  - 处理中断，终止子进程组并清理临时目录；
  - 避免使用 `xargs` 单一退出码掩盖具体失败。

**具体步骤**

1. 脚本开头增加 `cargo nextest` 可用性和版本检查。
2. Stage 1 串行执行：
   ```bash
   cargo build --locked --bin nvim-pilot
   "$NVIM_PILOT_BIN" --version
   cargo nextest list --locked --tests --message-format json > "$work/nextest-list.json"
   ```
   预编译全部测试二进制；后续不允许触发重编译。
3. `joint:rust` 将原 6 个 `cargo test` 命令改为一条 nextest 调用：
   ```bash
   cargo nextest run --locked --profile joint \
     --test forge_cli --test forge_mcp --test cockpit_iteration \
     --test sandbox_lifecycle --test resources_cli --test debug_trace_record
   ```
   由 `.config/nextest.toml` 控制组内串行与组间并发。
4. 其余 Stage 2 job 并行启动：
   - Forge：`uv lock --check`、必测 pytest、`check_junit.py` 在同一个 job 内串行，保持 JUnit 零跳过门禁。
   - 原生：`--suite all` 与 `--suite smoke` 各占一个 job。
   - `accept_cockpit.py --self-test`。
   - `accept_trace_viewer.py --all`。
5. 并发上限：
   - 支持 `NVIM_PILOT_JOBS` 环境变量或脚本参数覆盖；
   - 默认保守值，例如 `min(4, max(1, cpu_count / 2))`（8 核本机 4，4 核 CI 2）；
   - 文档说明失败诊断使用 `NVIM_PILOT_JOBS=1`。
6. 每个 job 日志写入 `$work/logs/<job>.log`，完成后按固定顺序汇总输出，避免并行输出交错。
7. 可选优化（需实测后决定是否进入首轮）：
   - 若 Forge pytest 进入关键路径，可拆分三个测试文件并发，使用 `-p no:cacheprovider` 与独立 JUnit 文件后合并检查；或引入 `pytest-xdist` 并更新 `forge/uv.lock`。
   - 原生 `--suite all` 可拆为 `unit`/`integration`/`ui` 三个并发 job，前提是确认 mini.test 测试间无共享状态。

**验证**

- 对比并行执行与 `NVIM_PILOT_JOBS=1`：
  - Forge JUnit 41 项零跳过零失败；
  - 原生 all 与 smoke 结果一致；
  - 6 个 Rust 集成目标共 43 项通过；
  - Trace Viewer 52/52；
  - Evidence self-test 通过。
- 注入失败 job，确认：
  - 脚本等待其余 job；
  - 所有日志可读且首个失败突出；
  - 返回非零；
  - 无遗留后台进程和临时目录。

---

### 阶段 C：`tests/accept_cockpit.py` 改用 nextest 并支持并发

**改动文件**

- `tests/accept_cockpit.py`
- 新增解析器夹具（例如 `tests/fixtures/nextest/` 或 `self_test` 内嵌样例）
- `tests/common/forge_lab.rs`（证据文件原子写加固）
- `tests/workflow_checks.sh`、`tests/plugin_dev_eval.py`（静态 token 断言更新）

**执行模型**

1. 增加 `--jobs N` 参数，默认遵循统一保守并发策略，支持 `--jobs 1`。
2. `--run` 在启动 worker 前执行一次 `cargo nextest list --locked --tests --message-format json` 预编译 CP 相关目标；构建失败直接清晰报错，不生成误导性样本分片。
3. 每个样本命令改为：
   ```bash
   cargo nextest run --locked --profile accept \
     --test <target> \
     -E 'test(=<exact_test_name>)' \
     --message-format libtest-json \
     --no-fail-fast \
     --retries 0
   ```
   - 保留每样本独立 `TMPDIR`、`XDG_DATA_HOME`；
   - 保留 `Popen(..., start_new_session=True)`、600 秒超时、进程组终止、外部 `ps` 清理观察；
   - 外部清理观察仍发生在任何 runner fallback cleanup 之前；
   - 每个样本的 stdout/stderr 独立保存。
4. 并发安全：
   - 相同 `(scenario, variant)` 的重复样本使用 key 级互斥锁或调度分组，确保不重叠；
   - `record_j_evidence` 改为临时文件写入后原子 rename，保持文件名与 JSON 结构不变；
   - 结果聚合按 `expected_samples` 原始顺序输出分片，不依赖完成顺序；
   - 捕获 Ctrl-C/SIGTERM，终止所有活动样本进程组并清理临时目录。
5. 解析器与判定：
   - 新增 nextest `libtest-json` 解析，产出 `executed_tests`、`passed_count`、`failed_count`、`ignored_count` 和汇总存在标记；
   - 保持现有严格判定：退出码为零、零失败、零 ignored、精确匹配预期测试、零匹配测试失败；
   - 超时保持 `incomplete` 并保留首次失败和清理标记；
   - nextest 测试失败/无测试匹配等非零退出码不得被当作通过；
   - `first_failure` 从 JSON 事件和保存的日志中提取 panic/assertion/error 文本；
   - 样本 `command` 记录实际 nextest 命令；记录 `cargo-nextest` 版本；
   - `--self-test` 增加 nextest 通过、失败、ignored、零匹配、超时/无汇总、JSON 损坏、乱序完成聚合、同 key 串行化等用例。
6. 兼容与回退：
   - 可保留 `--runner cargo-test` 作为诊断/回滚路径，默认先不切换；新旧路径在对照通过后切换默认值；
   - 更新文档中关于 `--exact` 的描述，并同步更新 `tests/plugin_dev_eval.py` 与 `tests/workflow_checks.sh` 的静态检查，改为校验精确 filterset、`VARIANT_TESTS`、`external_observation` 等关键断言。

**验证**

- `python3 tests/accept_cockpit.py --self-test` 全部通过。
- `--dry-run` 输出与原来一致。
- 独立窗口执行 `--run --mode pr --platform macos --jobs 1` 与 `--jobs 4` 对照：
  - 非 CP24 样本 70/70 通过，分片校验 `ok: true`；
  - `cleanup_failures`、`conflicts`、`wrong_context`、`missing` 均为空；
  - 分片结构、顺序一致；
  - 至少连续 3 次测试无时序 flake；
  - 无残留 nvim/cargo 进程和 `cp-*`/`cpxdg-*` 目录。

---

### 阶段 D：完整验证链与 CI 接线

**改动文件**

- 新增或扩展统一本地验证链脚本（例如 `scripts/run-verification-chain.sh`，名称实施时定），或扩展 `scripts/test-plugin-development.sh` 覆盖完整链。
- `.github/workflows/CI.yaml`、`nightly.yaml`、`release.yaml`（如需显式传 `--jobs` 或更新静态断言）。
- `docs/development/acceptance.md`、`docs/release.md`、`docs/development.md`。
- `skills/shared/managed-development.md`、必要时 `skills/nvim-plugin-dev/SKILL.md`。
- `tests/workflow_checks.sh`、`tests/plugin_dev_eval.py`、必要时 `tests/release_checks.sh`。
- `src/skills/catalog.rs` / `tests/skills_catalog.rs`（仅当 Skill 引用白名单受影响）。

**具体步骤**

1. 统一脚本覆盖 Stage 0–4，执行当前手工长链的全部步骤：
   - fmt、clippy、联合验证、skills 目标测试、静态检查、CP 矩阵、validate-dir、check-skills-package；
   - 将 `skills_catalog` / `skills_cli` / `skills_install` 接入 nextest 的独立 target 组（初始组内串行）。
2. 安排静态检查位置：确认 `workflow_checks.sh`、`release_checks.sh`、`plugin_dev_eval.py` 是否依赖构建产物；纯静态可放 Stage 0 并发，依赖二进制的放 Stage 2 并发。
3. CI 保持现有顺序要求：
   - `setup-plugin-development` -> `scripts/test-plugin-development.sh` -> `accept_cockpit.py --run` -> `--validate-dir`；
   - 确保 `tests/workflow_checks.sh` 中“联合检查必须在 CP 矩阵之前”的断言仍成立；
   - 4 核 runner 可显式传 `--jobs 2`，本机 8 核默认更高并发；
   - 日志记录 nextest 版本与并发参数。
4. 同步文档与 Skills：
   - 说明 nextest 安装、最小版本、并行度覆盖方式和串行复现方式；
   - 更新 CP 证据执行器描述与 `cargo test` 复现示例；
   - 运行 `tests/plugin_dev_eval.py`、`scripts/check-skills-package.sh` 验证 Skill 一致性。

---

## 5. 并发安全审计与第二轮放开

第一阶段保持每个 Rust 测试目标内部 `max-threads = 1`，仅并发不同目标。第二阶段逐个审计后放开目标内并发：

**审计项**

- 是否各自使用独立临时目录、XDG、TMPDIR；
- 是否存在固定端口、固定 socket、固定 `/tmp` 路径；
- 是否写入共享文件（特别是 `target/adv-j-evidence`）；
- 是否有时序敏感断言（debounce、超时、帧新旧、外部清理窗口）；
- 是否依赖测试顺序或进程内全局状态。

**候选目标**

- 优先审计：`sandbox_lifecycle`（166s 关键路径）、`cockpit_iteration`（115s）、`resources_cli`、`forge_mcp`、`forge_cli`、`debug_trace_record`。
- 通过多次重复与压力运行后，将对应 group 的 `max-threads` 提升到 2–4，同时受总并发预算约束。
- `cockpit_faults`、`cockpit_e2e`、`cockpit_stress`、`cockpit_real_plugin` 默认保持组内串行，除非具备充分隔离与稳定性证据。
- 若 `sandbox_lifecycle` 无法安全放开，则它构成联合脚本的并行下限（约 166s），需在基准记录中如实说明。

---

## 6. 风险与缓解

| 风险 | 缓解 |
|---|---|
| 并发下时序敏感测试 flake | 初始组内串行；总并发保守；CP 矩阵与联合验证分阶段；支持单并发复现；nightly 10 次重复验证 |
| 并发 cargo 编译替换二进制 | 只在 Stage 1 构建与预编译；测试阶段使用 `nextest list` 预编译产物；记录二进制摘要 |
| nextest `libtest-json` 为实验格式 | 固定最低版本并记录实际版本；夹具锁定解析行为；格式不符显式失败 |
| 同名证据文件写竞争 | 相同 `(scenario, variant)` 样本串行化；`record_j_evidence` 原子写 |
| 并行日志覆盖或退出码丢失 | 独立 job 日志、固定顺序汇总、保留所有非零退出码、保留首个失败 |
| Nix/CI 缺少 nextest 或版本差异 | `flake.nix` 加入依赖；脚本启动时版本检查；CI 记录实际版本 |
| 高负载导致清理观察误报 | 外部观察 token 保持每样本唯一；限制总并发；CP 矩阵不与重负载套件重叠 |

---

## 7. 验证矩阵（完成定义）

- `bash scripts/test-plugin-development.sh`：并行与 `NVIM_PILOT_JOBS=1` 对照均退出码 0，所有子套件测试数与产物一致。
- `python3 tests/accept_cockpit.py --self-test`：新增 nextest 夹具用例全部通过。
- `python3 tests/accept_cockpit.py --run --mode pr --platform macos`：非 CP24 样本 70/70 通过；`--validate-dir` 输出 `ok: true`；并行和串行结果一致。
- 至少 3 轮并行联合验证和 CP 矩阵无 flake，无残留进程/临时目录。
- `cargo clippy --locked --all-targets --all-features -- -D warnings`、`cargo fmt --check` 通过。
- `bash tests/workflow_checks.sh`、`bash tests/release_checks.sh`、`python3 tests/plugin_dev_eval.py`、`bash scripts/check-skills-package.sh` 通过。
- 目标二进制在 Stage 2–4 未被重编译或替换（摘要一致）。
- 实测记录并行前后各阶段耗时分母与并发参数，写入验收说明或报告。

---

## 8. 估计收益与回滚

- **基线**：`test-plugin-development.sh` 约 7m07s；CP 矩阵约 3m19s；整链约 11 分钟以上。
- **预计并行后**：联合脚本约 3–3.5 分钟（受 `sandbox_lifecycle` 166s 与预编译约束）；CP 矩阵 4 并发约 1–1.5 分钟；整链约 4–5 分钟。第二阶段的组内并发审计通过后可进一步缩短。
- **回滚**：
  - 调度层支持 `NVIM_PILOT_JOBS=1` 与 `accept_cockpit.py --jobs 1` 串行回退；
  - `accept_cockpit.py` 可保留 `--runner cargo-test` 诊断回退路径；
  - `cargo-nextest` 配置和脚本改动可独立回退，不影响产品实现与证据 schema；
  - 若并行引入不可控 flake，保留 nextest 调度但降低并发或仅启用跨目标并行。
