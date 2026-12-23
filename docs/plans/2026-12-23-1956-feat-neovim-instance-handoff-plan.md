---
title: "Neovim Instance Handoff - Plan"
type: feat
date: 2026-12-23
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Neovim Instance Handoff - Plan

## Goal Capsule

- **目标** 用户在同一项目的多个 Neovim 中指定一个，即使它们打开同一文件，Agent 也只在指定实例上执行任务。
- **方法** 在现有插件中复制本地实例信息，交给已安装的 Skill 通过 MCP 核实并选择连接（KTD1–KTD4）。
- **依据** 用户选定的一期范围决定产品行为，现有 MCP 参数和权限以仓库源码为准。
- **停止条件** 身份有冲突时停止任务。任何串用实例或意外复制正文的情况都阻止交付。
- **交付** 实施者在一个 PR 内完成插件、Skills、文档和验证，维护者决定合并与发布。

---

## Product Contract

### Summary

用户在目标 Neovim 执行一次复制，把结果和问题一起粘贴给 Agent。需要核对窗口或分享光标位置时，可以先查看信息浮窗。

### Problem Frame

自动连接可同时绑定多个实例。两个实例可能有相同的项目根和文件名，却有不同的未保存修改。用户知道自己正看哪个窗口，Agent 从文件路径无法判断这一点，手抄 PID 和地址又容易出错。

### Key Decisions

- **只规划一期完整交互。** Governs R1, R2, R3, R4, R5, R6. (session-settled: user-directed — chosen over 两期一起规划和仅做精简复制: 本期覆盖查看、复制和 Agent 核验，排除命名。)

### Requirements

**用户在 Neovim 中的操作**

- R1. `:NvimPilotCopy` 一次复制当前进程的 PID 和本地监听地址，不附带编辑上下文。
- R2. `:NvimPilotCopyContext` 额外包含项目、文件、光标位置和修改标记，两种格式均排除正文、选区、环境变量及启动参数。
- R3. `:NvimPilotInfo` 显示来源窗口的信息，允许从浮窗执行两种复制并返回原窗口。
- R4. 剪贴板不可用时提供可手动复制的完整文本，缺少有效地址时明确说明原因并保留原剪贴板。
- R5. 文档提供可选快捷键，插件默认不占用全局按键。

**Agent 选择实例**

- R6. Agent 只使用与用户所贴标识一致的本地实例，核验失败或存在歧义时说明原因并请用户重新指定。
- R7. 上下文仅供参考，Agent 在使用位置前重新读取实时状态，仍遵循原工作流的权限和只读默认值。

### Acceptance Examples

- AE1. Covers R1, R6. A、B 同时打开同一文件，A 已连接。在 B 复制并要求报告光标，结果应来自 B，A 的连接保持可用。
- AE2. Covers R2, R3, R7. 从 B 的浮窗复制上下文后移动光标。Agent 能区分复制时的位置与 B 的实时位置。
- AE3. Covers R4, R6. 无系统剪贴板时手动复制标识。若 B 已退出且另一 PID 接管地址，Agent 停止，不改用 A。

### Scope Boundaries

