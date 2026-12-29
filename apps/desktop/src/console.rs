use gpui_kit::*;
use orchestrator_app::{Output, logs::Line};
use orchestrator_core::Stream;
use regex::{Regex, RegexSet};
use std::{
    cell::OnceCell,
    collections::{BTreeSet, VecDeque},
    rc::Rc,
    sync::LazyLock,
};

pub const MUTED: u32 = 0x969faa;
pub const SUCCESS: u32 = 0x64dfbc;
pub const WARNING: u32 = 0xffc76a;
pub const ERROR: u32 = 0xff8494;
pub const TEXT: u32 = 0xdce1e8;
pub const BLUE: u32 = 0x88b5ff;

fn color(stream: Stream, text: &str) -> u32 {
    if stream == Stream::System && text.starts_with("Stopped unexpectedly.") {
        return ERROR;
    }
    static RULES: LazyLock<RegexSet> = LazyLock::new(|| {
        RegexSet::new([
        r"(?i)^(fatal|critical|crit|panic|unhandled exception)\b",
        r"(?i)^(err(or)?|fail(ed|ure)?|exception|target down|untrusted host key|unexpected exit|could not start|blocked|logreadfailed|stop failed|lost process status)\b|^[⨯✖×❌]",
        r"(?i)^(warn(ing)?|retrying|reconnecting|disconnected|paused|verify host|stoptimeout|skipped an output line)\b|^⚠",
        r"(?i)^(debug|dbug|trace|trce|verbose)\b",
        r"(?i)\b(authentication failed|connection (refused|failed|reset)|failed to|access denied|permission denied|timed out|econnrefused|eaddrinuse)\b|\b[a-z]+(error|exception):",
        r"(?i)\bnot (yet )?(ready|connected|listening)\b",
        r"(?i)^(success(ful(ly)?)?|connected|ready|(now )?listening|compiled successfully|build succeeded|server (ready|listening))\b|^[✓✔✅]",
        r"(?i)^(info(rmation)?|connecting|starting|stopped)\b|^[ℹ○]",
    ]).unwrap()
    });
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)^\s*(\[?(\d{4}-\d\d-\d\d[T ])?\d\d:\d\d:\d\d([.,]\d+)?Z?\]?\s+)?(sshcon:\s*)?\[?",
        )
        .unwrap()
    });
    match RULES.matches(&PREFIX.replace(text, "")).iter().next() {
        Some(0) => 0xff556e,
        Some(1 | 4) => ERROR,
        Some(2 | 5) => WARNING,
        _ if stream == Stream::System => 0xb9a1ff,
        Some(3) => MUTED,
        Some(6) => SUCCESS,
        Some(7) => BLUE,
        _ => TEXT,
    }
}

pub struct Row {
    pub line: Line,
    pub stamp: String,
    color: OnceCell<u32>,
    lowercase: OnceCell<String>,
}

pub fn utc(timestamp: u64) -> String {
    let seconds = timestamp / 1000;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

impl Row {
    pub fn color(&self) -> u32 {
        *self
            .color
            .get_or_init(|| color(self.line.stream, &self.line.text))
    }

    fn new(mut line: Line) -> Self {
        if line.text.contains('\x1b') {
            line.text = orchestrator_app::logs::strip_ansi(&line.text).into_owned();
        }
        let stamp = utc(line.timestamp);
        Self {
            color: OnceCell::new(),
            lowercase: OnceCell::new(),
            stamp,
            line,
        }
    }
}

pub struct Console {
    pub(crate) rows: VecDeque<Rc<Row>>,
    pub selected: BTreeSet<u64>,
    pub service: Option<String>,
    pub stream: Option<Stream>,
    pub paused: bool,
    pub follow: bool,
    pub dropped: u64,
    cursor: u64,
    pub scroll: UniformListScrollHandle,
}

impl Default for Console {
    fn default() -> Self {
        Self {
            rows: VecDeque::new(),
            selected: BTreeSet::new(),
            service: None,
            stream: None,
            paused: false,
            follow: true,
            dropped: 0,
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
        }
    }
}

impl Console {
    pub fn append(&mut self, output: Output) {
        let previous = self.cursor;
        if let Some(last) = output.lines.last() {
            self.cursor = self.cursor.max(last.seq);
        }
        self.dropped = self.dropped.max(output.dropped);
        self.selected.retain(|seq| *seq > output.dropped);
        while self
            .rows
            .front()
            .is_some_and(|row| row.line.seq <= output.dropped)
        {
            self.rows.pop_front();
        }
        self.rows.extend(
            output
                .lines
                .into_iter()
                .filter(|line| line.seq > previous || previous == 0)
                .map(|line| Rc::new(Row::new(line))),
        );
        if self.follow {
            self.scroll.scroll_to_bottom();
        }
    }
    pub fn visible(&self, search: &str) -> Vec<Rc<Row>> {
        let query = search.to_lowercase();
        self.rows
            .iter()
            .filter(|row| {
                self.service
                    .as_ref()
                    .is_none_or(|id| *id == row.line.service)
                    && self.stream.is_none_or(|stream| stream == row.line.stream)
                    && (query.is_empty()
                        || row
                            .lowercase
                            .get_or_init(|| row.line.text.to_lowercase())
                            .contains(&query))
            })
            .cloned()
            .collect()
    }
    pub fn copy(&self, search: &str) -> String {
        self.visible(search)
            .into_iter()
            .filter(|row| self.selected.is_empty() || self.selected.contains(&row.line.seq))
            .map(|row| {
                format!(
                    "{} {} {:?} {}",
                    row.stamp, row.line.service, row.line.stream, row.line.text
                )
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    }
    pub fn clear(&mut self) {
        self.rows.clear();
        self.selected.clear();
    }
}
