# 平台层边界与后台任务

## 状态

已采用。

## 决策

暂不把 `clipboard-platform` 拆成多个 Cargo crate。`Service` 协议、凭据、平台适配和三种系统能力共享同一组命令、事件、停止信号和数据库句柄；拆成 crate 会把稳定边界扩大为跨 crate API，并不能减少运行时耦合。

在现有 crate 内按职责拆分：

- `service/protocol/`：命令、事件和基础协议类型。
- `service/worker/commands/`：历史、设置和维护命令分发。
- 历史 Worker 只串行处理 SQLite 历史写入和剪贴板状态。
- 更新、翻译和 WebDAV 的网络/文件长任务各自在命名线程运行，完成后直接投递事件；历史 Worker 不再轮询翻译任务，也不等待 WebDAV 任务完成。

## 后果

保留 `clipboard-platform` 作为平台边界，避免引入仅为分层而存在的转发 crate。若未来需要独立发布或独立替换某项能力，再以真实消费者为依据拆成 crate；当前内部模块已经提供足够的职责隔离。