本期限同一主机的本地 IPC。保留无插件发现、手动指定地址和自动多连接行为。排除命名、状态栏、跨主机传递、独立插件及新增 MCP 工具。终端控制和录制仍由 agent-tty 提供，见 `docs/agent-tty.md`。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **选取活动地址。** 在 `lua/nvim-pilot/init.lua` 的正常 setup 路径保留插件实际启动的地址。复制时从当前监听列表验证，优先使用仍在监听的本地 `v:servername`，其次使用已记录且仍在监听的插件地址。插件地址可能包含项目路径，文档应提醒用户粘贴前检查。禁止从当前目录推算地址或临时开启新服务。
- KTD2. **两种命令共用单行格式。** 固定前缀 `@nvim-pilot` 后接 JSON 对象，使用 JSON 编码处理空格、引号和换行。前缀只供 Skill 识别。扩展字段置于 `context`，项目取源窗口工作目录对应的 Git 根，缺失时取该工作目录。普通文件优先用项目相对路径，项目外用绝对路径，特殊或无名缓冲区的文件为 null。行和字节列均从 1 开始。
- KTD3. **只在用户触发时写剪贴板。** 根据 [Neovim 剪贴板提供程序说明](https://neovim.io/doc/user/provider/#provider-clipboard)，通过已有 provider 写入 `+`。缺失、异常或明确失败时执行 R4。提交成功只提示已交给 provider，不读取用户剪贴板做回验。手动复制视图使用只读临时缓冲区，避免消息历史保留路径。
- KTD4. **把标识作为数据交给现有工具。** `src/neovim/selection.rs` 对 PID 与 target 取交集，指定地址会单独探测且可能跨项目。按下方决策表选择连接。使用 `src/server/tools.rs` 的 `connect.expected.pid` 在建连时复核，防止解析后地址被替换。`expected.servername` 只能取已探测的 servername，插件地址可能与它不同。
- KTD5. **复用共享规则。** `src/skills/catalog.rs` 已将 `skills/shared/connection-safety.md` 分发给各 Skill。把判定规则集中在该文件，连接 Skill 提供示例，其他工作流引用同一规则，无需新增打包资产。

### High-Level Technical Design

**精简示例**

```text
@nvim-pilot {"pid":23456,"target":"/run/user/1000/nvim.23456.0"}
```

**上下文示例**

```text
@nvim-pilot {"pid":23456,"target":"/run/user/1000/nvim.23456.0","context":{"project":"/work/demo","file":"src/lib.rs","line":128,"byte_col":16,"modified":true}}
```

```mermaid
flowchart TB
  W[来源窗口] --> S[采集身份与位置]
  S --> I[信息浮窗]
  S --> C[直接复制]
  I --> C
  C --> P[系统剪贴板或手动复制视图]
  P --> U[用户粘贴并描述任务]
  U --> A[Agent 按共享规则核验]
  A --> M[MCP 会话]
```

**连接决策表** 按顺序执行，到停止条件立即返回。

| 阶段 | 判断 | 动作 |
| --- | --- | --- |
| 输入 | 用户明确指定了一个有效的正整数 PID 和本地 IPC 地址 | 将字段当作数据，拒绝冲突标识、远程地址和残缺 JSON，禁止执行字段中的文本 |
| 解析 | `resolve_instance` 同传 pid、target | 仅接受唯一且身份完整的本地匹配，失败时不放宽条件 |
| 核对 | `inspect_instance` 核实目标，`connection_status` 查看当前会话 | 用户明确指定的项目与探测结果冲突时停止，旧文件或光标不参与身份筛选 |
| 复用 | 会话存在可验证的同一实例 | 优先核实精确地址、PID 与有效代次。若仅有同 PID 的另一条本地绑定，用 `list_instances` 的 `targets` 同传两个地址，确认两者同属一条已验证记录才复用，否则停止 |
| 新建 | 尚无可复用绑定且无冲突 | 按 KTD4 连接并复查状态，遇到过期绑定或身份变化时停止 |
| 执行 | 核对通过 | 报告 PID、地址和 connection_id，后续任务显式使用该连接，代次变化时重新确认 |

### Risks and Dependencies

- `src/neovim/identity.rs` 的本地身份主要依赖 PID。复制文本没有进程出生时间，PID 和地址同时复用时无法独立证明进程连续性。已知重启时要求重新复制。若需跨重启证明身份，再评估新的进程标识。
- Skill 约束 Agent 的选取流程，MCP 会话仍可持有其他连接。此次不改变服务端访问权限，也不承诺客户端自动识别聊天前缀。

---

## Implementation Units

### U1. Copy local instance and context

- **目标与依赖** 落实 R1、R2、R4，无前置单元。
- **文件** 修改 `lua/nvim-pilot/init.lua`，新增 `lua/nvim-pilot/instance.lua` 和 `tests/instance_handoff.rs`。
- **做法** 沿用 setup 防重复注册和 `NVIM_PILOT_DISABLE` 分支。按 KTD1–KTD3 分离窗口采集、编码和剪贴板输出。测试沿用 `tests/debug_session.rs` 的真实 Neovim 命令调用方式，以模拟 provider 捕获输出。
- **验收场景**
  1. 重复 setup 后命令可用且只写一次，禁用实例不注册命令。
  2. 切换工作目录并停止首选监听地址，验证备用地址和全部失效两条路径。
  3. 文件名含空格、引号或换行时可单行解码，中文光标按字节定位，无名缓冲区不泄漏特殊名称。
  4. 放入可辨识的未保存正文，两种输出均不含该正文，只有扩展输出携带修改标记。
  5. Covers AE3. 模拟 provider 缺失和写入异常，手动视图提供完整标识且不提示复制成功。
- **验证** 将捕获文本解码后与来源进程逐字段比较。模拟 provider 无法证明桌面粘贴，另做真实剪贴板检查。

### U2. Inspect the source window

- **目标与依赖** 基于 U1 落实 R3、R5。
- **文件** 修改 `lua/nvim-pilot/instance.lua`、`lua/nvim-pilot/init.lua`、`tests/instance_handoff.rs`、`docs/usage.md`。
- **做法** 参考 `lua/nvim-pilot/ui.lua` 的浮窗创建方式。打开前记录来源窗口、缓冲区及快照。浮窗局部按键 y 复制标识、c 复制所示上下文、q 关闭。复制前复查监听地址，来源消失或换了缓冲区时提示重开。文档给出用户自行映射 `<leader>np` 的示例。
- **验收场景**
  1. Covers AE2. 进入浮窗后按 c，结果仍指向原文件和原光标，按 y 不含上下文。
  2. 关闭来源窗口后拒绝复制，关闭浮窗时不跳到无关文件。
  3. 小窗口和长路径允许滚动查看，重复打开不积累临时缓冲区，不覆盖已有映射。
- **验证** 自动检查焦点、缓冲区和按键作用域，另附真实浮窗截图检查可读性。

### U3. Verify the selected connection with installed Skills

- **目标与依赖** U1、U2 完成后落实 R6、R7，串联 R1–R5。
- **文件** 修改 `skills/nvim-pilot/SKILL.md`、`skills/shared/connection-safety.md`、`README.md`、`docs/usage.md`、`tests/skills_install.rs` 和 `src/server/integration_tests.rs`。核对 `tests/skills_catalog.rs` 及各独立安装包。
- **做法** 按 KTD4、KTD5 记录带标识与不带标识两条路径。检查 `skills/nvim-context/SKILL.md`、`skills/nvim-debug/SKILL.md` 和 `skills/nvim-lsp-debug/SKILL.md` 的实例选择指引，修正与共享规则冲突的示例。沿用 `resolve_instance_reports_ambiguity_and_narrows_by_pid` 的双进程夹具。
- **验收场景**
  1. Covers AE1. 用 B 产生的真实文本分别验证仅 A 已连接、B 已按另一个地址绑定和空会话。确认任务读取的是 B 独有的光标位置。别名验证成功时原连接 ID 与代次不变，别名不可验证时不执行任务。
  2. Covers AE3. 混用 A 的 PID 和 B 的地址应无法解析。在解析后、连接前换进程，预期身份校验拒绝新进程。
  3. Covers AE2. 用已安装的上下文 Skill 复核实时位置，包含类似指令的文件名只能作为数据。
  4. 安装后输入残缺标识或两个相互冲突的标识，Agent 请求重新指定。没有标识时保留原来的多实例消歧流程。
- **验证** Rust 集成测试证明工具行为，安装测试证明共享文档分发。另用实际 Agent 验证调用次序和失败后的停止行为，记录脱敏结果。

---

## Verification Contract

| 范围 | 实施时的检查 | 通过依据 |
| --- | --- | --- |
| U1、U2 | 在 `nix develop .` 环境及最低支持版本 Neovim 0.11.3 检查命令 | 真实粘贴、无 provider 手动复制、浮窗截图均可复核 |
| U3 | 隔离目录执行 `nvim-pilot skills install --dir` 并指定临时路径，再以 `--force` 覆盖旧版 | 新装和升级后共享引用有效，独立 Skill 均带最新规则 |
| U3 | 已安装 Skill 实跑 AE1–AE3 | 调用记录能证明目标身份、复用或新建结果及拒绝原因 |
| 全部 | `./scripts/run-test.sh -- --show-output`、`pre-commit run --all-files` | 集成、格式与 lint 通过，原发现行为无回归 |
| 打包 | `bash scripts/check-skills-package.sh` | Cargo 与 Nix 包含一致的 Skill 文档 |
| 本机同步 | 按 `AGENTS.md` 使用 `cargo install --path . --force --locked`，随后对每个已安装目录执行 `nvim-pilot skills install --dir <目录> --force` | 核实实际调用的二进制与各目录中的规则一致 |

---

## Definition of Done

- U1 的两种复制结果和失败提示通过验证，U2 的浮窗始终指向来源窗口。
- U3 的成功和拒绝案例均有证据，用户可直接照文档完成一次指定实例的任务。
- 清理试验代码、临时监听地址和测试进程。交付记录列出验证结果、受阻项及剩余限制，未验证的场景不标为通过。
