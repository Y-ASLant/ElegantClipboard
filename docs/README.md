# 工程指南

[使用说明](../README.md) · [更新日志](CHANGELOG.md) · [界面规范](UI_GUIDELINES.md) · [Windows 随包说明](WINDOWS_PACKAGE_README.txt) · [历史验收记录](evidence/)

## 构建与验证

使用与 [CI](../.github/workflows/gpui.yml) 一致的稳定版 Rust 和仓库中的 `Cargo.lock`。Windows 使用 MSVC，macOS 安装 Xcode Command Line Tools，Linux 按 CI 配置安装系统依赖。打包脚本使用 PowerShell 7。

```sh
cargo run -p ElegantClipboard --locked
```

安装 `just` 后可在仓库根目录运行以下[任务](../.justfile)：

| 命令 | 用途 |
| --- | --- |
| `just check` | 源码行数、rustfmt、Cargo 检查、Clippy（警告视为错误） |
| `just test` | 运行锁定依赖的工作区测试。无桌面的 Linux 用 `dbus-run-session -- xvfb-run -a just test`。 |
| `just build` | 优化构建，输出到 `target/release/` |
| `just package` | 在 Windows x64 生成 ZIP 和 NSIS 安装包 |
| `just package-unix` | 在 macOS 生成 DMG，或在 Linux 生成 tar.gz、DEB 和 RPM。Linux 需 `dpkg-dev`、`rpm`。 |

手动验证原生界面时，先隔离数据目录并关闭自动采集。在单独的 PowerShell 会话运行：

```powershell
$env:ELEGANTCLIPBOARD_DATA_DIR = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$env:ELEGANTCLIPBOARD_NO_MONITOR = '1'
cargo run -p ElegantClipboard --locked
```

自动启动冒烟可另外设置 `ELEGANTCLIPBOARD_SMOKE_TEST=1`。应用会打开「存储」页并自动退出。关闭自动采集不阻止手动复制；需要验证真实剪贴板读写时，Windows 使用 `isolated_clipboard_smoke`，它拒绝写入 `WinSta0`，且不可并发运行。`history_click_preserves_external_foreground_and_allows_explicit_activation` 会启动记事本并移动鼠标，只在隔离交互桌面运行。

## 模块边界与维护约束

依赖方向为 `clipboard-gpui → clipboard-platform → clipboard-core`。界面也可直接使用核心层；核心层不能调用 GPUI 或系统 API。

| 目录（相对 `crates/`） | 职责与入口 |
| --- | --- |
| `clipboard-core/src/database/` | SQLite 连接、迁移、索引、查询、分组与保留策略 |
| `clipboard-core/src/preferences/` | 偏好类型、启动快照、备份白名单。持久化键在 `preferences.rs`。 |
| `clipboard-core/src/` | `backup.rs`、`legacy_backup.rs` 处理新旧 ZIP；`merge.rs`、`text_transform.rs`、`webdav.rs` 处理内容和同步数据。 |
| `clipboard-platform/src/service/` | 三平台共用 `Service`。`protocol/` 定义按领域拆分的命令和回执，`lifecycle.rs` 管理启动、后台线程和关闭，`worker/` 串行处理历史写入；更新、翻译和 WebDAV 的长任务在独立线程完成。 |
| `clipboard-platform/src/translation/` | 翻译配置、Google/Microsoft 网页翻译适配器，以及 OpenAI、Anthropic、Gemini 协议的请求和响应解析；不承载界面状态。 |
| `clipboard-platform/src/` | `drag_content.rs` 准备外拖数据；`windows/`、`macos/`、`linux/` 封装系统能力，`unix/` 共享剪贴板读写。 |
| `update-manifest/` | 更新清单格式、通道和版本校验、Ed25519 验签及 `sign-update` 发布工具。 |
| `clipboard-gpui/src/` | `main.rs` 按目标分派原生窗口；`tray.rs` 处理托盘，`state.rs` 管理历史，`design_system.rs`、`visual.rs` 管理样式。 |
| `clipboard-gpui/src/ui/` | `startup`、`view_init`、`events` 管理生命周期；`history_*`、`todo_*`、`settings_*` 分别负责列表、待办和设置。 |

桌面界面使用 GPUI Kit 1.1 和官方 GPUI 0.3.0 后端。Markdown 编辑器 0.7 直接依赖 Kit 1.x，与应用共用同一套组件和运行时，无需本地补丁。

