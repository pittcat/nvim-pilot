# nvim-pilot 沙箱 `run` 与 Plenary 测试执行交互问题报告

- 日期：2026-12-27
- 来源：用 nvim-pilot MCP 作为宿主，对外部 Go + Neovim 混合插件项目 MuxGrove（仓库 `/Users/pittcat/Dev/lua/muxgrove`）做全功能与对抗测试时实际踩到的工具侧问题
- 本文范围：**只记录 nvim-pilot 工具侧问题、源码根因分析与修复建议**。本次未修改 nvim-pilot 源码或测试。
- 对照结论：MuxGrove 自身的功能与回归测试在干净环境下全部通过（`go test -race -count=1 ./...` 64s 全绿、`PlenaryBustedDirectory` 36 个用例全过、`luacheck` 0 警告 0 错误），说明下述失败与卡点来自测试宿主的执行/交互/进程管理问题，而不是被测插件缺陷。

## 1. 验证环境

| 项 | 实际值 |
|---|---|
| 系统 | macOS，arm64 |
| nvim-pilot 二进制 | `0.8.0-rc.1`（sha `53e571f8429f4643798690b9a0db95548d268fab`，build_time `2026-12-27T12:16:38Z`） |
| nvim-pilot 源码 checkout | `/Users/pittcat/Dev/lua/nvim-pilot`，HEAD `53e571f8429f4643798690b9a0db95548d268fab`（与二进制 SHA 完全一致，工作区干净），下文行号均对应此提交 |
| Cockpit / 资源包 | 0.8.0-rc.1，`installed=true`、`verified=true`，`preflight_ok=true`（rxlua 可用） |
| Neovim（沙箱与被嵌套子进程） | `NVIM v0.13.0`（bob，`/Users/pittcat/.local/share/bob/v0.13.0/bin/nvim`） |
| Plenary | `/Users/pittcat/.local/share/nvim/lazy/plenary.nvim`（本地已有 checkout） |
| Git / tmux | git `2.50.1` / tmux `3.6a` |
| MCP 工具 | `debug_sandbox`（`run`/`create`/`destroy`）、`debug_run_tests`、`cockpit` |

## 2. 问题总览

| ID | 优先级 | 问题 | 是否已用源码核实机制 | 是否留下过副作用 |
|---|---|---|---|---|
| A | P1 | `debug_run_tests` 的 Plenary 通道使用嵌套 `nvim`（`PlenaryBustedFile`），内层丢失实验 `runtimepath`；外层正常退出时直接 `disarm()` 清理保护，留下 PPID=1 的孤儿 `nvim` | 是（机制链完整）；子进程长时间不退出的内部原因部分为推断 | 是：孤儿 `nvim` PID 3963 存活 9 分钟以上，后被手动清理 |
| B | P1 | `debug_sandbox` `run` 中 `lua`/`command` 步骤的 `timeout_ms` 字段在 schema 中存在但被 Rust 结构体静默丢弃；实际每步预算取顶层 `timeout_ms` 并被硬 clamp 到 30s，同步 RPC 超时后与 Lua 内 `vim.wait` 竞争 | 是 | 是：超时后 Lua 继续在沙箱执行并派生进程 |
| C | P1 | 同步 `eval_step` 超时只丢弃 RPC future，不取消 Lua 或回收子进程；超时类型被压成 `status="error"`/`verdict="invalid"` | 是 | 是：孤儿 `tests.test` 与后续测试并发干扰 |
| D | P2 | 非交互 `lua` 步骤默认（`auto_dismiss` 非 true）遇到 Neovim `hit-enter` 分页（`mode()=="r"`）时，`vim.wait` 内 `vim.schedule` 回调不执行；超时响应不含编辑器 `mode` 信息 | 是（交互现象实测；Neovim 内部分页阻塞机制为基于现象的推导） | 否（按 Enter 后沙箱恢复，无残留） |
| E | P3 | `mode: "custom"` 下传入 `plugins` 数组被静默忽略，plan/warnings 无提示 | 是 | 否（发现后改用 `plugin_dirs`） |
| F | P2 | `run` 的 `lua` 步骤直接靠 `nvim_exec_lua` 做 MessagePack 序列化：返回含循环引用或 `function` 的表会触发目标 Neovim `E1502: Lua failed to grow stack`，错误字符串畸形截断；返回 `nil` 时结果缺少 `returned` 字段 | 是（隔离沙箱实测 + 源码） | 在目标 Neovim 消息历史里留下 `E1502` |
| G | P2 | `run` 步骤错误分类塌缩：`syntax_error`、运行时 `error()` 与 RPC 超时全部归为 `status="error"`/`error_type="step_error"`/`verdict="invalid"`；错误前缀三层嵌套、缺 `line`/`traceback`/`side_effects`；`run.messages`（即使成功步骤）和 `failure_context.lua_messages` 混入跨步骤历史错误文本 | 是（隔离沙箱逐项实测 + 源码） | 无持久副作用（污染报告阅读与自动断言） |
| H | P2 | 实例交接别名核验体验断裂：`resolve_instance`/`inspect_instance` 单地址搜索导致 `aliases` 为空（省略字段），按 skill 规则回退到 `list_instances(targets=[...], all:true)` 时，`targets` 只做追加而非限定范围，`all:true` 又取消项目过滤，拉回机器上全部无关项目实例路径 | 是（本轮真实交接实测 + 源码） | 无写入副作用，但向上下文输出无关项目路径 |
| I | P2 | `cockpit` `action:"run"` 不返回该 run 的业务 `snapshot()` probe 结果：probe 只在 `iterate` 响应阶段另发一次 RPC 采样，run 记录本身不持久化 probe，超时/丢响应后按文档读 `run` 拿不到业务结果 | 是（本轮 `cockpit` 实测 + 源码） | 否 |
| J | P3 | `debug_sandbox` `create` 响应重复输出大对象：`capabilities`（完整 `supports` 矩阵）与 `managed` 块在顶层和 `plan` 内各出现一次，单次返回 5–7KB 静态/重复文本 | 是（实测 + 源码） | 无，仅消耗 Agent 上下文 |

## 3. 问题 A：`debug_run_tests` Plenary 通道丢 runtimepath 且留下孤儿进程

### 3.1 实测证据（observed）

