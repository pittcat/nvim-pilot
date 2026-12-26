# Phase 05 — 专项模板与可选能力组合

前置：04 PASS。目标：除 basic 外，交付 library、tui、agent、rpc 四类可运行模板，复用公共工程层而非复制整套代码。

## 任务
1. 统一 template manifest、共享文件、特性 flags 和模板测试矩阵；按功能、依赖、规则和测试场景组合模板；生成 NAME、namespace、入口、测试命令和文档一致。模板特性依赖支持度可通过 templates --json 查询。
2. library：可独立 require 的纯 Lua 函数库，尽量不依赖 vim；示范确定性函数、参数校验、错误处理；普通 LuaJIT/Lua 5.1 与 Neovim 可用性分别测试。生成可验证 rockspec，避免插件入口副作用。
3. tui：采用 morph.nvim（非强制全局依赖）作为优先 UI 方案，最小可交互状态面板；真实 keymap、更新、关闭、清理。首先评估官方发布/依赖安装方式是否与 Lux/rockspec 兼容；如不能，明确提供原生 UI 版本为默认或 opt-in，且不得偷偷 vendor 或引入 nvelope。对于 Git 插件依赖，在 README 列出安装声明及 pin 策略，真实验证。
4. agent：不绑定任何商用 Agent/账号；实现可替换 transport、消息与流式事件、取消与状态机；默认使用确定性本地 fixture/mock CLI，无网络/模型 API key；展示 streaming UI、错误、取消和恢复；外部 Agent 集成留接口，不冒充已支持所有 Agent。
5. rpc：最小本地 JSON-RPC 2.0 示例（可选 Neovim 原生 vim.uv 或子进程 stdio），严格 framing、请求 ID、timeout、错误、取消、资源释放；仅 loopback/stdio，不默认暴露网络端口，不实现未声明 MCP 完整协议。若示范 MCP，单独验证协商与版本；不能只用 JSON-RPC 冒充 MCP。
6. 对所有模板审查 LuaJIT/5.1 与第三方依赖，写 dependency matrix：名称、来源、版本要求、license、运行/测试归属、是否 C 扩展、离线可行性、消费者安装方式。没有匹配 rockspec 的 Git 依赖不强行提交到 LuaRocks；对仅支持 Git 安装的模板明确标注。
7. Native 模板不在此 MVP；后续单独计划处理 Rust/C 构建和跨平台 ABI，避免给 Python CLI 引入不必要工具链。

## 模板专属指导

每个模板均执行 03 的默认集成。两个 Agent 入口按任务指向适用的规则文件，写明要改的模块、可执行示例和预期结果。library 说明纯 Lua API 与兼容性，省去无关的窗口与命令要求。tui 增加窗口生命周期、键位与屏幕断言。agent 增加流式事件、取消与会话清理。rpc 增加协议、超时与子进程回收。所有模板的开发调试配置均与插件产品功能分离。

## 验证矩阵
| 模板 | 必需验证 |
|---|---|
| basic | require、命令、setup、health、UI fixture |
| library | 纯 Lua API、边界错误、Neovim require、rockspec |
| tui | 开窗、状态变化、按键、关闭、无残余 extmarks/keymaps、screen |
| agent | fake provider stream、取消、失败、重复会话清理 |
| rpc | 本地往返、并发 ID、畸形消息、超时、shutdown |

逐模板核对规则链接、命令、模块和示例与产物一致，分别验证默认生成与 --no-mcp。全部模板生成后在项目外 cwd 执行真实 Neovim 测试；需要 LuaRocks 依赖的模板执行 lx sync；测试在默认无用户配置下运行。检查模板之间不会泄漏配置/依赖。至少一个消费者安装路径真实验证（每模板），不能只验证开发环境。对于原生依赖不宣称跨平台通用。

## 交付
五类模板、各模板 README 和依赖/测试清单、docs/templates.md、reports/05-REPORT.md。通过后进入 06。
