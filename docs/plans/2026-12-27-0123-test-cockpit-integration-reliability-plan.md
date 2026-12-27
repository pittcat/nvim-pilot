---
title: "Pilot 3 - Cockpit Integration and Reliability - Plan"
type: test
date: 2026-12-27
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Pilot 3 - Cockpit Integration and Reliability - Plan

[2026-12-27 联合复核与未验收项](../reports/2026-12-27-pilot-integration.md)

## Goal Capsule

- **Objective** 维护者能在发布前发现偶发重载错误、状态丢失和资源泄漏，并判断联合开发是否真的节省时间。
- **Means** 真实 MCP、隔离 Neovim、独立资源核对和重复故障实验（KTD1–KTD5）。
- **Authority** 以本计划的 R 编号约束产品行为，KTD 编号约束实现。沿用 `AGENTS.md` 和 `docs/release.md` 的兼容及发布规则。
- **Execution profile** 本计划按一个 PR 组织，开发者交付实现与验证记录，维护者决定合并和发布。
- **Stop** 实验身份不明、清理失败或证据可能泄露时停止该批实验，保留已脱敏的最小诊断。

[1 · 工程整合](2026-12-27-0123-refactor-forge-cockpit-integration-plan.md) · [2 · Agent 开发流程](2026-12-27-0123-feat-agent-plugin-development-plan.md) · [3 · 联调与验收](2026-12-27-0123-test-cockpit-integration-reliability-plan.md)

---

## Product Contract

### Summary

为每轮修改保留可复查的运行、画面和资源证据。把 Cockpit 与 Pilot 的专项联调设为独立验收项，再验证 Forge 生成工程的完整使用过程。

### Problem Frame

原 Cockpit 联调报告 P01/P02 已覆盖一次编辑器保存、重新建实例和 copy 隔离。它无法证明 Agent 外部写盘、持续重载、异常恢复或多个实验相互隔离。单次 reload 耗时也无法估算开发任务耗时。

### Requirements

**正确性**

- R1. 每个 CP 场景在真实 Pilot 服务与独立 Neovim 上判定，明确记录输入、预期、实际、第一处差异及清理状态。
- R2. 重载同时核查运行记录、业务状态、独立资源计数和可见行为，避免旧帧与旧回调造成假通过。
- R3. 长时间压力、故障恢复、跨会话和版本边界都有独立判据。

**交付**

- R4. 五种 Forge 模板分别按自身能力验收，至少一个真实插件完成外部编辑到干净复验。
- R5. 发布判断保留所有首次失败，跨平台重复执行有明确的通过分母。
- R6. 在同一任务比较原生、Pilot、Pilot 加 Cockpit 三种模式的总成本与正确率。

### Scope Boundaries

不在用户工作实例或原始插件目录注入故障。测试范围限获准的临时副本。终端像素与媒体能力沿用可选 agent-tty，主矩阵覆盖 Neovim Grid。压力次数是验收预算，不构成可靠性概率保证。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **双基线**。先固定计划 1 导入前各仓提交、工作区差异和原测试结果，再在合并版本复跑。计划 2 每个接口可用时即接入对应 CP，用例未实现前按相同标准手工核查。
- KTD2. **真实交互**。沿用 `tests/sandbox_lifecycle.rs` 和 `src/server/debug/experiment_tests.rs`。每次独立重复使用新会话、私有 XDG、临时 fixture 和新实验。只在单次耐久测试内部复用同一实例。每轮写唯一可见标记。
- KTD3. **独立判据**。以外部记录的实验、目标、run、代次、revision 和 frame 关联，不从时间顺序推断因果。按资源类型和归属比对 Neovim 的 autocmd、映射、窗口、缓冲区与受管账本。timer 用工厂记录创建、关闭及副作用，独立于 scope 计数。
- KTD4. **有限等待**。新帧和 run 分别设 5 秒初始截止时间，启动独立设 60 秒。负向断言持续观察至少两个防抖周期加一次事件循环，并配同轮正向对照。保留实际耗时，调整阈值需附慢环境证据。
- KTD5. **失败保真**。结果分 passed、failed、blocked、incomplete、skipped。缺失样本、超时、断言不全和意外跳过均不能获得通过。诊断重跑另记，保留首次结果。