实验：`exp-0005`（`mode: "custom"`, `plugin_source: "link"`, `ui_backend: "persistent"`, `plugin_dirs` 包含 `/Users/pittcat/Dev/lua/muxgrove` 和 plenary 路径）。

沙箱内先验证环境（`debug_sandbox` `run` 的 `lua` 步骤）：`vim.opt.runtimepath:prepend('/Users/pittcat/Dev/lua/muxgrove')` 后，`:MuxGrove` 等 9 个用户命令全部注册成功（`commands_ok: true`）。

随后调用：

```json
{
  "experiment_id": "exp-0005",
  "runner": "plenary",
  "scope": "file",
  "file": "/Users/pittcat/Dev/lua/muxgrove/spec/muxgrove/client_spec.lua",
  "timeout_ms": 120000
}
```

工具耗时约 **50.15 秒**返回，关键字段：

- `status: "unparsed"`、`parsed: false`、`complete: false`、`reason: "unparsed"`
- `timed_out: false`、`exit_code: 1`、`counts: { total: 0, pass: 0, fail: 0, error: 0, skip: 0 }`
- `stdout_tail` 核心报错：`E5108: Lua: .../plenary/busted.lua:268 ... client_spec.lua:1: module 'muxgrove.client' not found`，其搜索路径只有 `./muxgrove/client.lua`、`/usr/local/share/lua/...` 等，**没有**实验已声明的 `/Users/pittcat/Dev/lua/muxgrove/lua/...`。

**约 9 分钟后**在宿主机执行 `ps -eo pid,ppid,pgid,etime,command` 仍看到该测试遗留的进程：

```text
PID   PPID PGID  ELAPSED  COMMAND
3963    1 3962  09:11    /Users/pittcat/.local/share/bob/v0.13.0/bin/nvim --headless -c set rtp+=.,/Users/pittcat/.local/share/nvim/lazy/plenary.nvim | runtime plugin/plenary.vim --noplugin -c lua require("plenary.busted").run("/Users/pittcat/Dev/lua/muxgrove/spec/muxgrove/client_spec.lua")
```

注意三点：PPID 已经是 1（父进程早已退出）；PGID 是 3962 而非它自己的 PID（属于外层测试进程组的遗留成员）；命令行里的 runtimepath 是相对路径 `rtp+=.`（`.` 为外层进程工作目录）而不是插件目录。

### 3.2 源码根因（observed code + inferred 运行时因果）

1. **双进程结构导致 runtimepath 不一致**
   - `src/server/debug/tests.rs:408`：`PLENARY_LAUNCH` 通过 `vim.cmd('PlenaryBustedFile ' .. ...)` 启动测试；`tests.rs:1912-1922` 外层 `nvim` 只使用 `sandbox.test_args`（`-c` 注入 `PLENARY_LAUNCH`）加环境变量 `NVIM_PILOT_TEST_FILE`。
   - 外层 `test_args` 的 `runtimepath` 来自 `src/server/debug/sandbox.rs:3078-3092` 的 `--cmd`（`vim.opt.runtimepath:prepend(...)`），只作用于外层 `nvim`。
   - 但 `PlenaryBustedFile`（以及 `PlenaryBustedDirectory`）由 plenary 内部**再 spawn 一个新的 `nvim --headless`**，命令形如实测的 `-c set rtp+=.,<plenary>`。`.` 是外层进程 cwd（`tests.rs:1837` `.current_dir(&current_dir)`，即沙箱私有 `work` 目录），所以内层 `nvim` 既没有外层 `runtimepath` 中的被测插件，也没有用户 `package.path`。
   - 路径可访问性检查 `src/server/debug/tests.rs:1209-1245` 使用 `sandbox.plugin_roots`（`Custom` 模式下由 `plugin_dirs` 构建，`sandbox.rs:2940-2960`），因此**前置文件检查能通过，真正跑测试的内层子进程却加载不到同一批插件目录**，校验与实际执行环境脱节。

2. **外层退出即解除清理保护，孙进程无人回收**
   - `src/server/debug/tests.rs:1927` 对外层 `nvim` 设置了独立进程组 `command.process_group(0)`，并建立 `ProcessGuard`（`tests.rs:1507-1537`，仅在显式 `kill()`/`Drop` 时调 `kill_process_tree`）。
   - `tests.rs:1944-1964`：`wait_result` 为 `Ok(...)`（外层进程正常结束，本次为 `exit_code: 1`）时直接 `guard.disarm()`（`tests.rs:1947-1949`），随后只 `child.wait()` 外层进程。即使外层退出后留下了同组（或已脱离树的）孙进程，也完全不会清理。
   - 同时 `tests.rs:2010` 之后仅按 `plenary` 输出文本解析结果：外层报错文本不属于任何用例计数，得到 `status="unparsed"`、`counts` 全 0，掩盖了“runner 环境加载失败 + 有残留后台子进程”的本质。
   - **证据边界（inferred）**：内层 PID 3963 为何在 `E5108` 后持续存活 9 分钟未自行退出（headless `hit-enter` 分页、plenary 管道句柄未关闭或进程等待等），本次未用调试器/堆栈附加确认，只确认了其 PPID=1 孤儿状态、命令行与长时间存活事实。

### 3.3 影响

- Agent 看到 `unparsed` + `timed_out: false` 容易误判为“测试输出格式不兼容”，并反复重试，每次重试都可能新增一个后台孤儿 `nvim` 进程。
- 残留进程会继续持有目录/socket/管道或消耗资源，干扰后续测试（本次后续 Go 集成测试中嵌套 `PlenaryBustedDirectory` 的子 `nvim` 也观测到存活超过 3m40s 的情况，详见问题 C）。

### 3.4 修复建议

