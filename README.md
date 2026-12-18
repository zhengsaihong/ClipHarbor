<p align="center">
  <img src="assets/icon.svg" alt="ClipHarbor logo" width="128">
</p>

<h1 align="center">ClipHarbor</h1>

<p align="center">
  一个兼容 macOS 和 Windows 的 YouTube 视频与播放列表下载器
</p>

<p align="center">
  <a href="https://github.com/zhengsaihong/ClipHarbor/releases"><img src="https://img.shields.io/github/v/release/zhengsaihong/ClipHarbor?display_name=tag&style=flat-square&label=release" alt="Latest release"></a>
  <a href="https://github.com/zhengsaihong/ClipHarbor/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/zhengsaihong/ClipHarbor/release.yml?style=flat-square&label=build" alt="Build status"></a>
  <a href="https://github.com/zhengsaihong/ClipHarbor/blob/main/LICENSE"><img src="https://img.shields.io/github/license/zhengsaihong/ClipHarbor?style=flat-square" alt="MIT License"></a>
  <a href="https://github.com/zhengsaihong/ClipHarbor/releases/latest"><img src="https://img.shields.io/badge/macOS%20%7C%20Windows-download-0f766e?style=flat-square" alt="Download for macOS and Windows"></a>
</p>

<p align="center">
  yt-dlp · Deno · FFmpeg · Rust · Tauri · React
</p>

<p align="center">
  <a href="https://github.com/zhengsaihong/ClipHarbor/releases/latest">下载最新版本</a>
  ·
  <a href="https://github.com/zhengsaihong/ClipHarbor/issues">反馈问题</a>
</p>

<p align="center">ClipHarbor 使用 yt-dlp 下载媒体，使用本地 Deno 处理 YouTube 的 JavaScript 校验，并使用 FFmpeg 合并、转换和校验文件。</p>

> 请只下载你有权保存的内容，并遵守 YouTube 条款和当地版权规定。

## 已实现功能

- YouTube 单视频、Shorts 和播放列表链接解析。
- 播放列表条目全选/单选、自动编号、并发下载、逐项状态和失败项重试。默认同时下载 3 项，可在「下载与目录」中设为 1–8 项。
- 频道视频、Shorts 与直播栏目解析；含播放列表的视频链接会先询问下载范围。
- 频道和播放列表使用流式识别，实时显示当前阶段、已发现数量、预计总数和最近识别的视频标题。
- 下载中可继续粘贴链接加入等待列表，关闭窗口后在系统菜单栏显示总体百分比。
- 浏览器 Cookie 不可用时，可使用隔离的 YouTube 官方登录窗口在本机保存会话。
- 分类式系统设置；修改后立即保存并生效，无需点击保存。可配置默认格式/画质、限速、目录、播放列表命名、字幕偏好、登录方式、界面主题与关闭到菜单栏。
- MP4、MKV、MP3。
- 1080p、4K、最高画质。
- MP4 强制 H.264 + AAC；4K 只有 VP9/AV1 时自动转码且不降低分辨率。macOS 优先使用 VideoToolbox 硬件编码，不可用时回退到软件编码。
- 人工字幕或自动字幕另存为 SRT。
- 使用标题命名，同名文件自动增加 `(1)`。
- 读取 Chrome、Edge、Firefox、Safari 的本机 YouTube 登录状态。
- 总体与单项进度、下载速度、字节数、剩余时间、文件名、处理阶段、取消与失败重试。
- 下载前磁盘空间检查和下载后 FFprobe 编码校验。
- 浅色、深色界面。
- yt-dlp 始终从本地运行；每 7 天最多检查一次 GitHub Releases，只有发现新版本才下载并经 SHA-256 校验后替换。

## 运行开发版

需要 Node.js 20+ 和 Rust stable。

```sh
npm install
scripts/install-sidecars.sh
npm run tauri dev
```

运行后会直接打开 ClipHarbor 测试窗口，不会生成 `.app` 或 `.dmg`。建议按下面顺序测试：

1. 粘贴一个公开 YouTube 视频，确认标题、封面和画质能够读取。
2. 粘贴一个公开播放列表，取消选择其中一项，再确认并发下载和队列进度。
3. 下载一个较短的 MP4 1080p 视频。
4. 分别测试 MKV、MP3 和独立 SRT 字幕。
5. 在设置中选择已登录 YouTube 的浏览器，再测试需要登录的视频或列表。
6. 最后再测试 4K VP9/AV1 转 H.264；这一步耗时和占用空间最多。

当前阶段只运行和测试开发版。确认功能稳定后，再生成个人安装包。

## Windows 开发版

在 Windows x64 PowerShell 中运行：

```powershell
npm install
powershell -ExecutionPolicy Bypass -File scripts\install-sidecars.ps1
npm run tauri dev
```

Windows 源码和组件脚本已准备，但当前版本只在 macOS Apple Silicon 上完成实际构建验证。

## 登录后视频

1. 先在浏览器中登录 YouTube。
2. 打开 ClipHarbor 设置。
3. 在“使用浏览器登录状态”中选择对应浏览器。
4. 重新解析链接。

ClipHarbor 不要求输入 Google 密码，也不会上传 Cookie。部分 macOS 浏览器可能要求额外的系统文件访问权限。

## yt-dlp 更新策略

应用不会在每次运行时克隆或拉取 Git 仓库。开发时准备的官方 yt-dlp 是离线可用的基础版本；应用每 7 天最多访问一次 GitHub Releases API。只有版本号变化时才下载当前系统对应的官方二进制文件，校验 SHA-256、试运行成功后再替换本地版本。更新失败时继续使用旧版本。设置页也可以手动点击“立即检查”。Deno、FFmpeg 和 FFprobe 始终使用本地文件，不在每次启动时更新。

## 验证命令

```sh
npm run build
cargo test --manifest-path src-tauri/Cargo.toml --offline
cargo clippy --manifest-path src-tauri/Cargo.toml --offline -- -D warnings
```

完整需求文档见 [`docs/PRD-v1.md`](docs/PRD-v1.md)。

## 许可证

ClipHarbor 自有源码和文档采用 MIT 许可证。[许可证全文](LICENSE)

随项目分发的 yt-dlp、Deno、FFmpeg 和 FFprobe 二进制文件各自遵循上游构建的许可条款。[yt-dlp 许可说明](https://github.com/yt-dlp/yt-dlp#license) · [Deno 许可证](https://github.com/denoland/deno/blob/main/LICENSE.md) · [FFmpeg 许可说明](https://ffmpeg.org/legal.html)