### High-Level Technical Design

**证据链**　独立实验 → 初始画面与清单 → 单一刺激 → 运行终态 → 同帧业务断言 → 独立资源核查 → 冷启动对照 → 销毁核验。

### Scenario Matrix

默认 Neovim 0.13+、persistent、100×30、网络关闭。除特别注明外，使用 link 指向可丢弃的 demo_panel 副本。预检旧目标、第三项选中和计数初值。每个子变体单独记样本，故障注入预期的拒绝只有与明确判据一致才算通过。

| ID | 触发与对照 | 必须观察到 |
|---|---|---|
| CP01 | 外部直接写盘及原子替换各一次，先不提交再显式提交 | 提交前旧标记不变，提交后恰好一个新 run 与新标记 |
| CP02 | 一批同时改入口标题和延迟子模块 | 只有一代生效，标题与首次 Enter 标签均来自该批次 |
| CP03 | 开启 watch 后连续真实保存，另测重载中保存 | 防抖窗口内合并一次，运行中写入只追加一次 |
| CP04 | 在同一实验连续 100 次修改并按 Enter | 每次计数只增一，选中项保持，旧代活跃资源为零 |
| CP05 | 同一实验 1000 次交替修改 | 每轮检查轻量计数，每 50 轮及结束核对完整清单，无多余受管资源 |
| CP06 | 注入语法错误再修复 | precheck_failed，旧窗口和旧代仍工作，修复后新标记出现 |
| CP07 | 新 setup 注册部分资源后抛错 | recovered，半成品清零，恢复代使用旧 revision，延迟 require 读取旧代码 |
| CP08 | 新旧 setup 均失败，另测恢复 health 失败 | restart_required，自动监听停止，再保存不产生重试 |
| CP09 | 旧 timer、schedule 在新代后到达 | 旧回调被拦截，新回调一次生效，业务计数无额外变化 |
| CP10 | 多轮映射与浮窗重建后输入 Enter | 同帧匹配本轮标题和第三项，后继帧计数增一，焦点正确 |
| CP11 | copy 中先改宿主，再改私有副本 | 宿主修改不生效，私有修改可见，重建后才读取宿主新值 |
| CP12 | 连续重发同 ID，再用同 ID 改参数 | 返回原记录或冲突，run 增量始终为一 |
| CP13 | 提交后丢响应、等候超时、记录淘汰 | 查询已有结果或明确未知，无第二次写入 |
| CP14 | 强制使用旧帧或命中另一窗口同名文本 | 错帧与歧义定位失败且不发送按键，准确定位后通过 |
| CP15 | 实验中止、到期、创建中断各一次 | 不重连工作实例，清理当前实验，其他实验仍可用 |
| CP16 | 缺依赖、关闭模块、旧服务缺能力 | 受管路径说明原因，普通 Pilot 操作仍可用 |
| CP17 | 两会话使用相同目标名和不同标记 | 各自仅见本实验事件，交叉读写被拒，销毁其一不影响另一方 |
| CP18 | 热重载后在全新实例重放同一前置操作 | 比较标题、选中项、计数、焦点和健康状态，排除运行 ID 等易变值 |
| CP19 | 越界软链接、同前缀目录、preload 遮蔽 | 拒绝错误目标，正常目标配置和资源不变 |
| CP20 | 冻结、环形淘汰、导出后离线查看 | 缺口可见，敏感哨兵未泄露，错误关联不被接受 |
| CP21 | vim.loader 开关分别执行 CP01、CP07 | 新代码和恢复代码均来自期望 revision，无缓存串用 |
| CP22 | 清理函数抛错，旁置非目标映射和窗口 | 继续逆序释放其余资源，报告失败，非目标资源仍可用 |
| CP23 | 改变已确认计划、撤销权限、调用受限工具组 | 无操作落地，返回对应拒绝原因 |
| CP24 | 修改真实插件的渲染与异步处理 | 独立重放业务断言，交互无重复，干净实例与热加载一致 |

