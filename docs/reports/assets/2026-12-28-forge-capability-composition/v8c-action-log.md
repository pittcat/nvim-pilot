# v8c Action Log — 会话式 JSON-RPC 助手面板（`demo.nvim`）

日期：2026-12-28。执行方式：模拟用户侧编码 agent（auto permission 非交互模式），遵循已安装的全局 skill `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md` 及按需读取的 `references/composition.md`（重点 §7.3 `agent`+`rpc`+UI、§8.1–8.4）与 `references/testing.md`。

未修改受保护目录：
- `<ISO_ACCEPT>/skills`（只读读取 SKILL.md/references）；
- `<REPO_WORKTREE>` 源码（仅调用其 `forge/.venv/bin/nvim-forge`、使用其 `target/debug` 环境，只读查看 `workflows/checks.py` 以确认 `check` 门控项）；
- 其他来源 checkout 的 `nvim-forge` skill 副本（未读取）。所有产物写入 `<ISO_ACCEPT>/scenarios/v8c/`。

## 1. 决策与提问

- `questions_asked = []`：目标路径（`<ISO_ACCEPT>/scenarios/v8c/demo.nvim`）、后端语言与实现方式（Python 标准库长驻脚本 `service/server.py`）、协议与帧格式（JSON-RPC 2.0 over stdio、`Content-Length: N\r\n\r\n`）、方法与行为（`ping`、流式/慢回复 `chat.send`、取消）、四项稳定性需求均已由用户明确给定，无阻塞歧义。
- 基础模板选 **`rpc`**：传输本身是严格的 Content-Length stdio JSON-RPC，与 `rpc` 的 `framing.lua`/`client.lua` 直接匹配；`agent` 默认携带本地 fixture/mock transport 与额外示例入口，作为主基线会引入并行 demo 入口。只从 `agent` 参考工程借鉴了会话状态机、取消冻结与面板渲染/按键的设计点，在本项目内重写为 `lua/demo/session.lua` 与 `lua/demo/ui.lua`。`.nvim-forge.json` 保持 Forge 原样输出（`"template": "rpc"` 不变；其中 `names.command_name` 字段是 Forge 命名元数据未改动，实际注册的用户命令为 `:DemoChat`）。

## 2. Phase A — Forge 基线生成与基线验证

环境变量统一：
`PATH` 前置 `<REPO_WORKTREE>/target/debug`，`NVIM_PILOT_FORGE_DIR=<REPO_WORKTREE>/forge`，离线镜像 `GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig`，并 `env -u` 去除所有大小写代理变量。

1. `nvim-forge new demo.nvim --template rpc --dry-run --json` → exit `0`，`conflicts` 为空。
2. `nvim-forge new demo.nvim --template rpc --json` → exit `0`（在 `<ISO_ACCEPT>/scenarios/v8c` 下新建目录，Forge 自带 `git init`；默认生成 `.mcp.json`、`.codex/config.toml` 和项目级 skills，未传 `--no-mcp`）。未 commit（用户未授权提交）。
3. 基线（Phase B 改动前）：
   - `nvim-forge sync --lua-version 5.1 --json` → exit `0`；
   - `nvim-forge test --suite smoke --json` → exit `0`（`smoke: ok`）；
   - `nvim-forge test --suite all --json` → exit `0`。
4. 临时参考工程：`nvim-forge new ref-agent --template agent --no-mcp --path .../v8c/ref`（首次未建父目录 exit 2，`mkdir` 后重跑 exit 0），仅阅读其 `session.lua`/`ui.lua`/`init.lua`，**未**对项目执行第二次 `init`，阅读后已删除整个 `ref` 临时目录。

## 3. Phase B — 组件实现顺序与增量

按 provider → consumer → connection → docs 顺序：

1. **Provider：`service/server.py`**
   - 纯 Python stdlib（`json`/`threading`/`time`/`os`/`sys`/`typing`），二进制 stdin/stdout 读写严格 `Content-Length` 帧，UTF-8 `ensure_ascii=False` 字节长度与 Lua `#body` 完全一致，写帧加锁。
   - 主线程持续读帧，`chat.send` 每个请求交给 daemon worker 线程，因此慢回复 A 与快速 B 并发处理互不阻塞；`ping` 主线程即时回 `{"pong": true}`。
   - 方法契约（同时写入 `README.md`、`doc/demo.txt` 与 `docs/architecture.md`）：
     - `ping` → `result = {"pong": true}`。
     - `chat.send` params：`session_id`(必填 string)、`text`(必填 string)、可选 `generation`、`delay_ms`(默认 20)、`chunk_delay_ms`(默认 20)、`parts`(默认把 `"reply:"..text` 按 4 码点切片)、`ignore_cancel`(默认 false)。流式通知 method `"chat.chunk"`，params `{session_id, request_id, generation, seq, text}`；响应 `result {session_id, request_id, generation, text, chunks, pid}`。
     - `$/cancelRequest` notification `{id, reason?}`：普通请求取消并回 `-32800` error；`ignore_cancel=true` 是明确的迟到帧故障开关——忽略取消并继续按 `delay_ms`/`chunk_delay_ms` 发送全部迟到分块和最终结果，用于证明客户端隔离守卫（而不是靠断连假装无迟到数据）。
     - `shutdown` → `result=null`；`exit` notification 或 stdin EOF → flush 后 `os._exit(0)`（daemon worker 不阻塞退出，退出码 0）。