1. **去掉 `PlenaryBustedFile` 二次 spawn**：Plenary runner 直接在同一个子进程 `nvim` 内加载并运行测试（例如 `--cmd` 注入实验 runtimepath 后执行 `lua require('plenary.busted').run(<file>)`，并按用例失败/通过显式 `cquit` / `qa!`），避免外层 `test_args` 与内层 `set rtp+=.` 两套环境不一致。若必须用 `PlenaryBustedFile`/`PlenaryBustedDirectory`，则让子进程 `cwd` 与传入 `rtp` 包含全部实验插件目录。
2. **进程清理按 PGID 而不只按进程树父子链**：`process_group(0)` 已经建了独立 PGID，外层退出后仍应检查/终止该 PGID 的残余成员（在 POSIX 上可用 `killpg`/`kill(-pgid)`），不要在 `Ok(result)` 分支直接 `disarm()`；即使 RPC/预算失败返回，也应保证清理任务已执行完毕（当前 `Drop` 只在 `guard` 未 `disarm` 时兜底）。
3. **结构化区分 runner 环境错误与 unparsed**：识别 `module ... not found`、`E492: Not an editor command`、`require plenary.busted failed` 等 runner 加载失败特征，将 `status` 标为 `environment_error`/`runner_invalid`（并返回 `environment_hint`），不要把 0 用例当成普通 `unparsed`。

### 3.5 临时规避

不使用 `debug_run_tests` 的 Plenary 通道，改在沙箱 `lua` 步骤里用 `vim.system({ vim.v.progpath, '--headless', '-u', '<repo>/spec/minimal_init.lua', ... }, { env = { PLENARY_PATH = ... } }):wait(15000)` 跑项目自带 runner，且显式传 `PLENARY_PATH`（沙箱私有 `HOME`/`stdpath('data')` 下默认找不到用户目录的 plenary），并同时检查 `exit_code == 0` 与解析出的 `Success > 0`（本次实测 nvim 报 `E492` 时 `exit_code` 仍为 0）。注意该方法仅适用于单次短于 30s 的命令（见问题 B）。

## 4. 问题 B：`run` 的步骤级 `timeout_ms` 被 schema 暴露却被 Rust 忽略，实际统一被 clamp 到 30s

### 4.1 实测证据（observed）

调用 A：顶层 `timeout_ms: 240000`，`steps` 为单个 `{"type":"lua","timeout_ms":220000,"code":"... vim.system({'go','vet' ...}):wait(60000); vim.system({'go','test',...}):wait(200000) ..."}`。
返回：`completed: false`、`verdict: "invalid"`，step 0 `status: "error"`、`duration_ms: 30001`，消息 `"Timeout: no answer within 30000 ms; the Lua code may still be running in Neovim and was not retried"`。

调用 B：顶层 `timeout_ms: 20000`，step `timeout_ms: 25000`，Lua 内部仅 `vim.wait(20000, ...)`。
返回：step 0 在 `duration_ms: 20002` 超时，同样报 `"Timeout: no answer within 20000 ms..."` —— 外层 RPC 预算与 Lua 内部 `vim.wait` 设成同一个数值时，RPC 先到期或同时到期，完全没有安全余量。

另外观察到：`debug_sandbox` 的 JSON schema 中，`steps` 数组里**每一个** step item（包括 `type: "lua"`、`type: "command"`）都声明了可选 `timeout_ms` 属性。

### 4.2 源码根因（observed code）

1. `src/server/debug/replay.rs:122-127`：`Step::Lua` 变体只有 `code: String` 与 `auto_dismiss: Option<bool>`，**没有 `timeout_ms` 字段**（`Command`、`Trigger` 等同样没有）。`Step` 未使用 `deny_unknown_fields`，因此调用方按 MCP schema 传在 `steps[i].timeout_ms` 的值被 serde **静默忽略**；MCP schema 由外层参数/生成逻辑把这些字段画到了所有 step item 上，形成“文档承诺支持、反序列化丢弃”的落差。
2. `src/server/debug/tools.rs:70-76`：`fn step_timeout(timeout_ms: Option<u64>)` 把传入的 `timeout_ms` `clamp(100, MAX_STEP_TIMEOUT.as_millis())`，其中 `MAX_STEP_TIMEOUT` 在 `src/server/debug/replay.rs:28` 定义为 `Duration::from_secs(30)`。
3. `src/server/debug/tools.rs:2815`：`run_steps(sandbox, &steps, step_timeout(timeout_ms))` 只传顶层这一个时长；`replay.rs:5609` `run_steps_with_context` 再次 `timeout.clamp(..., MAX_STEP_TIMEOUT)`；随后 `replay.rs:5673` 在循环里对每个 step 都调用 `execute_step(sandbox, index, &step, timeout)` 传入同一个值。
   - 结果：它既不是“整批总预算”（每个 step 都能用满这份预算），也不是“可逐 step 自定义的预算”（所有 step 共享同一个被截断的顶层值）。
4. `src/server/debug/sandbox.rs:3884-3895` 的 `eval` 调用 `execute_lua_bounded(..., timeout)`，最终 `src/neovim/client.rs:1169-1177` 用 `tokio::time::timeout(limit, call).await` 包裹 `nvim_exec_lua`。代码注释明确写着：超时只是丢弃等待中的 answer future，Lua 代码本身可能仍在 Neovim 里继续执行。

### 4.3 影响

- 超过 30 秒的常规测试（如 Go `-race` 集成测试约 60–70s）无法通过 `lua` 步骤的 `vim.system(...):wait(...)` 同步执行。
- 调用方看到 `step.status="error"`、`verdict="invalid"`，并不知道真正原因是 `MAX_STEP_TIMEOUT` 30s 上限，且不知道 Lua 还在沙箱里跑。

### 4.4 修复建议

1. 统一 schema 与结构体：若不支持步骤级 `timeout_ms`，就从 schema 的非对应 step item 上移除并写明“步骤预算取顶层 `timeout_ms`，上限 30s”；若希望支持，则在 `Step::Lua`/`Step::Command` 等加上 `timeout_ms: Option<u64>` 并在 `execute_step` 中优先采用（同时设为 `deny_unknown_fields` 或在解析时拒绝未知字段，避免再次静默吞参数）。
2. 明确区分“批次总 deadline”和“单步 RPC bound”：每步 RPC bound 取 `min(step_budget, remaining_batch_ms, MAX_RPC_STEP)`，并在错误消息中明确写出生效上限来源（如 `step rpc bound capped at 30000 ms by MAX_STEP_TIMEOUT`）。
3. 在 `debug_sandbox` 文档/schema `timeout_ms` 描述里直接写明默认与最大值（当前顶层 schema 描述只有 `"Per-step deadline in milliseconds"`，没有写 30s 上限，导致传入 240000 被静默截断）。

