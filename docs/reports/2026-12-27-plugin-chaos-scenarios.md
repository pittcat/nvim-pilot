# U1：全模板 Chaos 场景、七层清单与回放能力核对

- 计划：`docs/plans/2026-12-27-2324-feat-plugin-chaos-testing-plan.md`
- 适用模板：`forge/src/nvim_forge/templates/*/manifest.json` 当前六个模板
  `basic`、`library`、`cli`、`tui`、`agent`、`rpc`。
- 目的：固定每个模板的七层场景 ID、正常基线、离线断言、本地替身与不可验证
  判定，并核对现有 replay / sandbox / reducer 实际支持的动作。

## 1. 模板清单与基线

| 模板 | 清单来源 | 正常基线场景 ID | 基线入口/预期 | 判据与资产 |
|---|---|---|---|---|
| basic | `templates/basic/manifest.json` | `BASIC-BASE-1` | `:Command` 通知状态含项目名与默认 `prefix:`；`tests/integration/test_plugin.lua`、smoke | `tests/scenarios/chaos.md`、`tests/scenarios/chaos.json`、通知捕获与重载检查 |
| library | `templates/library/manifest.json` | `LIB-BASE-1` | `tests/pure_lua_spec.lua` 在无 `vim` 的 Lua/LuaJIT 通过；`tests/unit/test_library.lua` 正常值一致 | `tests/scenarios/chaos.md`、`tests/scenarios/chaos.json`、纯 Lua spec 与弱引用检查 |
| cli | `templates/cli/manifest.json` | `CLI-BASE-1` | 示例查询含空格/中文原样往返，`state=success`，进程退出；smoke 不启动命令 | `scripts/mock_cli.lua` 正常模式；命令通知/取消/恢复用例 |
| tui | `templates/tui/manifest.json` | `TUI-BASE-1` | 打开面板显示 `Count: 0`、`Parity: even`，`+`/`<CR>`/`-`/`r`/`q` 生效；`tests/scenarios/panel.md`、UI 截图基线 | 固定 `morph.nvim v0.2.4`；`tests/integration/test_panel.lua`、`tests/ui/test_panel_ui.lua` |
| agent | `templates/agent/manifest.json` | `AGENT-BASE-1` | fixture/`mock_agent_cli.lua` 正常模式流式完成，响应 `Deterministic fixture response` / `mock-cli stream ok` | `tests/scenarios/stream.md`；`tests/support/barrier_transport.lua`、mock CLI 预定义模式 |
| rpc | `templates/rpc/manifest.json` | `RPC-BASE-1` | framing 编码解码与 stdio `echo`/`add` 正常返回，`shutdown` 退出；`tests/smoke.lua` | `scripts/mock_rpc_server.lua` 正常方法；`tests/unit/test_framing.lua`、`test_client.lua`、`test_stdio_server.lua` |

每个模板的清单、现有测试和 `tests/support`/`scripts` 资产已在 U1 核对；模板只
提供起点，普通插件或旧工程按自身源码和已有测试推导场景，不要求迁移。

## 2. 七层清单与场景 ID（42 格）

单元格格式：状态；场景 ID；主判据/独立断言；离线证据（适用格）；不可验证处理。
所有模板都会在 `tests/scenarios/chaos.json` 中保留同样的分层与 ID；下表的
"三份结果"要求见第 4 节。

### basic

