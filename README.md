# ElegantClipboard

[English](README_EN.md) · [下载](https://github.com/Y-ASLant/ElegantClipboard/releases) · [更新日志](docs/CHANGELOG.md) · [反馈](https://github.com/Y-ASLant/ElegantClipboard/issues)

Windows、macOS 和 Linux 原生剪贴板管理器。历史保存在本机，支持搜索、分组、收藏和置顶。

## 快速上手

在目标应用按 `Alt+C` 唤出历史，输入关键词，按 `↑` / `↓` 选择，`Enter` 粘贴。从托盘打开时仅复制。快捷键可在「设置 → 快捷键」修改。

| 操作 | 用法 |
| --- | --- |
| 按来源筛选 | 点击卡片上的应用图标或名称，或用搜索栏内的漏斗按钮查找应用。点 `×` 清除，重新唤出时自动重置。 |
| 多选粘贴 | 勾选多条后合并粘贴，或选择序列粘贴，按 `Ctrl+Shift+G` 依次发送下一条。 |
| 拖出复制 | 拖动已选卡片，纯文本按列表顺序合并，图片和文件分别导出。按住 `Ctrl` 起拖，每条文本单独生成 `.txt`。 |
| 文本处理 | 右键转换大小写、驼峰或 Slugify，不改原文。启用翻译后可在卡片下查看译文。 |
| 待办 | 编辑 Markdown、插图、设提醒。将待办拖出面板即可创建桌面便签。 |
| 桌面通知 | 默认开启全部通知，在顶部居中显示。可在「设置 → 通知」按类别关闭。复制和粘贴音效默认关闭。 |

## 数据与隐私

- 可从托盘暂停采集，或在「设置 → 采集」按内容类型、来源应用过滤。普通文件只记路径，移动或删除原件后无法从历史恢复。
- **升级前先导出备份。** 在「设置 → 存储」导入 1.2.10 的 ZIP 或恢复新版备份，会替换当前保存位置的历史与媒体并重启。
- WebDAV 默认要求 HTTPS。可信局域网可在保存时确认使用 HTTP，仅对该地址生效，登录凭据可能被窃取。服务器同时提供 Digest 和 Basic 时优先使用 Digest。上传会覆盖远端快照，下载会合并到本地。
- 同步使用独立的端到端加密口令。可移植设置默认不同步，启用后也不包含登录密码、翻译密钥和代理凭据。
- **1.x 已停止维护。** 如果用过旧版或未加密预览版同步，请停用旧客户端，轮换相关密码和 API Key，按[迁移步骤](docs/README.md#旧版同步迁移)清理服务器明文数据。
- 在「设置 → 翻译」开启翻译并录制划词快捷键。在其他应用中选中文字，按下并松开快捷键。在线翻译会将原文发送给所选服务。
- Windows、macOS 和 X11 会先直接读取选区。应用只支持复制时，会尝试临时复制并恢复原剪贴板。无法安全备份时会跳过复制。Linux 选区和 macOS 临时复制的原文需先确认再发送。

## 平台差异

| 平台 | 安装与限制 |
| --- | --- |
| Windows x64 | 安装 `-setup.exe` 或解压整个 ZIP。将普通文本拖到桌面可生成 `.txt`。 |
| macOS | 打开 DMG，将应用拖入「应用程序」。自动粘贴和划词翻译需要辅助功能权限。 |
| Linux X11 | 提供 DEB、RPM 和 tar.gz。需要 Vulkan 驱动。划词翻译通过 XRes 校验来源，临时复制使用 `Ctrl+Insert`，与自动粘贴一样依赖 XTEST。 |
| Linux Wayland | 采集需要 data-control。划词翻译还需主选区支持和 GlobalShortcuts 门户授权，快捷键以桌面分配为准。只能拖出文件，不支持模拟复制、自动粘贴、全局唤出、来源识别和精确定位。 |

Windows 也可通过 WinGet 或 Scoop 安装：

```powershell
winget install --id Y-ASLant.ElegantClipboard -e
```

```powershell
scoop bucket add elegantclipboard https://github.com/Y-ASLant/ElegantClipboard
scoop install elegantclipboard
```

[从源码运行与验证](docs/README.md#构建与验证) · [MIT 许可证](LICENSE)
