# nvim-forge 顺序开发计划

本包包含 00 总体计划、01–08 八个顺序实施阶段，以及 EXECUTE_PROMPT.md 总控提示词。

目标是让 `nvim-forge new awesome.nvim` 生成一个可以直接交给 Codex 或 Claude Code 的插件工程。Python + uv 开发脚手架，Lux 管理 Lua 依赖。排除 mise、nvelope。

## 默认生成结果

```text
awesome.nvim/
├── AGENTS.md                         # Codex 入口
├── CLAUDE.md                         # Claude Code 入口
├── .agents/
│   ├── rules/                        # 通用规范与模板专项规则
│   └── skills/                       # nvim-mcp 分发的 Skills
├── .claude/skills/                   # 同一套上游 Skills
├── .mcp.json                         # Claude Code 项目配置
├── .codex/config.toml                # Codex 项目配置
├── lua/awesome/                      # 插件实现
├── plugin/                           # 加载入口
├── tests/                            # 原生测试与 UI 验证
├── scripts/                          # 开发和测试入口
├── doc/                              # Neovim 帮助
├── lux.toml
└── README.md                         # 独立开发、调试、发布说明
```

- 默认 new/init 需要本机可用的 nvim-mcp，自动准备两种客户端的项目配置和 Skills，保留客户端信任确认。显式 `--no-mcp` 可跳过，稍后用 init 补齐。详见 [生成契约](03-SCAFFOLD-BASIC.md)。
- Forge 自身的 Skill 仅供全局按需安装，负责选模板、创建工程和使用 CLI。项目无需它即可维护。详见 [Skill 与调试](06-AGENT-SKILL.md)。
- 最终验证包括从干净副本用 MCP 调试插件，以及移除 Forge 和 MCP 后独立完成开发和本地发布验证。

## 开始方式

1. 将整个计划目录解压到项目仓库的 plans/（或一个便于 Agent 读取的目录）。
2. 复制 EXECUTE_PROMPT.md 的全文交给能够读写仓库的 Coding Agent，告知 plans/ 路径。
3. Agent 先读 00-ROADMAP.md，再按 01 → 02 → 03 → 04 → 05 → 06 → 07 → 08 顺序执行。前一阶段不通过则不得把下一阶段标记完成。
4. 查看仓库 reports/STATUS.md、逐阶段报告和 FINAL_REPORT.md。

| 序号 | 文件 | 核心成果 |
|---|---|---|
| 00 | 00-ROADMAP.md | 范围、技术选型、验收协议 |
| 01 | 01-FOUNDATION.md | Python + uv + CLI |
| 02 | 02-TOOLCHAIN-LUX.md | 工具探测、Lux/Neovim 适配 |
| 03 | 03-SCAFFOLD-BASIC.md | 基础模板、项目规则、MCP 配置与 Skills |
| 04 | 04-DEV-TEST-WORKFLOW.md | 隔离开发、自动化测试 |
| 05 | 05-TEMPLATES.md | library/tui/agent/rpc 模板 |
| 06 | 06-AGENT-SKILL.md | 全局 Forge Skill 与项目 MCP 联调 |
| 07 | 07-PACKAGE-RELEASE.md | 跨平台、CI、打包及发布预演 |
| 08 | 08-FINAL-ACCEPTANCE.md | 全链路验收、缺陷闭环、交付 |

注意：此包是开发计划，不是已经实现的 CLI 或 Skill。项目名称暂定 nvim-forge；确切工具版本、Lux 接口、各平台可用性在开发阶段验证。正式发布和写入用户全局目录须另行授权。
