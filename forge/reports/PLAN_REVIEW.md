# nvim-forge 阶段 01–08 执行审查报告

审查日期为 2026-12-17，代码基线为 `0ee0247`。审查覆盖从首个提交 `1c79e17` 到该基线的 13 个提交、[开发计划](../docs/plans/00-ROADMAP.md)、测试、CI 配置及交付证据。文中行号均指该基线。

**结论为不通过。** 主要功能已交付，Linux 本机全量回归通过，但独立复现发现用户文件可能被删除、项目外文件可能被修改、四种模板无法补装 MCP，以及开发和测试命令误报成功。建议暂缓发布，修复后重新验收。

按项目负责人最新要求，**CI 只验收 Linux**。Windows 不在支持评审范围内，macOS 不作为 CI 门禁。历史计划和报告保留原始范围。本报告未修改工作流，也未触发远程 CI。没有将未实际发布、未 push 或未开发 Native 模板计为缺陷。

| 优先级 | 不通过 | 需确认 | 合计 |
|---|---:|---:|---:|
| P0 阻塞 | 6 | 0 | 6 |
| P1 重要 | 6 | 2 | 8 |
| P2 优化 | 2 | 0 | 2 |

计数按下文编号去重。帮助主题的 Ex 命令参数风险单独列为 P1-08，尚未验证能否触发额外命令。

## 1. 七项审查结论

| 维度 | 结论 | 主要依据 |
|---|---|---|
| 任务完成度 | 不通过 P0 | 四个专项模板无法完成承诺的 MCP 补装流程，见 P0-01。未发现明显超出 MVP 的实现。 |
| 回归风险 | 不通过 P0 | 公共命令 `init` 和 `build --force` 可能破坏已有文件，见 P0-02、P0-05。仓库从初始版本开始开发，缺少更早发布版供接口兼容性比较。 |
| Bug 隐患 | 不通过 P0 | 启动错误、全部跳过、空值和异常报告处理有缺口，见 P0-06、P1-01。 |
| 代码质量 | 不通过 P2 | 项目根目录解析重复，构建模块承担多种职责，见 P2-01、P2-02。 |
| 测试覆盖 | 不通过 P1 | 缺少关键失败路径，Linux 版本矩阵待验证，见 P1-05、P1-06。 |
| 文档同步 | 不通过 P1 | 补装说明与实测不符，验收摘要超出证据范围，见 P0-01、P1-07。 |
| 安全合规 | 不通过 P0 | 存在符号链接越界写入和临时文件覆盖风险，见 P0-03、P0-04。Ex 参数风险见 P1-08。 |

## 2. 分阶段核对