- Rust 文件不设固定物理行数上限。源码边界按职责划分，避免让单个模块同时承担协议、状态、渲染和系统调用；[check-source-size.ps1](../scripts/check-source-size.ps1) 仅统计源码规模，不阻断构建。
- 按职责划分协议、状态、渲染和系统调用。禁止按行数编号分片、用 `include!` 规避模块边界、只挪测试凑行数或为拆分扩大公共 API。
- 测试就近维护，覆盖行为、边界、持久化与失败恢复，不固定文案或控件接线。历史验收记录只说明当时的版本与环境。

## 关键行为

**采集与存储**

- 文本以及富文本的各表示合计上限为 1 MiB。PNG 上限 50 MiB、2500 万像素。每条文件记录最多 256 个路径，编码后最多 1 MiB，不保存普通文件副本。
- 启用去重时，默认分组里的同文记录可合并不同格式。编辑正文不会把旧格式关联到新正文；再次采集或从 WebDAV 下载时，只有正文仍相同才复用这类关联。
- Wayland 按格式和内容识别变化。应用写回不入库，但会更新采集基准。例如先复制 A，再从面板复制 B，回到原应用重新复制 A 仍能采集。两次检查之间未观察到的变化无法区分。
- 保留天数和每组数量分别以 `0` 表示不限，仅清理未置顶且未收藏的记录。删除记录先提交数据库，再清理未被引用的受管附件，不能删除外部原件。
- 旧版兼容基线为 1.2.10。由早期版本升级后导出的 ZIP 可保留额外字段和原生剪贴板格式；导入时恢复历史、分组、媒体及额外原生格式，跳过废弃字段、旧设置和 `staged` 副本，不修改原 ZIP。新版 ZIP 也包含可备份设置。导入和恢复会替换当前数据并重启，移动保存位置才需要空目录。
- 「存储 → 整理」压缩当前数据库。若程序所在目录与当前保存位置不同，会自动识别 1.2.10 旧库，包括从早期版本升级后保留额外字段或旧分组表的库，无需先导入。确认后一次清理旧库、图片、图标、文件副本、旧配置、日志及旧版程序 `elegant-clipboard.exe`。旧库已清理时，可单独删除旧版程序，不动其他文件。选择「保留」不会改写旧库，也不影响当前库的整理。
- 新备份使用 v3，恢复兼容 v1–v3，包括旧 GPUI 测试版（如 `v2.0.0-beta.8`）导出的备份。原地升级前请保留备份；结构不匹配的数据库不会被强制升级。

**标点快捷键**

在「设置 → 快捷键」中录制或输入组合键；划词快捷键在「设置 → 翻译」中录制。以下两行按美式键盘键位一一对应：

```text
原键   `  -  =  [  ]  \  ;  '  ,  .  /
Shift  ~  _  +  {  }  |  :  "  <  >  ?
```

例如 `` Alt+` `` 也可写作 `Alt+Backquote`，`Ctrl+?` 会保存为 `Ctrl+Shift+/`，`Ctrl++` 会保存为 `Ctrl+Shift+=`。这些写法按同一按键检查冲突。仍须搭配有效修饰键，不能只按 `Shift`。Wayland 全局绑定以桌面授权结果为准。

**复制、粘贴与外拖**

- `Command::Copy` 的 `mode` 选择格式或文本转换；`CopyPurpose` 区分普通复制与带编号的粘贴请求，`Command::Merge` 复用同一机制。`PasteCoordinator` 管理目标、请求代次和序列队列，不接受过期回执。
- 投递前核对目标窗口和剪贴板身份。系统确认按键已发送不代表目标应用已插入内容；目标失效时不向新窗口粘贴。
- 「设置 → 快捷键 → 文本粘贴」默认选择「保留原格式」。选择「始终纯文本」后，对所有目标应用生效。
- 历史粘贴、快速粘贴和序列粘贴遵循以上设置。右键可临时选择原格式或指定格式，`Shift+Enter` 只粘贴纯文本。图片、文件和没有纯文本表示的记录仍按原格式粘贴；普通复制和历史记录不变。
- Windows 文件历史按复制处理，即使原操作是剪切，粘贴历史记录也不会重放剪切指令。网页内容按原格式或 HTML 粘贴时保留原选区和来源网址（如有）。
- 开启「粘贴后恢复原剪贴板」后，默认粘贴（包括按设置转为纯文本）和原格式粘贴发送成功后会短暂等待再尝试恢复。重新唤出面板会取消余下的序列，但不取消已投递条目的恢复。期间发生新复制则保留新内容。
- 窗口内排序不生成外拖载荷。拖出后由 Windows OLE、macOS AppKit、X11 XDND 或 Wayland 文件接口接管。临时导出只保留到接收方读取所需的宽限期或应用退出。

