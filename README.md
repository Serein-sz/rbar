# rbar

[![CI](https://github.com/Serein-sz/rbar/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Serein-sz/rbar/actions/workflows/ci.yml)

rbar 是一款面向 Windows 和 [GlazeWM](https://github.com/glzr-io/glazewm) 的轻量顶部栏。它通过 Windows AppBar 在主屏顶部预留 32 个逻辑像素，随 DPI 缩放。正常退出时会归还工作区。

- 点击左侧编号切换工作区。白色高亮表示主屏当前工作区，圆点表示已有窗口。悬停可查看工作区别名与窗口数量。
- 工作区右侧显示平铺方向和当前窗口标题。使用 GlazeWM 快捷键时，顶部栏同步更新。
- 顶部栏中央显示本地日期和时间，鼠标悬停时在下方弹出月历和指针式时钟。鼠标移入弹窗时保持显示，可点击左右箭头查看其他月份（点击不抢走当前应用焦点）；移到顶部栏时钟和弹窗之外时关闭。月历根据 [holiday-cn](https://github.com/NateScarlet/holiday-cn) 标记节假日「休」与调休上班「班」。右侧显示 CPU 和物理内存使用率及最近 30 秒的趋势图。GlazeWM 离线时，rbar 会定期尝试重新连接。
- 节假日数据按年缓存在 `%LOCALAPPDATA%\rbar\holiday-cn\`，24 小时内不重复下载；过期或缺失的年份在后台刷新，离线时继续使用已有缓存。
- CPU 左侧的「中」或「英」表示前台窗口当前的输入模式。输入法未提供可读状态或使用其他语言布局时显示「—」。
- rbar 驻留在通知区域（托盘），不在任务栏或 Alt+Tab 中显示。

## 安装

在 Windows 10 或 11 x64 上，从 [Releases](https://github.com/Serein-sz/rbar/releases/latest) 选择一种方式。

| 文件 | 用途 |
| --- | --- |
| `rbar-v版本号-x86_64-pc-windows-msvc-setup.exe` | 为当前用户安装，默认目录为 `%LOCALAPPDATA%\Programs\rbar`。自动创建开始菜单快捷方式并注册 App Paths，可选桌面快捷方式。 |
| `rbar-v版本号-x86_64-pc-windows-msvc.zip` | 便携版，解压后运行 `rbar.exe`。 |
| `SHA256SUMS.txt` | 可使用 PowerShell 的 `Get-FileHash` 核对下载文件。 |

安装后可以从开始菜单启动，或按 `Win+R` 输入 `rbar`。需要退出时可右击通知区域中的 rbar 图标并选择「退出 rbar」。安装版可从 Windows 设置的应用列表卸载。

## GlazeWM 配置

rbar 通过本机 `ws://127.0.0.1:6123` 连接 GlazeWM，已在 GlazeWM 3.10.1 上验证。它读取 `%USERPROFILE%\.glzr\glazewm\config.yaml` 中的工作区顺序和别名，也可用环境变量 `GLAZEWM_CONFIG_PATH` 指定配置文件。无法读取配置时，仅展示 GlazeWM 返回的活动工作区。

为避免顶部栏参与平铺，将以下规则合并到已有的 `window_rules` 列表并重新加载 GlazeWM 配置。

```yaml
window_rules:
  - commands: ["ignore"]
    match:
      - window_process: { equals: "rbar" }
```

rbar 自行预留顶部空间，无需为它额外设置顶部间距。安装程序不会改写 GlazeWM 配置。

## 项目结构

```text
src/
├── main.rs          # 程序入口：DPI 与窗口参数
├── app.rs           # 应用状态及主栏、时钟弹窗的显示协调
├── tray.rs          # 托盘图标、退出菜单与图标绘制
├── platform/        # Windows 平台适配：AppBar、输入法状态
├── ui/              # 界面组件：顶部栏、时钟弹窗、系统指标
└── integrations/    # 外部数据：GlazeWM 连接与配置、holiday-cn 缓存
```

## 开发与打包

在 Windows 上安装 Rust stable、MSVC C++ 构建工具和 Windows SDK，在仓库根目录执行以下命令。

```powershell
cargo run --locked
cargo test --locked
cargo build --locked --release --target x86_64-pc-windows-msvc
```

安装 Inno Setup 6.7.4 后运行 `.\installer\package.ps1`，可用 `-Compiler` 指定 `ISCC.exe` 路径。生成的安装包和便携 ZIP 位于 `dist\`。

推送与 `Cargo.toml` 版本号一致的标签（例如 `v0.1.0`）会触发 [Release 工作流](https://github.com/Serein-sz/rbar/actions/workflows/release.yml)。工作流先检查格式、Clippy 和测试，通过后构建 Windows x64 版本并发布两个安装文件和 SHA-256 校验清单。