| 阶段 | 结论 | 依据 |
|---|---|---|
| 01 工程基础 | 通过 | 包结构、CLI 基础契约、锁文件和静态检查已落地。 |
| 02 工具链 | 通过 | Linux 已有工具下适配器、环境诊断及真实依赖测试通过。版本矩阵单列在 07。 |
| 03 项目初始化 | 不通过 P0 | P0-01、P0-02、P0-04 |
| 04 开发与测试 | 不通过 P0 | P0-03、P0-06、P1-01、P1-08 |
| 05 专项模板 | 不通过 P0 | P0-01、P1-02 |
| 06 全局 Skill | 不通过 P0 | P0-04。客户端内工具调用和 Skill 自动加载仍按原报告标为未验证，协议测试仅证明协议层可用。 |
| 07 构建与发布准备 | 不通过 P0 | P0-05、P1-03、P1-04。Linux CI 证据见 P1-05。 |
| 08 最终验收 | 不通过 P0 | 仍有未关闭的 P0/P1，未满足[最终验收条件第 35 行](../docs/plans/08-FINAL-ACCEPTANCE.md#L35)。 |

## 3. P0 阻塞项

### P0-01 · 不通过 · 四个专项模板无法补装 MCP

位置见 [scaffold.py 第 373–378 行](../src/nvim_forge/workflows/scaffold.py#L373-L378)、[第 407–420 行](../src/nvim_forge/workflows/scaffold.py#L407-L420)及 [README 第 44–49 行](../README.md#L44-L49)。

在临时目录分别执行 `nvim-forge new NAME --template TEMPLATE --no-mcp`，进入项目执行 `nvim-forge init`。五次生成均成功。`init` 固定加载 basic，导致其他模板自己的工程文件被判为冲突。

| 模板 | init 退出码 | 冲突数 |
|---|---:|---:|
| basic | 0 | 0 |
| library | 1 | 10 |
| tui | 1 | 12 |
| agent | 1 | 12 |
| rpc | 1 | 11 |

**修复与验收**　保留生成时的模板标识和命名信息，为旧项目提供安全识别或显式选择方式。五个模板分别执行两次 init，首次只补齐缺失文件，第二次无差异，业务文件哈希不变。

### P0-02 · 不通过 · init 在并发冲突时误删用户文件

位置见 [scaffold.py 第 305–313 行](../src/nvim_forge/workflows/scaffold.py#L305-L313)及[第 335–354 行](../src/nvim_forge/workflows/scaffold.py#L335-L354)。

在事务写入前放置同名文件，模拟预检后另一进程抢先创建。独占打开抛出 `FileExistsError` 后，异常分支仍调用 `unlink`。直接调用事务方法确认原文件消失。Skill 回滚还会删除快照后出现的所有新文件，存在类似风险。

**修复与验收**　独占创建成功后才登记文件归属。回滚只处理本事务创建且未被其他进程替换的文件。覆盖并发创建、修改及安装回滚期间新增第三方文件的情况。

### P0-03 · 不通过 · fmt 和 docs 可写入项目外目录

位置见 [checks.py 第 47–56 行](../src/nvim_forge/workflows/checks.py#L47-L56)、[第 366–383 行](../src/nvim_forge/workflows/checks.py#L366-L383)、[第 417–419 行](../src/nvim_forge/workflows/checks.py#L417-L419)及[第 508–513 行](../src/nvim_forge/workflows/checks.py#L508-L513)。

临时项目的 `lua/` 和 `doc/` 分别链接到项目外测试目录。真实 StyLua 修改了外部 Lua 文件，真实 Neovim 在外部创建了 tags，两个命令均返回 0。仅检查末端文件无法阻止父目录链接逃逸。

**修复与验收**　调用外部工具前校验每级路径及解析后的归属。隔离生成 tags 后再安全写回。对外链目录、悬空链接、多级链接及已有 tags 链接返回非零，断言外部文件树完全不变。

### P0-04 · 不通过 · 临时文件写入未防范链接覆盖

位置见 [skill_bundle.py 第 176–199 行](../src/nvim_forge/skill_bundle.py#L176-L199)、[第 384–387 行](../src/nvim_forge/skill_bundle.py#L384-L387)、[scaffold.py 第 315–324 行](../src/nvim_forge/workflows/scaffold.py#L315-L324)及 [build.py 第 826–828 行](../src/nvim_forge/workflows/build.py#L826-L828)。

静态审查发现多处用目标名及进程号拼出临时路径，再以普通写入模式打开。已有同名链接会被跟随。Skill ZIP 导出在替换前还会删除旧目标，替换失败时可能丢失旧 ZIP。

**修复与验收**　使用同目录随机、独占创建的临时文件，通过已打开的文件描述符写入。覆盖已获授权时直接原子替换，禁止覆盖时保留独占创建语义。测试冲突、替换失败、旧目标保留和临时文件清理。

### P0-05 · 不通过 · 强制构建失败会丢失旧产物

位置见 [build.py 第 766–781 行](../src/nvim_forge/workflows/build.py#L766-L781)及[第 820–834 行](../src/nvim_forge/workflows/build.py#L820-L834)。

在临时 dist 中放入旧 rockspec，启用强制覆盖并向第二次产物替换注入 I/O 异常。实测旧 rockspec 消失，且留下未清理的临时文件。当前回滚只删除已写入内容，没有恢复旧版本。

**修复与验收**　先生成并校验整套新产物，备份将被替换的文件，最后提交 manifest。对每一步替换注入异常，确认旧文件、旧 manifest 的哈希和文件清单全部恢复。

### P0-06 · 不通过 · 开发启动失败和测试全跳过均被判为成功

位置见 [dev.py 第 63–74 行](../src/nvim_forge/workflows/dev.py#L63-L74)、[test_runner.py 第 223–238 行](../src/nvim_forge/workflows/test_runner.py#L223-L238)及 [scripts_test.lua.j2 第 176–179 行](../src/nvim_forge/templates/_shared/files/scripts_test.lua.j2#L176-L179)。

- 在临时项目的 `tests/minimal_init.lua` 中主动抛错，实际执行 `dev --headless` 仍得到退出码 0 和 `dev: ready`。就绪标记没有验证初始化结果。
- 使用测试替身返回仅含一个 skipped case 的报告，Python 工作流返回 0 和 `passed`。Lua 入口也只检查失败数和总数。

**修复与验收**　初始化异常必须终止启动并保留错误原因。Lua 和 Python 两层均要求至少一个有效通过用例才能判为通过。覆盖全跳过、部分跳过、空集合与启动失败，验证退出码、JSON 状态和资源清理。

## 4. P1 重要项

| 编号及结论 | 位置与发现 | 修改建议及验收 |
|---|---|---|
| P1-01 不通过 | [test_runner.py 第 52–82 行](../src/nvim_forge/workflows/test_runner.py#L52-L82)、[第 255–263 行](../src/nvim_forge/workflows/test_runner.py#L255-L263)。替身报告中 `fails: null` 触发 TypeError，`fails: [""]` 触发 IndexError。 | 校验字段类型、空字符串及 counts、suite、exit_code 的一致性。异常报告应返回结构化错误和退出码 4。 |
| P1-02 不通过 | [tui/manifest.json 第 5 行](../src/nvim_forge/templates/tui/manifest.json#L5)、[neovim.py 第 15 行](../src/nvim_forge/adapters/neovim.py#L15)、[scaffold.py 第 133–140 行](../src/nvim_forge/workflows/scaffold.py#L133-L140)。TUI 声明最低 0.12.0，生成预检仅使用通用 0.10.0 门槛。 | 预检使用所选模板的最低版本，并覆盖低于、等于、高于最低版本的场景。 |
| P1-03 不通过 | [build.py 第 447–458 行](../src/nvim_forge/workflows/build.py#L447-L458)、[git.py 第 87–96 行](../src/nvim_forge/adapters/git.py#L87-L96)。只验证标签存在，干净工作树的 HEAD 仍可能领先于标签，造成源码包和 rockspec 指向不同代码。 | 校验标签对应的提交与打包源码一致，记录提交 SHA。加入标签落后于 HEAD 的测试。 |
| P1-04 不通过 | [publish.py 第 197–220 行](../src/nvim_forge/workflows/publish.py#L197-L220)、[build.py 第 453–465 行](../src/nvim_forge/workflows/build.py#L453-L465)。无产物时预演先构建后打标签，但构建要求已有标签。预演固定使用 v 前缀。 | 统一标签解析。先检查或规划创建标签，再构建、验证和发布。已有无前缀标签时复用原标签。 |
| P1-05 需确认 | [ci.yml 第 151–165 行](../.github/workflows/ci.yml#L151-L165)、[第 206–221 行](../.github/workflows/ci.yml#L206-L221)、[最终报告第 90 行](FINAL_REPORT.md#L90)。本地开发版通过，缺少 Linux 上 0.10.4、0.12.7、0.13.0 三个固定版本的实际 CI 结果。 | 仅收集 Linux 最低版本、TUI 和完整套件结果，保留版本和 JUnit 证据。必需用例跳过时门禁不得通过。工作流后续可同步精简[第 53 行](../.github/workflows/ci.yml#L53)和[第 166–175 行](../.github/workflows/ci.yml#L166-L175)的非 Linux 任务。 |
| P1-06 不通过 | [test_templates_real.py 第 677–684 行](../tests/integration/test_templates_real.py#L677-L684)、[test_scaffold_basic.py 第 293–337 行](../tests/integration/test_scaffold_basic.py#L293-L337)、[conftest.py 第 20–39 行](../tests/conftest.py#L20-L39)、[第 65–80 行](../tests/conftest.py#L65-L80)。仅 basic 覆盖补装。自动 fixture 复用固定临时镜像，冷缓存可能联网，并发进程可能相互影响。 | 为 P0 复现逐项增加回归测试，按需启用真实依赖 fixture。隔离镜像或加锁，验证冷缓存、无网络单元测试和并发运行。 |
| P1-07 不通过 | [STATUS 第 11–16 行](STATUS.md#L11-L16)、[最终报告第 8 行](FINAL_REPORT.md#L8)、[第 108 行](FINAL_REPORT.md#L108)、[场景 11 证据第 1–11 行](acceptance/11-project-agent.json#L1-L11)。证据没有逐模板记录补装结果，独立复现也与全部完成的摘要冲突。 | 保留历史运行结果，另记当前门禁未通过。修复后按模板记录退出码、文件哈希和重复 init 差异，再更新验收摘要。 |
| P1-08 需确认 | [checks.py 第 532–538 行](../src/nvim_forge/workflows/checks.py#L532-L538)。文档文件名拼入 Ex 命令，JSON 编码只处理 Lua 字符串边界。本次未验证能否触发额外命令。 | 限制帮助主题字符或使用结构化命令接口。用含空格、引号、分隔符的无害文件名验证参数边界及无额外副作用。 |

## 5. P2 可选优化

| 编号及结论 | 位置与发现 | 修改建议 |
|---|---|---|
| P2-01 不通过 | [dev.py 第 19 行](../src/nvim_forge/workflows/dev.py#L19)、[checks.py 第 30 行](../src/nvim_forge/workflows/checks.py#L30)、[test_runner.py 第 28 行](../src/nvim_forge/workflows/test_runner.py#L28)、[publish.py 第 44 行](../src/nvim_forge/workflows/publish.py#L44)、[build.py 第 890 行](../src/nvim_forge/workflows/build.py#L890) 重复解析项目根目录和转换异常。 | 提取共享函数，保留各命令的退出码和修复提示。 |
| P2-02 不通过 | [build.py 第 55–84 行](../src/nvim_forge/workflows/build.py#L55-L84)、[第 610 行](../src/nvim_forge/workflows/build.py#L610)、[第 719 行](../src/nvim_forge/workflows/build.py#L719)。构建对象同时负责依赖分析、打包、安装验证及文件事务。 | 优先分离产物事务与 rockspec 校验，保留工作流编排入口。 |

## 6. 本地实测与证据边界

| 检查 | 实际结果 |
|---|---|
| `uv lock --check` | 通过 |
| `uv run ruff check .` | 通过 |
| `uv run ruff format --check .` | 117 个文件通过 |
| `uv run ty check src tests` | 通过 |
| 默认环境执行 `uv run pytest -q` | 215 通过、34 跳过。默认搜索路径缺少 lx 和 StyLua。 |
| 指定本机已有工具后执行 `uv run pytest -q` | **249 通过、0 失败、0 跳过，59.89 秒** |
| `sha256sum dist/*.* dist/local-plugin-basic/*` | 分两次计算，wheel、sdist、Skill ZIP 及三个示例插件产物共六项均与[交付清单](FINAL_REPORT.md)一致。 |
| 常见密钥格式、私钥标记与 `shell=True` 静态检索 | 在 src、tests、reports、.github 范围未发现匹配。未对所有可能的运行日志和密钥格式作穷尽验证。 |

复跑 Linux 全量测试时，仅为当前命令指定已有工具路径。

```bash
TOOLS="$HOME/.local/share/nvim-forge-tools"
env PATH="$TOOLS/lux-0.55.10:$TOOLS/stylua-2.7.0:$PATH" \
    NVIM_FORGE_STYLUA="$TOOLS/stylua-2.7.0/stylua" \
    uv run pytest -q
```

本次独立复现使用临时目录、现有测试替身和故障注入，未将这些额外用例计入 249 项回归。未在真实客户端确认 Skill 自动加载及 MCP 工具调用，范围见[最终报告第 132 行](FINAL_REPORT.md#L132)。本次未执行远程 CI、推送或上传。

## 7. 建议复验顺序

1. 先修复 P0-02 至 P0-05。通过并发和异常注入验证项目外文件、用户新增文件及旧产物均保持完好。
2. 修复 P0-01、P0-06 和 P1-01。五模板补装及重复初始化均应通过，失败和未执行的测试不得被计为成功。
3. 修复模板版本预检、标签一致性、预演顺序及测试隔离问题，验证帮助主题参数边界。
4. 在 Linux 固定版本矩阵重跑核心流程，按场景保存结果。更新状态报告前逐项核对 P0/P1 闭环，P2 可单独排期。

**当前建议将 Phase 08 记为 FAIL。** 即使只考核 Linux，已复现的功能和数据安全问题仍足以阻塞验收。其他平台无需作为本轮放行条件。
