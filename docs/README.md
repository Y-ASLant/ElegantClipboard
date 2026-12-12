# GPUI 工程文档

本目录记录 ElegantClipboard GPUI 应用的架构决策、Windows 功能状态和验证证据。

- [变更日志](CHANGELOG.md)：从 GPUI 重构版 2.0.0 开始的版本记录。
- [跨平台 GPUI 应用状态](WINDOWS_MVP.md)：当前实现、依赖、运行方式、验证命令与限制。
- [UI 规范](UI_GUIDELINES.md)：GPUI 界面样式与交互约定。
- [Windows 独立包说明](WINDOWS_PACKAGE_README.txt)：ZIP 制品的运行与数据目录说明。
- [技术决策](decisions/0001-windows-gpui.md)：GPUI 和 gpui-kit 的选择依据。
- [技术决策 0002](decisions/0002-native-fidelity-transient-merge.md)：原生格式保真、瞬时过滤、同文合并与 blob 存储。
- [技术决策 0003](decisions/0003-core-paste-parity.md)：恢复剪贴板、去重策略、文本转换、按格式粘贴与条目备注。
- [技术决策 0004](decisions/0004-sequence-paste.md)：多选记录逐条序列粘贴的设计与快捷键。
- [设置窗口分组与布局方案](proposals/settings-layout.md)：九页设置已按三段侧栏和独立「关于」组织；当前交互见 [界面规范](UI_GUIDELINES.md)。
- [主题层次与操作反馈](proposals/theme-feedback.md)：未实现。恢复焦点环、控件高度和弹簧，并分开材质模式下的分隔线与卡片描边。设置布局方案不包含这些。
- [跨平台正确性修复验证](evidence/cross-platform-correctness-2026-10-27.md)：平台能力、粘贴目标与请求归属、格式编码和延迟采集修复的验证范围。
- [默认数据目录迁移验证](evidence/data-directory-migration-2026-10-27.md)：历史记录。当前版本不再搬迁旧数据目录或开机启动项。
- [普通文件仅保存路径](evidence/file-paths-only-2026-10-27.md)：移除文件副本、启动清理及旧备份兼容行为。
- [首次引导布局与动效](evidence/onboarding-motion-2026-10-27.md)：beta.9 四步动态预览的历史验证。
- [首次使用与配置引导](evidence/onboarding-setup-2026-10-28.md)：快捷键、复制粘贴教程、初始偏好与原生窗口验证。
- [全应用主题与动效](evidence/chakra-theme-2026-10-28.md)：Chakra 风格的原生组件统一、可调圆角与Windows实机验证。
- [项目质量与重构评估](evidence/project-quality-review-2026-10-31.md)：重构前的源码、CI 与设计取舍评估。
- [质量重构验证](evidence/quality-refactor-2026-10-31.md)：协议、粘贴状态、偏好、测试迁移和发布门槛的实现验证。
- [macOS 右键菜单透明宿主修复](evidence/macos-menu-transparency-2026-11-05.md)：原生窗口样式、Retina 坐标修复及待实机验收范围。
- [待办复用主页拖拽与预览](evidence/todo-shared-drag-2026-11-12.md)：共用原生预览窗口、指针会话、让位动效及 Windows 原生验收。
- `evidence/`：各项功能的历史验收记录。

当前仓库入口只有根 Cargo workspace；历史记录中出现的旧应用名称和路径仅用于说明迁移或兼容性测试，不是可构建入口。

## 模块边界与维护约束

依赖方向为 `clipboard-gpui -> clipboard-platform -> clipboard-core`，GPUI 可以直接调用核心层。业务校验、SQLite 和备份格式属于核心层；共享服务协议、剪贴板线程及各系统原生 API 属于平台层；窗口、托盘、交互状态和 GPUI Kit 组件属于界面层。