## WebDAV 安全

「设置 → 同步」默认要求证书有效的 HTTPS 地址。为每个远端目录设置独立的长口令，至少 12 个字符，不能使用 WebDAV 登录密码。其他设备必须使用相同的口令，建议保存在密码管理器中。口令不上传；遗失后只能用新的空目录重新同步。

- **仅限可信局域网**：输入 HTTP 地址并保存时，须明确接受登录凭据可能被窃取、流量可能被篡改的风险。确认只对本机保存的这一地址有效，也适用于定时上传。更换地址须重新确认，改用 HTTPS 或清空地址并保存即可撤销。同步内容仍需端到端加密。
- HTTP 仅直连本机、私有 IPv4 或 IPv6 唯一本地地址（ULA），不走应用代理，不跟随跳转。支持 `localhost`、单段主机名和 `.local`、`.lan`、`.home.arpa` 域名，所有解析结果都必须是本地地址。请勿将公网服务的 HTTPS 地址改成 HTTP。
- 同一时间只运行一个 WebDAV 任务。上传替换远端加密快照，下载合并本地历史。新增记录或空分组后，分组和历史列表会自动刷新。
- 设置同步默认关闭；启用后只传输[可移植偏好](../crates/clipboard-core/src/preferences/backup.rs)。剪贴板正文和选中的文件仍可能包含敏感内容。
- HTTPS 连接的普通文件读取可跟随最多 5 次 HTTPS 跳转，支持网盘的临时签名下载地址。跨源后不再发送 WebDAV 登录凭据，拒绝内网目标。使用本机代理或 TUN 时可识别 Fake-IP 域名映射，不接受直接指向虚拟 IP 的跳转。测试连接、写入、删除和清理前的条件读取仍不跟随跳转。请填写服务商提供的 WebDAV 地址，不要填写临时下载链接。
- 使用 Argon2id 派生密钥，XChaCha20-Poly1305 分块认证加密快照和附件。媒体文件名使用带密钥的摘要。服务端仍能看到对象大小、更新时间和重复访问；加密不能防止服务端删除或回滚整份快照。
- 本机由 Windows 凭据管理器、macOS 钥匙串或 Linux Secret Service 保存随机密钥。SQLite 中的连接凭据和翻译密钥使用该密钥加密。系统凭据库不可用时请解锁后重启；不会改为明文保存。**本地历史库和手动导出的 ZIP 不属于端到端加密范围**，请妥善保管。

### 旧版同步迁移

1. 停用所有旧客户端。1.x 已停止维护；若曾使用旧版 WebDAV，请在对应服务上更换 WebDAV 密码、翻译 API Key 和代理密码。升级不能撤回已上传的内容。
2. 先备份本地数据。保存可信的 HTTPS 连接，暂时不开启同步。如远端有缺失的历史，选择「导入旧版数据」，核对导入结果。旧包未加密、未经身份验证，只能手动导入历史和媒体，不导入设置。
3. 设置独立加密口令，启用并保存同步。上传后，在另一台设备验证下载。新格式与旧目录中的 `clipboard_sync.zip`、`media_map.json`、`media/` 分开，不会自动降级为明文。
4. 确认不再需要旧数据后，在原远端目录选择「清理旧版数据」。仅删除旧快照、索引及其引用的旧媒体，不递归删除目录。服务器必须提供强 ETag 并支持条件删除；文件被替换、旧索引损坏或存在未引用文件时，请手动核查。最后清空服务器回收站、旧版本和含敏感配置的历史备份。

## 发布

