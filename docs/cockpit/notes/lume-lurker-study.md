# lume / lurker 阅读与边界验证

研究日期：2026-12-26。仅作为阅读参考，不把两个库复制进插件或作为运行时依赖。

- lume：<https://github.com/rxi/lume>，本地克隆 `../lume`，commit
  `98847e7812cf28d3d64b289b03fad71dc704547d`（v2.3.0，MIT）。
- lurker：<https://github.com/rxi/lurker>，本地克隆 `../lurker`，commit
  `03d1373911f586c1c6d5d557527b5d510190fd94`（v1.0.1，MIT）。
- 两者都来自 rxi；lurker 依赖 lume 和 LÖVE 文件系统/图形 API。

## lume.hotswap 的机制

`lume.hotswap(modname)`（`lume/lume.lua:688`）在重新 `require` 模组后，把新表
递归合并进旧表（对表值递归调用 `update(old[k], v)`），同时记录 `_G` 快照，
失败时恢复全局表，最后把 `package.loaded[modname]` 恢复为旧表。

可借鉴：

- 错误时保留旧的 `package.loaded` 引用，是“失败不破坏旧版本”的基础。
- 重载期间需要包一层错误处理并回收/恢复状态。

不能直接采用（Cockpit 的边界）：

1. **旧表原地更新会残留已删除字段**：`update` 只遍历新表键，旧版本独有的字段
   不会被删除。Cockpit 选择替换 `package.loaded` 中的受管模块表，而不是原地
   合并；失败恢复时恢复完整旧缓存。
2. **旧闭包不受益于表更新**：持有旧模块表或局部引用的旧闭包仍会执行旧代码。
   Cockpit 为每个实例分配单调递增的 `generation`，用 `scope` 冻结旧代次回调，
   并记录 `stale_callback`。
3. **全局表快照无法回滚资源**：顶层代码创建窗口、buffer、autocmd、定时器或
   修改无关全局后抛错时，`lume` 只恢复 `_G` 表引用，不释放已产生的资源。
   Cockpit 禁止在顶层创建资源，所有资源经 `scope` 登记，失败时逆序清理并
   仅在清理完整后恢复旧缓存。
4. **顶层代码仍可能修改外部状态**：`hotswap` 预检工具只做语法编译，无法证明
   顶层执行安全；所以 Cockpit 在编译预检通过后才执行新代码，并保留失败恢复
   与 `restart_required` 路径。

## lurker 的机制

`lurker`（`lurker/lurker.lua`）在 LÖVE 的 `update` 循环中按 `interval`
（默认 0.5 s）轮询 `love.filesystem` 的 `modtime`，把变化的 `.lua` 文件路径
转成模块名后调用 `lume.hotswap`。出错时进入 error state，继续轮询；源文件
再次变化后重新 hotswap，成功则退出 error state。

可借鉴：

- 保存失败后保留旧现场/可操作，修正文件后重试恢复的交互模型。
- 重载过程出错不能阻塞编辑器主循环。
- 重载前用 `preswap` 钩子拒绝不合适的变更。

Cockpit 的差异：

- 不使用固定轮询，也不依赖 LÖVE：P0 由 Neovim `BufWritePost` 驱动，并做
  200 ms 防抖；未启用监听且面板关闭时没有周期轮询。
- 不扫描整个目录，只接受显式白名单 target 根目录和清单内模块文件，按真实
  路径做边界检查，拒绝越界符号链接与同前缀目录。
- 不在失败后无限自动重试：清理不完整或恢复失败会关闭该目标的自动重载并报告
  `restart_required`，由显式手动操作处理。
- 不原地更新全局/模块表；每个实例有独立 `scope` 与 `generation`。

## 验证

`tests/unit/test_reference_boundaries.lua` 用最小纯 Lua 实验验证边界：

- 原地合并保留已删除字段（说明为什么不能直接用 `lume.hotswap` 语义）。
- 替换 `package.loaded` 后，旧闭包仍捕获旧表（说明为什么需要代次守卫与
  scope 清理，而不是只清缓存）。
- 新模块顶层抛错前的外部副作用不会被旧缓存恢复（说明必须管住资源和失败
  恢复边界，顶层只允许定义函数/数据）。

真实重载的原型验证在 M0.5/M3 的 `demo_panel` 与验收测试中完成。
