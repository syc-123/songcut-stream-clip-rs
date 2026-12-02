# 迁移计划：Python 版 → Rust 版

参照版本：Python 仓库 [songcut-stream-clip](https://github.com/syc-123/songcut-stream-clip) 的分支 **`存档1`**（提交 `2033198`）。迁移期间 Python 版冻结，只修紧急问题；新功能在 Rust 版完成阶段 1 之后再做。

## 阶段

| 阶段 | 内容 | 完成标准 | 状态 |
|---|---|---|---|
| 0 | Rust 工程、网页、本地服务（状态、字体、GIF 转换、关闭）、启动器、CI 构建 Windows exe | CI 通过；exe 能打开网页、接管 Python 版 | ✅ 完成 |
| 1 | 移植 Python 后台：项目数据和校验、系统字体、静态图层（Rust 渲染器）、ASS 字幕、FFmpeg 导出、对比度取样、嵌入封面 | 同一项目导出的视频与 `存档1` 逐帧一致或在容差内；Python 版的界面测试和预览/导出对比测试改为对 Rust 服务运行并通过 | ⏳ |
| 2 | Rust 自己合成每一帧（歌词、逐字填充、滚动、模糊、进度条），多核并行；FFmpeg 只解码、编码 | 与阶段 1 结果在容差内一致；导出明显更快 | |
| 3 | 渲染器编译成 WebAssembly 替换网页里的画布绘制 | 预览与导出同源；删除重复的 JS / Python 几何代码 | |

## 阶段 1 对照表

| Python（`studio/`） | 行数 | Rust |
|---|---|---|
| `server.py` | 507 | `crates/studio/src/server.rs`（接口已就位，导出任务待移植） |
| `launch.py`、`close.py` | 167 | `crates/studio/src/launch.rs`、`main.rs` ✅ |
| `common.py` | 322 | `crates/core`（时间 ✅、字体、调色板、封面裁切） |
| `hydrogen.py`、`center_record.py`、`portrait.py` | 690 | `crates/core`（主题几何、取色） + `crates/render` |
| `layers.py`、`contrast.py` | 598 | `crates/render`（静态图层） |
| `ass.py` | 605 | `crates/studio`（阶段 2 由渲染器取代） |
| `export.py` | 520 | `crates/studio`（FFmpeg 命令与任务） |

## 测试策略

- Rust 单元测试覆盖每个移植的函数，测试用例照搬 Python 版的单元测试。
- 端到端：把 Python 版的 Playwright 界面测试和预览/导出对比测试改成启动 `songcut` 再运行（测试工具仍用 Python，只在开发时需要）。
- 黄金对照：同一批项目分别用 `存档1` 和 Rust 版导出，逐帧比较。阶段 1 的目标是绝大部分逐帧一致；文字栅格化不同的地方必须在对比测试的容差之内。
