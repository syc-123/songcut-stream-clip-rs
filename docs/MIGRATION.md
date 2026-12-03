# 迁移计划：Python 版 → Rust 版

参照版本：Python 仓库 [songcut-stream-clip](https://github.com/syc-123/songcut-stream-clip) 的分支 **`存档1`**（提交 `2033198`）。迁移期间 Python 版冻结，只修紧急问题；新功能在 Rust 版完成阶段 1 之后再做。

## 阶段

| 阶段 | 内容 | 完成标准 | 状态 |
|---|---|---|---|
| 0 | Rust 工程、网页、本地服务（状态、字体、GIF 转换、关闭）、启动器、CI 构建 Windows exe | CI 通过；exe 能打开网页、接管 Python 版 | ✅ 完成 |
| 1 | 移植 Python 后台：项目数据和校验、系统字体、静态图层（Rust 渲染器）、ASS 字幕、FFmpeg 导出、对比度取样、嵌入封面 | 同一项目导出的视频与 `存档1` 逐帧一致或在容差内；Python 版的界面测试和预览/导出对比测试改为对 Rust 服务运行并通过 | ✅ 完成（MP4 逐字节一致；Linux 和 Windows 的 CI 都运行） |
| 2 | Rust 自己合成每一帧（歌词、逐字填充、滚动、模糊、进度条），多核并行；FFmpeg 只解码、编码 | 与阶段 1 结果在容差内一致；导出明显更快 | 全部导出已切换（含 10 位沉浸歌词），2 核上快 1.8–4.6 倍 |
| 3 | 渲染器编译成 WebAssembly 替换网页里的画布绘制 | 预览与导出同源；删除重复的 JS / Python 几何代码 | ✅ 预览由 `songcut_wasm.wasm` 绘制，各主题的 JS 绘制和几何代码已删除（视频封面编辑器除外，见下） |

## 阶段 1 对照表

| Python（`studio/`） | 行数 | Rust |
|---|---|---|
| `server.py` | 507 | `crates/studio/src/server.rs`、`jobs.rs`：全部接口、导出任务（校验、上传、检查视频、取消、下载、过期清理）、系统字体列表 ✅ |
| `launch.py`、`close.py` | 167 | `crates/studio/src/launch.rs`、`main.rs` ✅ |
| `common.py` | 322 | `crates/core`：主题、画布尺寸、唱片转速、歌词滚动、调色板 ✅；`crates/render`：字体扫描、文字测量、`fit_text`、图片解码、封面裁切 ✅、`placeholder_art` |
| `hydrogen.py`、`center_record.py`、`portrait.py` | 690 | `crates/core/src/themes`：设置、背景取色、歌词运动、竖屏几何、流动背景（含 FFmpeg geq 表达式） ✅；绘制部分在 `crates/render/src/layers.rs` ✅ |
| `layers.py`、`contrast.py` | 598 | `crates/core/src/layout.rs`：自由排版 ✅；`crates/core/src/themes/contrast.rs`：取样区域、亮度时间线、取样滤镜 ✅；`crates/render/src/layers.rs`：所有主题的背景和静态图层、`transform_layer`、`clip_to_box` ✅（与 `存档1` 逐字节一致） |
| `ass.py` | 605 | `crates/render/src/ass.rs` ✅（与 `存档1` 输出的 ASS 文件逐字节一致；阶段 2 由渲染器取代） |
| `export.py` | 520 | `crates/studio/src/export.rs`：图层素材、FFmpeg 命令、背景亮度取样、嵌入封面 ✅（导出的 MP4 与 `存档1` 逐字节一致） |

## 阶段 2：songcut 自己画每一帧

| 部分 | 代码 | 对照 |
|---|---|---|
| ASS 字幕（歌词、进度条）：取代 libass | `crates/render/src/subtitles.rs` | `tests/parity/subtitles_compare.py`：同一个 ASS 文件分别交给 libass 和 songcut，每个 120x68 区域（480x270 下）的平均差在 Linux 上 ≤ 1.5/255，在 Windows（FFmpeg 9.1）上 ≤ 0.4/255 |
| 合成：叠加、转动的唱片封面、亮度自适应 | `crates/render/src/compose.rs`（照搬 FFmpeg overlay / rotate / maskedmerge 的整数运算） | 静态图层和转动的封面与阶段 1 逐像素相同 |
| 每一帧的排列（与阶段 1 的滤镜图一一对应）、多核渲染、管道送给 x264 | `crates/studio/src/frames.rs` | `tests/parity/phase2_compare.py`：同一项目分别用阶段 2 和阶段 1 的滤镜图（`SONGCUT_RENDERER=ffmpeg`）导出逐帧比较，Linux 上最差区域 ≤ 6/255（预览/导出对比测试的容差是 10） |
| 视频素材、动态背景、沉浸歌词的流动背景 | FFmpeg 只解码：把阶段 1 命令里产生底图和封面像素的部分截出来，输出原始 RGB 帧 | 同上 |

所有导出都走阶段 2。10 位色深的沉浸歌词按每通道 16 位合成（解码器输出 rgb48le，编码为 yuv420p10le / High 10）。`SONGCUT_RENDERER=ffmpeg` 可强制走阶段 1 的滤镜图。

速度（`tests/bench/export_bench.py`，20 秒，2 核机器）：只有音频的主题从 21–24 秒降到 6–7 秒；沉浸歌词 32 → 12.8 秒（10 位 19 秒）；视频素材 70 → 27 秒，动态背景 42 → 16 秒，沉浸歌词 + 视频 88 → 37 秒。FFmpeg 只做到小尺寸为止：流光的环境光是半尺寸模糊，沉浸歌词的流动底图是 45x80 的原始色场、视频背景是半尺寸模糊；放大（双线性 / 双三次）、降饱和度、变暗和叠加都由 songcut 多核完成，每个色场只放大一次。核心越多差距越大（阶段 1 的滤镜图大部分是单线程）。

发现并已修正的阶段 1 问题（`SONGCUT_LEGACY=1` 可还原 `存档1` 的原样输出，只给逐字节对照用）：

- FFmpeg 8 以后，ASS 颜色按脚本的 YCbCr 矩阵换算，不写矩阵时按电视范围处理，白色只有 235：用新版 FFmpeg 导出时，`存档1` 的歌词永远不是完全不透明（大约 92%）。现在 ASS 文件写明 `YCbCr Matrix: None`，阶段 2 本身也按全范围画，和预览一致。（Python 版 `存档1` 仍有这个问题。）
- FFmpeg 9 合成阶段 1 的 ASS 图层（alphamerge / unpremultiply / overlay）的方式和 FFmpeg 6 不同，半透明的歌词更细更淡。所以 Windows 的 CI 上阶段 1 / 阶段 2 的对照只作报告，以字幕逐文件对照和 `存档1` 的预览/导出测试为准。
- `rotate` 滤镜把角度乘 2^20 转成 32 位整数，约 2048 弧度后溢出（默认 40 秒一圈时是几个小时之后）；现在滤镜图里写 `mod(...,2*PI)`，阶段 2 也先把角度折回一圈之内。
- 阶段 2 先前漏掉了沉浸歌词的编码设置（CRF 16、aq-mode 3），已与阶段 1 统一。

## 阶段 3：网页预览用同一份渲染器

| 部分 | 代码 |
|---|---|
| 预览渲染器：项目 → 场景和逐帧排列（与导出完全相同），任意时刻画成 RGBA | `crates/wasm`（编译到 `wasm32-unknown-unknown`，约 2.4 MB，没有任何导入；C 接口，不用 wasm-bindgen） |
| WebAssembly 里没有 FreeType：纯 Rust 的字形轮廓（ttf-parser）和光栅化 | `crates/render/src/ft_pure.rs`、`outline.rs`（不做 hinting，和 FreeType 平均差约 4/255） |
| 字体按需取：网页先拿字体清单，渲染器缺哪个文件再取哪个 | `GET /api/font-registry`、`GET /api/font-file?path=`（只给清单里的文件） |
| 网页这边：只提供会动的东西（视频帧按渲染器给的尺寸、模糊和位置画好、动态背景的明暗），其余都由渲染器画 | `web/js/app/wasm-preview.js`；`render.js` 只剩调度 |
| 渲染器文件 | `GET /wasm/songcut_wasm.wasm`：打包时放在 `web/wasm/`，开发时直接用 `target/wasm32-unknown-unknown/release/` 里的 |

删除的网页代码：`render-flow.js`、`render-vinyl.js`、`render-portrait.js`、`render-common.js`、`lib/center-record.js`、`lib/flow-text-cache.js`，以及 `lib/vinyl-theme.js`、`lib/hydrogen-theme.js`、`lib/portrait-themes.js` 里的绘制和几何（只留下编辑器要用的设置规则和取色）。拖动 / 缩放封面画面用的封面位置也改由渲染器给出。视频封面编辑器（`cover.js`）仍由网页自己画：那张图本身就是从网页导出的，不存在两份代码。

预览在页面线程上同步绘制（`drawPreview()` 返回时画面已经更新）。改动项目后重建一次场景：浏览器里 50–190 ms（拖动元素时只重新摆放、不重画元素；背景、固定阴影、文字排版都有缓存）；播放时每帧 4–16 ms，沉浸歌词约 55 ms（色场放大和半透明底图按导出的精度逐像素合成）。为此给渲染器加的优化（稀疏模糊、矩形裁切、`alpha_composite` 跳过透明像素、未移动图层直接复制）都有与原算法逐字节比较的单元测试，导出仍与 `存档1` 逐字节一致。

`存档1` 的预览/导出对比测试（容差 10）：各区域最大差 4.5（Linux），剩下的主要是测试取导出帧时 0.72 秒落在 0.733 秒那一帧，以及 JPEG 解码的细微差别。

## 测试策略

- Rust 单元测试覆盖每个移植的函数，测试用例照搬 Python 版的单元测试。
- 端到端：`tests/e2e/run_python_tests.py` 把 `存档1` 的 Playwright 界面测试（`tests/ui`）和预览/导出对比测试（`tests/parity`）原样运行，只把其中的 `SingleInstanceServer` 和 `render_job` 换成 `songcut`（测试工具仍用 Python，只在开发时需要）。Windows 的 CI 机器上 Chrome 画预览里氢播放器进度条时间的方式略有不同，`存档1` 自己在那里也得 10.4（容差 10），所以 Windows 任务把 `SONGCUT_PARITY_TOLERANCE` 设为 11；CI 会同时跑一遍 Python 版作为基准。
- 黄金对照：同一批项目分别用 `存档1` 和 Rust 版导出，逐帧比较。阶段 1 的目标是绝大部分逐帧一致；文字栅格化不同的地方必须在对比测试的容差之内。

## 自动对照（随机输入，与 `存档1` 的 Python 函数比较）

`tests/parity/` 里的脚本生成大量随机输入，同时交给 Python 版函数和 Rust 版（`examples/probe.rs`），要求结果完全相同。CI 的 parity 任务会检出 `存档1` 自动运行。

```bash
SONGCUT_PY=../songcut-stream-clip python3 tests/parity/core_probe.py 3000    # 项目数据、自由排版、时间、唱片转速、歌词滚动
SONGCUT_PY=../songcut-stream-clip python3 tests/parity/themes_probe.py 600  # 氢播放器、中心唱片、竖屏主题、背景对比度的规则
SONGCUT_PY=../songcut-stream-clip python3 tests/parity/render_probe.py 6     # 字体名、字体列表、文字宽度、行高、省略号截断、换行
SONGCUT_PY=../songcut-stream-clip python3 tests/parity/image_probe.py 80     # 图片解码、裁切、缩放、叠加、封面裁切（逐字节一致）
python3 tests/parity/draw_probe.py 800                                       # ImageDraw：矩形、圆角矩形、椭圆、扇形、弧、多边形、线（逐字节一致）
python3 tests/parity/text_probe.py 400                                       # 文字绘制：字形、锚点、多行、半透明底色上的混合（逐字节一致）
python3 tests/parity/filter_probe.py 400                                     # 高斯模糊、BICUBIC 旋转、ImageEnhance.Color、灰度、ImageChops.add、带遮罩粘贴（逐字节一致）
SONGCUT_PY=../songcut-stream-clip python3 tests/parity/layers_probe.py 30    # 所有主题的背景、每个静态图层、进度条底层、自由排版移动/缩放/裁切后的图层（逐字节一致）
SONGCUT_PY=../songcut-stream-clip python3 tests/parity/ass_probe.py 120      # 歌词和进度的 ASS 文件及其白色 alpha 副本（逐字节一致）
SONGCUT_PY=../songcut-stream-clip python3 tests/parity/export_compare.py     # 黄金对照：同时启动两个服务，经 HTTP 接口导出同一批项目
```

`export_compare.py` 需要 FFmpeg（带 libass）和 `cargo build --release -p songcut-studio`。它把每个主题、视频素材、动态背景（自适应颜色）、竖屏视频等项目分别交给 Python 版和 Rust 版导出，逐帧比较（目前 9 个项目的 MP4 文件逐字节相同），并比较 27 个出错和取消场景的状态码与提示文字。

图片处理逐字节一致：缩放照搬 Pillow 的 Resample.c（定点系数、RGBA 先预乘再缩放），叠加照搬 AlphaComposite.c；画图照搬 Draw.c 和 ImageDraw.py（不抗锯齿，直接替换像素，与 Pillow 在 RGBA 图上的行为一致）；JPEG 用 libjpeg-turbo 系的解码器（mozjpeg，与 Pillow 相同的 IDCT 和色度上采样），PNG 等格式用 `image` crate。

文字测量与 Pillow（FreeType + Raqm/HarfBuzz）逐 1/64 像素一致，做法记在 `crates/render/src/text.rs`：

- 每个字形的宽度按 FreeType 不做 hinting 的算法换算，再由 HarfBuzz（hb_ft）取整到 1/64 像素；字距调整按 HarfBuzz 的定点缩放。
- 只有旧式 `kern` 表的字体：HarfBuzz 先缩放再把字距拆给前后两个字，所以这里直接按表逐对计算。
- 文字按 Raqm 的规则切成同一文字系统（拉丁、汉字……）的片段分别排版，成对的括号跟随开括号所在的片段。
- 行高（`getmetrics`）按 FreeType：字体设了 USE_TYPO_METRICS 时用 OS/2 typo 值，向上 / 向下取整到整像素。
- 字体名按 FreeType 的规则读取（Pillow 的 `getname()`），非 ASCII 字符变成 `?`，所以自带字体的名字以 `fonts.json` 为准。

Pillow 在 Windows 上没有 Raqm（官方安装包缺 FriBiDi），用的是“基本排版”：每个字按 FreeType 带 hinting 的整像素宽度排，再加旧式 `kern` 表的字距，不做 HarfBuzz 排版。所以 Rust 版在 Windows 上也用基本排版，其他系统用 Raqm（`songcut_render::text::pillow_has_raqm`，可用环境变量 `SONGCUT_TEXT_LAYOUT=raqm|basic` 指定）。两种排版都有对照：CI 在 Linux 上用 `SONGCUT_TEXT_LAYOUT=basic` 再跑一遍文字相关的对照，Windows 任务直接在 Windows 上跑对照和整段导出。对照用 Pillow 12.3.0（开发 `存档1` 时的版本）；Pillow 13 改了缩放算法，CI 固定在 12.3.0。

FreeType 用 `vendor/freetype-sys-nopng`（换成了 FreeType 2.14.3 源码，与 Pillow 12 自带的版本相同；`freetype-sys` 的打包在 Windows 上缺 zlib 头文件）。FreeType 版本不同时 hinting 后的字形会差 1 像素左右，所以固定版本。文字的栅格化、锚点、遮罩混合照搬 Pillow 的 `_imagingft.c` 和 Paste.c。

已知差异：`Image.effect_noise` 用的是 C 库的 rand()，各系统不同；Rust 版用 Windows 上新进程的 rand() 序列（沉浸歌词封面背景的细微噪点）。可变字体（文件名带 `[wght]`、`-VF` 之类）里依赖上下文替换（calt）的字，少数情况下与 Pillow 的字形不同；工作台自带的可变字体本来就不用于导出。

ASS 文件要逐字节一致，数字必须按 Python 的规则打印：整数和浮点数不同（`854` 与 `854.0`），所以 `songcut_core::py::Num` 保留 Python 的 int / float 类型，自由排版的数值也记录了它在 Python 里的类型（未保存的值取 schema 里的整数默认值，被夹到上下限时变成那个整数）。立方用 `powf(3.0)`（与 Python 的 `**` 一样走 C 库的 pow），JSON 浮点数解析开启 `float_roundtrip`。Windows 上 Python 写文本会把换行写成 CRLF，`ass::platform_newlines` 照做。