1. 用 `pwsh -File scripts/bump-version.ps1 <版本>` 更新工作区版本和锁文件。将用户可见变化写入 [更新日志](CHANGELOG.md)。
2. 确认签名密钥已配置，推送 `gpui` 和同一提交上的 `v<版本>` 标签。仅支持 `vX.Y.Z` 和 `vX.Y.Z-beta.N`，更新日志用 `## X.Y.Z · Stable · YYYY-MM-DD` 或对应的完整测试版号。**旧版客户端内置的 `UPDATER_TOKEN` 应视为已公开，不要复用或扩大权限。** 2.0.1 起不再使用该令牌。撤销旧令牌后，2.0.0 会尝试匿名检查，使用该令牌的 1.2.10 客户端则需手动升级。
3. [发布工作流](../.github/workflows/release.yml) 校验标签、运行三平台 CI，对同一提交的六个安装包和压缩包生成清单，签名并验包后创建草稿。核对九个附件（六个包、`latest.json`、`latest.json.sig`、`*-setup.exe.sha256`）和更新日志再发布。不要在签名后替换任何文件。正式版标为 Latest，测试版标为预发布。
4. 正式版发布后，[Scoop 工作流](../.github/workflows/scoop-bucket.yml)更新 `bucket/elegantclipboard.json`，[WinGet 工作流](../.github/workflows/winget-publish.yml)向 `microsoft/winget-pkgs` 提交清单 PR。自动发布和手动补发都使用对应 GitHub 正式版的发布日期和发布说明（正文 1–10000 字符）。提交前须配置独立的仓库密钥 `WINGET_TOKEN`，仅供 [WinGetCreate](https://github.com/microsoft/winget-create/blob/main/doc/token.md) 提交步骤使用，不要复用旧令牌。清单更新后再修改 README 的安装说明。

### 更新签名

- **首次配置**：发布维护者在可信的 Windows 电脑上用有仓库密钥管理权限的 GitHub CLI 登录，运行 `pwsh -File scripts/initialize-update-signing.ps1`。只提交 `assets/update-public-key.hex` 公钥。脚本拒绝覆盖现有密钥；常规发版无需再运行。私钥由 GitHub Actions 的 `UPDATE_SIGNING_KEY` 保存，仅在发布签名步骤提供给已构建的工具。限制发布标签和工作流的写入权限。
- **恢复**：`%LOCALAPPDATA%\\ElegantClipboard-Release\\update-signing-key.dpapi` 是 Windows 当前用户的加密备份，不可直接跨机使用。如果远端密钥丢失，在原用户环境执行 `pwsh -File scripts/initialize-update-signing.ps1 -Restore`，脚本核对公钥后再上传。不要把备份放入仓库。更换公钥会导致老客户端无法验证新版本，不能在每次发布时重新生成。
- **客户端**：2.0.1 起，正式版从 GitHub Releases 的 `latest/download/latest.json` 及 `.sig` 匿名获取清单；测试版仅用公开的 Releases Atom 源定位测试标签，再取该标签的清单。客户端先用内置公钥验证原始清单，再读取同通道版本和更新日志，不使用 GitHub REST API 或内置令牌。清单或签名缺失、校验失败时，不回退到未签名的自动更新。2.0.0 仍能用原来的安装包名称及 `.sha256` 文件更新，但不会验证新签名。
- **安装与手工验包**：Windows 在下载时和启动安装器前按签名清单校验大小和 SHA-256；macOS、Linux 仍从发布页手动安装。可将九个附件单独放在一个目录，使用可信源码中的公钥运行 `cargo run --locked -p update-manifest --bin sign-update -- verify 2.0.1 <附件目录> assets/update-public-key.hex` 验证所有包。清单签名不替代 Windows Authenticode 或 macOS 公证。

## 诊断与性能

- 数据目录的 `logs/` 保存 `application.log` 和 `panic.log`。分享日志前检查异常消息中的本地路径。CI 失败时查看 `quality-logs-*` 附件。
- `cargo run -p clipboard-core --example measure_history --release --locked` 在临时库测量列表和搜索，不包含界面绘制、输入防抖或后台排队。
- Windows 常驻采样用 `scripts/measure-gpui-idle.ps1 -ProcessId <PID> -OutputPath <CSV>`，不等同于滚动帧率测试。

## 设计决策

[GPUI 技术选型](decisions/0001-windows-gpui.md) · [格式保真与去重](decisions/0002-native-fidelity-transient-merge.md) · [复制与粘贴](decisions/0003-core-paste-parity.md) · [序列粘贴](decisions/0004-sequence-paste.md) · [平台边界与后台任务](decisions/0005-platform-boundaries.md)。
