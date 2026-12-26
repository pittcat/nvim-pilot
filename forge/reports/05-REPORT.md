# Phase 05 报告 — 专项模板与可选能力组合

- 状态：**PASS**
- 日期：2026-12-17
- 平台：Linux x86_64（本地已验证）；macOS / Windows 未本地验证

## 1. 基线

- Phase 04 PASS，commit `6a5a86e`。
- 工具：nvim 0.13.0-dev（LuaJIT 2.1）、lx 0.55.10、nvim-mcp 0.7.2、git 2.43.0、StyLua 2.7.0、系统 Lua 5.1.5。
- 说明：本地代理（CCProxy）对 libgit2 的 HTTPS 连接偶发 SSL/超时，测试/验证中 `LuxAdapter.sandbox_env(..., include_proxy=False)` 直连 GitHub 完成真实 `lx sync`；产品代码仍保留代理环境透传。

## 2. 实施内容

### 公共模板层（复用而非复制）

- 抽取 `src/nvim_forge/templates/_shared/files/`：`.gitignore`、`.luarc.json`、`stylua.toml`、`selene.toml`、`tests/minimal_init.lua`、`scripts/test.lua`、`scripts/dev.lua`，所有五类模板通过 `shared/files/...` 引用。
- `scaffolding/manifest.py`：支持 `shared/` 源解析、`features` 与 `template_vars`；`templates --json` 暴露 `capabilities`、`requirements`、`features` 与生成清单。
- `scaffolding/render.py`：插件入口校验受 `features.plugin_entry` 控制（library 无 plugin 文件）。
- 复用既有 manifest/render/validate/atomic new/transactional init/MCP config merge + nvim-mcp Skills/isolated env/test runner/check/fmt/docs 工作流。

### library 模板

- 纯 Lua 模块 `lua/<ns>/init.lua`（不引用 `vim`）：`version`、`normalize_text`（trim/lower/collapse 选项校验）、`clamp`（有限数/NaN/inf/区间校验）、`chunk`（连续数组/正整数校验，返回独立表）。
- 无 `plugin/` 入口、无命令/窗口要求；`lux.toml` 含 `[build.modules]` 与可替换 `OWNER` 的 `[source]` 模板。
- 测试：`tests/unit/test_library.lua`（5 用例 mini.test）、`tests/pure_lua_spec.lua`（可在系统 Lua 5.1 与 Neovim LuaJIT 下单独运行）、`tests/smoke.lua`。

### tui 模板

- 评估结论：`morph.nvim` 无 LuaRocks rock（`lx search` 无结果），但 Lux 0.55.10 可将其作为固定 Git 依赖安装（`github:jrop/morph.nvim` v0.2.4）到 `.lux/5.1/...`；因此采用 **morph.nvim 优先 + Git-only 分发**，不使用 nvelope、不 vendor、不伪装 LuaRocks 可发布。
- 面板：浮动 scratch 窗口；`panel.lua` 组件以 morph 根元素（覆盖整块面板）绑定 `+`/`<CR>`/`-`/`r`/`q` 键；state/`Count`/`Parity` 更新；`teardown()` 顺序 unmount（恢复 buffer-local keymaps、清理 extmarks）→ 删 augroup → 关窗 → 删 buffer；`WinClosed` 外部关闭自动清理；可重复开关。
- 测试：`tests/unit/test_config.lua`（3）、`tests/integration/test_panel.lua`（3：开窗/extmarks/keymaps/按键更新/关闭/外部关闭/重复清理/全局 keymap 不变）、`tests/ui/test_panel_ui.lua`（1：80x24 屏幕文本 + 按键变化 + `q` 关闭 + 提交的 `tests/screenshots/panel_ui.txt` 基准，`ignore_attr=true`，显式环境变量更新）、`tests/smoke.lua`。
- README 明确列出 lazy.nvim/vim.pack/pack 安装声明、`tag = "v0.2.4"` pin 策略与升级流程，并说明 rockspec 含 Git 依赖不可发布到 LuaRocks。

### agent 模板