---

## Implementation Units

### U1. Capture baseline evidence

- **Goal** 保留每次实验的输入、结果与清理证明。
- **Requirements** R1、R5、KTD1、KTD2
- **Dependencies** 先在计划 1 U1 前采集源基线，自动化接入使用计划 1 U3 的迁入样例
- **Files** `tests/cockpit_e2e.rs`、`tests/common/cockpit.rs`、`tests/fixtures/cockpit/`、`docs/reports/cockpit-baseline.md`
- **Approach** 复用原 demo_panel 与 P01/P02，固定来源与初始状态。记录候选版本、平台、随机种子、后端和实验内相对时间。
- **Test scenarios**
  - 正常实验销毁时进程已回收、目录移除、列表无本次实验。
  - 故意设置错误标题时保留预期、实际及首个失败帧，后续步骤停止。
- **Verification** 证明测试能发现错误，不能以进程退出码代替结果。

### U2. Exercise reload behavior

- **Goal** 验证真实外部写盘和编辑器保存。
- **Requirements** R1–R3、KTD3、KTD4
- **Dependencies** U1、计划 2 U3–U4
- **Files** `tests/cockpit_e2e.rs`、`tests/common/cockpit_reload.rs`、`tests/cockpit/integration/test_hot_reload.lua`
- **Approach** 按 CP01–CP04、CP10–CP11、CP14、CP18、CP21 覆盖两种触发途径。先保存失败样例，再接入自动化。
- **Test scenarios**
  - CP01 由沙箱外进程写盘，禁止用内部 write 模拟。
  - CP10 在同一 frame_id 上完成两条断言。
  - CP18 从最终源码启动，重新构造状态后比较。
- **Verification** 原生测试解释内部代次，真实 MCP 验证用户可见结果。

### U3. Inject faults and load

- **Goal** 检出恢复错误和跨实验污染。
- **Requirements** R2、R3、R5、KTD3–KTD5
- **Dependencies** U1、计划 2 U2–U5
- **Files** `tests/cockpit_faults.rs`、`tests/cockpit_stress.rs`、`tests/cockpit/integration/test_lifecycle.lua`、`tests/debug_trace_record.rs`
- **Approach** 运行 CP05–CP09、CP12–CP13、CP15–CP17、CP19–CP20、CP22–CP23。对队列顺序使用可控时钟，再用真实事件循环复测。
- **Test scenarios**
  - CP05 每次保留资源增量及首个偏离点，采集内存趋势供排查。
  - CP07 在恢复后首次触发延迟模块，拒绝误用新文件。
  - CP13 区分已执行但未送达与未执行，核查 run 数。
  - CP17 同时提交、交错销毁，按会话检查日志。
- **Verification** 完整矩阵逐项有记录。资源数量稳定不能替代行为计数检查。

### U4. Verify generated projects

- **Goal** 覆盖安装后的三组件协作。
- **Requirements** R4、R5
- **Dependencies** U2、U3、计划 2 U6
- **Files** `forge/tests/e2e/test_pilot.py`、`tests/accept_cockpit.py`、`tests/plugin_dev_eval.py`、`tests/skills_cli.rs`
- **Approach** 在隔离安装后生成五种工程。basic 走受管全链，其他模板按能力验证。CP24 使用获准的真实 UI 插件固定版本临时副本，记录适配差异与独立预期。
- **Test scenarios**
  - basic 依次生成、同步、测试、改动、故障、修复、冷验、构建及安装验证。
  - library 无 vim 依赖，agent 使用本地模拟，rpc 验证取消。
  - tui 的 Git-only 安装验证为预期 skipped，LuaRocks 发布仍阻止。
  - 升级 Skills 后完成一次成功任务和一次权限拒绝。