2. **Consumer：`lua/demo/client.lua`、`framing.lua`**
   - `framing.lua` 原样保留（协议完全匹配）。
   - `client.lua` 在原 `rpc` 客户端基础上扩展：`opts.cwd`/`opts.owned`（默认 true）透传 `uv.spawn`；非预期退出 `_on_exit` 先做 `_fail_all_pending(-32000, "transport exited ...")` 再标记 `_closed=true` 并关闭 transport 管道（保留原有测试断言的 `"transport exited"` 消息格式）；`transport:close()` 只在 `owned=true` 且未退出时发 SIGTERM；新增 `pending_count()` 与 `active_timer_count()`。原有注入式 fake transport 与 mock server 单测/集成测试保持兼容（`scripts/mock_rpc_server.lua` 仅保留为客户端底层故障测试 stand-in，产品代码零引用、零回退）。
   - 所有权细节修正：`owned=false` transport 的 `close()` 关闭本地管道但**不杀进程**，且保留 uv 进程句柄直到子进程自然退出回调关闭句柄（见第 4 节 zombie 问题）。
3. **Connection：`lua/demo/session.lua`**
   - 每个 manager 至多持有一个长驻 `client`（`self._client`），`_connecting` 防并发重复启动；连接惰性建立在首次请求时（`setup`/插件加载不 spawn 服务）。
   - `send` 每次分配全新 `session_id` 并递增 `generation`；`_on_notification` 要求 `session_id`、`generation` 与当前 active 会话完全一致且处于 running/streaming 才拼接文本；`_on_result` 先检查 `gen/sid` 再清理 `_active_ids`，旧回调绝不碰新会话或新连接的 pending id。`cancel()` 递增 `generation`、对每个 `_active_ids` 调用 `client:cancel`（同步移除 `_pending` 并 stop/close timer），状态立即 `cancelled`、文本冻结；长驻 server 跨会话保留。
   - `_on_client_exit` 通过 client 实例 identity 匹配，只清理属于当前连接的退出，不会误清新重启 client；服务退出后下一次 `send` 自动 `_ensure_client` 重启新 server。
   - 统计证据：`stats.received_chunks` 记录所有到达客户端的分块（含 `applied=false` 丢弃项），`stats.chunks_dropped` 计数；取消请求的最终迟到响应由 client 记入 `late_responses()`，供测试证明 A 迟到帧确实过了真实管道。
   - 外部模式支持：`external_client` 注入时 manager 只取消自身 pending id，从不 close 外部 client 或杀外部进程。
4. **UI 与公开入口：`lua/demo/ui.lua`、`init.lua`、`config.lua`、`plugin/demo.lua`、`health.lua`**
   - 原生 scratch buffer + 浮窗（不引入 morph.nvim 依赖）。buffer 局部 `q`（`ui.close_key`）关闭、`c`（`ui.cancel_key`）取消。
   - `ui.open` 记录 `source_win`/`source_cursor`；`ui.close`（由 `rpc.close()` 统一调用，含 `q`、WinClosed、`VimLeavePre`）删除订阅、删除 `DemoChatPanel` augroup、关窗删 buffer、恢复来源窗口与精确光标（防重入 `state.closing` 守卫，防已关闭的迟到 render 写入）。
   - `init.lua` 暴露唯一 `setup(opts)` 与 `open`/`close`/`send`/`cancel`/`toggle`/`teardown`/`new_manager`/`new_client`/`status`/`state` 等 API；`setup` 通过 `nvim_create_user_command("DemoChat", ..., force=true)` 与固定 augroup `DemoChatLifecycle`（`clear=true` + 单个 `VimLeavePre`）保证幂等。`config.lua` 校验所有键类型（含嵌套 `ui` 键）并在非法参数时报错、不污染旧配置；`command` 数组整体替换避免 `tbl_deep_extend` 残留旧 argv 尾元素。
   - `health.lua` 检查模块、framing roundtrip、`python3` 可执行性和 `service/server.py` 可读性，不 spawn 进程。
   - `lux.toml` `[build.modules]` 补登 `demo.session`、`demo.ui`（未新增依赖）。

## 4. 测试中实际发现的问题与修复记录（诚实时间线）