- 可替换 transport 注册表（`register`/`unregister`/`names`/`new`）：内置 `fixture`（进程内确定性 timer 流，支持 `chunks`/`delay_ms`/`fail_at`/`fail_message`）与 `cli`（`vim.uv.spawn` 本地子进程，newline-delimited JSON 协议）；`scripts/mock_agent_cli.lua` 提供确定性本地 mock CLI（支持 `--delay-ms`、`--fail`），无网络、无模型 API key、无商用 Agent 绑定。
- session 状态机：`idle -> running -> streaming -> completed | cancelled | failed`；事件 `state/message/chunk/done/error/cancelled`；订阅/取消订阅；timeout、取消、错误、关闭后严格不再发事件；timeout/cancel/error/done/close 关闭 timer、pipe、子进程句柄与 transport；重复 session 无泄漏。
- 流式 UI：`ui.lua` 浮窗 scratch buffer 显示 state/prompt/response/last event；`q` 关闭、`c` 取消、外部 `WinClosed` 清理；`init.show()` 命令切换。
- 测试：`tests/unit/test_config.lua`（3）、`tests/unit/test_session.lua`（6：流/取消/失败/超时/重复清理+计数假 transport/非法参数）、`tests/integration/test_stream_ui.lua`（4：流式 UI 完成、失败与按键取消、`q`/外部关闭/重复清理、mock CLI 成功/失败/取消）、`tests/smoke.lua`。

### rpc 模板

- `framing.lua`：严格 `Content-Length`（CRLF 头、单值数字、字节长度精确、8 KiB 头限制、1 MiB 默认帧限制、畸形头/重复/缺失/非法 JSON 报错并丢弃缓冲不猜测边界）。
- `client.lua`：本地 stdio 子进程 transport（`vim.uv.spawn` pipes）+ 可注入 fake transport；请求 id 递增、并发回调按 id 匹配、JSON-RPC 错误对象、null result、timeout、`$/cancelRequest` 取消、迟到响应跟踪、协议错误收集、`shutdown`+`exit`、幂等 `close()`、pipe/进程/定时器清理，进程退出/发送失败错误传播。
- 仅本地 stdio，不监听任何端口，不实现/不宣称 MCP。
- `scripts/mock_rpc_server.lua`：确定性 stdio 服务（`echo/add/slow/fail/malformed/shutdown/exit`）。
- 测试：`tests/unit/test_framing.lua`（6）、`tests/unit/test_client.lua`（8）、`tests/integration/test_stdio_server.lua`（4：真实子进程 roundtrip/错误/shutdown、并发 id、超时/取消、畸形帧恢复）、`tests/smoke.lua`。

### 文档与清单

- `docs/templates.md`：模板矩阵、特性查询说明、模板专项说明、**依赖矩阵**（名称/来源/版本要求/license/运行或测试归属/是否 C 扩展/离线可行性/消费者安装方式）、测试验证矩阵。
- 每个模板含独立 `README.md`（用法、原生命令、依赖、布局、消费端安装、规则链接）、`AGENTS.md`/`CLAUDE.md`（同一数据）、模板专项 `.agents/rules/*.md`、`doc/<ns>.txt`。
- Native（Rust/C）模板按计划排除，不在 MVP 中。

### 新增测试

- `tests/unit/test_template_catalog.py`（10）：五模板清单/feature 查询/多名称渲染一致性/library 无 vim 与无插件入口/StrictUndefined。
- `tests/integration/test_templates_real.py`（5）：library/tui/agent/rpc 真实同步+完整套件+check+rockspec+独立消费者安装；全模板默认 MCP 与 `--no-mcp` 契约 + 真实 StyLua 检查 + 交叉隔离。

## 3. 实际验证与结果

