---
title: Sandbox and Test Runner Reliability - Plan
type: fix
date: 2026-12-27
deepened: 2026-12-27
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
origin: docs/reports/2026-12-27-sandbox-run-and-test-runner-issues.md
---

# Sandbox and Test Runner Reliability - Plan

## Goal Capsule

- **Objective** 插件开发者能判断一次测试是否真的执行、失败在哪、何时可以安全再跑。丢失响应后，Agent 能查到对应运行的证据。
- **Means** 按作业归属回收进程，按步骤传递预算，按运行保存证据，按指定地址发现实例（KTD1–KTD6）。
- **Authority** 用户确认的全项目范围和 `AGENTS.md` 优先。以 [原报告](../reports/2026-12-27-sandbox-run-and-test-runner-issues.md) 的实测为基线，以源码和回归用例检验修复建议。
- **Execution profile** 一个 PR，先完成 P1，再完成诊断、交接和输出优化。实现者负责开发和联合验证，维护者决定合并与发布。保留当前分支。
- **Stop conditions** 无法证明进程或实例归属时停止对应写入或发信号，保留诊断。不得清理宿主共享进程组、真实编辑器或默认 tmux 服务。

---

## Product Contract

### Summary

覆盖沙箱、独立测试、回放和复用这些能力的入口，同时修复 Forge、验收脚本、Cockpit 与实例交接中同类问题。每个入口都要能解释生效参数、结果来源和未完成的清理。

### Problem Frame

报告在 `53e571f` 观察到测试外层退出后仍有 Neovim 存活，另一次 RPC 超时后 Go 测试继续运行。两次测试互相干扰，调用方又只看到了未解析或无效的结果。旧消息混进新运行、业务快照无法追溯和交接时返回其他项目路径，进一步降低了诊断可信度。

### Key Decisions

- **跨项目模块排查** (session-settled: user-directed — chosen over 仅查 A–J 的直接调用链: 覆盖共用机制在不同入口的失效方式)。Governs R1, R2, R3, R4, R5, R6, R7, R8.

### Requirements

**执行与回收**

- R1. Plenary 在实际执行用例的进程中能加载实验声明的插件。环境失败、无用例、断言失败、输出不完整和超时可区分。
- R2. 自有短作业在正常退出、异常退出、取消和超时后都要检查残留。无法确认清理时不得报告安全完成。
- R3. 沙箱写操作超时后明确报告执行状态和可能的副作用。状态不明期间禁止自动重试和重叠写入，保留只读诊断及销毁能力。

**输入与证据**

- R4. MCP schema、反序列化和实际执行对支持字段达成一致。调用方能看到有效时限及限制来源，非法参数在副作用之前被拒绝。
- R5. 当前步骤的返回值、错误类别、提示状态和新增消息可可靠区分。超时不得冒充业务断言失败。
- R6. Cockpit 的同一成功运行在 iterate 和 run 中提供一致的业务证据。缺失或淘汰时明确告知，不能借用当前状态。

**发现与交付**

- R7. 交接核验只探测给定地址，保留身份、项目与连接代次校验。默认列表仍支持原有发现行为。
- R8. Agent 可选择简短响应，保留诊断和恢复必需信息。已安装的 Skills 使用与服务一致的参数和恢复指引。

### Acceptance Examples

- AE1. Covers R1, R2. 私有 work 目录外的插件仅通过实验路径可见。用例成功加载后即使启动器提前退出，同组残留也会被发现并处理。
- AE2. Covers R3, R5. Lua 修改缓冲区后卡住，调用方能识别超时和可能已写入。第二个写请求不会重复执行第一批工作。
- AE3. Covers R6. A 完成后响应丢失，B 已提交。按 A 的编号查询只能读到 A 的快照或明确的不可用原因。
- AE4. Covers R7. 两个地址指向同一实例，环境变量指向第三个项目。核验过程中第三个地址收到零连接。

### Scope Boundaries

仅覆盖本项目发起或管理的执行。保留用户编辑器的权限和交互边界，不默认发送回车，不清空消息，不给外部 agent-tty 服务套用本地进程组清理。沿用 `docs/agent-tty.md` 的显式后端选择。

暂不新增通用后台作业服务、跨重启的快照数据库或按 PID 全机搜索别名。现有实验和运行记录足以支持本次恢复。若未来要求跨服务重启恢复，再单独设计留存与授权。主动脱离进程组且无可信作业标识的进程无法承诺自动清除。