## 5. 问题 C：RPC 超时后 Lua/子进程继续失控运行、状态字段误导排查

### 5.1 实测证据（observed）

承接问题 B 的调用 A（30s 超时）：

- 工具返回超时报告后，宿主 `ps` 仍看到沙箱（PID 3661）派生的 `go test -race -count=1 ./...` 在继续运行。
- 等待外层 `go test` 进程（PID 17156）消失后，其 `tests.test` 二进制（PID **17177**，`PPID` 变为 **1**，`PGID` 与 MCP server 相同）依然存活，并派生了子进程 `nvim ... PlenaryBustedDirectory ...`（PID **23592**，观测时 `etime` 已达 **03:43**）。
- 此时若重新发起第二轮 `go test`（PID **30179** / `tests.test` **30201**），两批测试会并发执行（观测到新的 `PlenaryBustedDirectory` 子 `nvim` PID 36668 也在运行），把原本干净环境下 64s 可全部跑完的套件拖到数分钟仍不结束。
- 这些残留测试进程的 `PGID` 与当前 MCP server（PID 85450）相同，清理时不能简单按进程组杀（否则连 MCP server 一起杀掉）；本次只能逐个核对命令行 PID 发 TERM/KILL，其中孤儿 `plenary.busted` 进程（PID 3963）对 TERM 未退出，最终用了 KILL。

返回值层面的错误分类问题（超时、语法错、运行时错统一压成 `error`/`step_error`/`invalid`）以及 `messages`/`lua_messages` 混入历史消息的问题，补充了专门隔离实测后统一在 **问题 G** 详述；此处聚焦问题 C 的超时后失控执行与副作用不可回收。

### 5.2 修复建议

1. 错误分类保留超时语义（完整错误分类统一方案见问题 G）：`sandbox.eval` 的 `NeovimError::Timeout` 应映射为 `StepStatus::Timeout` 与 `error_type: "step_timeout"`；批次 `run` 给超时加明确的顶层字段（如 `timed_out: true`），不要与 `verdict: "invalid"` 混在一起只能靠字符串识别。
2. 同步 `eval` 超时后的善后与可查询句柄：为 `run` 的 `lua`/`command` 步骤提供与 `exec_lua` `interaction: "observe"` 类似的 execution handle（先 `vim.schedule` 启动并把结果写入会话内句柄表，立即返回 handle ID，随后用短 RPC `execution_status`/轮询获取）。这样 30s 上限只约束单次 RPC，而不是 Lua 工作本身；同时支持显式取消或 `debug_sandbox` `run` 超时后的进程组清理策略选项（清理进程时注意本次观测到的测试子进程与 MCP server 共享 PGID 现象，按测试子进程自身 PID/作业句柄跟踪，不要盲目杀整个 PGID）。

## 6. 问题 D：`lua` 步骤默认路径遇到 `hit-enter` 分页时异步回调停摆，且超时响应看不到 `mode`

### 6.1 实测证据（observed）

在沙箱内直接执行被测插件的 `M.new` 非交互调用（失败分支名 `../../evil-escape`）：

- 插件 `picker.lua` 内部在创建失败时会调用自己的 `notify_fn("create failed: ...")`（即使调用方传了 `cb`，`picker.lua:897-898` 也先通知再 `finish(err)`）。默认 `vim.notify` 输出多行错误消息触发 Neovim `hit-enter` 分页提示。
- 测试 chunk 里随后执行 `vim.wait(15000, function() return done end, 20)` 等待 `client.request` 回调。`client.request` 的完成路径使用 `vim.schedule(finish)`。
- 实际结果：Lua chunk 卡在 `vim.wait` 直到超时，外层 RPC 也在 30s 触发 `Timeout: no answer within 30000 ms`。之后只读探测发现：**`vim.api.nvim_get_mode().mode == "r"`**（`hit-enter` 分页模式）、当前 buffer 名为 `health://`（此前 `checkhealth` 遗留、未被 `tabclose` 关掉的 buffer）。
- 通过 `debug_sandbox` 发送一个 `<CR>`（`keys` step, `mode: "input"`）后，`mode` 立刻恢复 `"n"`；随后同样的 `M.new`/`M.remove` 调用在**用测试侧 `vim.notify` 捕获器替换掉默认通知**后 1.1s 内全部正常完成（回调本身没有任何插件 bug，`picker.lua:898` 确实调了 `finish(err)`）。

### 6.2 源码与机制分析（code observed；Neovim 内部阻塞细节 inferred）

- `src/server/debug/replay.rs:4571-4590`：`Step::Lua` 仅在 `auto_dismiss == Some(true)` 时走 `run_monitored_step`（具备提示观察/受管取消能力）；默认（schema 默认省略）走 `eval_step` -> `sandbox.eval` -> 裸 `nvim_exec_lua` 有界等待。
- `LUA_STEP`（`replay.rs:529-543`）是直接同步 `loadstring(params.code)` 并 `chunk()` 执行，不是非阻塞调度执行。
- 机制推导（inferred）：Neovim 进入 `hit-enter`（`mode = "r"`）后，主事件循环停留在 prompt 等待按键，Lua 的 `vim.wait` 不会泵送 `vim.schedule` 队列中的回调，导致依赖 `vim.schedule` 投递结果的异步 API 无法完成 `vim.wait` 条件。而 `nvim_get_mode` 等轻量 RPC 此时仍能被响应（本次实测超时后能成功读出 `mode="r"`）。

### 6.3 修复建议

1. 超时时的只读现场快照：当 `eval_step` 超时/出错时，服务端额外做一次独立的短 RPC 读取 `vim.api.nvim_get_mode()`、`nvim_get_current_buf` 名称/`buftype`、`nvim_win_get_config(0).relative`（浮窗信息），放进 `failure_context.editor_state`。本次卡住时 RPC 明明能返回 `mode="r"`，但失败报告里完全没有它，Agent 只能盲猜“代码死循环”。
2. 提供非阻塞默认的 `lua` 执行模式：`lua` 步骤改为通过 `vim.schedule` 在 `LUA_STEP` 中启动 chunk 并把结果写入一个以 `request_id` 索引的 Lua 全局表后立刻返回，随后用短 RPC 轮询该表。这样即使 chunk 内部 `vim.wait` 遇到提示，外层也不会把 30s 的 RPC 连接一次性堵死，且可配合键输入/观察/取消优雅退出。
3. 在 skill / schema 文档提醒：测插件 UI/错误路径时默认捕获 `vim.notify`（测试代码侧捕获通知不等于替用户批准权限提示； guarded `auto_dismiss` 仅用于明确的交互授权路径，两者语义不同，文档可写得更直白）。