| 层 | 状态 / ID | 判据与断言 | 证据与样本 |
|---|---|---|---|
| UI | 适用 `BASIC-UI-1` | 有效 prefix 后再传错误类型，通知仍显示最新有效 prefix，每次命令仅 1 条 | `tests/integration/test_plugin.lua`（通知捕获）；错误类型未改变 prefix |
| 交互 | 适用 `BASIC-INT-1` | 连续执行命令及重载后各通知一次，命令仍可执行 | `consecutive commands notify once each...`；3 次原 prefix + 2 次重载后 |
| 状态 | 适用 `BASIC-STATE-1` | 修改 `status().config` 副本不改变实际配置 | `status configuration copy cannot mutate...`；V8 共享引用缺陷 |
| 协议 | 不适用 | 无传输通道，命令与状态在进程内同步 | 依据：manifest 无 rpc/streaming/transport 能力 |
| 生命周期 | 适用 `BASIC-LIFE-1` | 首次隐式初始化、重复 setup、模块/入口重载后命令仍可用 | `command lazily...`、`consecutive commands...`、`setup validates...` |
| 资源 | 适用 `BASIC-RES-1` | 重载后仅 1 个命令注册，autocmd 数量不累积 | `consecutive commands...` 断言 `commands == 1`、前后 autocmd 数相等 |
| 环境 | 适用 `BASIC-ENV-1` | 未知字段/错误类型保留旧配置，随后命令显示旧 prefix | `valid setup then invalid options...`、`rejects unknown options`、`rejects wrong value types` |

### library

| 层 | 状态 / ID | 判据与断言 | 证据与样本 |
|---|---|---|---|
| UI | 不适用 | 纯 Lua 库无界面 | 依据：`features.plugin_entry=false`、无 `tui`/UI 文件 |
| 交互 | 不适用 | 无编辑器入口或用户命令 | 依据：manifest 无 `command`，`lua_init.lua` 不引用 `vim` |
| 状态 | 适用 `LIB-STATE-1` | 重复调用结果一致，输入表/字符串不变；5 项分 2 组再拼接保留尾项 | 单元边界/分块/不可变用例 + `tests/pure_lua_spec.lua` |
| 协议 | 不适用 | 无传输通道或请求/响应协议 | 依据：无 framing/transport/client 实现 |
| 生命周期 | 适用 `LIB-LIFE-1` | 清除 `package.loaded` 重新加载后同输入同输出 | `reloading the module gives identical outputs...` |
| 资源 | 适用 `LIB-RES-1` | 多轮分块后弱引用显示已释放输入不被长期持有 | `chunk does not retain released input tables across rounds` |
| 环境 | 适用 `LIB-ENV-1` | 无 `vim` 全局的 Lua 5.1/LuaJIT 仍可运行 clamp/normalize_text/chunk | `module runs without a vim global...` + 独立 `lua tests/pure_lua_spec.lua` |

### cli

| 层 | 状态 / ID | 判据与断言 | 证据与样本 |
|---|---|---|---|
| UI | 适用 `CLI-UI-1` | 成功通知内容等于本次结果，错误通知为 WARN 且带项目名前缀、不泄露原始坏输出 | `notifications match success result and error state` |
| 交互 | 适用 `CLI-INT-1` | 启动、命令 `!` 取消（子进程退出）、再次启动完成 | `command bang cancels a running command...` |
| 状态 | 适用 `CLI-STATE-1` | 旧任务晚到回调不能覆盖新结果或新状态 | `late old callbacks after teardown and restart...`、`AE3: teardown...` |
| 协议 | 适用 `CLI-PROTO-1` | 参数保持单个 argv 项；坏 JSON/错误字段类型判 `invalid_output`，后续正常请求可成功 | `argv is passed directly...`、`exit code, signal, empty, bad JSON and wrong field...` |
| 生命周期 | 适用 `CLI-LIFE-1` | 运行中 teardown/reconfigure 后能再次运行 | `AE3: teardown and module reload...`、`command bang...` |
| 资源 | 适用 `CLI-RES-1` | 完成/取消/启动失败释放计时器与活动槽；取消和退出后 OS 级 pid 已退出 | `completed, cancelled and spawn-failed tasks release timers...`、`real timeout, manual cancel...`、`VimLeavePre...` |
| 环境 | 适用 `CLI-ENV-1` | 可执行文件缺失报 `spawn_error`；恢复配置后正常请求成功 | `missing executable error recovers after restoring configuration`、`AE2: missing executable...` |

### tui