- 单个 `.rs` 文件最多 **640** 物理行（空行、注释、示例与测试均计入）；Cargo.lock、文档和构建产物不计入。`scripts/check-source-size.ps1` 是唯一检查入口（`$maximumLines = 640`，默认 `$WarnAt = 560`），由 `just check` 与 `.github/workflows/gpui.yml` 调用；纯 `cargo check` 不含此项。
- **拆分按职责内聚**，640 是 CI 硬兜底而非目标尺寸或均分依据。仓库总行数无上限。
- 行数信号与 PR 边界：
  - **< 560**：功能 PR 不顺手拆无关文件。
  - **560–640**（脚本 `Write-Warning`，不 fail）：下一功能前先开独立 refactor PR 按职责切开；禁止在功能 diff 里夹带无关拆分。
  - **将 > 640**：同 PR 必须先拆到职责边界，否则 CI 失败。
- 拆分粒度：一个模块一个变化理由（协议 / 渲染 / 事件 / 测试夹具等）。同一类型可在职责明确的私有子模块中分别实现方法；跨模块可见性只开放到实际需要的父模块，**不为拆文件扩大 `pub` 或 crate 公共 API**。
- 反模式：按行数均分或编号分片（`foo_1.rs`）；用 `include!` 把大文件藏进外部文本；仅为过线把测试挪到无关目录；预拆仍在共同演化、尚无稳定边界的逻辑。
- 测试与对应业务模块就近组织，共用必要的隔离 fixture。
- 删除代码前确认生产调用、测试用途、资源引用及兼容导入路径。历史验收记录不是死代码，不因重构删除；旧版 ZIP 导入仍是受支持功能。

结构检查命令：

```powershell
.\scripts\check-source-size.ps1
```

### 核心层

| 路径（相对 `crates/clipboard-core/src`） | 职责 |
|---|---|
| `database/mod.rs`、`schema.rs` | 连接生命周期、初始化、维护及 schema |
| `database/migrations.rs` | 仅当表已是 1.2.10 且没有 2.0 表时补 `note`；其他旧结构拒绝打开且不改库 |
| `database/repository.rs`、`repository/` | 记录模型与查询条件；查询、写入、保留策略分别实现 |
| `database/groups.rs`、`settings.rs` | 分组和设置仓储 |
| `preferences.rs`、`preferences/types.rs` | 设置键与持久化；设置值类型、默认值和校验 |
| `preferences/snapshot.rs`、`preferences/backup.rs` | 启动偏好的类型化快照；复用偏好键常量的备份过滤，不更改存储键或格式 |
| `backup_common.rs::check_central_directory_names` | 新旧 ZIP 共用原始目录项去重与数量校验，避免依赖合并同名条目后漏检 |
| `backup.rs`、`backup_common.rs`、`import.rs`、`legacy_backup.rs`、`legacy_migration.rs` | GPUI 备份、1.2.10 ZIP 导入、升级后清理 UI 状态 |
| 各模块的 `tests.rs` / `tests/` | 就近维护的隔离业务测试；仓储测试按记录、查询、保留、分组及设置分类 |

旧数据库只支持从 main 分支已发布的 **1.2.10** 直接升级。保留原 `is_pinned` 作为普通列表置顶；只为当时已收藏且已置顶的记录初始化 `is_favorite_pinned`。当前格式重开不再回填；不迁移早期版本或未发布的 2.0 开发库。旧版 ZIP 导入到新目录时按备份内容重写受管图片和图标引用。

### 平台层与共享服务

`clipboard-platform/src/service/` 保存三平台唯一的 Service、命令协议、队列和 Worker，避免复制数据库与偏好业务。`windows/` 保留 Windows 原生格式及剪贴板写回；`unix/` 实现 clipboard-rs 读写、数据目录隔离的本地 socket 单实例唤回及 Linux 文件 URI 处理。`macos/`、`linux/` 分别实现原生热键、来源、自动启动、外部点击、粘贴目标及拖放。