## 7. 问题 E（P3）：`mode: "custom"` 传入 `plugins` 数组被静默忽略且无 warning

### 7.1 实测与源码（observed）

- 第一次建沙箱传 `mode: "custom"`, `plugin_source: "link"`, `plugin_dirs: ["<plenary>"]`, `plugins: [{"name":"muxgrove","dir":"/Users/pittcat/Dev/lua/muxgrove","source":"link","module":"muxgrove"}]`。
- 返回 plan：`data_dirs/linked` 只有 plenary，`linked` 列表只有 plenary，`plugins` 字段为 `{"conflicts": [], "detected": 1, "source_dirs": ["<plenary>"]}`，且 `warnings: []`（没有任何“plugins 被忽略”的提示）。随后 `debug_run_tests` 也报 `test file is not readable in the experiment (or outside its private/plugin directories)`，因为 `plugin_roots` 只收录了 `plugin_dirs`。
- 源码：`src/server/debug/sandbox.rs:1095-1104`（plan 插件统计）与 `sandbox.rs:2940`（`Custom` 分支构建 `plugin_roots`/`runtime_paths`）只处理 `resolved.plugin_dirs`；`resolved.plugins` 仅在 `SandboxMode::Bisect` 分支（`sandbox.rs:1102`、`3013`）处理。

### 7.2 建议

schema 顶层 `plugins` 的 description 虽然提到 `"Local plugins a bisect experiment may load"`，但类型上对所有 `mode` 开放且静默丢弃。建议非 `bisect` 模式收到非空 `plugins` 时直接返回参数错误 `invalid_parameter`（或在 plan/create 的 `warnings` 加显式 `plugins_ignored_outside_bisect_mode`），避免调用方以为两组参数等价叠加。

## 8. 问题 F：`run` 的 `lua` 步骤返回值依赖 `nvim_exec_lua` 原生序列化，非 JSON 值会触发目标栈溢出报错

### 8.1 实测证据（observed，隔离沙箱 `exp-0006`）

新建 `mode: "minimal"`、`ui_backend: "temporary"` 的独立沙箱 `exp-0006`（实验后已销毁，确认 `process_reaped: true`、`directory_removed: true`），逐项运行单步 `lua`：

1. **返回含循环引用和函数的表** `local t = {}; t.self = t; return { cyclic = t, fn = function() end }`：
   - step 失败（0.006s），`verdict: "invalid"`，返回 `message` 为：`API error: Lua execution failed: Error processing request: 1 - 'Cannot convert given Lua table')` —— 错误文本本身带半截括号/引号（`1 - '...')`），明显是底层 MessagePack 转换器错误被二次包装后不完整地截断/拼接。
   - `lua_messages` 里出现 **`E1502: Lua failed to grow stack to 8001`**（Lua 栈溢出错误已进入目标 Neovim 的消息缓冲区）。
2. **只返回一个普通函数** `return function() end`：
   - 同样报 `step_error` + `verdict: "invalid"`，消息为 `'Cannot convert given Lua type')`（同样残缺转换错误）。它的 `lua_messages` 里也显示 `E1502`，但由于 `lua_messages` 本身混入上一步历史（见问题 G），这里**不能断定** `function` 返回又新触发了一次 `E1502`；能确证的是 `E1502` 在**上一步循环表返回时首次出现在此前无 `E1502` 的消息历史中**。
3. **返回 `nil`** `return nil`：
   - 步骤本身成功（`status: "ok"`，`verdict: "pass"`），但返回的 `result` 是 **`{"count": 1}`，`returned` 字段直接缺失**（不是显式的 `returned: null`）。若后续调用方或后续 `step:` 引用按路径取 `returned` 会找不到该键。

### 8.2 源码根因（observed code）

- `LUA_STEP`（`src/server/debug/replay.rs:529-543`）直接 `local results = pack(chunk()); return { data = { returned = results[1], count = results.n } }` —— 返回的 Lua 表原样交给 `nvim_exec_lua` 的 C 层 MessagePack 转换器序列化。它既没有在 Lua 内先做纯数据/JSON 检查与深度限制（Cockpit 的 `reload.lua:156-163` 就有 `util.is_plain_data(snapshot)` 检查，此处没有），也没有处理循环表；当 C 转换器遇到 `function`/自引用表时报 `Cannot convert given Lua ...` 并伴随 `E1502` 栈溢出错误写进 `:messages`（`E1502` 的精确触发位置为 C 序列化路径，属推断；`E1502` 文本进入 `:messages` 为观测事实）。
- `sandbox.eval`（`src/server/debug/sandbox.rs:3884-3896`）里的 `convert_nvim_value_to_json` 是在 `execute_lua_bounded` **已经拿到 msgpack 返回值之后**才跑的 —— 对不可转换值根本走不到这一步，`nvim_exec_lua` 在 RPC 响应编码阶段就已失败。
- `returned = results[1]` 在 `results[1] == nil` 时，Lua 表键 `returned` 不存在（值为 nil），JSON 编码自然丢键。

### 8.3 影响与修复建议

- 测试/业务探针最常见的就是 `return` 一张普通 Lua 表。一旦混入一个闭包、upvalue、类对象（含 `__tostring`/元表）或循环引用，得到的不是清晰的“返回值非纯数据”校验错误，而是 `E1502` 栈溢出消息 + 残缺错误字符串，并污染目标编辑器 `:messages`（进而触发问题 G 的后续成功 run 误带错误日志）。
- 建议：`LUA_STEP` 在 Lua 内对第一个返回值做**有深度上限（如 8–16 层）和访问节点上限的纯 JSON 数据编码/清洗**（优先直接 `pcall(vim.json.encode, value)` 并捕获编码错误；或先写递归 `is_plain_data` 检查，返回结构化的 `{ error = { code = "return_value_not_encodable", message = ..., path = "..." } }` 指明在哪个字段遇到函数/循环引用），随后让 `lua` 步骤返回 JSON 字符串或在 `execute_lua_bounded` 前解码；对 `nil` 显式返回 `vim.NIL` 或同时返回 `returned_present = true, returned = vim.NIL`，保证字段存在且显式为 `null`。

