# Phase 06 — 全局 nvim-forge Skill 与项目级 nvim-mcp 联调

前置为 05 PASS。03 已负责在 new/init 时交付项目配置、规则和 nvim-mcp Skills。本阶段验证客户端实际使用流程，并交付可选的全局 Forge Skill。

## 全局 Skill

1. 创建 skills/nvim-forge/SKILL.md，frontmatter 包含 name 和 description。触发场景包括选择模板、创建插件、初始化已有项目、诊断环境和使用 Forge CLI。按需加载 references/{cli,templates,project-layout,dependencies,development,testing,mcp-integration,release}.md。
2. 用一个实际案例演示 templates → new → doctor → test，说明已有项目如何先预览 init、保留用户文件和补齐 MCP。进入插件目录后优先读取项目入口和规则。插件操作交给上游 nvim-plugin-dev 等 Skills，避免复制其调试实现。
3. 提供 nvim-forge skill list/show、skill install --target-dir PATH [--dry-run]、skill uninstall --target-dir PATH。仅管理全局 nvim-forge Skill，明确区分 nvim-mcp skills 子命令。安装目标为显式指定的用户级目录或测试用临时目录，new/init 永不触发全局安装。
4. wheel 与独立 zip 包含完整 Skill 树。记录版本、管理清单和 hash。禁止路径穿越、符号链接逃逸和覆盖用户改动。安装和更新失败回滚，卸载仅移除未修改的自有文件。不得自动注册账户、启动 Agent 或修改全局 MCP 配置。

## 项目调试流程

把以下步骤落实到生成项目的 debugging.md，按实际 nvim-mcp 版本校验工具参数。项目只需自身规则和上游 Skills。

1. 检查客户端已加载项目配置、可发现相关 Skills 和 MCP 工具。区分配置存在、客户端已授权、服务已连接、工具实际调用成功。未授权时保留原生路径。
2. 调用 debug_sandbox 的 plan，使用 custom 模式，plugin_dirs 包含当前插件和所需本地依赖，默认 copy。核对入口、风险与 trust_digest。按上游要求获得信任确认后，使用匹配的摘要和 confirm_trusted 创建实验。配置或代码来源变化时重新规划。默认禁用网络。沙箱进程仍有当前用户的系统权限。
3. 后续操作绑定 experiment_id，禁止将实验代码发给工作实例。用 debug_run_tests 建立基线。mini suite 需要真实 mini.test 及可发现的测试。检查完成状态、用例数量、失败、跳过、超时和退出码。缺 runner、空集合或不完整结果均不能判为通过。
4. 用 debug_sandbox 的 run 重放命令和按键，以有界等待和屏幕或状态断言复现故障，保存失败步骤和预期、实际结果。修改源码后重建 copy 沙箱再验证，旧副本的 reload 无法同步源码。成功、失败和超时均执行 destroy 并确认清理。
5. 对已获授权的工作实例只读诊断时参照 nvim-debug，先核实目标和 PID，再查消息、命令、映射和模块来源。性能问题参照 nvim-performance。无法连接时执行 04 的原生流程并记录缺失证据。

## 验证与交付

- 校验 Skill frontmatter、引用、命令和包内容。在临时用户目录演练预览、安装、升级、冲突、回滚、卸载，检查所有生成项目均不含 Forge Skill。
- 用真实本地 MCP 客户端或测试驱动执行 tui 场景，注入按键回归、复现失败、修复、重建实验、验证状态和关闭清理。无需模型 API。验证授权缺失、runner 缺失和超时分支。
- 分别记录 Codex 与 Claude Code 的版本、项目发现、信任提示、Skills 加载和工具调用证据。仅有配置解析或协议测试时明确标为客户端未验证，不能宣称已通过客户端联调。
- 交付全局 Skill、安装器、项目调试指引、兼容矩阵、测试和 reports/06-REPORT.md。通过后进入 07。
