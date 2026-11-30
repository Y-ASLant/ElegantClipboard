use super::{Event, worker::Worker};
use anyhow::{Result, anyhow};
use chrono::{Local, NaiveDate};
use std::time::{Duration, Instant};

const MAX_CLOCK_INTERVAL: u64 = 30;

pub(super) struct TodoClock {
    day: NaiveDate,
    next_reminder: Option<i64>,
    refresh: bool,
    wake_at: Instant,
}

impl TodoClock {
    pub(super) fn new() -> Self {
        Self {
            day: Local::now().date_naive(),
            next_reminder: None,
            refresh: true,
            wake_at: Instant::now(),
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.refresh = true;
        self.wake_at = Instant::now();
    }

    pub(super) fn tick(&mut self, worker: &Worker) -> Result<()> {
        let monotonic = Instant::now();
        if monotonic < self.wake_at {
            return Ok(());
        }
        // Bound retries for genuine database errors; normal ticks never query
        // SQLite until a task changes or its cached reminder becomes due.
        self.wake_at = monotonic + Duration::from_secs(5);
        let now = Local::now();
        if self.day != now.date_naive() {
            self.day = now.date_naive();
            worker
                .events
                .send_blocking(Event::TodoDayChanged)
                .map_err(|_| anyhow!("窗口已关闭"))?;
        }
        if self.refresh {
            self.next_reminder = if worker.preferences.todo_preference()?.enabled {
                worker.history.next_todo_reminder_at()?
            } else {
                None
            };
            self.refresh = false;
        }
        let now = now.timestamp();
        if self.next_reminder.is_some_and(|next| next <= now) {
            self.refresh = true;
            let due = worker.history.claim_due_todo_reminders(now)?;
            if !due.is_empty() {
                worker
                    .events
                    .send_blocking(Event::TodoReminders(due))
                    .map_err(|_| anyhow!("窗口已关闭"))?;
            }
            self.next_reminder = worker.history.next_todo_reminder_at()?;
            self.refresh = false;
        }
        let delay = self.next_reminder.map_or(MAX_CLOCK_INTERVAL, |next| {
            next.saturating_sub(now).clamp(1, MAX_CLOCK_INTERVAL as i64) as u64
        });
        self.wake_at = monotonic + Duration::from_secs(delay);
        Ok(())
    }
}