## 9. 问题 G：错误分类塌缩与消息窗口未隔离（连成功 run 也会带上一条失败的历史错误消息）

### 9.1 隔离实测汇总（observed，`exp-0006`）

针对 `debug_sandbox` `run` 的 `lua` 步骤逐类构造输入，实际返回如下：

| 构造输入 | step `status` | step `result.error_type` / 消息 | 批次 `verdict` | 其他观察 |
|---|---|---|---|---|
| 语法错误 `this is not valid lua syntax ===` | `"error"` | `"step_error"`；消息 `'[string ...]:1: '=' expected near 'is'` | `"invalid"` | `LUA_STEP` 原返回的 `code="syntax_error"` 丢失；`line`/`traceback` 字段无；`expected`/`actual` 均 `null` |
| 运行时 `error('BOOM_PROBE_RUNTIME')` | `"error"` | `"step_error"`；消息为三层嵌套 `'API error: Lua execution failed: Error processing request: 0 - \'Lua: [string ...]:1: BOOM_PROBE_RUNTIME\nstack traceback...'` | `"invalid"` | 同上；`messages: []` |
| 返回循环表 + function | `"error"` | `"step_error"`；残缺 `'Cannot convert given Lua table')'` | `"invalid"` | 产生 `E1502` 并进入 `lua_messages` |
| 返回 `function() end` | `"error"` | `"step_error"`；残缺 `'Cannot convert given Lua type')'` | `"invalid"` | 同样带 `E1502` |
| **紧接着** `return nil`（合法无错） | **`"ok"`** | **`result: {"count":1}`** | **`"pass"`** | **成功 run 顶层 `messages` 仍包含上一步失败遗留的 `["E1502: Lua failed to grow stack to 8001"]`**（本条消息并非本步产生） |

另外结合主测试期间真实观察：

- 失败步骤的 `failure_context.lua_messages` 多次包含数分钟前其他步骤留下的 `"create failed: invalid branch name..."`、`"Created and opened ... (not_requested)"`，让调用方误以为当前失败步骤发生了重复创建。
- `failure_context` 在每次 `status="error"` 时都重复塞入固定结构：`causal_inference: false` 出现 3 次、`relations_policy`、4 项 `event_gaps`（`lua_events_unattached` 占 3 个长字符串字段）—— 固定约 1KB 的元数据模板占失败输出的大半，而真正的 `actual`/`expected` 却是 `null`。

### 9.2 源码定位（observed code）

1. **错误 code 丢失**：`src/server/debug/replay.rs:5499-5508` `probe_data(value)` 只检查 `value.get("error")` 并提取其中的 `.message` 字符串返回 `Err((StepStatus::Error, message))`，丢弃了 `LUA_STEP` 专门给出的 `error.code`（如 `syntax_error`）；运行时错误则在更外层由 `sandbox.eval`（`sandbox.rs:3895` `.map_err(|e| e.to_string())`）拼成 `API error: Lua execution failed: ...` 字符串，再进入 `execute_step` 的 `Err(e) => Err((StepStatus::Error, e))`（`replay.rs:4587`），统一变成 `StepStatus::Error`，而 `StepOutcome` 对失败 step 的 `result` 只填了 `{ "error_type": "step_error", "message": ... }`（最终由 `replay.rs:478-484` 归为 `Verdict::Invalid`）。
2. **消息窗口未按步骤切片**：
   - `messages_tail`（`src/server/debug/replay.rs:886-898`）每次执行 `MESSAGES_LUA`（`replay.rs:593` 处 `vim.api.nvim_exec2("messages", { output = true })` 读取**全部消息历史**），然后 `.lines().rev().take(20)` 取整份历史最后 20 行（逆序返回）。
   - `run_steps_with_context` 结束时（`replay.rs:5747`）无条件调用一次 `messages_tail` 放进 `RunReport.messages`（`replay.rs:446`），**即使 `run.completed=true` 且全部 step `status=ok` 也原样带上** —— 这就是 `return nil` 成功步骤会带出上一步 `E1502` 的原因。
   - `build_failure_context` 的 `lua_messages`（`replay.rs:4502-4507`）又对这个已经按“最新在前”排好的数组做 `.iter().rev().take(8)` —— 二次反转后从**最旧的一端**取 8 条，实际拿到的是这最近 20 行里**最旧的 8 条**（第 13–20 新的消息）而不是最新 8 条，且同样没按当前 step 时间过滤。另外 `messages_tail` 按单 `.lines()` 切分，多行 traceback 块可能被 `.take(20)` 从中间截断。

### 9.3 影响

- Agent 无法可靠地从结构化字段区分：测试业务断言失败 / Lua 语法写错 / Lua 运行时抛错 / 返回值不可编码 / RPC 超时 —— 全部落在 `error` + `step_error` + `invalid`，只能靠正则解析自由文本。
- 一个成功通过的 `lua` 步骤，其返回 JSON 的 `messages` 数组里却包含 `E1502` 或上一步错误信息；若调用方写 `assert #result.run.messages == 0` 或简单 grep `error`/`E%d+` 判失败，会**把成功的步骤误判为失败**（假阴性/误报）。
- 对于部分执行后中途 `error()` 的 Lua（前几行改了 buffer 或执行了命令，最后一行报错），没有任何 `side_effects` / `executed` 字段提醒，对比顶层 `exec_lua` 工具明确提供 `side_effects`、`executed`、`line`、`traceback` 的结构化契约，存在明显的能力倒退。

### 9.4 修复建议