| 命令/场景 | 退出码 | 结果 |
|---|---|---|
| `uv run ruff check .` | 0 | All checks passed |
| `uv run ruff format --check .` | 0 | 84 files already formatted |
| `uv run ty check src tests` | 0 | All checks passed |
| `PATH="$TOOLS:$PATH" NVIM_FORGE_STYLUA=... uv run pytest -q`（去代理直连） | 0 | **217 passed**，0 failed，0 skipped |
| library：`lx sync`（双次锁文件一致） | 0 | 仅 test_dependencies mini-nvim；纯 Lua 5.1 spec 输出 `pure lua spec: ok`；`nvim -l` LuaJIT spec ok；smoke ok；mini.test 5 passed；check exit 0；`lx generate-rockspec` 生成 `mathlib-0.1.0-1.rockspec`（v0.1.0 source tag、build.modules、lua>=5.1、无 mini-nvim），Neovim `loadfile` 语法通过；独立目录纯 Lua 5.1 与 Neovim 消费端 require 通过 |
| tui：`lx sync`（双次锁文件一致） | 0 | `.lux/5.1/<hash>-morph-nvim@v0.2.4-1/src/morph.lua` 存在，`lux.lock` 记录 morph-nvim v0.2.4-1 与 mini-nvim test dep；mini.test 7 passed（unit 3 + integration 3 + ui 1），UI 基准未被改写；check exit 0；rockspec 含 `morph-nvim==v0.2.4` 与 4 个模块、无 mini-nvim；pack/start 消费端（仅复制插件 + 固定 morph.nvim）真实打开面板显示 `Count: 2` 并清理 |
| agent：`lx sync`（双次锁文件一致） | 0 | 运行时无 Lua 依赖；mini.test 13 passed（unit 9 + integration 4）；smoke ok；check exit 0；rockspec 含 transport/session/ui 模块、无 test dep；pack/start 消费端 fixture 会话返回 `ok!` 并清理 |
| rpc：`lx sync`（双次锁文件一致） | 0 | 运行时无 Lua 依赖；mini.test 18 passed（unit 14 + integration 4）；smoke ok；check exit 0；rockspec 含 framing/client 模块、无 test dep；pack/start 消费端 framing + 真实 stdio echo 往返 + shutdown/进程退出通过 |
| 全模板默认生成 / `--no-mcp` 契约（5×2） | 0 | 默认：`.mcp.json`、`.codex/config.toml`、33+33 Skills 内容一致、无 `nvim-forge` Skill、AGENTS==CLAUDE、规则链接存在、无模板变量残留/CRLF/home 路径；`--no-mcp`：无 MCP 配置与 Skills，保留入口/规则/原生流程；全部模板 Lua 文件真实 `stylua --check` 通过；项目 `lua/` 仅含自身 namespace，无 `.lux` |

## 4. 缺陷修复记录（阶段内）

- 修复 RPC client 中方法调用误用 `.` 而非 `:` 导致 `self` 为 nil；修复单元测试闭包 id 作用域与等待条件。
- 修复 agent session 实例字段 `state` 与 `state()` 方法同名遮蔽；统一内部 `_state`；清理多处 `.`/`:` 调用及 fixture `fail_at` 语义（先发 N 个 chunk 后失败）。
- 修复 tui 按键只在光标位于元素上才生效的问题：改为整块面板根元素绑定键位；调宽默认面板 56→62 避免提示行截断；面板渲染在 `-c` 启动阶段受 morph VimEnter 等待影响，相关 smoke/文档改用 `-l tests/smoke.lua`；测试等待真实渲染。
- 修复 `check` 工作流对无 `plugin/` 的 library 模板误报与无 health 模块时误失败（分别 skipped）。
- 修复模板 Lua 文件与 StyLua 2.7.0 格式差异，并在长名称（`<template>-default.nvim`）下修正会触发行宽回绕的代码行。
- 为测试沙箱增加 `include_proxy=False` 选项，避免本地不稳定代理干扰真实 `lx sync` 验证。

## 5. 未验证内容与已知限制

- macOS / Windows 未本地运行；由 Phase 07 CI 矩阵验证。
- tui 模板仅支持 Git 分发（morph.nvim 不在 LuaRocks；rockspec 含 Git 依赖不可发布 luarocks.org）；README 已明确声明，不宣称 LuaRocks 支持。
- 模板 `lux.toml` 的 `[source]` 使用 `OWNER` 占位符，发布前必须替换为真实仓库 owner；rockspec 校验基于占位 URL 的语法/字段验证，真实远程发布留待用户授权与 Phase 07 本地安装流程。
- `morph.nvim` 首次 `lx sync` 与 mini.nvim 一样需要网络获取固定 tag；之后完全使用项目本地 `.lux` 树离线运行。
- 系统 Lua 5.1 解释器为可选工具；缺失时仅跳过纯 Lua 5.1 进程检查（本机已实际执行通过）。
- 未安装 `selene`；`check` 仅验证其缺失告警与 fake 调用测试。
- 原生 C/Rust 模板不在本期 MVP。
- UI 截图使用 `ignore_attr=true`，不比较高亮属性；跨 Neovim 版本文本稳定性由 Phase 07 CI 复核。

## 6. 后续项

- Phase 06：全局 nvim-forge Skill、`skill` 子命令、项目级 nvim-mcp 调试流程与客户端联调验证。
- Phase 07：跨平台 CI、Python/插件/Skill 打包、LuaRocks 本地构建安装与发布预演。

## 7. 提交

- 见 `reports/STATUS.md`。
