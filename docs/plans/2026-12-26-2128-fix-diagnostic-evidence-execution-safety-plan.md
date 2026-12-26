---
title: "Nvim Pilot Diagnostic Evidence and Execution Safety - Plan"
type: fix
date: 2026-12-26
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Nvim Pilot Diagnostic Evidence and Execution Safety - Plan

## Goal Capsule

- **Objective** 让 Agent 能判断光标处真实生效的高亮、失败脚本可能留下的修改，以及断线后能否安全找回原实例。
- **Means** 共享位置探针、按身份判定恢复动作、在 Lua 跨 RPC 前封装结果，再补齐诊断和服务状态（KTD1–KTD6）。
- **Authority** 用户确认的范围和仓库 AGENTS.md 约束实现。产品行为以 R 编号为准，机制以 KTD 编号为准。
- **Execution profile** 三个 PR。先让两项误报修复独立可发布，再交付执行契约变更，最后交付 P1。前两个 PR 均为下个版本的发布条件。
- **Stop conditions** 只读探针引入新附着、断线后可能重放脚本、重启对象无法验证时，阻止相关动作并报告证据缺口。
- **Ownership** 实施者负责代码、测试、文档和本机安装验证。维护者决定合入与发布，本计划不授权发布或重启现有服务。

---

## Product Contract

### Summary

先消除会导致错误操作的诊断结果，再让常见排障任务无需编写 Lua。客户端应能从单次响应区分观察结果、推断和无法验证的状态。

### Problem Frame

Markdown 的注入树被漏报，重复 capture 缺少位置，关掉高亮也可能被解释成没有 parser。Lua 已经修改状态后，返回值转换仍可能失败，调用方若按服务器错误重试就会重复执行。断连提示还可能把已经退出的进程当作可恢复目标。相同版本号下并存的旧服务和旧 Skills 会延长这些错误的影响。

### Key Decisions

- **完整覆盖两批工作** (session-settled: user-directed — chosen over P0-only planning: 保留从纠错到排障和运维的完整验收范围)。Governs R1, R2, R3, R4, R5, R6, R7, R8, R9, R10.

### Requirements

**P0 / Evidence and recovery**

- R1. 三个位置探针返回覆盖目标点的捕获名、语言及半开范围，包含祖先与递归注入，并分别表达 parser 附着和高亮激活。
- R2. 断连错误保留完整结构化目标，仅在原身份可验证时建议重连。退出、身份变更和无法验证必须给出各自的恢复指引。
- R3. 保持 exec_lua 参数及默认格式，普通和监控执行都只运行一次，能够区分语法、运行和返回值编码失败及其副作用。
- R4. 脚本与编码失败返回 isError 和 structuredContent，保留模块加载提示。合法 JSON 保持原生值，debug 与 auto 回退返回受限 Lua 文本。

**P1 / Diagnostics and operations**

- R5. diagnose 支持 treesitter，列出候选 parser、内存符号证据和实际查询健康度，区分被遮蔽文件并沿用分页、展开与版本比较。
- R6. 能只读定位 Vimscript 与 Lua 函数定义，并过滤消息、整块阅读 traceback。
- R7. 客户端能识别服务端构建，CLI 能比较运行进程、磁盘二进制和已安装 Skills 的版本。
- R8. 仅显式请求可平滑重启本用户可验证归属的 HTTP 服务，stdio 和归属不明的进程不受影响。
- R9. connection_status 可显示最近移除的连接及原因，保持活动列表和 count 原义。

**Cross-cutting**

- R10. 兼容 Neovim 0.11.3，保持权限、会话隔离和只读边界，随接口更新同步交付工具描述、文档、安装包及 Skills。

### Scope Boundaries