1. **服务端 `ignore_cancel` 延迟被短路跳过**：独立 Python 驱动第一次测 A/B 时发现 A 的分块在 0.069s 内全部到达（220ms 延迟没生效）。原因 `if not ignore_cancel and cancel_event.wait(remaining)` 在 `ignore_cancel=True` 时短路，既没 wait 也没 `time.sleep`。修复为 `if ignore_cancel: time.sleep(remaining)`，并用真实时间线复测确认：B 在取消后 `~14-17ms` 完成，A 迟到分块在 `~184/220ms` 到达、A 响应在 `~217-220ms` 到达（`server_direct_test.py` 断言 `b_finish_s < 0.08 < 0.18 < a_late_finish_s`）。
2. **驱动脚本自身漏传必填 `text`**：一次手写的独立测试漏了 `text` 字段，服务端正确返回 `-32602`；补齐参数后通过。说明服务端参数校验确实生效（后续 mini.test 也有覆盖）。
3. **Lua 测试草稿语法笔误**：3 个新测试文件把赋值式测试函数结尾写成 `end)`，被 `stylua`/`selene` parse error 和 mini.test 加载错误立即发现，替换为 `end` 后格式化与静态检查通过；每次 Edit 追加用例时出现的两处同类笔误也当场修复并全量通过。
4. **非 owned 子进程 zombie 导致断言失败**：首次 `--suite all` 为 **35/36 通过（exit 1）**。失败项为 `owned=false` 的 60s sleeper：`transport:close()` 原先同时关闭了 uv 进程句柄，之后测试为清理它发 SIGKILL 时 libuv 已不再接管 `waitpid`，进程成为 zombie——`ps` stat 为 `Z`（`pid_alive_os` 判死），但 `uv.kill(pid,0)` 对 zombie 仍返回 `0`，导致追加断言失败。修复为 `owned=false` `close()` 保留 uv 进程句柄给退出回调自动回收，**绝不向子进程发信号**；重跑 `--suite all` 37/37 通过。
5. **Forge `docs`/`dev` 参数旗标不支持 `--json`**：批量跑命令时 `nvim-forge docs --json`、`docs --check --json`、`dev --headless --json` 返回 exit `2`（`usage_error: No such option: --json`，这是 CLI 参数错误而非产品失败）。去掉 `--json` 后重跑 `docs`、`docs --check`、`dev --headless` 全部 exit `0`。失败尝试也保留在 `evidence/command-results.json` 中，最终规范命令清单在 `evidence/canonical-commands.json`（全部 exit 0）。
6. **临时字节码缓存清理**：验证 Python 语法时运行过一次 `python3 -m py_compile`，产生 `service/__pycache__`，已删除，后续不再对 `server.py` 做产生 pycache 的编译（直接执行脚本不会为 `__main__` 生成 pycache）。
7. **验收报告计数精确核对**：核对 mini.test JSON 报告文件分布（7 服务集成 + 5 面板 + 7 stand-in stdio + 18 单元 = 37），报告中的 `counts` 直接取自 `native-all-final.json`。

## 5. 新增与合并文件

- 新增：
  - `service/server.py`
  - `lua/demo/session.lua`
  - `lua/demo/ui.lua`
  - `tests/unit/test_session_guard.lua`（fake external client 单元测试，明确标注 stand-in）
  - `tests/integration/test_service_chat.lua`（7 个真实 `service/server.py` 用例）
  - `tests/integration/test_panel.lua`（5 个真实按键/真实服务 UI 用例）
  - `doc/tags`（由 `nvim-forge docs` 生成并提交到工作区文件）
- 合并/更新：
  - `lua/demo/client.lua`、`lua/demo/config.lua`、`lua/demo/init.lua`、`lua/demo/health.lua`、`plugin/demo.lua`
  - `lux.toml`（`[build.modules]` 补两个模块名，无新增依赖）、`tests/smoke.lua`
  - `README.md`、`doc/demo.txt`、`docs/architecture.md`（含组件表、协议 schema、所有权/cancel/close 策略、重启策略、SHA-256、七层矩阵）
  - `AGENTS.md` 与 `CLAUDE.md`（保持两者字节一致）、`.agents/rules/architecture.md`、`.agents/rules/neovim-api.md`、`.agents/rules/testing.md`
  - `tests/scenarios/chaos.md` 与 `tests/scenarios/chaos.json`（更新七层链接到真实存在的测试用例名，并注明 Chaos 探索未执行）

未运行项说明：`scripts/verify.lua`（插件管理器安装矩阵参考脚本）仍引用模板初始 `command_name` 与 mock server，属于模板参考工具，本次未运行；`.mcp.json`/项目 skills 已生成但客户端 MCP trust 需用户在客户端侧批准，本次所有验证均用原生 `lx`/`nvim` 脚本和 Forge CLI 完成，不依赖 MCP。