| 路径（相对 `crates/clipboard-platform/src`） | 职责 |
|---|---|
| `service/protocol.rs`、`service/lifecycle.rs` | 完整命令/事件协议、服务启动及线程关闭 |
| `service/capture.rs`、`service/read_content.rs`、`service/watcher.rs`、`service/queue.rs` | 采集快照、监听、有界队列和反馈背压 |
| `service/data.rs`、`service/file_actions.rs` | 数据目录、实例锁、导入恢复、占用统计及系统文件定位 |
| `service/worker/` | 共用命令分发、采集入库、历史、偏好、备份及快照 |
| `windows/read_formats.rs`、`windows/worker/`、`windows/privacy.rs` | Windows 格式保真、写回和隐私标记 |
| `unix/read_formats.rs`、`unix/clipboard.rs`、`unix/instance.rs`、`unix/file_list.rs` | Unix 剪贴板读写、单实例、本地文件 URI 编码与校验 |
| `linux/` | X11/XRes 来源、XTEST、XInput2、被动按键抓取、XDND/INCR 传输和 XDG 自动启动 |
| `macos/` | Carbon 快捷键、NSWorkspace 来源、NSEvent、NSDraggingSession、Accessibility 粘贴及 LaunchAgent |
| `sequence.rs`、`unix/x11_sequence.rs` | Windows 序列号、macOS changeCount、X11 XFixes generation 和 Wayland 内容身份 |
| `notification.rs`、`notification/` | Windows WinRT、macOS UserNotifications 与 Linux D-Bus 系统通知；由界面层在后台调用 |
| `service/tests/` | 三平台共用服务行为回归；Windows 图标与信号同步等专属夹具单独按平台编译 |

Windows 文件采集与写回校验共用 `windows/read_files.rs`：在当前线程创建专属消息窗口，用非空 HWND 打开会话后直接读取文件列表，避免同进程其他线程的 `OpenClipboard(NULL)` 会话关闭当前读取。主内容及隐私标记读取共用 `retry_clipboard_read`：遇到 `ERROR_ACCESS_DENIED`（5）或 `ERROR_CLIPBOARD_NOT_OPEN`（1418）时，在 250 ms 重试预算内重新执行完整读取；其他错误立即返回。读取外层不嵌套剪贴板 guard，快照仍由前后序列号校验防止混入不同次复制的内容。

Linux X11 采集内容与来源查询整体受前后 selection generation 校验保护；不以无关前台窗口冒充 clipboard owner。XDND 在释放鼠标后锁定目标和位置，等待最终响应期间不重新投放到另一窗口。Wayland 必须支持 data-control，按完整载荷轮询检测变化，不能区分相同内容的再次复制。

`window_effect.rs` 提供当前系统的真实材质能力及降级策略，不覆盖已保存的偏好；Windows DWM、macOS 模糊和 Linux 不透明分别由 GPUI 原生层应用。

复制协议统一为 `Command::Copy { id, mode, purpose }` 与 `Command::Merge { ids, purpose }`。`CopyMode` 指定格式/转换，`CopyPurpose` 区分普通复制和带请求编号的回贴；成功回执与失败分类使用同一目的信息，不再维护成对的 `*ForPaste` 命令。核心合并结果 `MergedContent.text` 始终包含按选中顺序合并的文本，Windows 和 Unix 写回共用这一契约。`Service.initial_preferences` 持有核心层 `PreferenceSnapshot`，启动数据警告仍独立保存。

### GPUI 界面层

`crates/clipboard-gpui/src/design_system.rs` 集中配置主题语义色、字体、圆角与动效，`visual.rs` 管理应用布局和内容动画。`crates/clipboard-gpui/src/ui.rs` 保留共享视图状态和动作声明；入口、渲染及交互实现位于私有 `ui/` 子模块，不改变 `main.rs` 的 `ui::run` 调用。

GPUI 原生分派在 `main.rs` 按目标选择 `windows/` 或 `unix/`；Unix 的窗口实现分别在 `macos/` 和 `linux/`，浮窗几何在 `popup_geometry.rs` 共用。`ui/`、`state.rs`、`visual.rs` 和 `window_effect.rs` 由三平台共用，不直接调用 Win32。音效的 `Sound` 枚举、启停判定与 WAVE 合成位于三平台共用的 `sound_core.rs`，`windows/` 与 `unix/` 的 `sound.rs` 只保留各自播放后端。`capabilities.rs` 将 Wayland、粘贴按键和音效能力映射到设置说明与禁用状态。

`tray.rs` 共用托盘菜单与事件，`linux/tray.rs` 负责 Linux 宿主检测；Linux GTK 事件在 GPUI 前台任务中分派。`unix/` 使用真实窗口目标、剪贴板身份和修饰键校验控制自动粘贴，macOS 的 `Cmd+V` 需要辅助功能授权。平台限制和本机构建命令见根 README。

