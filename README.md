# fmp-lrc — FlashMusic 歌词插件

中文 | [English](./README_EN.md)

基于 Rust 开发的 [FlashMusic](https://github.com/byqy/FlashMusic) 歌词插件（协议 `api_version = 1`，插件 ID：`lrclib-lyrics`）。

## 功能特性

- **自动下载缺失歌词**：切歌时若当前曲目无歌词，自动依据文件名与曲目时长匹配下载同步歌词，并防止切歌串台与重复请求。
- **手动搜索与更换歌词**：无歌词界面提供「下载歌词」按钮，已有歌词时可通过右键菜单「搜索 / 更换歌词」打开搜索弹窗（默认预填文件名，可自由修改关键词）手动挑选并替换歌词。

## 安装到 FlashMusic

### 方式一：下载 `.fmplugin` 一键安装（推荐）
1. 在 [Releases](https://github.com/byqy/fmp-lrc/releases) 下载最新的 `.fmplugin` 安装包。
2. **双击安装**：直接双击下载好的 `.fmplugin` 文件即可自动唤起 FlashMusic 并完成校验、安装或覆盖升级（保留原有配置与启用状态）；若未关联文件类型，也可打开 FlashMusic → 设置 → **插件** → 点击「**导入插件**」手动选择 `.fmplugin` 文件导入。
3. 开启插件开关即可使用。

### 方式二：自行本地构建与打包

```powershell
cargo test
cargo build --release
Copy-Item .\target\release\lrclib-lyrics.exe .\lrclib-lyrics.exe -Force

# 打包为可一键导入的 .fmplugin 压缩包
$stage = ".\target\package\lrclib-lyrics"
New-Item -ItemType Directory -Path $stage -Force | Out-Null
Copy-Item .\plugin.json, .\lrclib-lyrics.exe, .\README.md, .\LICENSE $stage -Force
Compress-Archive -Path $stage -DestinationPath .\lrclib-lyrics.zip -Force
Move-Item .\lrclib-lyrics.zip .\lrclib-lyrics.fmplugin -Force
```

开发期热联调也可使用 `mklink /J "%APPDATA%\xyz.byqy.flashmusic\plugins\lrclib-lyrics" "<本仓库路径>"` 软链接，回到设置页点「刷新」即可。

## License

[MIT](./LICENSE)