---

## Planning Contract

### Evidence and Priority

基线为 `53e571f`。A–J 的运行现象来自报告，以下扩展项来自静态追踪。风险触发条件需要在实现时验证。孤儿长期存活的内部原因、分页调度细节和 E1502 的精确触发点仍属推断。

| 优先级 | 来源 | 代码证据与影响 | 落点 |
|---|---|---|---|
| P1 | A | `src/server/debug/tests.rs` 的 PLENARY_LAUNCH 嵌套启动，wait 返回后 disarm。已有 kill_process_tree 会发组信号，缺口在调用时机 | U1 |
| P1 | 扩展 | 同文件约 1944 行的 Ok 分支也包含 wait 错误。两个读任务超时后丢失句柄。capture_stream 只留前 4 MiB，尾部摘要可能丢失 | U1 |
| P1 | 扩展 | `src/forge.rs` 约 527 行先读完 stdout 再读 stderr。大 stderr 可能阻塞。Python adapter 另建会话，外层组清理覆盖不到内层 | U2 |
| P1 | 扩展 | `scripts/run-parallel-jobs.py` 的 run_job 在 leader 退出时移除 active，TERM 后仅按 active 升级，忽略 TERM 的后代可能逃过清理 | U2 |
| P1 | B、E | `src/server/debug/replay.rs` 的 Step 派生带标签 schema，Lua 和 Command 不接收 timeout_ms。报告所述客户端扁平展示仍需与原始 tools/list 对照。custom 仅处理 plugin_dirs | U3 |
| P1 | 扩展 | replay 的 Tests 分支直接传自己的预算，Wait 的内部等待可用尽外层剩余时间。compare、profile、bisect 和 Cockpit 都复用 run_steps | U3 |
| P1 | C、D | `src/server/debug/sandbox.rs` 原生 spawn 未隔离组，销毁主要等待直接子进程。普通 eval 丢失超时类型，监视路径另有独占 UI 前提 | U4 |
| P2 | F、G | replay 的 LUA_STEP 直接返回对象，probe_data 只留消息。messages_tail 与 failure_context 二次反转，成功也采历史 | U5 |
| P2 | H、扩展 | `src/neovim/selection.rs` 只关闭两个目录来源，`src/neovim/discovery.rs` 约 347 行仍追加 NVIM。精确地址也可能探测额外实例 | U6 |
| P2 | I | `lua/nvim-pilot/cockpit/reload.lua` 约 689 行验证后丢弃快照，`src/server/debug/cockpit.rs` 约 1124 行另行采样 | U7 |
| P3 | J | `src/server/debug/tools.rs` 约 2155 行重复展开 plan 和 capabilities，受管摘要还有重叠字段 | U8 |

### Key Technical Decisions