| `ui/` 模块 | 职责 |
|---|---|
| `startup`、`view_init`、`window_lifecycle`、`window_render` | 应用启动、状态初始化、窗口生命周期及主窗口渲染 |
| `events`、`history_events`、`preference_events`、`shortcut_events` | 平台事件路由和各领域状态更新 |
| `navigation`、`history_list`、`history_card`、`row_actions`、`row_menu` | 列表导航、虚拟列表、卡片、按钮及上下文菜单 |
| `list_surface` | 历史与待办的独立列表渲染边界、搜索工具栏缓存；辅助功能活跃时保留完整语义树 |
| `drag`、`drag_visual`、`external_drag`、`external_drag/preview` | 历史与待办共用的拖拽会话、命中与让位动效、原生预览浮窗；历史条目另有窗口外传输载荷 |
| `todo_drag`、`todo_card`、`todo_layout`、`todo_motion`、`todos` | 待办虚拟列表、筛选索引与实测行高缓存、排序命令及完成状态变化动效；拖拽复用共用会话与预览 |
| `selection`、`groups`、`confirmation` | 批量选择、分组及确认交互 |
| `editor_actions`、`editor_window`、`file_cards` | 按需加载文本编辑、独立编辑窗口、备注保存及文件卡片信息；主窗口无整页预览 |
| `hover_lifecycle`、`hover_window` | 悬停请求、浮窗生命周期和内容 |
| `settings_window`、`settings_*` | 设置窗口与按功能划分的页面；快捷键、过滤、音效、悬停和关于独立实现 |
| `shortcuts`、`shortcut_labels`、`paste_actions`、`storage`、`data_import` | 快捷键注册与显示、受控粘贴、数据占用与恢复到独立目录 |
| `paste_coordinator`、`paste_requests`、`paste_delivery`、`sequence` | 私有粘贴状态、请求代次、原生投递及序列适配；序列队列与单条投递并存，投递阶段由 `wait` 是否已消费区分 |
| `image_assets`、`thumbnail_cache` | 可见范围图片资源、后台缩略图与纹理生命周期 |
| `onboarding`、`onboarding_shortcut`、`onboarding_practice`、`onboarding_favorites`、`onboarding_preferences` | 首次引导的步骤与导航、真实快捷键配置、隔离的搜索粘贴及拖拽收藏练习、初始偏好 |
| `favorite_drop`、`content`、`presentation` | 主列表与引导共用的收藏落点、主界面内容布局、主题及本地化展示 |

历史列表按固定网格取页（256 行/页）。启动快照和切换分组的首页都受页宽限制；总行数用于滚动几何，不等于常驻条目数。未加载的行按单行高估算，显示骨架占位。可见范围及预取余量决定需要哪些页，滑过整张列表不会保留所有条目。

`Command::Query` 携带 `offset`/`limit`。普通回执按绝对偏移合并，结构变更使旧位置失效；拖拽期间推迟处理的回执也遵守这一顺序。悬停和定位使用绝对行号，不按已加载条目重新编号。切换分组时保留旧视口，新分组首页到达后再滚顶替换；这不会消除首次解码未缓存图片的等待。

从收藏返回「全部」时，同一分组和搜索条件的全部首页在点击时恢复，不等待数据库再返回一次。收藏中的采集、删除等变更随收藏快照一起更新这份首页；普通翻页不重复读取全部。后台查询仍负责同步当前操作的作用域。

纯状态算法在 `state.rs`，行为测试在 `state/tests.rs`；UI 专属布局、拖拽和预览测试在所属子模块。`ui/thumbnail_cache.rs` 最多并发解码两张缩略图，校验外部文件版本和过期结果。离屏缩略图按字节与条数预算淘汰，缓存命中时切回分组无需再次解码。`ui/image_assets.rs` 管理可见范围、拖动引用和纹理回收；直接渲染原文件的动图在条目驻留期间保留 GPUI 原图资产。隐藏窗口后收紧缓存预算，悬停预览与复制仍用原图。