1. 对齐顶层 `exec_lua` 的错误契约：`LUA_STEP` 用 `pcall`/`xpcall`（带 `debug.traceback`）包住 chunk 执行，在 Lua 侧捕获 `syntax_error`（`loadstring` 阶段）、`runtime_error`（带 chunk 内行号）、`return_value_not_encodable`，直接输出**编码好的 JSON 字符串**（外层 `json.decode` 一次即可拿到干净的结构化对象），统一返回 `{ status, error_type, message, line, traceback, side_effects_hint }`。`probe_data` 保留完整 `error` 对象写入 `outcome.result`，`execute_step` 按错误类别映射到 `StepStatus` 与顶层 `error_type`（`syntax_error`/`runtime_error`/`step_timeout` 等），不要塌缩成 `step_error` + `invalid`。
2. 消息窗口按步骤隔离：`run` 和每个 step 开始前记录一次消息历史基线行数（不执行 `messages clear`，避免清空实例自身诊断信息），结束时只切片基线之后新增的完整消息块；`RunReport.messages` 仅在存在步骤失败时附加本步增量（或改名为 `editor_messages_delta` 并只含本次 `run` 新增内容）；修正 `lua_messages` 的双重 `.rev()` 方向错误。

## 10. 问题 H：实例交接的别名核验路径不连贯，`list_instances(targets=...)` 追加默认源导致拉入无关项目信息

### 10.1 真实使用记录（observed）

用户粘贴了 `@nvim-pilot` 标识（PID `83727`，`target` 为原生 socket `/var/folders/.../T/nvim.pittcat/.../nvim.83727.0`）。本会话 `connection_status` 里已有一个活跃绑定 `connection_id="b036941"`，但其绑定地址是插件 socket `/tmp/nvim-pilot.%Users%pittcat%Dev%lua%muxgrove.83727.sock`，两者地址不同。

按项目安装的 `nvim-debug` / `nvim-pilot` skill（`references/connection-safety.md` 第 4 条“Same pid at another local address”规则）必须验证这两个地址属于同一进程：

1. 先调 `resolve_instance({pid: 83727, target: "<native socket>"})`（`status: "unique"`）与 `inspect_instance({pid, target})`：返回的 `instance` 只有 `target`、`source`、`identity`、`project_root` 等，**没有 `aliases` 字段**，无法用来证明它与已绑定插件 socket 的别名关系。
2. 再按 skill 指引调 `list_instances({targets: [bound_target, pasted_target], all: true})`：返回结果里第一条记录确实带 `target: "<plugin sock>"` 和 `aliases: ["<native sock>"]`（完成了验证），但**同时返回了另外 10 条本机其他项目的 Neovim 实例**（各自 cwd / project_root 如 Python、Rust、Trade、私人文档等路径），单次返回约 4KB 无关项目路径。

### 10.2 源码根因（observed code）

1. **单地址解析刻意关闭其他来源，导致找不到别名**：
   - `src/neovim/selection.rs:213-221` `selection_options`：当 `criteria.target.is_some()` 时，注释明确写 `"A single explicit address is the whole search space"`，设置 `options.explicit = vec![target]`、`options.plugin_dirs = Some(Vec::new())`、`options.runtime_dirs = Some(Vec::new())`。
   - 因为只探测这一个地址，不会发现同一 PID 的另一个 socket，所以 `DiscoveredInstance.aliases` 为空；而 `src/neovim/discovery.rs:58-59` `aliases` 带 `#[serde(default, skip_serializing_if = "Vec::is_empty")]`，空数组直接**从 JSON 省略**，调用方分不清“没有别名”和“本工具没查别名”。
2. **`list_instances` 的 `targets` 只做加法，不做过滤**：
   - `list_instances`（`src/server/tools.rs:407-424`）调用 `selection::list_instances_with_targets`（`src/neovim/selection.rs:305-314`），直接以 `all_projects = all`、`explicit = targets` 调 `discover_instances`。
   - `src/neovim/discovery.rs:341-360` `candidate_targets`：先 `push(options.explicit)`，**紧接着继续 push `$NVIM` 环境变量、`plugin_candidates`（全局插件 socket 目录全部 socket）和 runtime 目录 socket**，合并到同一实例或作为独立实例返回（`discovery.rs:597` 合并同进程别名）。
   - 所以 `targets` 与 `all: true` 组合时的实际语义是“枚举机器上全部项目的实例，外加你指定的显式地址”，而不是“只查这几个显式地址”。schema 里 `targets` 描述写的是 `"Explicit socket paths or TCP addresses added to the default discovery candidates"`（对加法行为有描述），但与 `all` 配合后被 skill 规则当成“按目标查别名”的工具使用，就产生了拉入全机无关实例的结果；另外 `list_instances` 没有 `project` 参数（只有 `all: bool`），无法在已知项目根时限定项目。

### 10.3 影响与修复建议

- 单实例交接验证被迫做一次全机扫描，把其他无关项目的目录结构/项目名带进 LLM 上下文（隐私暴露面 + 上下文浪费 + 扫描耗时）。
- 建议：
  1. 给 `list_instances` 增加 `restrict_to_targets: bool`（或当显式传入非空 `targets` 时提供 `only_explicit` 选项，只探测返回这些显式候选）；同时为 `list_instances` 增加可选 `project` 过滤参数（对齐 `resolve_instance` 的 `SelectionCriteria`）。
  2. 在 `resolve_instance` 和 `inspect_instance` 的返回里提供可选的 `with_aliases: true`（或当精确地址匹配到实例后，补做一次同 PID 其他 socket 归属核对），直接返回完整 `aliases`（含空数组显式字段 `aliases: []`），让调用方在单实例查询内完成双地址同进程验证，无需调用 `list_instances(all=true)`。
  3. 同步更新 `nvim-pilot` / `nvim-debug` skill 中的交接条款，避免引导模型走全量扫描路径。

## 11. 问题 I：`cockpit` `action:"run"` 不含业务 probe 快照，与超时恢复指引不配套

### 11.1 实测证据（observed）

在托管实验 `exp-0003`（Cockpit `status` 正常，`last_run_id=1`）调用 `cockpit` `{"action":"run","experiment_id":"exp-0003","target":"muxgrove_bp","run_id":1}`（同样测过 `exp-0001` 的 `run_id:1`），返回的 `result.run` 字段只有：

```json
{
  "changed_paths": [], "found": true, "generation": 1, "previous_generation": 0,
  "revision": "...", "run_id": 1, "started_ns": "...", "finished_ns": "...",
  "status": "ok", "target": "muxgrove_bp", "trigger": "setup"
}
```

里面有 `run` 状态与 `revision`，但**没有任何 `probe` / `snapshot` / 业务探针结果字段**；业务 probe 只有在 `cockpit` `action:"iterate"` 的响应里（顶层 `result.probe`）才能看到。