不提供脚本回滚、自动重试、自动改绑、消息清除、函数求值或自动修复 parser。终端会话操作沿用 agent-tty。服务状态仅覆盖 nvim-pilot，不做通用进程管理。历史记录不持久化。诊断不在目标实例加载新 parser、重置查询缓存或执行用户配置。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **先查已有树**。[0.11.3 的实现](https://github.com/neovim/neovim/blob/v0.11.3/runtime/lua/vim/treesitter.lua)把 parser 放在局部弱表中，直接调用 get_parser 可创建实例。优先取活动高亮持有的树，其次在受支持版本中只读定位原生 get_parser 的具名 parsers 上值，校验来源、表形状、缓冲区和语言树接口。禁止遍历任意闭包或输出上值。包装函数、调试信息缺失或布局不符则报告 unknown。保留 parser.available 表示探针可用性，新增 parser_attached 和 highlighter_active，未知用显式 null 和 basis。
- KTD2. **只对失效绑定补充异步判定**。src/server/core.rs 的 get_connection_pinned 是同步查找。用 src/server/resources.rs 的异步 call_tool 返回边界统一补充错误，避免阻塞正常请求。只探测原目标，沿用 src/neovim/identity.rs 的作用域与限时 probe_identity，短连接用后关闭，不安装为活动连接。显式 reconnect 仍须在提交前复核原身份与 generation。
- KTD3. **只包装面向用户的 exec_lua**。直接和受监控路径共享 bootstrap 与解码器，内部依赖原始 msgpack 的 execute_lua 保持不变。按 [MCP 工具错误规范](https://modelcontextprotocol.io/specification/2025-06-18/server/tools)同时提供结构化对象和等价文本。参数、权限及连接错误沿用原协议分类。
- KTD4. **分开现场和磁盘证据**。[查询实现](https://github.com/neovim/neovim/blob/v0.11.3/runtime/lua/vim/treesitter/query.lua)编译时可能加载语言，[语言接口](https://github.com/neovim/neovim/blob/v0.11.3/runtime/lua/vim/treesitter/language.lua)也有加载路径。现场只检查确认已加载的语言，保留查询缓存及覆盖信息。其余静态列出候选，必要时在授权的隔离实例按同版本和相同 runtimepath 验证，标记为磁盘复现。缺失环境记未验证，不能计为现场通过。
- KTD5. **构建来源与文件一致性分开**。复用 build.rs 的 SHA 和 dirty，构建时间优先取可复现构建输入，缺失据实标记。以进程启动时的可执行文件摘要和当前目标文件摘要判断 stale_binary，不能从进程路径重新读取新文件冒充旧映像。旧进程无可靠证据时返回 unknown。
- KTD6. **复用断连缓存**。沿用 src/server/core.rs 的 5 分钟、64 条、按会话和代际隔离的记录。建议先沿用此窗口，避免为了展示 10 分钟历史而延长原绑定的恢复资格。

### High-Level Technical Design

**连接判定顺序（R2、R9）**。先取快照，释放映射锁，再做有总时限的只读探测。回写前检查代际。进程存活信息只适用于本地，绑定时尽可能保存进程启动标识以识别 PID 复用。

| 证据 | error_type | suggested_action | 调用方行为 |
| --- | --- | --- | --- |
| 已确认原本地进程退出或 PID 已复用 | process_exited | resolve_instance | 重新选择，禁止向替代进程 reconnect |
| 原目标回复且身份相符 | stale_connection | reconnect | 显式恢复原绑定，不重放调用 |
| 回复身份不符 | identity_mismatch | resolve_instance | 不接受替代进程 |
| 无身份、超时、权限不足或只有 PID 存活 | identity_unverified | resolve_instance | 提示证据不足，禁止自动操作 |
| 探测期间已换代 | binding_changed | connection_status | 丢弃旧探测，不影响新连接 |

**Lua 返回路径（R3、R4）**。用户源码经参数传入 → 固定名称的原始 chunk 编译 → xpcall 执行一次 → Lua 封装字符串 → Rust 解码 → 即时响应或 execution_status 快照。监控超时只改变等待状态，原任务仍持有结果。

| 阶段或模式 | 输出 | 副作用或重试 |
| --- | --- | --- |
| 编译失败 | syntax_precheck，行号与消息 | none |
| 运行失败 | runtime_error，行号、消息、traceback，必要时附模块提示 | partial_possible |
| auto / json 可编码 | 原生 result，保留既有格式字段 | 已运行 |
| auto 不可编码 | debug 文本、fallback_reason、path、type | 已运行，禁止重跑取值 |
| json 不可编码 | result_encoding，字段路径与类型 | partial_possible，注明 chunk 已返回 |
| debug | 受限 vim.inspect 文本和截断标记 | 已运行 |
| 发送后断线 | 协议错误，执行状态未知 | 禁止自动重试 |

**诊断数据流（R1、R5）**。缓冲区已附着树 → 各语言树根 → 单行查询 → 点过滤 → 三个视图。磁盘候选和内存证据分别进入 diagnose，按语言、查询种类、来源和规范路径生成稳定 ID，变动信息进入内容与 revision。

**服务生命周期（R7、R8）**。启动登记 → 状态比对 → 显式重启前复核 → 停止接收新请求并等待在途调用 → 服务管理器重启 → 核验新进程、构建和监听地址。排空超时则中止并恢复接收，禁止强杀。

---

## Implementation Units

### PR1: Correct observed evidence and recovery hints

Waits on: none.

### U1. Shared Tree-sitter point inspection

**目标与依赖** P0-1，R1、R10，无前置依赖。

**文件** 新增 src/server/lua/treesitter_probe.lua，修改 src/server/lua/debug/language.lua、src/server/lua/debug/highlights.lua、src/server/lua/theme.lua、src/server/debug/mod.rs、src/server/theme.rs。测试放 src/server/debug/integration_tests.rs 和 src/server/theme.rs。

**方案** 沿用 include_str 嵌入共享 helper，避免运行时依赖插件路径。按 KTD1 获取已有树，区分未解析、过期和不存在。用 pairs 递归收集子语言，遍历每棵树的 root。按零基字节坐标查询 [row, row+1)，按捕获元数据修正后的起止位置过滤，起点包含、终点排除。保留相同名字不同范围的捕获及既有优先级信息。各视图沿用原坐标契约，显式标注单位。缺树或查询异常时给原因，只有完成过滤后才允许提示无匹配。

**验收** 先扩展已有禁止创建 parser 的集成用例，真实 RPC 验证三处输出，纯区间判断另用表驱动测试。

- 在带 markdown_inline、Lua 和 Vim 围栏的 Markdown fixture 中预先完成注入解析，断言三种语言均出现，并能定位围栏内捕获。
- 分别在第 50 行靠左与首几行靠右命中已知捕获，添加远处同名标点后结果不变。
- 覆盖多字节字符、跨行祖先、结束边界和同名不同范围，三视图对同一点的语言与范围一致。
- 只持有非高亮 parser 时返回已附着且高亮关闭。无 parser 时探针不创建实例，包装过的访问器无法验证时不得声称未附着。

### U2. Identity-aware connection errors

**目标与依赖** P0-3，R2、R10，独立于 U1。

**文件** src/server/core.rs、src/server/resources.rs、src/neovim/identity.rs、src/neovim/discovery.rs。测试放 src/server/core.rs、src/neovim/integration_tests.rs、src/server/integration_tests.rs。

**方案** 按 KTD2 统一首次失效、重复查找、后台清理及并发换代分支。完整 target 只来自原绑定，preview_text 只用于消息。统一生成 message、recovery_note 和 auto_retry=false。不要把整个项目发现流程放在普通错误路径。同步入口无充分证据时采用保守结果。

**验收** 单测覆盖矩阵，真实 socket 与 HTTP 测试证明跨请求行为。

- 退出子进程并等待回收，首次及重复请求都给 process_exited，超过 80 字符的 target 保持逐字相同。
- 仅关闭 RPC 通道，原进程仍监听且身份相同，显式 reconnect 成功，原请求未重发。
- 原路径换进程、远端与本地 PID 碰撞、探测超时均不误绑，远端不做本地 PID 判断。
- 探测中安装新代际，旧结果不能覆盖新记录。未知 ID 继续返回原未知连接错误。

### PR2: Make Lua failures actionable

Waits on: PR1 merge only. 两项紧急纠错需在客户端适配 Lua 错误契约期间即可交付。

### U3. Single execution and safe result encoding

**目标与依赖** P0-2，R3、R4、R10，复用 U2 的断线处理。

**文件** 新增 src/server/lua/exec_lua.lua，修改 src/server/tools.rs、src/server/execution.rs，复用 src/neovim/client.rs 的参数化调用。测试放 src/server/execution.rs、src/neovim/integration_tests.rs、src/server/integration_tests.rs。

**方案**

普通路径使用 execute_lua_with_args，监控路径继续使用 execute_lua_bounded，把源码和格式放入现有参数向量，沿用剩余超时预算。仅替换用户 chunk 的调用，提示观察与关闭脚本保留原始返回类型。

1. 按 KTD3 兼容 LuaJIT 的 loadstring 和支持字符串的 load，保持原第一返回值、全局环境和源码行号。错误处理器在栈展开前采集 traceback，兼容非字符串错误对象。
2. 先检查表形状，避免编码器静默把混合键变成字符串。按稳定顺序用原始访问追踪路径、循环、深度和节点预算。保留 vim.NIL、空字典、数组、旧 fallback_reason 分类和可表示数值语义。
3. JSON 成功后仅跨 RPC 传安全字符串。inspect 前生成受限预览，约束深度、元素数、单行宽度和总字节，转义非法字节，不依赖 inspect 支持 width。格式化失败也不得重新执行。
4. 直接与监控完成分支共享结果映射，保留 debug recording 清理和 lua_module_load_failed 提示。按 ID 查询失败终态返回同一错误及 execution_id，列表不泄露结果正文。旧代际、取消和超时不覆盖终态。

**验收** 单测检查解码与快照，真实 RPC 检查 Lua 类型，MCP 测试核对 isError、文本、structuredContent 与协议错误边界。

- 普通 JSON、false、nil、空表、空字典及多返回值与原契约一致，显式 debug 不含 Rust Map 包装。
- io.stdout 的 auto 回退给出 userdata_value 和 result.u，混合键给出 non_string_key 和数字键路径。json 两者都返回编码错误。
- 循环、超深、宽表、非法 UTF-8、非有限数和报错的元方法均不会导致无界输出或 RPC 编码崩溃。
- 首行语法错误和后续行语法错误均不改变目标缓冲区。第 3 行运行失败保留前面的变量修改，下一次调用能读回。
- 缺失模块保留提示。监控调用先超时再取结果，计数器仅增加一次。真实断线仍走协议错误。

### PR3: Complete diagnostic and operational workflows

Waits on: PR2 merge only. P0 必须能在服务治理与新增探针完成前独立进入下个版本。

### U4. Tree-sitter diagnosis topic

**目标与依赖** P1-1，R5、R10，依赖 U1。

**文件** src/server/diagnosis.rs、src/server/lua/debug/diagnosis.lua、src/server/lua/treesitter_probe.lua、src/server/debug/sandbox.rs。测试放 src/server/diagnosis.rs 和 src/server/integration_tests.rs。

**方案** 扩展 topic、target、expected 白名单与证据映射。省略语言时枚举 runtimepath 候选和已知附着语言，可按语言与查询种类缩小范围。按 KTD4 收集路径顺序、size、mtime、可用时的文件摘要、进程启动时间、内存节点数和排序符号指纹，展开时可查具体节点名。首候选仅代表磁盘顺序。mtime 较新提示可能过期，版本差异需独立证据。

用 get_files 保留实际继承与扩展顺序，对已加载语言保护调用 query.get。按有效拼接行映射文件和局部行号，覆盖或缓存导致无法归属时保留原错误和候选。单独列 shadowed_queries，不对每个文件孤立编译后汇总。复用 summary、expand、page、since_revision，限制单次工作量并标记未检查项。

**验收** 纯证据测试验证 ID 与差异，真实 runtimepath fixture 验证加载顺序。

- 上层正确、下层含 dictionnary 错误时 active failures 为零。调换优先级后报告 Invalid node type、文件与行号。
- 继承与 extends 文件不能误标遮蔽，缓存覆盖来源不明时不能捏造路径。
- 两份 parser 内容不同、磁盘晚于进程启动时分别告警，展开能区分 dictionary 与 dictionnary。
- 未加载语言在目标进程保持未加载。翻页无重复，未变 revision 无差异，变更只影响相关证据。

### U5. Build and skill provenance

**目标与依赖** P1-3，R7、R10，无技术前置。

**文件** build.rs、src/main.rs、src/server/debug/tools.rs、src/skills/catalog.rs、src/skills/install.rs。测试放 src/skills/install.rs、src/server/debug/integration_tests.rs 和 scripts/check-skills-package.sh。

**方案** 按 KTD5 在 debug_get_environment 添加服务端 server_build，区分 Neovim 环境和 MCP 进程。校验工作树变化能触发元数据刷新。安装成功后原子写入每个受管 Skill 的 manifest，含 git_sha、catalog 版本和内容摘要，支持部分安装及无 Git 的 Cargo/Nix 包。

**验收**

- 同版本不同提交或 dirty 状态可区分，无 Git 时不伪造 clean。
- 隔离目录首次安装、部分升级、强制覆盖、失败中断后，manifest 只描述实际完成的文件。
- 内容被本地修改和旧版无 manifest 分别报告 modified 与 unknown，不能判为最新。

### U6. Service status and controlled restart

**目标与依赖** P1-3，R7、R8、R10，依赖 U5。

**文件** src/main.rs、新增 src/service.rs、src/http_transport.rs、install.sh。测试放 src/service.rs、tests/install_migration.sh 和新增 tests/service_status.sh。

**方案** service status 合并当前用户进程枚举和私有启动记录，以 PID、启动时间和可执行身份核对，列出 HTTP/stdio、构建、启动时间、摘要差异及两个默认 Skills 根目录的逐项状态。避免展示完整命令行、环境变量和密钥。service restart 复用安装脚本的 launchd 或 systemd 用户服务标识，校验服务定义、二进制、监听者及所有者，遵循生命周期图。无管理器或多目标歧义时拒绝。明确旧 HTTP 会话需重新初始化。

**验收** 以临时服务定义和隔离端口验证，禁止操作真实常驻进程。

- 通过仅当前用户可访问的本地控制通道请求排空，验证对端进程和启动标识。旧服务不支持排空时返回手动升级指引，不退化为直接发送终止信号。
- 两个同版本不同构建并存，替换磁盘文件后只有旧摘要标记 stale，旧版无启动记录仍可列出。
- HTTP 有在途请求时等待其完成，再验证新构建与监听端口，stdio 进程保持存活。
- 端口被占、PID 复用、服务定义不符、排空超时均不误杀，新服务启动失败返回可操作错误。

### U7. Function and message probes

**目标与依赖** P1-2，R6、R10，无技术前置。

**文件** src/server/debug/tools.rs、src/server/lua/debug/environment.lua、src/server/lua/debug/config.lua、src/surface.rs。测试放 src/server/debug/tests.rs、src/server/debug/integration_tests.rs。

**方案** 注册只读 debug_inspect_function，使用严格名称语法和固定查询，禁止拼接任意 Ex 表达式。Vimscript 返回定义体、来源和行号。Lua 只沿全局或已加载模块的原始字段查找，用 getinfo 的 Slu 获取来源和行区间，不读 upvalue 内容、不调用 require 或目标函数。消息按原始时间顺序先合并 traceback 标题与连续制表符行，再做 contains 字面匹配或 pattern 正则匹配，最后倒序分页。两个过滤器互斥，默认保留旧分页，显式 group_tracebacks 启用聚合。

**验收**

- 定位 DeleteCurBufferNotCloseWindow 与已加载 Lua 函数，计数器不变，闭包密钥不出现。C 函数、动态 chunk 无文件时明确缺失。
- 拒绝带管道或换行的函数名，缺失模块不触发加载，受限工具组不能访问新工具。
- 仅栈中间行命中过滤也返回整块原文，下一条普通消息不被吞并。非法正则、空结果、分页边界与默认旧调用均有断言。

### U8. Recently closed connections

**目标与依赖** P1-4，R9、R10，依赖 U2。

**文件** src/server/core.rs、src/server/tools.rs。测试放 src/server/core.rs 和 src/server/integration_tests.rs。

**方案** 保留 connection_status 对活动连接的 refresh_connection_liveness。按 KTD6 在已有记录补充 close_reason，区分通道关闭与已确认退出。刷新后有记录时附 recently_closed，按时间倒序只投影 connection_id、identity、target、closed_at_ms、close_reason。读取历史不额外联网或续期。

**验收**

- 三个活动连接中一个退出并清理后 count 为 2，历史仅含被移除项，未知 ID 不生成历史。
- 时间边界、容量淘汰、主动清除、同 ID 重连和 HTTP 会话隔离均不残留错误记录。

---

## Verification Contract

### Skill and documentation coverage

| 单元 | 同步文件 | 安装后行为验证 |
| --- | --- | --- |
| U1、U4 | skills/nvim-debug/SKILL.md、skills/nvim-debug/references/symptoms.md、skills/nvim-theme-dev/SKILL.md | 用位置与查询证据定位问题，未知状态不触发附着 |
| U2、U8 | skills/shared/connection-safety.md、skills/shared/connection-operations.md、docs/tools/reconnect.md、docs/tools/connection_status.md | 同身份恢复成功，退出后重新选择，历史不算活动连接 |
| U3 | skills/nvim-pilot/SKILL.md、skills/shared/async-execution.md、skills/shared/connection-safety.md、skills/shared/lua-runtime-debug.md | 同时识别旧服务协议异常和新结构化错误，部分执行后先读状态，禁止重放 |
| U5、U6 | skills/nvim-pilot/SKILL.md、docs/usage.md、docs/release.md | 能发现旧服务和旧 Skills，归属不明时停止重启 |
| U7 | skills/nvim-debug/SKILL.md、skills/nvim-plugin-dev/SKILL.md、docs/tools.md | 优先只读探针，找不到函数时不执行它 |

每个单元核查工具 schema、示例与实际序列化结果，并检索其他 Skills 的旧错误码和重试指引。新增资源同步 src/skills/catalog.rs 与安装测试。U3 在 docs/tools.md 明列客户端迁移，解析 JSON-RPC error 的客户端还须检查 result.isError。

### Quality gates

- 在 nix develop 环境对最低支持版和项目固定版运行 scripts/run-test.sh。记录版本、fixture 和跳过项，缺少 Markdown、Lua 或 Vim parser 不算通过。
- 每批通过 cargo fmt、全目标全特性 Clippy 零警告和 pre-commit 全文件检查。接口变化运行 scripts/check-skills-package.sh，核查 Cargo 与 Nix 产物。
- 在隔离目录分别验证全新安装和旧版升级，按上表执行成功与失败场景。服务改动另跑 tests/install_migration.sh、tests/service_status.sh，发布前按 docs/release.md 核查 tests/release_checks.sh 和 tests/workflow_checks.sh。
- 每批功能完成后按 AGENTS.md 执行 cargo install --path . --force --locked，再用 nvim-pilot skills install --dir 指定每个已安装目录并加 --force，核对 .agents 和 .claude 等实际位置。不得将二进制替换视作常驻进程已升级。

---

## Definition of Done

- U1–U3 全部验收通过才满足下个版本的 P0 条件。交付证据包含真实注入结果、两类断连响应和脚本执行次数。
- U4–U8 各自满足验收及对应 Skills 检查，保留查询来源、构建一致性、受控重启、只读探针和历史隔离的验证记录。
- 每批移除未采用的实验代码和重复捕获实现，清理隔离实例与临时服务。交接列出未验证平台、失败检查和仍运行的旧服务，不能把未知状态算作通过。
