# Pilot、Forge 与 Cockpit 联合验收复核

2026-12-27，基线 `53ba6d3`，macOS，Neovim 0.13.0。以下本地结果含本次工作区新增的回归测试。远端记录仅对应基线提交。

**主流程已接通，尚不具备发布验收结论。** Forge 负责生成工程，Pilot 控制授权、会话和资源版本，Cockpit 在实验内重载。三个计划的 17 个单元均有实现或交付物。仍缺跨平台重复证据、部分安装渠道和固定环境的真实插件验收。

## 按计划核对

| 计划与单元 | 已有实现和本次验证 | 尚未证明 |
| --- | --- | --- |
| [工程整合](../plans/2026-12-27-0123-refactor-forge-cockpit-integration-plan.md) U1–U2 | 导入历史、来源清单、授权声明、模板基线和迁移保护均在仓库中。Forge 可独立运行 | 本轮未从两个原始提交完整还原并逐文件比对 |
| U3–U4 | 原生 Lua 五个入口、CLI 透传与错误处理通过 | 最低版本 0.11.3 和 stable 的核心回归、低版本受管拒绝未重跑 |
| U5 | 资源包校验、回退、仓库外副本调用 Forge、Cargo 离线安装通过 | 本机缺 Nix，未验证 Nix 产物和实际发布包全新安装 |
| [Agent 开发](../plans/2026-12-27-0123-feat-agent-plugin-development-plan.md) U1–U3 | basic 受管模板、MCP 计划确认、防越界、受限工具组和实验生命周期通过 | 长临时路径下发生一次启动超时，见下文 |
| U4–U5 | CLI/MCP 判定对照、批量修改、旧版恢复、错误帧拒绝、Trace 关联和离线校验通过 | 未运行浏览器交互验收。冻结到导出再到 Viewer 仍需同一份真实记录贯穿 |
| U6 | 隔离安装和升级、生成成功、写入拒绝有覆盖 | 旧服务能力不足、恢复和拒绝尚未全部通过升级后的 Skill 在同一安装中复验 |
| [可靠性](../plans/2026-12-27-0123-test-cockpit-integration-reliability-plan.md) U1–U3 | 有[基线](cockpit-baseline.md)，CP01–CP23 本机各执行一次，包括 CP05 的 1000 轮 | 不能据此推断 Linux/macOS 重复矩阵通过。CP13 丢响应重放未完整覆盖等待超时和淘汰后的真实请求 |
| U4 | 五模板按自身能力测试，新增同一生成项目跨组件回归。CP24 的 picker-demo 副本通过一次 | 未取得固定环境授权样本的三次独立记录。联合检查选取 Forge 的模板和端到端测试 |
| U5 | [已有脚本基准](pilot-development-benchmark.md)每任务每模式 10 次，未观察到总耗时下降 | 报告对应旧提交 `6f5e4c0`，没有固定模型或 token 成本数据 |
| U6 | 聚合器 8 项自测和工作流静态检查通过 | 当前 SHA 无成功的联合 CI 和 Nightly，不能放行 |

## 同一项目的回归

从根目录执行以下测试。

```bash
cargo test --locked --test cockpit_iteration forge_generated_target_matches_clean_neovim_after_managed_edit -- --test-threads=1
```

候选 Pilot 调用 Forge 生成 `basic --managed`，随后直接读取生成的
`nvim-pilot.toml`，以 link 和持久 UI 打开项目。先写入语法错误，确认
`precheck_failed`，再修复并将标题改为 `JointV2`。确认只增加一次运行、
旧代资源不再活跃、销毁返回进程与目录清理成功，并独立核对 PID。
最后在干净 Neovim 中直接加载同一模块，比对完整业务快照。
这个用例覆盖源码树中的生成和重载。原生构建安装由 Forge 测试覆盖，
浮窗与按键由 CP10 等专门用例覆盖。

一次手工实验把 `TMPDIR` 指向 macOS 默认临时目录下再嵌套的临时目录及
`tmp/`，60 秒内未收到 Neovim 监听响应。短路径手测和默认临时目录下的
自动回归通过。尚未确定根因。复查时固定同一工程和资源版本，只改变
`TMPDIR` 长度，记录监听路径长度、启动日志和失败后的清理结果。

## 优先补齐的证据

1. [基线 CI](https://github.com/pittcat/nvim-pilot/actions/runs/52049761715)
   的 pre-commit 在空白、文件结尾及 Clippy 等检查上失败，后续
   Cockpit、兼容性和打包作业跳过。后续工作区已将 PR、Nightly 和发布验收接入同一条
   `bash scripts/test-plugin-development.sh`，准备 uv、Lux 和指定版本的 Neovim。
   仍需恢复 CI 并在远端核实新流程。
2. `tests/accept_cockpit.py` 按变体建样本，但执行只传 CP 前缀。
   多个标签可能重复同一个组合测试。清理字段直接取测试通过状态，
   版本来自命令行。应从具体变体采集进程、目录、实际版本及首个差异，
   缺证据时阻止通过。CP24 授权变量目前没有由执行器核验。
3. 在同一候选提交完成两平台 Nightly、授权 CP24、五模板安装分项和对照报告。
   发布流程应检查实际分项和提交，拒绝必测项被 pytest 跳过或旧报告沿用。
   原始要求见[发布指南](../release.md)。

## 本地验证范围

后续将联调收进 `bash scripts/test-plugin-development.sh`。本机执行通过，
包括 Forge 必测 11 项且零跳过、原生 Lua all 和 smoke、Rust 24 项和 Viewer 52 项。
这些用例与下方分项重叠，不重复累计。远端工作流的实际执行结果仍待验证。

- Rust 12 个集成测试目标共 84 个不同用例通过，重复运行不累加。
  包括 `forge_cli`、`forge_mcp`、`resources_cli`、`sandbox_lifecycle`、
  `cockpit_iteration`、`cockpit_e2e`、`cockpit_faults`、`cockpit_stress`、
  `cockpit_real_plugin`、`debug_trace_record`、`skills_cli`、`skills_install`。
- Cockpit 原生 unit、integration、ui、all、smoke 通过，all 为 78 例。
  `python3 tests/accept_trace_viewer.py --all` 通过 52 项。
- Forge 锁文件、Ruff、格式和类型检查通过。`uv run pytest -q` 通过 466 项，
  跳过 2 项仅适用于 Linux x86_64 的 Lux 引导安装测试。
- Cargo 技能包离线检查、安装迁移、发布静态检查及工作流检查通过。
  在隔离仓库中分别引入入口漂移、嵌套入口和缺失规则文件，三次均被拒绝。
- 本次只改仓库规则、文档及回归测试，未更改产品接口、模板或分发的 Skill。
  后续工作按需查阅[联动适配](../development/integration.md)、[联合使用](../development/managed.md)和[联合验收](../development/acceptance.md)。