| 层 | 状态 / ID | 判据与断言 | 证据与样本 |
|---|---|---|---|
| UI | 适用 `TUI-UI-1` | 缩窗（50x12 / 90x26）不遮住计数且窗口在屏幕范围内；关闭恢复焦点/光标；当前帧可见 | 离线 `resize keeps count...`、`close restores focus...`、UI `shrunk screen...`；真实终端/渲染另取 `panel.md` MCP 证据 |
| 交互 | 适用 `TUI-INT-1` | 连按 `+`/`<CR>`/`-`/`r`/`q`，关闭后原窗口可输入唯一标记 | `open, key-driven updates...`、`close restores focus, cursor and input...` |
| 状态 | 适用 `TUI-STATE-1` | 计数/奇偶/显示一致；重开回到默认 0 或配置的 `initial_count` | `reopen resets default count...`、UI `reopened panel shows reset count...` |
| 协议 | 不适用 | 面板在本地通过 morph 更新，无传输协议 | 依据：manifest 无 `jsonrpc`/streaming/transport |
| 生命周期 | 适用 `TUI-LIFE-1` | 强关窗口后立即重开，旧 WinClosed 回调不关闭新面板；外部关闭后重开正常 | `force close followed by immediate reopen...`、`external window close...` |
| 资源 | 适用 `TUI-RES-1` | 多轮关开/强关后窗口、临时 buffer、全局 keymap、augroup 回到基线 | `external window close triggers cleanup...`、`q key closes the panel` |
| 环境 | 适用 `TUI-ENV-1` | 缺 `morph.nvim` 报可定位原因（含 `lx sync --lua-version 5.1`）且无窗口/buffer 泄漏，恢复后可打开 | `missing morph dependency reports actionable error...` |

### agent

| 层 | 状态 / ID | 判据与断言 | 证据与样本 |
|---|---|---|---|
| UI | 适用 `AGENT-UI-1` | 取消后 UI 文本冻结，新会话 UI 不含旧文本；当前屏幕完成态正确 | 离线 `cancel key freezes old UI and a new session shows no old text`；真实屏幕另取 `stream.md` MCP 证据 |
| 交互 | 适用 `AGENT-INT-1` | 输出中按 `c` 取消，再按 `q` 关闭重开仍可用 | `failure and cancellation states...`、`cancel key freezes old UI...` |
| 状态 | 适用 `AGENT-STATE-1` | 取消 A 后启动 B，A 的迟到尾块/结束事件无法改变 B | `cancelled session late events cannot change the next session` |
| 协议 | 适用 `AGENT-PROTO-1` | 迟到分块、重复 done 不产生二次写入；mock CLI 故障模式被会话保护吞并 | `late chunk and duplicate done...`、`mock CLI fault modes...` |
| 生命周期 | 适用 `AGENT-LIFE-1` | 取消/销毁/重建后旧订阅失效；旧 UI 清理后新 UI 可用 | `close and rebuild invalidate old subscriptions...`、`q key and external window close...` |
| 资源 | 适用 `AGENT-RES-1` | 会话结束/关闭后订阅清空、计时器释放、transport close 调用 | `close and rebuild...`、`repeated sessions close transports...`、`q key...clean up UI resources` |
| 环境 | 适用 `AGENT-ENV-1` | 替身传输失败/未知故障模式后新会话或默认正常模式仍能完成 | `transport failure then a new session completes normally`、`mock CLI fault modes and unknown mode recovery...` |

### rpc

