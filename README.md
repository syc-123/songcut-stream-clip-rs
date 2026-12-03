# 歌切制作台（Rust 版）

[songcut-stream-clip](https://github.com/syc-123/songcut-stream-clip) 的 Rust 重写版：本地制作歌词视频和视频封面的工具。网页界面不变，后台和渲染改用 Rust，最终目标是：

- **一个 `songcut.exe` 就能运行**，不需要安装 Python；
- **导出更快**：每一帧由 Rust 在多个核心上并行渲染，FFmpeg 只负责解码和编码；
- **预览和导出出自同一份渲染代码**（编译成 WebAssembly 给网页预览用），效果天然一致。

> 当前进度：**阶段 1 已完成**，`songcut.exe` 可以直接替换 Python 版使用。**阶段 2**：所有导出的每一帧都由 songcut 自己多核合成，FFmpeg 只负责解码和编码，导出快 1.8–4.6 倍（2 核机器测得），画面与阶段 1 在容差之内；还顺带修正了新版 FFmpeg 下歌词不完全不透明的问题。**阶段 3**：网页预览改由同一份渲染代码（编译成 WebAssembly）绘制，预览就是导出的画面，原来网页里各主题的画布绘制代码已删除。详见 [docs/MIGRATION.md](docs/MIGRATION.md)。

## 使用（Windows）

1. 在 GitHub 仓库的 **Actions** 页面打开最新一次成功的 “CI” 运行，下载 `songcut-windows`（压缩包），解压到任意文件夹。
2. 双击 `songcut.exe`。浏览器会自动打开制作台页面；使用期间请保持那个黑色窗口打开，关闭它或在页面上点“关闭制作台”即可停止。
3. 导出视频需要 FFmpeg（带 libass）：已经装在系统里（命令行能运行 `ffmpeg`）即可；也可以把 FFmpeg 放在 `songcut.exe` 旁边的 `ffmpeg\bin\` 里，或设置环境变量 `SONGCUT_FFMPEG`。

如果 Python 版制作台正在运行，`songcut.exe` 会询问是否关闭它再启动；两个版本不能同时占用 8765 端口。

命令行参数：`songcut --port 8765 --no-browser`。

## 开发

需要 Rust（stable）和它的 WebAssembly 目标（`rustup target add wasm32-unknown-unknown`）。

```
cargo build --release --target wasm32-unknown-unknown -p songcut-wasm   # 预览渲染器（网页预览要用）
cargo run --bin songcut          # 启动制作台（开发时直接使用仓库里的 web/）
cargo test --all                 # 单元测试
cargo fmt --all && cargo clippy --all-targets -- -D warnings
```

与 Python 版（`存档1`）对照（需要 FFmpeg、Python、Pillow 12.3.0；界面测试还需要 `pip install playwright` 和 Chrome）：

```
cargo build --release -p songcut-studio
SONGCUT_PY=../songcut-stream-clip python3 tests/parity/export_compare.py     # 两个版本导出同一批项目，逐帧比较
SONGCUT_PY=../songcut-stream-clip python3 tests/e2e/run_python_tests.py      # 用 Python 版的界面测试和预览/导出对比测试检验 songcut
```

| 目录 | 作用 |
|---|---|
| `crates/core` | 项目数据、排版规则（`web/layout-schema.json`）、主题几何、歌词时间 |
| `crates/render` | Rust 渲染器（导出和预览共用） |
| `crates/wasm` | 预览渲染器：`crates/render` 编译成 WebAssembly，由 `web/js/app/wasm-preview.js` 调用 |
| `crates/studio` | `songcut.exe`：本地网页服务和启动器，接口与 Python 版完全相同 |
| `web/` | 网页界面（来自 Python 版 `存档1`；预览改由 WebAssembly 渲染器绘制） |
| `docs/MIGRATION.md` | 分阶段迁移计划和对照表 |

每次推送到 GitHub，CI 都会在 Linux 上检查格式、运行 clippy 和测试，在 Windows 上构建 `songcut.exe` 和预览渲染器（放在 `web/wasm/`）、做启动冒烟测试，并打包成可下载的 `songcut-windows.zip`。推送 `v*` 标签时会自动发布 Release。

## 字体

`web/fonts` 里的 26 款字体均为 SIL Open Font License 1.1 开源字体，许可证在 `web/fonts/licenses`。