- **Verification** CP24 缺少可用样本时记 blocked，禁止用 demo_panel 替代。

### U5. Measure developer time

- **Goal** 量化减少的重复操作和引入的额外成本。
- **Requirements** R6
- **Dependencies** U4
- **Files** `tests/plugin_dev_oracle.py`、`tests/bench_cockpit.py`、`docs/reports/pilot-development-benchmark.md`
- **Approach** 固定模型、任务、输入状态和验收脚本，轮换三种模式的执行顺序。选 UI 改动和异步故障各一项，每模式每项至少 10 次独立尝试。
- **Test scenarios**
  - 计时从接收任务到干净复验和清理结束，另列准备与热迭代时间。
  - 记录正确率、失败数、工具调用、重启、可得 token 与中位数、P95。
  - 缺失 token 记不可用，超时列入分母并单列，不删除慢样本。
- **Verification** 只在正确率不降且两项中位耗时均下降时报告观察到提速，同时公开样本量和分布。

### U6. Enforce evidence gates

- **Goal** 区分快速检查、夜间负载和发布验收。
- **Requirements** R1、R5、KTD5
- **Dependencies** U2–U5
- **Files** `.github/workflows/CI.yaml`、`.github/workflows/nightly.yaml`、`.github/workflows/release.yaml`、`tests/workflow_checks.sh`、`docs/release.md`、`skills/nvim-plugin-dev/SKILL.md`
- **Approach** 聚合预期场景和样本清单，检查缺分片、缺清理、首次失败和跨提交混入。将复现及报告读取步骤写入已安装 Skill。
- **Test scenarios**
  - 同一场景相同样本 ID 被重复上传时去重，缺少独立重复仍阻止通过。
  - 删除一个报告分片，聚合失败。
  - 首次失败后重试成功，原批仍失败。
  - 旧提交的绿色报告不能放行新候选版本。
- **Verification** 用构造报告验证聚合逻辑，再用真实候选版本验证门槛。

---

## Verification Contract

### Required runs

- 相关 PR 在 Linux 的 Neovim 0.13+ 上将 CP01–CP04、CP06–CP14、CP16–CP18、CP23 各独立重复 3 次。变更涉及的其余场景至少执行一次。
- Nightly 在 Linux 和 macOS 各跑 CP01–CP23。除 CP05 每平台一次完整 1000 轮外，每个适用变体独立重复 10 次。CP21 单列统计，不抵扣 CP01、CP07 的样本。CP24 在有授权的固定环境独立运行 3 次。
- 发布候选要求同提交 Nightly 全绿、U4 五模板安装结果、CP24 证据和 U5 对照报告。另跑最低 0.11.3 与 stable 的核心回归，低于 0.13 只验证受管拒绝和核心能力。不得用低版本结果替代 0.13+ 矩阵。

### Evidence and reproduction

通过 `scripts/run-test.sh`、Forge pytest、迁入的 mini.test 全套和 smoke 记录分层结果。用 `tests/workflow_checks.sh` 核查工作流。预期样本数按场景变体、平台、版本和重复次数展开，要求所有必跑样本通过。预期的 Git-only 跳过只证明分类正确。

失败保留脱敏 manifest、事件序号区间、run 摘要、资源差异、帧引用、复现步骤和清理结果。仅在授权时附经校验 Trace。对真实缺陷在新实例独立复现两次，最小化后转为 mini.test 或 Rust 回归，核对原版失败、修复通过、回退再失败及正常对照。混合结果标 flaky，未解决前阻止放行。

---

## Definition of Done

U1–U6 的报告可按候选提交复核。CP01–CP24 均有实际结果和独立清理记录。即使效率无提升也如实交付数据，不能因性能改善放宽正确性门槛。
逐项附上 U 编号对应的验证证据，标明未执行项，移除试验代码、临时目录及本次创建的子进程。
