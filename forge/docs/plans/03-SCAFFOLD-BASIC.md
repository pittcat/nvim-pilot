# Phase 03 — 可运行 Basic 模板与项目生成器

前置：02 PASS。目标：一条命令创建真实可加载、可测试的 Neovim 插件。

## CLI 契约
- nvim-forge new NAME [--template basic] [--path DIR] [--no-mcp] [--dry-run] [--json]
- nvim-forge init [--path DIR] [--no-mcp] [--dry-run] [--json]：现有插件补齐缺失的工程文件，不覆盖已有业务。
- nvim-forge templates [--json]：列出可用模板、描述及能力要求。

## 任务
1. 实现模板 manifest：schema_version、template ID、最小 nvim 版本、工具和依赖要求、入口 module、生成文件清单。模板随 Python 包分发，通过 importlib.resources 读取；Jinja2 StrictUndefined；生成文本 UTF-8、固定换行。
2. 名称规则：Git/repo 名、Lua module namespace、命令名称、rock package 名分别规范化；允许合理的 .nvim 后缀，拒绝路径穿越及冲突；生成前预览映射；模板路径和值不可逃逸目标目录。
3. new 在临时目录完成渲染、语法/清单检查，再安全落地；目标已存在默认拒绝，失败不留下半生成项目。init 采用计划/写入清单；冲突输出明确，不强制覆盖，保留现有文件；重复 init 幂等。dry-run 不写磁盘。
4. basic 文件：lux.toml（Lua 5.1 兼容约束；实际 Lux 字段由 02 验证）、lua/<ns>/{init,config,health}.lua、plugin/<ns>.lua、tests/minimal_init.lua、tests/smoke.lua、scripts/dev.lua、README.md、下述 Agent 文件、doc、.luarc.json、StyLua/Selene 配置、适当 .gitignore；初始模板不默认引入非必要 Lua 运行依赖。生成文件不要硬编码用户 home。
5. 实现最小可用功能：setup 配置合并、一个用户命令、状态读取、checkhealth；plugin 入口轻量，命令触发时 require；重复 setup 幂等，非法参数有清晰报错。
6. 设计运行时交付：纯 Git 插件通过 runtimepath 可加载，LuaRocks 依赖通过准确 rockspec 和明确的消费者安装流程解决。无额外依赖的 basic 在原生 pack 下可用。不要让用户必须运行 lx shell 才能启动其已安装的 basic 插件。模板开发依赖与运行依赖隔离；不把 Python/uv 安装到插件消费者机器上。

## 所有模板的项目级 Agent 文件

```text
<project>/
  AGENTS.md
  CLAUDE.md
  .agents/
    rules/{architecture,lua-style,neovim-api,dependencies,testing,debugging}.md
    skills/<nvim-mcp skill>/SKILL.md
  .claude/skills/<nvim-mcp skill>/SKILL.md
  .mcp.json
  .codex/config.toml
```

- 两个入口从同一份模板数据渲染，明确项目目标、模块位置、任务对应规则、原生命令和完成标准。直接链接仓库内规则，不能假定客户端自动发现规则或已安装全局 Skill。绝不生成项目级 nvim-forge Skill。
- 规则写清实际 namespace、配置校验、轻量入口、LuaJIT 兼容、异步与资源清理、Lux 依赖交付、测试断言、调试与回归步骤。basic 给出新增命令的示例，从改哪个模块到如何验证。03 至少提供可运行的 smoke，04 补齐开发测试命令，07 补齐发布说明。
- 默认 new/init 在写入前核实 nvim-mcp 能力。按 02 验证的格式为 Claude Code 和 Codex 注册同一个本地 stdio 服务，命令用 PATH 中的 nvim-mcp，参数与命令分开。禁止写入个人路径、凭证、自动信任或默认操作用户实例的配置。
- 在临时生成目录分别执行 `nvim-mcp skills install --dir .agents/skills` 和 `nvim-mcp skills install --dir .claude/skills`，复用上游完整分发内容及 references。核对 list、两份文件清单与内容，不维护 Skills 副本。把配置、规则和 Skills 一起纳入生成清单和版本控制，确保 clone 可用。
- 缺少或不兼容的 nvim-mcp 时默认预检失败，给出安装、重试及 `--no-mcp` 选项。显式跳过时保留入口、规则和原生流程，省略 MCP 配置与项目 Skills，说明以后用默认 init 补齐。禁止自动联网安装程序或写入全局目录。
- init 保留已有规则、第三方 Skills 和其他 MCP 服务。仅在可安全保留原内容时追加缺失配置，遇到同名不同内容或无法解析则列出冲突并停止写入。禁止 --force。中途失败回滚本次改动。dry-run 只预览动作与冲突，不运行实际安装。结果分别报告文件状态与尚待客户端确认的信任、连接状态。

## 验证
- 对默认生成、显式跳过再补齐、已有配置合并、同名冲突、第二个目录安装失败分别验证。检查两个入口指向同一套有效规则，两个客户端配置可解析，项目无 Forge Skill，用户全局目录不变。
- 对 basic 生成多组名称、路径、README/manifest，确认模板变量无残留，所有 Lua 代码通过真实 Neovim 加载。
- nvim --headless -u NONE（或本地确认的等效启动方式）将生成目录加入 runtimepath，显式加载 plugin；验证命令、setup、状态、错误和清理。
- 在项目之外的 cwd 运行，避免只靠 cwd 把 Lua 加入搜索路径；测试无用户配置；测试真实 lx sync。
- new 重复同名拒绝；init 保留既有 init.lua，重复执行无额外 diff；dry-run 无目录副作用；恶意路径拒绝；模板安装于 wheel 后仍能生成（07 复验）。

## 交付
模板 manifest、生成器、basic 项目、真实 smoke、tests、使用说明、reports/03-REPORT.md。通过后进入 04。