## 6. 最终规范验证命令与结果（全部 exit 0）

以下命令均在 `demo.nvim` 根目录、离线镜像与去代理环境下实际执行（完整 stdout 尾部与耗时见 `evidence/canonical-commands.json`）：

1. `lx sync --lua-version 5.1` → exit `0`（输出 `Already in sync.`）。
2. `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke` → exit `0`（stdout 含 `smoke: ok`；smoke 内含真实 Python `ping` 与 PID 回收断言）。
3. `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all --report .../evidence/native-all-final.json` → exit `0`，`passed=37, failed=0, skipped=0, total=37`。
4. `nvim-forge test --suite smoke --json` → exit `0`（`marker: "smoke: ok"`）。
5. `nvim-forge test --suite all --json` → exit `0`（`37 passed, 0 failed, 0 skipped`，`counts.total=37`）。
6. `nvim-forge check --json` → exit `0`（`check: ok (18 passed, 0 failed, 0 skipped)`；本机装有 stylua 2.4.0 与 selene 0.33.0，两者 `--check`/扫描全部通过）。
7. `nvim-forge docs --check` → exit `0`（`demo.txt` helptags 最新且 `:help` 可解析）。
8. `nvim-forge dev --headless` → exit `0`（隔离沙箱实例 `dev: ready` 并正常清理退出）。
9. `python3 .../evidence/server_direct_test.py` → exit `0`（服务端独立协议自测，详见报告 `server_direct_test`）。
10. `nvim --headless --clean -u tests/minimal_init.lua -l .../evidence/collect_evidence.lua .../evidence/scenario-evidence.json` → exit `0`（独立 headless 实测数值探针，作为报告各验证字段的实测证据）。
   - 另曾运行 `python3 -m py_compile service/server.py` exit `0`（语法确认，缓存已删除）。

## 7. 清理与 OS 级证据

- 进程存活判定同时用 `vim.uv.kill(pid, 0)` 与 `ps -p <pid> -o stat=`（排除 `Z` zombie 状态）。
- 自有 Python 服务 PID 在以下场景均确认 OS 层退出：面板 `q` 关闭、`rpc.close()`、`WinClosed`、manager `teardown()`、`close()` 以及独立 Neovim 子进程正常 `vim.cmd('qa')` 退出（`VimLeavePre` 触发清理 + stdin EOF 兜底）。
- 服务 SIGKILL 测试旧 PID 与新重启 PID 在 close 后也都确认退出。
- 外部进程保护证据：
  - 预先由测试直接 `uv.spawn` 的真实 `service/server.py`（外部进程）注入为 `external_client`：manager 执行 `send`/`cancel`/`close`/`teardown` 后外部 PID 仍存活，随后向其发送 `ping` 仍返回 `{"pong": true}`；测试探针最后自行清理该外部进程（确认 exit）。独立 headless 探针同样测得 `external_server_pid=26758`（首次运行值）在插件 teardown 后存活且 ping 成功，随后由探针自己退出清理。
  - `owned=false` 的 sleeper Python 子进程在 `client:close()` 后确认仍存活，之后由测试显式 SIGKILL 清理。
- 最终在外层 Python（所有 Neovim 均已退出后）扫描 `ps -axo pid,ppid,stat,command`：匹配 `service/server.py` 或 `time.sleep(60)` 的残留进程数为 **0**（见 `evidence/os-residue.json`）。
- 临时目录：测试内自建的 `vim.fn.tempname()` 目录用例结束时断言 `isdirectory == 0`；本次运行时段内 `$TMPDIR` 下没有新增 `nvim-forge-*` 沙箱目录（检查到现存 `nvim-forge-env-*` 的 mtime 均为 12月27日或当日 00:20 之前，属于其他先前任务，未触碰）。

## 8. Chaos 状态与重跑说明

- 当前 agent 会话可用技能列表中未安装 `nvim-chaos-test`（项目目录内由 Forge 分发给终端用户的 `.agents/skills/`、`.claude/skills/` 模板说明不等于本会话已安装可调用的 Chaos 技能），且开放式 Chaos 探索按 `composition.md` §8.3 须显式授权、绝不隐式启动。因此开放式 Chaos 探索记为 **`unexplored`**，具体未探索条目写入 `agent-report.json` 的 `unexplored_chaos_items`。
- 稳定的跨边界断言已固化为原生 mini.test 回归（在 `scripts/test.lua --suite all` 中每次运行都覆盖）：A/B 迟到真实到达并丢弃、双窗口焦点光标真实按键恢复、取消/关闭/退出后进程/定时器/pending 清零与外部进程不杀。
- 重跑同一实现不会重复注册命令/autocmd/keymap（`no_duplicate_registration` 用例已验证 6 轮循环计数恒为 1）；`.nvim-forge.json` template 元数据保持不变。
