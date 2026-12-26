# nvim-cockpit 开发与验收计划

2026-12-26 · 设计稿 v1.1 · 面向实现与测试 Agent

## 1. 第一次演示要让人看到什么

在同一个 Neovim 进程中打开示例浮窗，选中第三项。把源码里的标题从 Alpha 改成 Beta，按下保存。窗口显示 Beta，第三项仍然选中，按回车只触发一次动作。再故意写错 Lua 语法，旧窗口仍可操作。打开 Cockpit 时间线，定位红色失败记录，按回车打开出错文件和行。修正后再次保存，恢复自动刷新。

这段演示贯穿三个功能。RxLua 连接保存、过滤、合并和刷新事件。Hot Reload 更新受管插件。Blackbox 保留前后证据。三者共用同一套资源登记和清理机制。第一版先跑通这段演示，再做复杂面板。

**交付形态**　独立仓库 nvim-cockpit，单一插件，模块可分别关闭。仅使用仓库自带的虚构测试插件 demo_panel。无需用户工程、联网服务、麦克风、凭据或外部常驻进程。以下命令和接口中，Forge 工作流来自上游，其余 Cockpit 能力均是待实现设计。

## 2. 从 nvim-forge 开始

采用 [pittcat/nvim-forge](https://github.com/pittcat/nvim-forge) 的 [basic 模板](https://github.com/pittcat/nvim-forge/blob/main/docs/templates.md)。它已经提供配置、状态命令、健康检查和三类测试。**最低支持 Neovim 0.13.0**，优先覆盖 macOS 与 Linux。可直接使用 0.13 提供的 API，无需为更早版本维护兼容分支。LuaJIT / Lua 5.1 ABI 和 Lux 5.1 profile 保持不变。首版使用原生浮窗，减少运行时依赖。

按 [命名实现](https://github.com/pittcat/nvim-forge/blob/main/src/nvim_forge/scaffolding/naming.py) 保留仓库名 nvim-cockpit、命名空间 nvim_cockpit、入口 plugin/nvim_cockpit.lua、命令 :NvimCockpitStatus。另加 :Cockpit 子命令，避免维护两套配置入口。

### 2.1 现有工程基线与新建参考

当前仓库已经生成 basic 模板。直接从项目根目录开始，使用本机同级 Forge 的虚拟环境。首次检查时没有 HEAD，仅计划已暂存。提交基线前复核暂存区和未跟踪文件，保留已有工作。无需重新生成项目。

```bash
export PATH="$PWD/../nvim-forge/.venv/bin:$PATH"
nvim-forge init --dry-run
nvim-forge test --suite smoke --json
nvim-forge test --suite all --json
```

本机基线（Forge d2dddb9、Neovim 0.13.0）已通过 smoke 与 11/11 个 mini.test 用例，dry-run 无迁移差异。以下建仓步骤仅供在空目录从头复现。

开发机准备 Python 3.12+、uv、Git、Neovim、Lux 的 lx。默认生成 Pilot 客户端配置和项目技能时还需安装 nvim-pilot。下面从本地 nvim-forge 仓库根目录开始，目标为同级新目录。记录实际 Forge commit。已有目标目录时先核对元数据，只运行 init --dry-run 评估，禁止覆盖已有工程。

```bash
uv sync --locked
uv run nvim-forge templates --json
git rev-parse HEAD
uv run nvim-forge new nvim-cockpit --template basic --path ..
export PATH="$PWD/.venv/bin:$PATH"
cd ../nvim-cockpit
nvim-forge sync --lua-version 5.1 --json
nvim-forge test --suite smoke --json
nvim-forge test --suite all --json
```

没有 Pilot 时在 new 命令末尾加 --no-mcp，后续从生成工程执行 nvim-forge init --dry-run，再按差异补齐。切换目录后用 Forge 虚拟环境中的 CLI，避免假设生成工程也是 Python 项目。按管理器记录安装所需工具，运行插件无需 Forge 或 Pilot。

### 2.2 保留生成模板的工程约定

- 先读 AGENTS.md、CLAUDE.md 和 .agents/rules/。保留已有的 Forge 元数据、lux.toml、lux.lock、tests/minimal_init.lua、scripts/test.lua、scripts/dev.lua 和 scripts/verify.lua。本次检查未见 .nvim-forge.json，模板测试正常，无需手工补造。不要将个人路径或令牌写入项目。
- 保留模板原始 smoke 标记与状态 API。在 scripts/verify/feature.lua 增加命令注册、打开面板、关闭清理和健康检查断言。更新 doc/nvim_cockpit.txt 与 README。
- 先跑原样基线。M0 将 README、帮助、AGENTS.md、CLAUDE.md 和 Lua 风格规则中的最低版本统一为 Neovim 0.13.0。健康检查显式检测 `vim.fn.has("nvim-0.13")`，版本不足时提示升级，并测试版本判断。
- 报告中区分依赖缺失、测试失败和未执行。所有破坏性测试仅改写临时目录里的 fixture 副本。

## 3. Lua 库选型与落地方式

| 库与上游 | 引入级别 | 在 Cockpit 里具体负责什么 | 验证与限制 |
|---|---|---|---|
| [RxLua](https://github.com/bjornbytes/RxLua) | P0 运行时，Lux 管理 `rxlua`，加载 `require("rx")` | Subject、订阅、filter、map。对外只暴露 Cockpit 事件接口 | 锁定依赖，验证取消订阅、重入、异常隔离。防抖时间由 Neovim 适配层控制 |
| [mini.test](https://nvim-mini.org/mini.nvim/doc/mini-test.html) | P0 仅测试 | 子进程、按键、截图和断言 | 沿用 Forge 的 Lux Git 测试依赖，禁止重复安装另一版本 |
| [lume](https://github.com/rxi/lume/blob/master/lume.lua) | 阅读参考 | 研究 hotswap 更新旧表引用的手法 | 不直接执行全局表更新。用删除字段、旧闭包测试验证边界 |
| [lurker](https://github.com/rxi/lurker) | 阅读参考 | 研究文件变化触发重载的流程 | 不带入 LÖVE 运行环境 |
| [nui.nvim](https://github.com/MunifTanjim/nui.nvim) | P1 候选 | 多窗布局、树形资源列表 | 原生面板满足需求就不添加。与 morph.nvim 二选一，先比较最低版本、分发和清理 |
| [nvim-nio](https://github.com/nvim-neotest/nvim-nio) | P1 候选 | 将来并发运行测试子进程、超时与取消 | 只有异步流程复杂时评估，P0 只用 vim.uv 和 vim.schedule |
| [sqlite.lua](https://github.com/kkharji/sqlite.lua) | P2 可选 | 主动开启的跨会话故障查询 | 验证原生 SQLite、FFI 和打包。缺失时仍支持内存记录和手动导出 |

**依赖交付决策（已确认）**　首版仅增加 RxLua。统一在 `lux.toml` 声明依赖，用 Lux 同步并提交生成的 `lux.lock`，按 Lua 5.1 profile 开发与测试。选用 [rxlua 0.0.3-1](https://luarocks.org/rxlua-0.0.3-1.rockspec)，不复制上游源码，不手工改安装树。mini.nvim 仅作测试依赖。

```bash
# M0 首次添加，之后新检出只需 sync
lx add rxlua@0.0.3-1 --lua-version 5.1
lx sync --lua-version 5.1
```

- 预期 `[dependencies]` 为 `rxlua = "==0.0.3"`。检查锁文件中的发行修订、来源和哈希。仅事件适配器按需加载 `rx`，依赖缺失时给出安装提示，状态命令和健康检查仍可用。禁止启动时联网安装或扫描开发机的 .lux。
- 每次新增运行时 Lua 文件同步更新 `[build.modules]`。由 Lux / Forge 从清单生成 rockspec，校验依赖约束、模块映射和源码标签。消费者按 rockspec 解析依赖，开发锁文件仅约束 Lux 环境。不要默认提交构建生成的根目录 rockspec。
- M0 在干净目录试验 lazy.nvim 的 rocks 支持与可发现的 rockspec，以及 vim-plug 的显式依赖安装步骤或安装钩子。若需随 Git 提供 rockspec，记录文件名、生成方法和一致性检查。两条路径都要验证 Lua 5.1 搜索路径和实际加载来源，不能借用开发环境。记录上游版本、许可证和安装要求。
- 本机已在临时工程用 lx 0.55.10 验证依赖同步、按锁文件重新安装、生成 rockspec，以及真实 Neovim 中的 Subject、filter、map、订阅和重复取消。首次元数据获取失败，重试成功。正式工程尚未添加依赖，管理器安装和完整发布验证待跑。

**依赖实验**　M0 用同一组事件分别运行 RxLua 适配器和最小回调基线。测 1、10、100 个订阅者，分别注入 10,000 个事件，记录耗时、GC 后内存、取消后剩余回调。若库原生时间操作阻塞或无法可靠取消，保留 RxLua 流操作，仅将定时和取消移交自有适配层。若基础订阅行为不合格，提交复现与替代决策再调整，不静默跳过 RxLua。

## 4. 模块边界与目录

以下路径相对于 lua/nvim_cockpit/。保留模板的 init.lua、config.lua、health.lua。init.lua 仅装配模块并提供公共 API。

| 模块 | 责任 | 明确边界 |
|---|---|---|
| events.lua、scheduler.lua | 事件分发、单调序号、按目标防抖、主线程切换 | 只在主循环操作编辑器，订阅异常不终止其他订阅 |
| runs.lua | 按 run_id 保存进行中及近期终态，按数量淘汰已完成记录 | 独立于 Blackbox，查询返回脱敏副本，不淘汰进行中记录 |
| scope.lua、resources.lua | 资源归属、逆序清理、前后差异 | 不删除未登记资源，不接管其他插件 |
| reload.lua、targets.lua | 目标白名单、预检、切换代次、错误恢复 | 不修改全局 require，不批量清空 package.loaded |
| blackbox.lua、ring.lua、export.lua | 记录、筛选、冻结、脱敏导出 | 只保存有限的结构化数据，不持有函数和编辑器对象 |
| ui/panel.lua、ui/jump.lua | 面板、过滤、跳转和焦点恢复 | 按需加载，忽略自身刷新产生的事件 |
| adapters/pilot.lua（P1 候选） | 能力探测、结构化查询和受控操作 | P0 通过沙箱调用公共 API，核心模块不得 require Pilot |

事件路径为“编辑器或受管插件 → 规范化与脱敏 → 分配 seq → 写入黑匣子 → 通知订阅者”。先记录再执行订阅者，避免嵌套事件颠倒时间线。重入事件排队，限制队列长度并记录丢弃计数。关闭面板不停止记录，关闭记录不影响热重载。

## 5. 公共接口草案

```lua
local cockpit = require("nvim_cockpit")
cockpit.setup({
  targets = {
    demo_panel = {
      root = vim.fn.expand("~/dev/demo_panel"),
      entry = "demo_panel",
      modules = { "demo_panel", "demo_panel.ui" },
      mode = "managed",
      watch = true,
    },
  },
  reload = { debounce_ms = 200 },
  blackbox = { enabled = true, capacity = 5000, max_bytes = 2097152 },
  -- P0 无需配置 Pilot，联调由外部沙箱发起。
})
```

示例路径仅供说明。实际测试注入临时绝对路径。默认 targets 为空，自动重载必须由用户显式指定可信根目录。禁止自动执行仓库里发现的配置。

保留 enabled、prefix、show() 和状态快照。setup(nil) 应用默认值。重复 setup 先校验完整配置、目标归属及所需依赖，再准备未激活的监听器，失败只清理本次准备的资源。配置相同时不重复注册。成功切换后释放旧监听器，旧回调立即失效。enabled=false 停止受管活动，保留诊断。shutdown() 可重复调用，显式 setup 可重新启动。status() 初次调用可填充默认值，关闭后只读，不重启监听。

| 命令 | 对应行为 |
|---|---|
| :NvimCockpitStatus / :checkhealth nvim_cockpit | 查看版本、能力、目标根目录状态、依赖和最近失败 |
| :Cockpit reload demo_panel | 手动重载并返回本次操作编号 |
| :Cockpit watch demo_panel on 或 off | 控制该目标的保存触发器 |
| :Cockpit toggle / timeline / resources | 切换面板、打开指定页 |
| :Cockpit freeze / resume | 固定最近现场或恢复记录。冻结期间标注缺口 |
| :Cockpit export | 手动导出脱敏 JSONL 至私有新文件，返回路径 |

为 Agent 提供 status()、reload(name)、runs.get(run_id)、events.query(opts)、resources.snapshot(name)、resources.diff(a,b) 和 shutdown()。历史事件按 after_seq 分页，单次最多 200 条。手动重载被拒绝时直接返回 unsupported 或 busy。已接受的手动或自动重载分配 run_id，status() 暴露每个目标最近的 run_id。runs.get 返回 running 或终态 ok、precheck_failed、recovered、restart_required，只有 ok 表示新代码已生效。已淘汰或未知编号返回明确的未找到结果。关闭或冻结 Blackbox 不影响查询和终态写入。

## 6. 实现关键路径

### 6.1 Reactive

1. P0 只监听 BufWritePost 和受管插件显式事件。先规范化真实路径，校验根目录边界、文件类型、模块清单及实际加载来源。拒绝符号链接越界和同前缀目录混淆。
2. 按目标合并 200 ms 内的保存，保留全部变化路径。单目标最多一个重载在执行，期间新到的保存合并为一次后续重载。不同目标互不覆盖。watch off 取消待触发和待补跑的自动任务，已入主线程队列的任务也要核对监听器是否仍有效。
3. 使用 vim.uv 定时器，回主线程后重新核对 generation。订阅返回可重复调用的 dispose。捕获每个订阅者的错误，禁止错误报告递归触发自己。
4. P1 再增加外部编辑器文件监听。P0 外部 Agent 改文件后必须主动调用 reload，不能假定 Neovim 收到 BufWritePost。

### 6.2 Lifecycle 与 Hot Reload

受管插件约定三个函数：setup(scope, state) 创建资源，snapshot() 返回可复制的业务状态，teardown() 处理自定义清理。状态仅允许有大小限制的基础值和无循环表。避免转移旧函数、窗口句柄、线程或 userdata。窗口允许重建，以用户可见状态为验收依据。

- run_id 标识一次操作，revision 标识完整清单的代码版本，generation 标识运行实例。同一目标在进程内每次创建实例都分配递增代次，失败也不复用。恢复旧代码时沿用旧 revision 并分配新 generation。回调须核对 scope 仍活跃且属于当前实例。
- 每个 scope 关联 target 和 generation。封装 autocmd、独立 augroup、临时窗口、buffer 局部 keymap、timer、订阅和 scheduled callback。登记类型、资源 ID、创建源码、代次和释放函数。冲突时拒绝覆盖已有资源。
- P0 每个模块名只归一个目标。受管 Lua 模块顶层仅定义函数和数据，资源在 setup 内创建。首次激活与每轮切换都核对完整清单、实际来源、同名缓存和 package.preload 冲突。预先加载全部受管模块，确保可保存完整旧模块集合，包括业务逻辑中延迟使用的子模块。无法确认归属时拒绝接管。
- 首先编译检查清单内全部新文件，保存旧模块引用及状态。预检失败时保留旧代次，不执行 teardown。预检不能证明顶层代码执行安全。
- 冻结旧代次回调，尝试 teardown，再逆序释放资源。即使单项失败也继续清理并保存错误。清理不完整时停止切换，标记 restart_required。
- 只清理明确归属该目标的缓存键，使用正常加载路径重新 require，执行一次 setup，核对新标题、回调和资源。首版重载整个目标，局部依赖图优化延后。
- 新 require、setup 或验证失败时先停用并清理新代次，移除本轮产生的受管缓存及加载失败标记。确认清理完整后恢复全部旧缓存，用新 scope 和新代次重建旧实现。验证通过才报 recovered。清理失败、恢复不完整或无法验证时停用该目标自动重载，报告 restart_required。不可逆外部副作用不承诺回滚。
- 对未接入生命周期的插件仅提供观察与显式诊断。P1 再增加兼容模式。全局引用、原生模块和未登记的任务均标记为观测盲区。

### 6.3 Blackbox 与界面

每条事件包含 schema_version、seq、monotonic_ns、target、generation、run_id、kind、level、source、resource_id 和有限的 details。跨进程传递的纳秒时间用十进制字符串。仅对确有证据的关联写 parent_seq。事件顺序本身不能证明因果。

- 环形缓冲区同时限制 5,000 条与 2 MiB 编码载荷，单条上限 4 KiB。超限先截断字段再编码，确保合法 UTF-8 和 JSON。另测 Lua 实际堆占用。首次严重异常写入后冻结，可手动恢复。
- 采集前采用字段白名单。默认不记录正文、按键内容、局部变量、请求参数、环境变量或原始异常全文。路径显示相对位置，未知来源只记摘要。导出不覆盖旧文件，Unix 文件权限 0600。
- P0 页面只做 Timeline 和 Resources。按 Tab 切页，Enter 跳转，q 关闭并恢复原焦点。跳转前校验路径归属和行号，源文件失效时显示提示。面板打开时限频刷新，隐藏后停止渲染。
- 资源差异按类型、创建位置和代次统计。旧代仍活跃才给出明确告警。数量增长仅标“疑似”，同时显示未受管范围。

## 7. Pilot 集成与职责划分

依据 [nvim-pilot README](https://github.com/pittcat/nvim-pilot) 和 [Tools Reference](https://github.com/pittcat/nvim-pilot/blob/main/docs/tools.md)。Pilot 已提供 debug_sandbox、debug_session、debug_trace_record 和离线查看能力。Cockpit 提供内部事件及受管资源证据。保留 Pilot 的授权、沙箱范围和归档校验，禁止绕过确认或抢占 Lua debug hook。

1. 本机参考 Pilot 85d536f。用 debug_sandbox 的 plan / create，指定 mode=custom、ui_backend=persistent、allow_network=false，plugin_dirs 指向受控 Cockpit 目录和临时 demo_panel 副本。按计划完成授权。plugin_source=link 会直接暴露目录，只修改临时副本。copy 模式在修改后重建实验。记录版本与配置，结束后销毁实验。
2. 先通过现有沙箱命令与 UI 断言验证，不要求 Pilot 修改。每轮只选一个重载执行者，使用 Cockpit 时不再同时执行 Pilot reload。
3. 选中第三项，记下旧 run_id，在沙箱内实际保存源码，等待新 run_id 出现并通过 runs.get 确认 ok。用 screen_wait 匹配新标题，按同一 frame_id 断言标题和选中行，再按回车验证计数增量。保留两个步骤的帧与操作编号。不能以命令返回成功代替渲染断言。
4. P1 若需要机器可读接口，在 Pilot 单独评审一个可选 action 集合。只开放 status、events、resources、reload，调用前核对能力、目标和授权。没有适配器时明确标注不可用。
5. 按同一测试步骤关联 Pilot 帧和 Cockpit 序号，分别保留原始报告。未扩展正式 schema 前不向 .trace.zip 私自塞入文件。最后新建干净实例，重复功能断言。

## 8. 实施顺序与工作量

估算按一名熟悉 Lua 的开发者计算，包含测试和文档，不含外部仓库等待。每阶段提交可单独验证的变更，未通过验收时保留复现和失败报告。

| 阶段 | 估算 | 提交内容 | 完成条件 |
|---|---:|---|---|
| M0 工程基线 | 1–2 人日 | 统一 Neovim 0.13.0 最低版本要求、Lux 接入、RxLua 实验、demo_panel | 0.13.0 下原始套件通过，版本检查与文档一致，样例可选第三项，记录两种管理器安装试验和依赖决策 |
| M0.5 重载原型 | 1–2 人日 | 临时样例验证旧回调、恢复和模块缓存 | 复现旧回调写入已关闭窗口，验证代次保护与旧 revision 重建，保留前后证据 |
| M1 事件与记录 | 2–3 人日 | 适配器、虚拟时钟、环形缓冲、runs | E01–E05、B01、B05 通过，可注入重载执行器 |
| M2 资源管理 | 2–3 人日 | scope、代次、配置切换、异常清理 | C01–C02、L01–L03 使用样例生命周期验证，M3 用正式重载复跑 |
| M3 重载 | 3–5 人日 | 预检、重建、恢复、目标隔离 | H01–H10、B04 通过，复跑 E、L 系列，演示保存刷新和失败恢复 |
| M4 诊断界面 | 2–3 人日 | 面板、跳转、导出、健康检查 | B02–B03、U01–U02 通过，完成第 1 节完整演示 |
| M5 联调与发布验证 | 2–4 人日 | Pilot 演示、性能、双管理器、文档 | P01–P02、D01–D03 通过，独立安装可用 |

首版合计 **13–22 人日**，待原型验证后重新估算。关键路径为资源管理 → 可靠重载 → 干净环境复验。P1 排期在实测后确定，包括外部文件监听、依赖图、Pilot 结构化接口。P2 再评估跨会话数据库、火焰图和复杂面板。

## 9. 可执行验收清单

每条测试记录版本、平台、fixture 修订、操作、预期、实际、耗时及失败证据。默认每个集成场景使用新的子 Neovim。仅压力测试在同一实例反复执行。异步测试使用虚拟时钟或带截止时间的条件等待，避免固定 sleep。

| ID | 操作 | 通过条件 |
|---|---|---|
| C01 | 有效 setup 后传入非法配置或注入监听器准备失败 | 旧配置、旧监听器仍有效，无新增残留 |
| C02 | 重复 setup、shutdown 和重新启用 50 轮 | 无重复监听、资源残留，关闭后查询状态不重启 |
| E01 | 同目标 100 ms 内保存两个文件共 10 次，推进到最后一次后 201 ms | 只触发一次，包含两个路径 |
| E02 | A 正在重载时再次保存 A 三次，并保存 B | A 补跑一次，B 独立完成，A 无重叠 |
| E03 | 首订阅抛错，第二个计数，然后重复取消两次 | 第二个收到首事件，取消后计数不增长，无递归错误 |
| E04 | 防抖等待中或主线程任务排队后关闭 watch | 不再执行本次自动刷新，手动重载仍可用 |
| E05 | 订阅者在回调内取消自身 | 其余订阅者各收到一次，后续事件不再触发已取消订阅 |
| B01 | 分别用短事件和超长多字节事件打满容量 | 条数和编码字节均受限，序号单调，丢弃数正确，JSON 可解析 |
| B02 | 注入假令牌、正文、绝对路径，触发异常后再发事件 | 冻结保留错误现场，内存和导出不含敏感样本，恢复后标明缺口 |
| B03 | 关闭记录后执行刷新，再关闭面板并继续发事件 | 重载仍成功，隐藏时渲染次数保持不变 |
| B04 | 分别在冻结和关闭记录时执行重载 | runs.get 按新编号查到正确终态，历史记录保持不变 |
| B05 | 修改查询返回的事件及嵌套字段 | 后续查询内容不变，M4 补验导出内容不变 |
| L01 | 同一进程重载 100 次，每轮按一次回车 | 业务动作恰好 100 次，受管资源回到稳定基线，旧代活跃数为零 |
| L02 | 旧定时器回调已经排队时重载，再让回调运行 | 旧回调不更新新窗口，记录 stale_callback，当前代仍可用 |
| L03 | 让一个清理函数抛错并放置无关插件资源 | 后续清理继续，失败项有位置，无关资源不变，停止自动重载 |
| H01 | Alpha 改 Beta，保存，检查浮窗和选中行 | 同一 PID，新标题可见，第三项仍选中，回车只执行一次 |
| H02 | 写入语法错误，再修正 | 旧窗口一直可用，失败时 generation 未切换，修复后成功 |
| H03 | 新 setup 创建一半资源后抛错 | 半成品资源清零，旧版本通过健康检查才标 recovered |
| H04 | 让新旧 setup 同时失败 | 返回 restart_required，自动重载关闭，没有无限重试 |
| H05 | 写同名前缀目录、越界软链接和其他插件文件 | 均不触发重载，其他插件缓存引用保持一致 |
| H06 | G1 回调排队，G2 失败，恢复旧代码后执行旧回调 | G3 使用 G1 的 revision，拒绝 G1 和 G2 回调 |
| H07 | 两目标声明同名模块，另测 preload 或 runtimepath 遮蔽 | 拒绝接管，原目标和无关缓存不变 |
| H08 | 新模块在 require 过程中抛错 | 不残留半加载模块，完整恢复或明确 restart_required |
| H09 | 恢复后首次调用延迟使用的子模块 | 入口和子模块均来自旧 revision，不混用磁盘新版 |
| H10 | 分别在 vim.loader 开启和关闭时运行 H01、H03、H09 | 实际标题、子模块行为与预期 revision 一致 |
| U01 | 时间线选中错误按 Enter，再删除对应临时源文件重试 | 首次打开正确文件与行，第二次提示失效，不创建空文件 |
| U02 | 连续开关面板 50 次，缩小终端，使用中文标题 | 焦点恢复，无孤儿浮窗或临时 Buffer，无越界错误 |
| P01 | Pilot 在 link 沙箱执行 H01，保留同帧证据 | 标题、选择和按键都有断言，能关联本次 run_id |
| P02 | 新建干净实例重复用例，再测试 copy 模式 | 无热重载历史也能通过，旧副本不误报已更新 |
| D01 | 在无开发依赖树、无预装 rx 的环境，用 lazy.nvim、vim-plug 分别测试缺依赖、按文档安装、首次使用、卸载 | 缺依赖有提示，装好后实际运行 RxLua 流并核对来源，运行无需 Python、Forge 或 Pilot，卸载后新进程无命令 |
| D02 | 在 macOS、Linux 分别用 Neovim 0.13.0 和满足最低要求的最新稳定版执行核心测试 | 同一版本只跑一次，记录各平台实际版本和结果，未跑组合标为未验证 |
| D03 | 从构建产物在独立 Lua 5.1 树安装并用 Neovim 加载 | rockspec 自动解析 rxlua，运行时模块齐全，无 mini.nvim 依赖，核对许可证、入口与帮助的实际安装位置 |

**独立核对资源**　不能只检查 Cockpit 自己的计数。对 autocmd、窗口、buffer、映射使用 Neovim API 枚举交叉验证。Timer 用测试工厂登记真实句柄和回调次数，关闭后等待事件循环完成。另用一个故意漏清理的负例确认测试会失败。

**初始性能目标，尚未实测**　在同机同配置预热 10 次后采样 100 次。报告中位数、P95、最大值及相对空白基线。目标为小样例重载 P95 ≤ 100 ms，不含 200 ms 防抖；最后一次保存到可见刷新 P95 ≤ 350 ms；未启用监听且面板关闭时无周期轮询。记录十轮打满缓冲后的 GC 堆趋势并解释持续增长。测量结果与目标分栏写，不把估算当成测试成绩。

## 10. 合并和发布检查

按 [Forge 测试指南](https://github.com/pittcat/nvim-forge/blob/main/docs/testing.md) 在生成工程执行。先提供真实的 NVIM_FORGE_LAZY_PATH 和 NVIM_FORGE_PLUG_PATH。smoke 必须单独跑，all 仅涵盖 mini.test 套件。

```bash
nvim-forge fmt --check
nvim-forge check --json
# 修改帮助后先执行 nvim-forge docs，审阅 doc/tags
nvim-forge docs --check
nvim-forge test --suite smoke --json
nvim-forge test --suite all --json --keep-artifacts
nvim-forge verify --manager all --source local --json
nvim-forge verify --manager all --source git --json
```

最后一条验证已提交的 HEAD，首次提交前记为未执行。Forge verify 与 D01 分别记录，不能用注入依赖路径的测试代替用户安装。对照 [Forge 发布指南](https://github.com/pittcat/nvim-forge/blob/main/docs/release.md) 在确认真实源码地址并替换 lux.toml 中的 OWNER、准备好版本和干净标签后，在隔离副本中执行构建及 `--verify-install`。仅收集 dist/ 产物。分别记录构建、安装验证和发布资格，跳过不算通过。

解包核对插件模块、许可证、帮助和入口，排除 fixtures、会话记录及开发配置。RxLua 由 rockspec 声明并在安装时解析，包内无需附带 rx.lua。将 unlisted_lua_module 警告作为交付缺陷处理。若 rockspec 仅安装 Lua 模块，须补齐或明确配套的 Neovim runtimepath 安装步骤，并在干净实例验证命令和帮助。开发计划不包含对外发布操作。

**交付物**　源码、锁文件、第三方声明、最小演示、自动化套件、安装与卸载说明、Pilot 联调步骤、性能原始数据、REPORT.md。报告按通过、失败、阻塞、未执行分组，保留测试命令、退出码、失败现场与已知限制。缺 Pilot 时可以完成独立插件验证，不能把联调标成通过。

## 11. 第一张开发工单

从 M0 开始。保留模板基线并记录验证结果，分开交付独立 demo_panel、Lux 依赖变更与订阅实验。样例只包含三项列表、可修改标题、一个异步回调和回车计数器。M0.5 再提交最小重载原型及故障复现和修复证据。不要在这一阶段开发数据库、复杂布局或新的 MCP Server。

**待验证事项**　M0 用实际安装结果确定两种管理器的依赖安装步骤及是否需要提供可发现的 rockspec。M0.5 验证完整模块恢复和缓存行为。M5 核验跨平台矩阵和 Pilot 联调。发布前确认仓库所有者与源码地址。上述事项不阻塞当前基线工作。
