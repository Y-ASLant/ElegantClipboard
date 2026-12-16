use super::super::super::{CapturedClipboard, source_app};
use super::super::queue::CommandPermit;
use anyhow::Result;
use clipboard_core::NativeFormatCapture;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// 瞬时内容确认窗口时长。
pub(crate) const TRANSIENT_WINDOW: Duration = Duration::from_millis(300);
/// pending 上限：超过后立即确认最旧条目（退化为旧行为，不丢数据）。
pub(crate) const MAX_PENDING: usize = 8;
/// 确认重读的最大尝试次数。
pub(crate) const MAX_ATTEMPTS: u8 = 3;
/// 重读失败后的顺延间隔。
const RETRY_DELAY: Duration = Duration::from_millis(250);
/// 到期判定允许的调度误差；超出后不能把当前变化等同于窗口内覆盖。
const CONFIRMATION_GRACE: Duration = Duration::from_millis(50);

pub(crate) struct PendingCapture {
    pub(crate) sequence: u32,
    pub(crate) content: CapturedClipboard,
    pub(crate) extra: Vec<NativeFormatCapture>,
    pub(crate) formats: Vec<String>,
    pub(crate) source: Option<source_app::SourceApp>,
    pub(crate) silent: bool,
    /// 原始瞬时确认窗口结束时间；重试顺延不会改变该截止点。
    pub(crate) window_end: Instant,
    /// 下一次确认时间；仅在重读失败时顺延。
    pub(crate) due: Instant,
    pub(crate) attempts: u8,
    _permit: Option<CommandPermit>,
}

/// 300ms 瞬时内容确认窗口。
///
/// 划词工具/Excel 碎片会快速改写剪贴板再还原：条目到期时若序列号已变，
/// 重读当前内容判定——为空（被还原）或不同（被取代）则丢弃，相同则照常入库。
/// 被自身写回（粘贴回贴）取代的条目仍入库，避免「复制后立刻从本应用粘贴」丢数据。
/// 若 watcher 到窗口结束后才看到替代内容，或 worker 繁忙导致确认明显延迟，
/// 则无法证明变化发生在窗口内，必须保守入库而不是丢弃合法复制。
pub(crate) struct TransientWindow {
    pending: VecDeque<PendingCapture>,
}

impl PendingCapture {
    pub(in crate::service) fn hold_permit(mut self, permit: CommandPermit) -> Self {
        self._permit = Some(permit);
        self
    }
}

pub(crate) enum PollOutcome {
    /// 内容应入库（载荷在配对的 PendingCapture 中）。
    Deliver,
    /// 内容被瞬时覆盖或还原，丢弃。
    Discard,
}

/// 确认重读的结果：(剪贴板序列号, 当前内容, 格式名, 内容是否不可判定)。
/// `undecidable` 为 true 时载荷不可信（读取可能静默失败），不能凭它判定条目被取代。
pub(crate) type ConfirmationRead = (u32, Option<CapturedClipboard>, Vec<String>, bool);

impl TransientWindow {
    pub(crate) fn new() -> Self {
        Self {
            pending: VecDeque::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// 登记一条待确认采集；溢出时立即返回应入库的最旧条目。
    pub(crate) fn push(&mut self, entry: PendingCapture) -> Vec<PendingCapture> {
        let mut immediate = Vec::new();
        while self.pending.len() >= MAX_PENDING {
            if let Some(oldest) = self.pending.pop_front() {
                immediate.push(oldest);
            }
        }
        self.pending.push_back(entry);
        immediate
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.pending.front().map(|entry| entry.due)
    }

    /// 取出到期条目并判定。`reread` 在 CaptureState 临界区内重读当前剪贴板，
    /// 返回 (序列号, 当前内容, 格式名, 内容是否不可判定)。`sequence_observed_at`
    /// 提供 watcher 首次看到某个序列号的时间，用来区分窗口内覆盖与确认延迟后的合法复制。
    /// 同一批次内缓存首次重读结果：序列号未变时后续条目直接复用，避免重复全量读取。
    /// 序列号未变时载荷不可信（读取可能静默失败），条目照常入库，不比较内容。
    pub(crate) fn poll_due(
        &mut self,
        now: Instant,
        ignored_sequence: u32,
        sequence_observed_at: &dyn Fn(u32) -> Option<Instant>,
        reread: &mut dyn FnMut() -> Result<ConfirmationRead>,
    ) -> Vec<(PendingCapture, PollOutcome)> {
        let mut results = Vec::new();
        let mut cached = None;
        while self.pending.front().is_some_and(|front| front.due <= now) {
            let mut entry = self.pending.pop_front().expect("checked front above");
            let outcome = {
                let read = cached.get_or_insert_with(|| reread().map_err(|_| ()));
                match read {
                    Ok((current, content, formats, undecidable)) => {
                        if *current == entry.sequence {
                            // 确认读可能补上首次快照漏掉的格式名；空结果不覆盖已有名称。
                            if !formats.is_empty() {
                                entry.formats.clone_from(formats);
                            }
                            PollOutcome::Deliver
                        } else if ignored_sequence != 0 && *current == ignored_sequence {
                            // 自身写回是另一份剪贴板，不采用它的格式名。
                            PollOutcome::Deliver
                        } else {
                            let replacement_in_window = sequence_observed_at(*current).map_or(
                                now.saturating_duration_since(entry.window_end)
                                    <= CONFIRMATION_GRACE,
                                |seen_at| seen_at < entry.window_end,
                            );
                            if replacement_in_window {
                                match content {
                                    // 读取无法判定内容（图片格式不可读等），保守保留。
                                    _ if *undecidable => PollOutcome::Deliver,
                                    // 内容为空/不同：被还原或取代，丢弃。
                                    None => PollOutcome::Discard,
                                    Some(current_content) if *current_content == entry.content => {
                                        entry.formats.clone_from(formats);
                                        PollOutcome::Deliver
                                    }
                                    Some(_) => PollOutcome::Discard,
                                }
                            } else {
                                // worker 被阻塞后，当前变化可能已经发生在确认窗口之外。
                                // 剪贴板管理器宁可多保留一次，也不能把合法复制误判成覆盖。
                                PollOutcome::Deliver
                            }
                        }
                    }
                    Err(()) => {
                        entry.attempts += 1;
                        if entry.attempts >= MAX_ATTEMPTS {
                            PollOutcome::Discard
                        } else {
                            entry.due = now + RETRY_DELAY;
                            self.pending.push_back(entry);
                            continue;
                        }
                    }
                }
            };
            results.push((entry, outcome));
        }
        results
    }

    /// 退出时清空全部未确认条目（<300ms 窗口内，重启后无损失）。
    pub(crate) fn drain(&mut self) {
        self.pending.clear();
    }
}

pub(crate) fn new_pending(
    sequence: u32,
    content: CapturedClipboard,
    extra: Vec<NativeFormatCapture>,
    formats: Vec<String>,
    source: Option<source_app::SourceApp>,
    silent: bool,
    now: Instant,
) -> PendingCapture {
    PendingCapture {
        sequence,
        content,
        extra,
        formats,
        source,
        silent,
        window_end: now + TRANSIENT_WINDOW,
        due: now + TRANSIENT_WINDOW,
        attempts: 0,
        _permit: None,
    }
}

#[cfg(test)]
mod tests;