- KTD1. **由启动方持有作业所有权**。Unix 原生沙箱与每个短作业分别建独立组。启动时保存身份，清理时验证专属组、生命周期及宿主排除条件。直接子进程由唯一持有者 wait，组内残留单独核验。不得在 leader 已回收后对旧 PID 补发单进程信号。取消时把清理交给仍持有句柄的监督任务。读任务保留可取消句柄，超时显式终止并收尾，依据 [Tokio JoinHandle](https://docs.rs/tokio/latest/tokio/task/struct.JoinHandle.html)。
- KTD2. **保持顶层 timeout_ms 的单步默认语义**。普通步骤缺省 5 秒，范围 100–30000 ms，显式超界在执行前给出边界和替代入口。Lua、Command 接受单步覆盖。Tests 保持独立 runner 预算，上限 600000 ms。已有调用方总截止时间始终优先，耗尽后禁止用下限重新扩张。只有受控等待能预留 RPC 返回时间，任意 Lua 内的等待无法由服务改写。
- KTD3. **分别记录调用结果和实验可用性**。保留内部 Pass、Fail、Invalid，避免 bisect 将基础设施异常判成可复现失败。公开报告另给 timed_out、具体 error_type、执行确定性、清理状态与下一步。写 RPC 已发出且结果未知时隔离该实验，只有取得同一操作终态并核清自有作业才解锁，否则销毁重建。普通查询超时不触发写隔离。
- KTD4. **在 Lua 跨 RPC 前验证数据**。按当前递归路径判环，限制深度、节点数和编码字节数。只接受 JSON 可表达的有限值，保留 vim.NIL 与空对象语义。使用受保护的编码并在 Rust 解析一次。先以深度 16、10000 节点、单值 256 KiB 做边界用例，根据现有夹具记录调整依据。
- KTD5. **在候选生成处限定来源**。为 list_instances 增加可选 restrict_to_targets，默认关闭。精确 target 复用同一限定逻辑。无需为 resolve 或 inspect 增设隐式扫描。aliases 只证明本次已验证的候选。
- KTD6. **复用已验证的业务快照**。在 verify 时冻结副本，健康检查、缓存一致性检查和提交成功后才随 runs.finish 写入。沿用 runs.lua 的内存淘汰机制。资源快照、恢复用旧状态与业务证据分开。

### High-Level Technical Design

下列流程说明 KTD1–KTD6 的责任边界，具体类型由各模块沿用现有接口。

**组件关系**　MCP / CLI → 参数与权限检查 → 实验或 Forge 作业持有者 → Neovim / 测试子进程 → 结果消费者。

**调用协议**　校验整批 → 预留操作身份 → 发起一次 → 收到终态或记录未知 → 只读核验。

**实验状态**　可写 → 写入中 → 已确认完成 → 可写。写入中 → 结果未知 → 隔离 → 核验解锁或销毁。

**短作业生命周期**　创建专属组 → 并发读流 → 等待 leader → 核验余组 → 有界收尾 → 发布报告。

**清理决策**　归属不明则停止发信号。已确认且组为空则结束。有残留先 TERM，宽限期后仍存活且归属有效才 KILL。最终核验失败返回清理未确认。

**证据流**　步骤前基线 → 受保护的执行 → 有界返回值和消息增量 → StepOutcome → RunReport → 回放或归约判定。

| 输入组合 | 接口行为 |
|---|---|
| 普通 Lua / Command | 仅观察提示，按 KTD2 计时 |
| 显式 auto_dismiss | 仅现有授权及独占 UI 检查通过后可处理已确认提示 |
| 录制草稿携带 auto_dismiss | 拒绝，保留原权限边界 |
| 限定发现且 targets 为空 | 参数错误，不回退默认来源 |
| 限定发现且 all 为真 | 仅放宽项目过滤，候选集不扩大 |
| create 未选精简 | 保留原响应结构 |

### System-Wide Impact

Forge 的 machine_timeout 允许配置 0 关闭外层时限。顺序读管道此时可能无限等待，因此 U2 即使在无超时模式也要并发读流。保留既有配置语义。Python 对独立会话负责，Rust 不能仅凭自身组已退出就宣称整个树清理成功。

Cockpit 的 run 查询同时返回当前 target 与资源。U7 必须标清它们的采样时间和来源，历史业务证据只取对应记录。显式 target 与记录不一致时先拒绝，再读取资源。限制返回给本实验授权方，避免在 iterate 的 run 和 probe 中重复携带同一快照。

以 `docs/development/integration.md` 为准。公开字段优先追加。严格拒绝原来静默忽略的参数属于兼容性变化，需在工具说明和变更记录中给出替换示例。已有归档采用独立兼容读取，禁止把新请求的严格校验直接套到旧归档上。

---

## Implementation Units

### U1. Test runner ownership and Plenary

- **Goal** 让独立测试和 Tests 步骤共享真实可用的运行环境和完整终态。**Requirements** R1, R2。**Dependencies** 无。
- **Files** `src/server/debug/tests.rs`、`src/server/debug/experiment_tests.rs`、`src/testdata/debug/plugins/test-fixture/lua/plenary/busted.lua`、`tests/plugin_dev_oracle.py`。
- **Approach** 先固定现有替身的计数和失败详情，再以预置、记录版本的真实 Plenary 做隔离验证。沿用 sandbox.test_args，在同一 headless 进程调用 [plenary.busted.run](https://github.com/nvim-lua/plenary.nvim/blob/master/lua/plenary/busted.lua#L206-L254)。尊重其退出行为，空文件也可能退出 0。以结构化启动错误、完整摘要和退出码共同判定。按 KTD1 修复所有 runner，参考 `src/server/debug/agent_tty.rs` 的共享读流截止时间。分开保留有界解析数据与滚动尾部，明示截断。
- **Test scenarios**
  1. Covers AE1. link 和 copy 各加载只能从实验路径找到的模块，断言路径、用例数和失败名。
  2. 缺依赖、空文件、未知输出和断言中出现 module not found 分别归类，避免只凭字符串判环境错误。
  3. leader 退出 0、退出 1、等待错误、超时及取消分别带持管道的后代，断言组清理和读任务终止，旁路哨兵存活。
  4. 输出超过捕获上限且摘要在末尾，保留真实尾部，缺失摘要不能判通过。Mini 和 Lua 的既有结果仍可读。
  5. 对照 TestRunReport::status 的非 Mini 分支，构造解析成功但计数全零、只出现成功行、正常退出但清理未确认三例。分别验证 empty、incomplete 和清理错误，独立工具与 Tests 步骤均不得报通过或将其作为业务失败归约。
- **Verification** 替身验证协议，真实依赖验证加载与退出。缺真实依赖记 blocked，禁止静默安装或用替身代替。

### U2. Forge and verification jobs

- **Goal** 消除桥接阻塞和调度中断后的残留。**Requirements** R2。**Dependencies** U1 的清理判据。
- **Files** `src/forge.rs`、`forge/src/nvim_forge/adapters/runner.py`、`scripts/run-parallel-jobs.py`、`tests/accept_cockpit.py`、`tests/forge_cli.rs`、`tests/forge_mcp.rs`、`forge/tests/unit/test_runner.py`。
- **Approach** Rust 同时排空两条流并限制留存，沿用 machine_timeout。Python 在创建专属会话时保留组身份。桥接取消先通知内层清理，外层兜底时分别记录未证实的内层结果。调度器保留待核验组直到收尾完成。检查 CP 样本同类路径，保留首失败和日志。
- **Test scenarios**
  1. 假 uv 先写满 stderr 再输出合法 JSON，正常结束且无错误超时。超限 JSON 仍拒绝。
  2. 外层取消时 Python 已启动独立会话，断言内层哨兵退出或明确未确认，禁止重复执行写命令。
  3. 调度自测让 leader 响应 TERM、后代忽略 TERM，检查最终清理和原始失败码。另一作业及宿主不受影响。
- **Verification** 桥接测试覆盖协议，Python 和调度器自测以真实隔离子进程验证清理。仅模拟退出码不足以验收。

### U3. Request and deadline consistency

- **Goal** 让有效参数与公开声明一致。**Requirements** R4。**Dependencies** U1 的测试预算边界。
- **Files** `src/server/debug/tools.rs`、`src/server/debug/replay.rs`、`src/server/debug/sandbox.rs`、`src/server/debug/cockpit.rs`、`src/server/debug/profile.rs`、`src/server/debug/bisect.rs`、`src/server/integration_tests.rs`、`tests/debug_replay.rs`、`tests/sandbox_lifecycle.rs`。
- **Approach** 保存原始 tools/list 与实际反序列化对照，按 Step 变体验证，不依赖客户端展示。plan/create 共用模式检查，非 bisect 非空 plugins 指向 plugin_dirs。比较、归约、录制回放和受管断言复用 KTD2，分别注明 Wait、UI 等内部字段含义。先校验全批，再执行第一步。
- **Test scenarios**
  1. Lua 单步覆盖顶层默认值，Command 缺省继承。测试 99、100、30000、30001 ms 以及不支持的 Trigger 字段。
  2. 第二步字段拼错时第一步零写入。custom 混传拒绝，bisect 合法配置和空数组保留。
  3. Tests 请求 120 秒时不被普通 30 秒截断。调用方只剩 50 ms 时不可补到 100 ms。Wait 到期保留条件超时类型。
  4. 对比原始 schema、MCP 调用和旧录制样本，区分客户端展示偏差与服务端丢参。
- **Verification** 参数测试证明拒绝时机，集成测试证明预算传到最后一个等待点。

### U4. Sandbox timeout containment

- **Goal** 阻止未结束的 Lua 与下一批写入并发。**Requirements** R2, R3, R5。**Dependencies** U1, U3。
- **Files** `src/neovim/client.rs`、`src/server/debug/sandbox.rs`、`src/server/debug/replay.rs`、`src/server/debug/tools.rs`、`src/server/debug/agent_tty.rs`、`tests/sandbox_lifecycle.rs`、`tests/debug_replay.rs`、`tests/agent_tty_backend.rs`。
- **Approach** 原生 spawn、启动失败、TTL、Drop 和 destroy 共用 KTD1。保留 NeovimError 到调用边界。在实验共享写入口落实 KTD3，覆盖取消、连接中断及其他工具复用。先用短时 get_editor_mode 探测，其他上下文取不到时标 unavailable。只读探测独享一次有限收尾预算。外部后端按已验证会话关闭。
- **Test scenarios**
  1. Covers AE2. 超时后子进程仍活，第二批写被拒，销毁后验证专属组和目录，MCP 哨兵存活。
  2. hit-enter 记录 mode 和 blocking，默认零按键。无独占 UI 的授权请求仍拒绝。探测也超时时保留原错误。
  3. 取消、TTL 与 destroy 竞争只回收一次。连接身份变化后旧完成通知不得解锁新实验。
- **Verification** 真实沙箱验收进程边界。假 agent-tty 仅验证后端路由和降级，无法证明外部服务内部回收。

### U5. Lua results and message attribution

- **Goal** 让诊断可以按字段判读。**Requirements** R5。**Dependencies** U3, U4。
- **Files** `src/server/debug/replay.rs`、`src/server/debug/tests.rs`、`src/server/debug/experiment_tests.rs`、`tests/debug_replay.rs`、`tests/accept_reduction.py`。
- **Approach** 默认和监视路径共用 KTD4。捕获编译和运行错误，保留行号、受限 traceback、执行与副作用信息。调整 probe_data 及测试探针调用方。用有界历史后缀和前后重叠定位增量，无法定位时声明缺口。按时间顺序取本次最新 20 行及失败步最新 8 行，标明多行截断。保留独立环境诊断工具的全局历史语义。
- **Test scenarios**
  1. 无返回、显式 nil、多返回分别核对 count 与 returned。nil 对应显式 null，后续引用区分缺键。
  2. 循环、函数、过深、超限、非有限数字产生有路径的编码错误，共享但无环子表成功，编辑器无新增 E1502。
  3. 语法错未执行，写后运行错提示可能有副作用。断言、RPC 超时与编码错误在归约时不混为同一失败。
  4. 失败后静默成功不带旧消息。重复行、清空、滚动和超过 20 行时核对顺序及缺口。
- **Verification** Lua 夹具证明编码行为，连续 MCP 请求证明跨运行隔离。并发编辑器消息仅声明时间窗口，不推断因果。

### U6. Explicit instance discovery

- **Goal** 双地址交接无需扫描其他项目。**Requirements** R7。**Dependencies** 无。
- **Files** `src/neovim/discovery.rs`、`src/neovim/selection.rs`、`src/server/tools.rs`、`tests/instance_handoff.rs`、`tests/instances_cli.rs`。
- **Approach** 依 KTD5 在读取环境与枚举目录之前截断候选来源。沿用已有同进程去重和连接复核。保留默认追加语义，警告也限定地址范围。
- **Test scenarios**
  1. Covers AE4. 用计数监听器同时验证精确 resolve、inspect 和限定 list 的实际连接集合。
  2. 两个不同 PID、失效地址或代次变化不能当作别名接管。缺少 aliases 不视为已验证。
  3. 限定空列表拒绝，默认列表仍可发现环境和目录候选。
- **Verification** 选择单测检查候选，交接测试检查网络接触面和最终绑定。

### U7. Cockpit run evidence

- **Goal** 只读恢复能取回当次业务快照。**Requirements** R6。**Dependencies** U5 的数据边界规则。
- **Files** `lua/nvim-pilot/cockpit/reload.lua`、`lua/nvim-pilot/cockpit/runs.lua`、`src/server/debug/cockpit.rs`、`tests/cockpit_iteration.rs`、`tests/cockpit_faults.rs`、`tests/cockpit/unit/test_runs.lua`、`tests/cockpit/integration/test_hot_reload.lua`。
- **Approach** 按 KTD6 将冻结值送入 finish_task。iterate 从匹配 target、run_id、generation 和 revision 的记录生成原有 probe 结构，禁止再次 require 当前入口。超限时仅标证据不可用，业务断言不得通过。避免随列表、事件和 trace 广播原值。
- **Test scenarios**
  1. Covers AE3. A 后修改模块状态并提交 B，重复查 A 内容不变，查询不增加 snapshot 调用次数。
  2. verify 后 health 失败、恢复旧版、历史淘汰或 target 不符均不能拿旧成功冒充本次成功。
  3. CLI 与 MCP 的 marker、冷热启动快照及资源差异判定保持一致，超限样本有明确原因。
- **Verification** 原生测试检查副本和淘汰，跨进程用例验证丢响应后只读恢复及同请求去重。

### U8. Response size and installed workflows

- **Goal** 减少重复输出并让安装后的 Agent 正确恢复。**Requirements** R3–R8。**Dependencies** U1–U7。
- **Files** `src/server/debug/tools.rs`、`src/server/debug/replay.rs`、`skills/shared/connection-safety.md`、`skills/shared/managed-development.md`、`skills/shared/interaction-state.md`、`skills/nvim-debug/SKILL.md`、`skills/nvim-pilot/SKILL.md`、`skills/nvim-plugin-dev/SKILL.md`、`skills/nvim-forge/SKILL.md`、`docs/development/managed.md`、`CHANGELOG.md`、`tests/skills_install.rs`、`tests/skills_catalog.rs`、`tests/sandbox_lifecycle.rs`。
- **Approach** create/run 增加可选 compact，默认兼容。简版仅保留一次能力集、实验身份、必要受管状态、警告和恢复信息。失败模板按代码去重，保留实际差异及因果限制。Skills 优先简版，完整信息走 plan 或完整响应。旧服务缺限定发现能力时停止自动交接，禁止退回全机扫描。
- **Test scenarios**
  1. 相同 managed 和普通夹具比较序列化字节数，简版小于完整版且无重复能力块。旧调用仍能读取原字段。
  2. 安装与升级后按示例完成一次成功测试、一次超时恢复、一次别名冲突拒绝和一次丢响应查询。
  3. Forge 安装包和共享引用保持一致，新增资源时同步 `src/skills/catalog.rs`。
- **Verification** 包检查验证文件，隔离安装后的真实工具调用验证示例可用性及拒绝路径。

---

## Verification Contract

| 层次 | 仓库入口 | 放行证据 |
|---|---|---|
| Rust | `scripts/run-test.sh` 与上述单元列出的集成目标 | 覆盖嵌入式 experiment_tests 和独立目标，记录原始 MCP schema |
| Forge | `forge/` 的 uv、ruff、ty、pytest 检查，见 `docs/development/forge.md` | CLI 与 MCP 对同一候选的输出、退出码和回收一致 |
| Cockpit | `tests/cockpit/scripts/test.lua` 的 all、smoke 及 `tests/accept_cockpit.py` | Neovim 0.13+ 和锁定 RxLua 下冷热一致，普通路径另验最低 0.11.3 |
| 调度 | `scripts/run-parallel-jobs.py --self-test` 与 `scripts/test-plugin-development.sh` | 串行与并发均保留首次失败，记录 PID、PGID、结束状态和旁路哨兵 |
| Skills | `scripts/check-skills-package.sh` 与安装、升级测试 | 共享引用逐份一致，成功和拒绝用例均有证据 |
| 联合 | `scripts/run-verification-chain.sh`，遵循 `docs/development/acceptance.md` | 同一候选摘要，fmt、clippy、CP、Trace、Viewer 和残留检查通过。CP24 缺授权记 blocked |

测试使用临时 HOME、XDG、项目和自有进程。涉及 tmux 时每次显式传临时 socket，子进程移除 TMUX 和 TMUX_TMPDIR，验证实际输出并保留失败码。实现时记录真实 Plenary 版本、操作系统及进程组行为，禁止按全机名称清理。

---

## Definition of Done

- A–J 和扩展风险逐项关联对应 U 单元的验证记录。风险未复现时保留触发条件、证据和处理结论。
- U1–U8 各自的 Verification 满足，报告区分测试失败、基础设施失败、未知执行和清理未确认。
- 联合验证无跨实验污染、无无关地址连接，旧调用和权限拒绝回归通过。阻塞项不得记为通过。
- 删除废弃尝试、临时夹具与残留进程，保留可追溯的脱敏证据。未获授权不切分支、不发布。