### 11.2 源码根因（observed code）

- `src/server/debug/cockpit.rs:444-473` `COCKPIT_RUN_LUA` 调用 `cockpit.runs.get(params.run_id)`（`lua/nvim-pilot/cockpit/runs.lua:121-130` 直接返回 `records[run_id]` 深拷贝）并附上 `target` 状态与资源快照。`lua/nvim-pilot/cockpit/runs.lua` 全文没有 `snapshot` 字段记录（只有 module 源码 `cache_snapshot` 用于热重载缓存恢复，见 `reload.lua:45`，不是业务 probe）。
- `iterate` 里的 `probe` 是流程结束后**另外发起的一次独立 RPC eval** 采样得到（`cockpit.rs:503-510`：`local ok, snapshot = pcall(module.snapshot)`，直接 `require` 当前 target entry module 再调 `module.snapshot()`）。

### 11.3 影响与修复建议

- 项目自带参考文档 `references/managed-development.md` 写明：当 `iterate` 遇到 `cockpit_eval_failed` 或超时/响应丢失时，应当**只读查询 `status`/`run` 来跟踪已提交运行的结果、绝不重放**。但调用方按此读 `run` 时，只能确认 run 状态为 `ok` 和 revision，却**读不到这一次运行的业务 `snapshot()` 判定值**，无法确认 `iterate` 所断言的业务结果到底是什么。
- 而且 `iterate` 里的 `probe` 是在 run 完成提交后另发一次 RPC 采样出来的；如果调用方在两次 RPC 之间又改了磁盘文件或状态，采样值与 run 记录本身没有持久化绑定。
- 建议：在 `lua/nvim-pilot/cockpit/` 的运行完成路径（候选 `verify` 成功时）把校验过的 `snapshot` 结果**持久化进该 run 的 record**（例如 `record.probe_snapshot` 或 `record.business_probe`，受限深度/纯数据校验沿用 `reload.lua:160` 的 `util.is_plain_data`），让 `runs.get` / `cockpit` `action:"run"` 能返回对应 run 自身的业务快照；`iterate` 的 `probe` 优先读同一份已持久化数据而非事后重采。

## 12. 问题 J（P3）：`debug_sandbox` `create` 响应重复嵌入大对象，浪费 Agent 上下文

### 12.1 实测与源码（observed）

- 单次 `debug_sandbox` `create` 返回的 JSON（约 5–7KB）包含：
  - `data.capabilities`：完整的 capabilities 对象（含 20+ 个 `supports.*` 布尔字段）；
  - `data.plan`：完整 plan 对象，内部又有一份完全相同的 `capabilities`，以及 `risks` 长字符串数组（6 条中英文风险说明）、`managed` 配置对象（resource digest/preflight/capabilities）等；
  - `data.managed`：`sandbox.managed_summary()` 返回的大块摘要，其中同样包含 `capabilities`、`resource` 等大部分与 `data.plan.managed` 重叠的信息。
- 源码：`src/server/debug/tools.rs:2155-2167` 在构造 `created` JSON 时同时写入 `"capabilities": plan.capabilities` 和 `"plan": plan`（`plan` 按值 move 进来），随后又 `object.insert("managed", managed_summary)`，而 `plan` 内部本就已包含 `managed`。每次 `create` 都要把这些重复块原样送进模型上下文。

### 12.2 建议

`create` 响应只保留精简的身份与必要状态（`experiment_id`、`pid`、`status`、`private_root`、`managed` 的精简摘要 `{ name, target_ref, source_mode, preflight_ok, resource_version }`），完整 plan/capabilities 放到 MCP resource 或只提供 `include_plan: true` 选项时再返回；`capabilities` 只保留一份并剔除与 `ui_backend` 无关的字段。类似地，`run` 失败上下文中的 `relations_policy`、`event_gaps` 固定长文本（每次重复声明 `lua_events_unattached` 等）也建议压缩为错误码。

## 13. 未覆盖、证据边界与清理确认

- 本次未修改 nvim-pilot 仓库任何源码/测试文件，本报告是该仓库唯一新增文件（两次补充记录均在同一份文档中完成）。
- 报告中的源码结论均已对照运行中二进制对应的精确 commit `53e571f`（第二轮补充测试时重新执行 `git rev-parse HEAD` 与 `git status` 核对一致）。
- 推断与观测分离说明：内层 `nvim` 在 `E5108` 后为何持续存活 9 分钟未退出未做 Lua/C 堆栈采样（已在问题 A 标为推断）；`E1502` 的触发位置归于 C 层 MessagePack 序列化是基于 `nvim_exec_lua` 失败消息与 `sandbox.eval` 调用顺序的推导（已在问题 F 标明）；`hit-enter` 下 `vim.schedule` 不执行的具体 Neovim 调度细节为基于观测的推导（已在问题 D 标明）。
- 本轮测试产生的孤儿进程（PID 3963、17177、23592、30179、30201、36668 及测试子进程）均已按核实后的精确 PID 清理（未按共享的 MCP server PGID 杀进程）。所有会话自有沙箱实验（`exp-0001` 至 `exp-0006`）均通过 `debug_sandbox destroy` 正常销毁，确认 `process_reaped: true`、`directory_removed: true`；补充探针沙箱 `exp-0006` 的进程（PID 62994）经 `ps` 核实已回收，最终 `debug_sandbox list` 返回空列表（`experiments: []`）。临时 git 仓库与测试用临时 tmux socket/server 全部清理，宿主默认 tmux server（PID 62788）除用户在会话中明确要求删除的一个 worktree 窗口外未被触碰。

补充：本轮使用过程中**表现正常、未发现问题的 nvim-pilot 能力**（供参考，避免误把上面局部问题外推到整个工具）：`cockpit` 的 `plan/create` 预检、`iterate` 热重载判定（marker、revision 变化、`base_run_id` 防陈旧、`resource_diff` 资源隔离检查）、`status`/`resources` 查询与 `destroy` 清理在多轮热重载/冷启动测试中都稳定工作；`resolve_instance`/`inspect_instance`/`connect`/`connection_status` 的身份核对与 `connection_id`/`generation` 绑定机制在锁定用户实例时没有发生串实例或误连。
