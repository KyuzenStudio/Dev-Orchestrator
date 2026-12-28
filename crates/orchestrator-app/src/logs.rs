use crate::{config::Project, process::Stream};
use aho_corasick::{AhoCorasick, MatchKind};
use orchestrator_core::Endpoint;
use regex::Regex;
use std::{
    borrow::Cow,
    collections::VecDeque,
    sync::{LazyLock, Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn strip_ansi(text: &str) -> Cow<'_, str> {
    static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;:]*m").unwrap());
    ANSI.replace_all(text, "")
}

fn reported_endpoint(text: &str) -> Option<Endpoint> {
    static LISTENER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:listening (?:on|at)|running (?:on|at)|server (?:started )?at|local|network)(?:\s*:\s*|\s+)(\S+)").unwrap()
    });
    if !text.contains(':') {
        return None;
    }
    let plain = strip_ansi(text);
    if let Some(found) = LISTENER.captures(&plain) {
        let prefix = plain[..found.get(0)?.start()]
            .trim_end()
            .to_ascii_lowercase();
        if prefix.ends_with("not") || prefix.ends_with("not yet") {
            return None;
        }
        return Endpoint::parse(&found[1]);
    }
    Endpoint::parse(plain.trim())
}

#[test]
fn recognizes_server_announcements_not_requests() {
    for (line, expected) in [
        (
            "      Now listening on: https://localhost:7010",
            "https://localhost:7010",
        ),
        (
            "  - Local:   \x1b[32mhttp://localhost:\x1b[1m3000\x1b[0m/",
            "http://localhost:3000",
        ),
        (
            "➜ Network: http://192.168.1.8:5173/",
            "http://192.168.1.8:5173",
        ),
        ("Listening on 0.0.0.0:3030", "http://127.0.0.1:3030"),
        ("http://[::1]:5000", "http://[::1]:5000"),
    ] {
        assert_eq!(
            reported_endpoint(line).unwrap().browser_url().as_deref(),
            Some(expected)
        );
    }
    for line in [
        "GET http://localhost:7777",
        "not listening on 127.0.0.1:4000",
        "Local: file://localhost:1234",
        "Listening on http://localhost:80@evil.test",
        "Now listening on: http://localhost:•",
    ] {
        assert!(reported_endpoint(line).is_none(), "{line}");
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Debug)]
pub struct Line {
    pub seq: u64,
    pub service: String,
    pub stream: Stream,
    pub timestamp: u64,
    pub text: String,
}

#[derive(Default)]
struct Ring {
    lines: VecDeque<Line>,
    bytes: usize,
    seq: u64,
}

pub struct Logs {
    ring: Mutex<Ring>,
    secrets: AhoCorasick,
}

impl Logs {
    pub fn new(project: &Project) -> Self {
        let inherited = std::env::vars_os().filter_map(|(name, value)| {
            let name = name.to_string_lossy().to_uppercase();
            [
                "TOKEN",
                "SECRET",
                "PASS",
                "KEY",
                "CREDENTIAL",
                "CONNECTION",
                "DATABASE_URL",
                "AUTH",
                "COOKIE",
            ]
            .iter()
            .any(|part| name.contains(part))
            .then(|| value.to_string_lossy().into_owned())
        });
        let values = project
            .services
            .iter()
            .flat_map(|service| service.env.values().cloned())
            .chain(inherited);
        let patterns: Vec<_> = values
            .flat_map(|value| {
                value
                    .split(['\r', '\n'])
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        let secrets = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(patterns)
            .unwrap();
        Self {
            ring: Mutex::default(),
            secrets,
        }
    }

    pub fn push(&self, id: &str, stream: Stream, text: &str) {
        self.record(id, stream, text, None);
    }

    pub(crate) fn record(
        &self,
        id: &str,
        stream: Stream,
        text: &str,
        discovery: Option<&OnceLock<Endpoint>>,
    ) {
        let mut safe = String::with_capacity(text.len());
        if stream == Stream::System {
            safe.push_str(text);
        } else {
            self.secrets
                .replace_all_with(text, &mut safe, |_, _, output| {
                    output.push('•');
                    true
                });
            if let Some(slot) = discovery
                && slot.get().is_none()
                && let Some(endpoint) = reported_endpoint(&safe)
            {
                let _ = slot.set(endpoint);
            }
        }
        let mut ring = self.ring.lock().unwrap();
        ring.seq += 1;
        let seq = ring.seq;
        ring.bytes += safe.len();
        ring.lines.push_back(Line {
            seq,
            service: id.to_owned(),
            stream,
            timestamp: now(),
            text: safe,
        });
        while ring.lines.len() > 1000 || ring.bytes > 512 * 1024 {
            ring.bytes -= ring.lines.pop_front().unwrap().text.len();
        }
    }

    pub fn since(&self, cursor: u64) -> (u64, u64, Vec<Line>) {
        let ring = self.ring.lock().unwrap();
        let dropped = ring.seq - ring.lines.len() as u64;
        let lines = ring
            .lines
            .iter()
            .skip(cursor.saturating_sub(dropped) as usize)
            .cloned()
            .collect();
        (ring.seq, dropped, lines)
    }
}