| 层 | 状态 / ID | 判据与断言 | 证据与样本 |
|---|---|---|---|
| UI | 适用 `RPC-UI-1` | `show()` 状态提示与公开 `status()` 字段一致 | `status prompt matches public status...`、`tests/smoke.lua` |
| 交互 | 适用 `RPC-INT-1` | 连续查看状态不发出任何请求帧 | `status prompt matches public status...` 断言 `#fake.sent == 0` |
| 状态 | 适用 `RPC-STATE-1` | 完结（成功/错误/超时/取消/关闭）后挂起集合为空 | `terminal request outcomes leave the pending set empty` |
| 协议 | 适用 `RPC-PROTO-1` | 分片、逆序、重复及超时后迟到按 ID 处理，回调至多一次 | `split chunks match response ids...`、`out of order, duplicate and split responses...`、`timeout and cancellation...`、framing 分片/畸形用例 |
| 生命周期 | 适用 `RPC-LIFE-1` | `shutdown` 后新客户端可请求；旧客户端拒绝新请求 | `shutdown releases resources and a new client serves requests`、`stdio roundtrip...` |
| 资源 | 适用 `RPC-RES-1` | 退出/关闭后子进程 OS 级退出、管道关闭、挂起与请求计时器释放 | `shutdown releases resources...`、`early server exit...`、`terminal request outcomes...` |
| 环境 | 适用 `RPC-ENV-1` | 本地服务提前退出后挂起请求得到明确 `TRANSPORT` 终态；新客户端恢复可用 | `early server exit resolves pending requests and a new client recovers` |

## 3. 现有动作与回放/缩减能力核对

### `src/server/debug/replay.rs`（`Step`）

- 可直接重放：`lua`、`command`、`trigger`、`wait`（条件 + 有界超时 + 可选
  locator）、`query`、`reload`、`keys`（`input`/`normal`/`insert`）、`tests`
  （mini/plenary/lua runner，预算可达 600000 ms）、`screen`、`screen_wait`
  （`text_present`/`text_absent`/`next_refresh`/`changed`/`idle`）、
  `screen_diff`、`screen_assert`（含 `floats` 几何、mode、cursor、region、
  `pattern`、`text_at`、同一帧 query）、`resize`、`assert`（`eq`/`ne`/`gt`/
  `ge`/`lt`/`le`/`contains`/`truthy`/`falsy`/`exists`）和 `open`。
- 探针：`window`、`complete`、`extmarks`、`statusline`、`screen`、`floats`；
  支持只读 locator 防误输入。
- 限制：屏幕快照主网格不合成浮动窗口（浮动窗口用 `floats`/`screen_assert`
  或配置查询）；固定睡眠不是完成证据；写 `lua`/`command` 步预算上限 30000 ms，
  长测试应使用 `tests` 步或 `debug_run_tests`；`keys` 使用真实输入/mode 语义。

### `src/server/debug/sandbox.rs`

- 模式：`clean`、`minimal`、`custom`、`user_config`；`plugin_source` 默认
  `copy`（隔离副本），`link` 标记 `isolation_not_guaranteed`。
- 默认无网络；`custom` 与执行用户代码需 `confirm_trusted` + 精确
  `trust_digest`；进程/目录隔离不等于权限隔离。
- UI 后端：`temporary`、`persistent`（Grid/浮动窗口/焦点/尺寸证据）、显式
  `agent_tty`（真实终端特性；缺 CLI/版本/能力须报告且不可静默回退）。
- 步骤预算：顶层 `timeout_ms` 与单步 `lua`/`command` 100–30000 ms；`tests`
  独立预算 100–600000 ms；写超时进入 `quarantined`，只读查询/销毁仍可用。
- 生命周期与清理：create/run/reload/destroy/list；destroy 报告
  `process_reaped`/`directory_removed`；孤儿清理需重新确认 `cleanup_digest`。

### `src/server/reduction.rs`（`debug_reduce_repro`）

- 支持 `plan`（只读绑定步骤、策略、预算、配置、draft hash）→ `start`
  （`confirm`/`plan_id`/`plan_digest`）→ `status`/`cancel`/`export`。
- 删除单位是按 `step_kind`（open/lua/command/trigger/wait/query/reload/keys/
  tests/screen/screen_wait/screen_diff/screen_assert/resize/assert）或显式
  `policy.groups` 的依赖组；`locked_steps`/非 removable 步永不删除；依赖边
  禁止静态删除；共享根因组需显式策略。
