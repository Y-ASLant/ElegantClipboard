# ElegantClipboard

[English](README_EN.md) · [下载](https://github.com/Y-ASLant/ElegantClipboard/releases) · [更新日志](docs/CHANGELOG.md) · [反馈问题](https://github.com/Y-ASLant/ElegantClipboard/issues)

适用于 Windows、macOS 和 Linux 的原生剪贴板管理器。历史记录保存在本机，可选 WebDAV 同步。

## 快速上手

- 在目标应用按 `Alt+C` 打开历史，输入关键词搜索，按 `↑` / `↓` 选择，按 `Enter` 粘贴。通过托盘打开时只能复制。
- 多选后可合并粘贴，或按勾选顺序逐条粘贴。序列粘贴时，按 `Ctrl+Shift+G` 发送下一条。
- 在「设置 → 快捷键」修改快捷键或绑定快速粘贴槽位。

## 功能

- **剪贴板**：搜索文本、链接、富文本、图片和文件路径。支持分组、收藏、置顶、备注和悬停预览。
- **拖出复制**：拖动已选卡片，文本按列表顺序合并，图片和文件分别导出。按住 `Ctrl` 起拖，每条文本单独生成 `.txt`。
- **采集过滤**：按内容类型或来源应用过滤。可搜索运行中的应用并批量添加规则。
- **翻译与待办**：支持划词翻译、Markdown 待办和提醒。将待办拖出面板即可创建桌面便签。
- **备份与迁移**：在「设置 → 存储」查看数据目录、导出备份或导入 1.2.10 的旧版 ZIP。

普通文件只记录原路径，移动或删除原件后无法从历史恢复。编辑 HTML 记录会将其保存为纯文本。

## 平台差异

| 平台 | 使用说明 |
| --- | --- |
| Windows | 可用安装包或便携 ZIP。将文本卡片拖到桌面即可生成 `.txt` 文件。 |
| macOS | 自动粘贴需要辅助功能权限。 |
| Linux X11 | 需要图形会话和 Vulkan 驱动，自动粘贴依赖 XTEST。 |
| Linux Wayland | 采集需要合成器支持 data-control。不支持全局快捷键、自动粘贴、来源识别和精确定位。 |

## 从源码运行

使用 Rust 1.100+。Windows 需要 MSVC，macOS 需要 Xcode Command Line Tools，Linux 依赖见 [Ubuntu 构建配置](.github/workflows/gpui.yml)。

```sh
cargo run -p ElegantClipboard --locked
```

[工程文档](docs/README.md) · [构建与验证](docs/WINDOWS_MVP.md#验证命令) · [MIT 许可证](LICENSE)
