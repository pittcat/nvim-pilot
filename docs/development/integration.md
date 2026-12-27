# 模块怎样协作

Nvim Pilot 是一个项目。一次插件开发从生成工程开始，到修改在干净实例中复现结束。
Forge 负责工程文件和工程命令，Rust 负责 CLI、MCP、授权与实验生命周期，
Cockpit 负责 Neovim 内的重载和资源释放。三个模块共享一次变更、一个候选版本和一份验收结果。

## 改一处时，哪些地方跟着改

先用字段名、命令或错误码检索实际调用方。例如修改 `trigger` 前执行
`rg -n 'trigger' forge/src src lua tests forge/tests skills docs`。
沿下表从产生数据的地方查到最后使用结果的地方。把适配、示例和回归放在同一次变更中。

| 变更起点 | 谁跟着适配 | 通过条件 |
| --- | --- | --- |
| Forge 命令、参数或 `nvim-forge/v1` 结果 | 在 `forge/src/nvim_forge/workflows/` 实现一次，`cli.py` 处理输入输出。同步 `src/forge.rs`、`src/main.rs` 和 `src/server/forge.rs` 的路由、允许列表、确认摘要与错误映射 | 对照 CLI 与 MCP 生成结果。篡改确认参数、换会话或权限不足时零写入。发布和任意命令不能自动进入 MCP |
| basic 模板的 `nvim-pilot.toml`、入口或模块列表 | 同步 `forge/src/nvim_forge/templates/basic/`、`src/server/debug/sandbox.rs` 的解析、预检和传给 Lua 的配置，以及 `lua/nvim-pilot/cockpit/` 中的注册、监听和卸载 | 新模板直接启动，已有项目保留用户文件。旧配置走原默认值，不支持的值在执行前明确拒绝 |
| Cockpit 生命周期、快照、资源计数或终态 | 同步生成的 `managed.lua` 示例和 `src/server/debug/cockpit.rs` 的判定。CLI 与 MCP 共用判定逻辑 | 成功只新增一次运行，故障恢复到旧版仍判本次失败。重发同一请求不重复执行，旧帧不能满足新断言 |
| 新事件、帧引用或失败原因 | 同步 `src/trace/`、`viewer/src/`、离线构建产物、工具说明与 `skills/shared/managed-development.md` | 旧归档可读，新归档能按运行和帧定位。缺口可见，伪造引用和敏感字段被拒绝 |
| 依赖、模板资产、Skill 或版本 | 同步适用的 Cargo、uv、Lux 清单和锁文件，核对 `src/resources.rs`、`src/skills/catalog.rs`、`forge/hatch_build.py`、安装脚本和 Nix 包 | 在源码目录外使用同版资源，验证新装、升级和损坏包回退。全局 `nvim-forge` Skill 不写入生成项目 |

例如新增保存触发方式，先定义旧工程缺省行为和不支持时的错误，再适配 Rust 解析与
Lua 监听，最后让模板输出新值。用旧配置、新生成项目和非法配置分别测试。
若某个调用方无需改动，记录现有测试如何证明兼容。不要为配合新模板静默重写已生成的工程。