拖拽性能验证（Windows）：GPUI 包 107 项测试通过、1 项交互桌面测试忽略；构建、Clippy、格式与 640 行检查通过。隔离原生窗口使用 2,000 条混合行高待办，可访问树中仅出现约 7–9 个可见及预绘制行；已验证排序持久化、滚动、搜索、窗口变窄后的换行、完成待办及完整文本 OLE 外拖。非激活窗口下以每秒 20 次指针步进采样 60 次，浮窗位置跟随延迟中位数约 4.6ms、P95 约 7.9ms，未抢接收窗口焦点；该数据不是渲染帧率，也不是修改前后对比。未在 macOS、Linux 或混合 DPI 下实机测量。连接辅助功能时重建子树是当前 GPUI 缓存不重放语义节点的兼容处理，虚拟列表仍生效。

确认操作仅由 `HistoryConfirmation` 表示当前类型与分组作用域，保存中的状态仍按操作分别保留。普通偏好使用 `PendingPref<T>`，仅在保存成功后替换生效值；快捷键注册回滚、语言和显示布局等副作用仍由专用处理器负责。窗口隐藏复用清理与隐藏动作，各入口的保护条件不合并。

正文、待办独立编辑窗口与主窗口备注共用互斥编辑会话。保存中编辑窗口被释放时，保留会话等待回执；失败后仅清理已失去窗口的会话，仍打开的编辑器保留草稿供重试。拖拽预览在拖拽结束后隐藏复用，主视图释放时销毁，失去主视图的拖拽任务不再操作旧预览句柄。

历史卡片优先展示非空备注，在底部信息行标注「备注」，标题不加前缀图标。清空备注即恢复原摘要；图片缩略图和文件类型始终保留。搜索仅命中原文或文件路径时，备注下方显示一行带高亮的命中片段。备注只改变卡片展示，不替换悬停预览、复制或粘贴的数据。

`PasteCoordinator` 统一持有目标、复制请求、快捷槽位请求、合并状态和序列队列；窗口显隐、失焦、剪贴板替换与回执通过转换方法更新，不由各入口直接修改内部字段。GPUI 适配器保留执行任务与原生窗口副作用；正常回贴隐藏不等同于用户取消。状态回归覆盖取消后重入、旧成功/失败回执、序列首条归属、推进等待和合并释放。

### 发布质量门槛

`gpui.yml` 同时用于分支 CI 与 `workflow_call`。标签发布先检查版本，再对同一提交执行三平台检查、测试、原生剪贴板/窗口冒烟和打包；草稿发布只下载这次质量门槛产出的包，不重新构建。Windows 同时启动构建目录与 ZIP 解压后的程序，macOS 从 DMG 内启动，Linux 使用私有 Xvfb。Linux 打包同时产出 `.tar.gz`、`.deb` 和 `.rpm`，并在打包脚本内核对安装路径、版本和关键依赖。

`scripts/run-ci-command.ps1` 保存完整命令输出及真实退出码，失败不转换为成功；CI 使用 `always()` 上传 `target/ci-logs/`。历史失败日志访问受限时不能仅凭本地成功宣称修复。

### 可重复测量

运行 `cargo run -p clipboard-core --example measure_history --release --locked`，在临时数据库生成 10000 条确定性文本记录（其中 10 条为 1 MiB），输出首页、ASCII 搜索、中文搜索及未命中查询的 p50/p95。测量范围是预热后的核心列表读取加计数，不包含 UI 防抖、worker 排队或绘制。默认自动清理数据；如需原生浏览同一数据，可追加一个尚不存在的数据目录路径，程序拒绝覆盖已有目录。样本关闭主唤出热键并完成引导；原生验收须设置 `ELEGANTCLIPBOARD_NO_MONITOR=1`（GUI 无命令行参数）。

已运行实例的常驻采样复用 `scripts/measure-gpui-idle.ps1`。短时 CPU/内存采样不代表长期稳定性、图片滚动帧率或跨显示器验收。

Windows 隔离剪贴板示例使用空名称窗口站，因此实际复用登录会话窗口站，而不是每次创建私有剪贴板。示例以命名互斥量拒绝并发运行；它仍不写入交互桌面 `WinSta0` 的剪贴板。启动服务前，示例会将两个自定义测试格式加入临时数据库的采集名单，保持“读取全部格式”关闭，以验证名单内原生格式的采集和写回。