- 每次试验新建 sandbox 与 XDG；只有两个新试验保持冻结签名才删除组；断言/
  位置/实际值/异常任一不同判 OTHER，混合判 FLAKY；预算耗尽返回
  `best_so_far`/未完成，不宣布 `proven`。
- `export` 输出可审阅补丁（`tests/test_*.lua`、`minimal_init.lua`、
  `run_regression.lua` 及额外变体）；`write: true` 才写入，拒绝符号链接逃逸与
  用户已改文件（`write_conflict`），不覆盖现有入口。
- 生成的离线回归无需 MCP：`nvim --headless -u NONE -i NONE -n -l
  tests/run_regression.lua` + `NVIM_PLUGIN_DEPS`；退出 0 通过、1 原断言失败、
  3 阻断、4 无效测试输入。

### 重放分类

| 类别 | 适用内容 | 实现方式 |
|---|---|---|
| 可直接重放 | 配置/命令/通知、编辑器窗口/buffer/光标、屏幕文本、lua 断言、`tests` 套件 | `Step` 列表 + frozen assertion；state/屏幕在 MCP 或离线 mini.test |
| 需要本地替身/夹具 | agent 延迟尾块/重复结束/取消竞态；rpc 逆序/分片/重复/超时后迟到/提前退出；cli mock 模式 | 项目 `scripts/mock_*` 预定义模式 + `tests/support/barrier_transport.lua` 事件屏障；固定本地事件顺序 |
| 仅供交互观察/另取证据 | 真实终端渲染、像素/字体、实际按键焦点、`agent_tty` 终端 TUI 特性 | `tests/scenarios/panel.md`/`stream.md` MCP persistent/显式 agent_tty 当前帧；离线断言不替代屏幕结论；缺能力时列 `unverified` |

## 4. 三份预期结果样例（正常 / 故障 / 证据不足）

每个模板至少一条正常基线（第 1 节），每条场景按以下结构输出三份结果：

1. **正常**：按基线/正常序列执行，在当前观测上全部可证伪断言通过，清理确认
   （`process_reaped=true`、`directory_removed=true`）。
2. **故障**：写明失败发生在哪一步、实测值、首个失败与禁止变化。示例：
   - `TUI-STATE-1`：重开后仍显示 `Count: 2`（预期 `Count: 0`，来源 buffer
     未被写入）→ 在"重开"步失败；独立断言 `Count: 0` + 当前帧/窗口内容；
     即使屏幕无面板、日志无错误也判交互失败。
   - `AGENT-STATE-1`：A 取消后 B 响应含 `A-TAIL`（预期仅 `B-ONLY` 且 B 仍
     处于 streaming/completed）→ 在"旧尾块送达"步失败；由显式屏障保证事件
     已实际投递。`A` 尾块/结束事件未送达则记 `unverified`，不得记为通过。
   - `RPC-PROTO-1`：逆序响应把 id1 的结果交给 id2/重复响应触发二次回调 →
     在"按 ID 处理/回调次数"断言失败；超时迟到响应不得改写终态。
   - `cli`/`basic`/`library` 各自以 V8/V9/V10 的缺陷断言为首个失败依据：
     status 共享引用、chunk 丢弃尾项、错误类型 JSON 被当成功。
   - 资源/环境：pid 未退出/窗口/buffer/keymap/augroup 未回到基线，或缺失
     依赖后窗口/buffer 泄漏、恢复后无法打开 → 对应资源/环境断言失败并附
     首个差异与清理结果。
3. **证据不足**：缺授权/依赖/观察能力、旧帧、错过取消窗口、事件未投递、
   预算耗尽、清理未确认均输出 `unverified`/`blocked`/`not_run` 及原因；
   保留在适用分母中，不标 `not_applicable`，不折算为通过。只有确认能力不
   存在（basic/library 无传输、library/tui 无 UI 或协议）才记
   `not_applicable` 并附依据。
