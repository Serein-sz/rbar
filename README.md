# rbar

[![CI](https://github.com/Serein-sz/rbar/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Serein-sz/rbar/actions/workflows/ci.yml)

rbar 是一款面向 Windows 和 [GlazeWM](https://github.com/glzr-io/glazewm) 的轻量顶部栏。它通过 Windows AppBar 在主屏顶部预留 32 个逻辑像素，随 DPI 缩放。正常退出时会归还工作区。

- 顶栏最左侧是 Windows 开始按钮：点击打开 rbar 开始面板，包含快捷操作（终端、资源管理器、任务管理器、设置）、电源操作（锁定、睡眠、重启、关机，其中重启和关机需在 3 秒内再次点击确认）、开始菜单应用列表（后台枚举当前用户与公共开始菜单中的快捷方式并提取图标，不包含 UWP/商店应用搜索）以及「所有应用」和「系统开始菜单」入口；再次点击按钮或点击面板外区域关闭。悬停约 150ms 弹出快速操作卡片（终端、资源管理器、任务管理器、设置、锁定、睡眠），移入卡片保持显示，点击动作后收起。右击按钮发送 Win+X 打开系统快捷链接菜单。
- 点击左侧编号切换工作区。白色高亮表示主屏当前工作区，圆点表示已有窗口。悬停可查看工作区别名与窗口数量。
- 工作区右侧显示平铺方向和当前窗口标题。使用 GlazeWM 快捷键时，顶部栏同步更新。
- 顶部栏中央显示本地日期和时间，鼠标悬停时在下方弹出月历和指针式时钟。鼠标移入弹窗时保持显示，可点击左右箭头查看其他月份（点击不抢走当前应用焦点）；移到顶部栏时钟和弹窗之外时关闭。月历根据 [holiday-cn](https://github.com/NateScarlet/holiday-cn) 标记节假日「休」与调休上班「班」。右侧显示 CPU 和 RAM 使用率及最近 60 秒的趋势图。悬停 CPU 卡片弹出性能详情：实时使用率、处理器型号与频率、物理核心/逻辑处理器与运行时间，以及整体和每个逻辑处理器最近 60 秒的趋势图；悬停 RAM 卡片弹出内存详情：使用量趋势曲线、已用/可用构成条，以及提交内存、缓存、分页缓冲池、非分页缓冲池、进程、线程和句柄统计。移出对应卡片或弹窗后自动关闭。GlazeWM 离线时，rbar 会定期尝试重新连接。
- 右侧 Magpie 状态点显示本机 [Magpie](https://github.com/yetone/magpie) 网关状态：在线为绿点；配额剩余不高于 20% 时变琥珀色、不高于 10% 时变红并在标签显示最低百分比。点击状态点打开 Magpie 面板；悬停弹出卡片，展示今日用量、缓存配额与重置倒计时、活跃/最近请求，并可打开主窗口、刷新配额或复制网关地址。卡片通过 SSE 订阅新请求并闪烁提示。Magpie 离线时保留最近缓存并显示未连接。
- Magpie 默认连接 `http://127.0.0.1:3425`，地址读取自 `%USERPROFILE%\.config\magpie\gateway.json`，可用环境变量 `MAGPIE_ADDR` 覆盖；若存在 `local-key` 会自动附带认证。快捷操作调用 `PATH` 中的 `magpie.com`（或 `magpie.exe`），也可用 `MAGPIE_CLI` 指定路径。
- 后台自动检查 GitHub Release 或本机更新清单并下载校验。发现新版本时顶栏右侧显示「下载中」，校验通过后变为「重启更新」；托盘菜单提供「查看版本信息」、「检查更新」和「重启并更新到 vX.Y.Z」；点击「查看版本信息」会弹出当前版本与项目地址。点击更新后优雅退出并应用更新后重启，不会未经确认自动重启。本机更新详见[自动更新](#自动更新)。
- 节假日数据按年缓存在 `%LOCALAPPDATA%\rbar\holiday-cn\`，24 小时内不重复下载；过期或缺失的年份在后台刷新，离线时继续使用已有缓存。HTTP 请求使用 `ureq`，Magpie 实时请求流也通过同一客户端读取。
- CPU 左侧的「中」或「英」表示前台窗口当前的输入模式。输入法未提供可读状态或使用其他语言布局时显示「—」。
- 顶栏右侧可显示一个 AI 状态徽章，汇总 Claude Code 与 Codex 的运行中会话：`待确认 > 出错 > 运行中 > 空闲`，存在多个会话时附带总数，超过一个会话完成后绿色闪烁提示。悬停时弹出按 Claude Code / Codex 分组的会话列表（项目名、模型、状态和最近更新时间），移出徽章和弹窗后关闭。只展示运行状态，不读取或展示提示词、回复及工具参数。
- rbar 驻留在通知区域（托盘），不在任务栏或 Alt+Tab 中显示。

## 安装

在 Windows 10 或 11 x64 上，从 [Releases](https://github.com/Serein-sz/rbar/releases/latest) 选择一种方式。

| 文件 | 用途 |
| --- | --- |
| `rbar-v版本号-x86_64-pc-windows-msvc-setup.exe` | 为当前用户安装，默认目录为 `%LOCALAPPDATA%\Programs\rbar`。自动创建开始菜单快捷方式并注册 App Paths，可选桌面快捷方式。 |
| `rbar-v版本号-x86_64-pc-windows-msvc.zip` | 便携版，解压后运行 `rbar.exe`。 |
| `rbar-v版本号-x86_64-pc-windows-msvc.exe` | 单文件便携版，供自动更新替换使用。 |
| `SHA256SUMS.txt` | 可使用 PowerShell 的 `Get-FileHash` 核对下载文件。 |
| `latest.json` | 自动更新清单，包含版本号、下载地址、文件大小和 SHA-256。 |

安装后可以从开始菜单启动，或按 `Win+R` 输入 `rbar`。需要退出时可右击通知区域中的 rbar 图标并选择「退出 rbar」。安装版可从 Windows 设置的应用列表卸载。

### 自动更新

rbar 启动约 45 秒后及之后每 24 小时检查默认清单 `https://github.com/Serein-sz/rbar/releases/latest/download/latest.json`（也可改为本机目录或自定义地址）。发现更高版本时在后台下载并校验 SHA-256：

- 下载期间顶栏按钮显示「下载中」且不可点击，校验通过后变为可点击的「重启更新」。
- 托盘菜单可随时手动「检查更新」；更新就绪后显示「重启并更新到 vX.Y.Z」。
- 安装版会退出后静默运行安装程序更新原目录；便携版会替换当前 `rbar.exe`，替换或启动失败时回滚旧版本。
- 更新日志写入 `%LOCALAPPDATA%\rbar\update.log`，下载文件保存在 `%LOCALAPPDATA%\rbar\updates\`。
- 更新包始终校验清单中的 SHA-256；目前发布文件未做代码签名。

#### 本机更新（不经过 GitHub）

可用环境变量让 rbar 直接从本机读取更新清单和更新包，无需网络或 HTTP 服务：

- `RBAR_UPDATE_DIR`：指定本机更新目录，自动读取其中的 `latest.json`。
- `RBAR_UPDATE_MANIFEST`：指定本机 `latest.json` 路径、`file:///` 地址，或自定义 HTTPS / 本机 `localhost`、`127.0.0.1` 清单地址；优先使用 `RBAR_UPDATE_DIR`。

本机清单中更新包的 `url` 可写相对清单所在目录的路径、绝对路径（如 `D:\rbar-update\rbar.exe`）、`file:///` 地址或 HTTPS 地址。示例 `D:\rbar-update\latest.json`：

```json
{
  "version": "0.3.2",
  "assets": {
    "portable": {
      "url": "rbar-v0.3.2-x86_64-pc-windows-msvc.exe",
      "sha256": "替换为更新包的 64 位 SHA-256",
      "size": 12345678
    }
  }
}
```

开发构建和便携版会替换当前运行的 `rbar.exe`，因此建议先复制到独立目录再测试：

```powershell
$env:RBAR_UPDATE_DIR = "D:\rbar-update"
D:\rbar-dev\rbar.exe
```

清单版本号需高于当前运行程序版本；启动约 45 秒后自动检查，也可通过托盘「检查更新」立即触发。安装目录中的版本需在清单提供 `installer`，便携版或开发构建提供 `portable`。本机模式也允许更新包使用 HTTPS 地址；远端地址必须为 HTTPS，`http://` 仅允许 `localhost` / `127.0.0.1`。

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

## AI 运行状态（Claude Code / Codex）

rbar 通过 hooks 监测 Claude Code（CLI、桌面端与 IDE 扩展共用用户配置）以及 Codex（CLI 与 Codex 桌面端）的运行中会话。纯 ChatGPT 网页/聊天不提供 hooks，因此不在监测范围内。

在命令提示符或 PowerShell 中运行当前 `rbar.exe` 即可安装或移除 hooks：

```powershell
rbar.exe --install-agent-hooks
rbar.exe --remove-agent-hooks
```

- 安装会合并写入 `%USERPROFILE%\.claude\settings.json`（若设置了 `CLAUDE_CONFIG_DIR` 则使用该目录）和 `%USERPROFILE%\.codex\hooks.json`（若设置了 `CODEX_HOME` 则使用该目录），保留已有设置与 hooks，只在文件已存在时先生成 `.rbar-<时间戳>.bak` 备份。重复执行不会重复添加；rbar 移动路径后重新安装会替换旧的 rbar hook 命令。不会修改 `Codex` 的 `config.toml` 或 `notify`。
- hooks 调用 `"<rbar.exe 绝对路径>" --agent-hook claude|codex`。若当前会话已启动，需要重启 Claude Code / Codex 后才会加载新 hooks。Codex 还需要在 `/hooks`，或桌面端 `Settings → Hooks / Review hooks` 中信任 rbar hooks（修改配置后需重新信任）。
- 移除命令只删除 rbar 添加的 handlers，保留其他 hooks 和配置；若 `hooks.json` 仅包含 rbar hooks 则删除该文件。移除时也会立即清空 rbar 的 AI 会话状态。
- 状态事件与持久化会话位于 `%LOCALAPPDATA%\rbar\agents\`（`events\` 与 `sessions.json`）。hook 助手只提取事件名、会话 ID、当前目录名、模型名等白名单元数据并原子写入本地事件文件，不联网、不监听端口，也不保存提示词、transcript、工具参数或回复内容。
- 事件映射：`SessionStart` → 空闲，`UserPromptSubmit` → 运行中，`PermissionRequest` 以及需要输入的 `Notification`（`agent_needs_input`、`elicitation_dialog`、`permission_prompt`）→ 待确认，`Stop` → 空闲并触发完成闪烁，`StopFailure` → 出错，`Interrupt` → 空闲，`SessionEnd` → 移除会话。运行中超过 2 小时会退化为空闲，会话超过 24 小时会被清理。

## 项目结构

```text
src/
├── main.rs          # 程序入口：AI hook CLI、DPI 与窗口参数
├── app.rs           # 应用状态及主栏、开始面板、时钟/Magpie/AI 弹窗的显示协调
├── agent_hooks.rs   # Claude Code / Codex hooks 安装、移除与事件助手
├── tray.rs          # 托盘图标、更新菜单与图标绘制
├── updates.rs       # 更新检查、下载校验、更新助手与静默安装
├── platform/        # Windows 平台适配：AppBar、输入法状态
├── ui/              # 界面组件：顶部栏、弹窗基类、时钟/Magpie/AI 弹窗、系统指标
└── integrations/    # 外部数据与系统操作：AI 会话状态、开始菜单快捷方式、GlazeWM 连接、holiday-cn 缓存、Magpie 状态与 SSE 流
```

## 开发与打包

在 Windows 上安装 Rust stable、MSVC C++ 构建工具和 Windows SDK，在仓库根目录执行以下命令。

```powershell
cargo run --locked
cargo test --locked
cargo build --locked --release --target x86_64-pc-windows-msvc
```

安装 Inno Setup 6.7.4 后运行 `.\installer\package.ps1`，可用 `-Compiler` 指定 `ISCC.exe` 路径。生成的安装包、便携 ZIP、单文件便携版和 `latest.json` 位于 `dist\`。

推送与 `Cargo.toml` 版本号一致的标签（例如 `v0.1.0`）会触发 [Release 工作流](https://github.com/Serein-sz/rbar/actions/workflows/release.yml)。工作流先检查格式、Clippy 和测试，通过后构建 Windows x64 版本并发布安装文件、更新清单与 SHA-256 校验清单。
