use crate::{
    app::{RowStatus, SpendStatus, SubagentRow},
    model::{ModelKey, ThreadId},
    ui::{
        conversation::usage::{spend_label, tokens_label},
        workspace::projects::unix_seconds,
    },
};

pub const MISSING: &str = "—";
pub const EMPTY_TITLE: &str = "No Subagents yet";
pub const EMPTY_CAN_START: &str = "This Conversation's agent can start Subagents; each appears here while it runs and after it reports.";
pub const DEFAULT_MODEL: &str = "Harness default";
pub const DEFAULT_EFFORT: &str = "Default effort";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Running,
    Earlier,
}

impl Section {
    pub const ALL: [Self; 2] = [Self::Running, Self::Earlier];

    pub fn of(status: RowStatus) -> Self {
        match status {
            RowStatus::Starting | RowStatus::Running => Self::Running,
            RowStatus::Queued
            | RowStatus::Completed
            | RowStatus::Stopped
            | RowStatus::Failed
            | RowStatus::Unknown => Self::Earlier,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Running => 0,
            Self::Earlier => 1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Earlier => "Earlier",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubagentList {
    running: Vec<SubagentRow>,
    earlier: Vec<SubagentRow>,
    selected: Option<ThreadId>,
}

impl SubagentList {
    pub fn set_rows(&mut self, rows: Vec<SubagentRow>) {
        let previous = self.selected_position();
        let (running, mut earlier): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .enumerate()
            .partition(|(_, row)| Section::of(row.status) == Section::Running);
        earlier.sort_by(|(a_ix, a), (b_ix, b)| {
            let settled = |row: &SubagentRow| row.settled_at.as_deref().and_then(unix_seconds);
            settled(b).cmp(&settled(a)).then_with(|| b_ix.cmp(a_ix))
        });
        self.running = running.into_iter().map(|(_, row)| row).collect();
        self.earlier = earlier.into_iter().map(|(_, row)| row).collect();
        if self.selected.is_some_and(|id| self.position(id).is_none()) {
            self.selected = previous
                .map(|(_, flat)| flat.min(self.len().saturating_sub(1)))
                .and_then(|flat| self.flat(flat))
                .map(|row| row.thread);
        }
        if self.selected.is_none() {
            self.selected = self.flat(0).map(|row| row.thread);
        }
    }

    pub fn section(&self, section: Section) -> &[SubagentRow] {
        match section {
            Section::Running => &self.running,
            Section::Earlier => &self.earlier,
        }
    }

    pub fn len(&self) -> usize {
        self.running.len() + self.earlier.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn rows(&self) -> impl Iterator<Item = &SubagentRow> {
        self.running.iter().chain(&self.earlier)
    }

    pub fn row(&self, section: Section, row_ix: usize) -> Option<&SubagentRow> {
        self.section(section).get(row_ix)
    }

    pub fn position(&self, thread: ThreadId) -> Option<(Section, usize)> {
        Section::ALL.into_iter().find_map(|section| {
            self.section(section)
                .iter()
                .position(|row| row.thread == thread)
                .map(|row_ix| (section, row_ix))
        })
    }

    pub fn selected(&self) -> Option<&SubagentRow> {
        let (section, row_ix) = self.position(self.selected?)?;
        self.row(section, row_ix)
    }

    pub fn selected_index(&self) -> Option<(Section, usize)> {
        self.position(self.selected?)
    }

    pub fn select(&mut self, section: Section, row_ix: usize) {
        if let Some(row) = self.row(section, row_ix) {
            self.selected = Some(row.thread);
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.is_empty() {
            return;
        }
        let current = self.selected_position().map_or(0, |(_, flat)| flat);
        let last = self.len() as isize - 1;
        let target = (current as isize + delta).clamp(0, last) as usize;
        self.selected = self.flat(target).map(|row| row.thread);
    }

    pub fn select_edge(&mut self, last: bool) {
        let target = if last {
            self.len().saturating_sub(1)
        } else {
            0
        };
        self.selected = self.flat(target).map(|row| row.thread);
    }

    pub fn running_count(&self) -> usize {
        self.rows().filter(|row| row.status.running()).count()
    }

    pub fn has_ticking_rows(&self) -> bool {
        self.rows()
            .any(|row| row.status.running() && row.started_at.is_some())
    }

    pub fn total_spend_label(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let (mut total, mut known, mut at_least) = (0u64, false, false);
        let (mut unavailable, mut missing) = (false, false);
        for row in self.rows() {
            match row.tokens {
                Some(SpendStatus::Complete(tokens)) => {
                    total = total.saturating_add(tokens.total());
                    known = true;
                }
                Some(SpendStatus::Partial(tokens)) => {
                    total = total.saturating_add(tokens.total());
                    known = true;
                    at_least = true;
                }
                Some(SpendStatus::NoneYet) => {}
                Some(SpendStatus::Unavailable) => {
                    at_least = true;
                    unavailable = true;
                }
                None => {
                    at_least = true;
                    missing = true;
                }
            }
        }
        Some(match (known, unavailable, missing) {
            (true, _, _) => tokens_label(total, at_least),
            (false, true, _) => spend_label(SpendStatus::Unavailable),
            (false, false, true) => MISSING.to_owned(),
            (false, false, false) => spend_label(SpendStatus::NoneYet),
        })
    }

    fn selected_position(&self) -> Option<(Section, usize)> {
        let (section, row_ix) = self.position(self.selected?)?;
        Some((
            section,
            match section {
                Section::Running => row_ix,
                Section::Earlier => self.running.len() + row_ix,
            },
        ))
    }

    fn flat(&self, flat_ix: usize) -> Option<&SubagentRow> {
        self.rows().nth(flat_ix)
    }
}

pub fn empty_hint(start_reason: Option<&str>) -> &str {
    start_reason.unwrap_or(EMPTY_CAN_START)
}

pub fn title(row: &SubagentRow) -> &str {
    match row.title.trim() {
        "" => MISSING,
        title => title,
    }
}

pub fn status_label(status: RowStatus) -> &'static str {
    match status {
        RowStatus::Starting => "Starting",
        RowStatus::Running => "Running",
        RowStatus::Queued => "Queued",
        RowStatus::Completed => "Completed",
        RowStatus::Stopped => "Stopped",
        RowStatus::Failed => "Failed",
        RowStatus::Unknown => "Unknown",
    }
}

pub fn model_label(model: Option<&ModelKey>) -> &str {
    model.map_or(DEFAULT_MODEL, |model| model.id.as_str())
}

pub fn effort_label(effort: Option<&str>) -> &str {
    effort.unwrap_or(DEFAULT_EFFORT)
}

pub fn token_label(tokens: Option<SpendStatus>) -> String {
    tokens.map_or_else(|| MISSING.to_owned(), spend_label)
}

pub fn elapsed_label(row: &SubagentRow, now: i64) -> String {
    let started = row.started_at.as_deref().and_then(unix_seconds);
    let ended = if row.status.running() {
        Some(now)
    } else {
        row.settled_at.as_deref().and_then(unix_seconds)
    };
    match (started, ended) {
        (Some(started), Some(ended)) => compact_elapsed((ended - started).max(0)),
        _ => MISSING.to_owned(),
    }
}

fn compact_elapsed(seconds: i64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3_600, seconds / 60 % 60),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Follow {
    seen: usize,
    opened: bool,
}

impl Follow {
    pub fn new(count: usize) -> Self {
        Self {
            seen: count,
            opened: false,
        }
    }

    pub fn observe(&mut self, count: usize, running: bool) -> bool {
        if !running {
            self.opened = false;
        }
        let open = running && count > self.seen && !self.opened;
        self.seen = count;
        self.opened |= open;
        open
    }
}

#[cfg(test)]
mod tests;
