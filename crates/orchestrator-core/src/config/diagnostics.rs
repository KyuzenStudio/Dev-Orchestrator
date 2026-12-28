use super::{Config, Project, parse_error};
use crate::error::Error;
use serde::{Deserialize, de::IgnoredAny};
use std::{collections::BTreeMap, ops::Range, path::PathBuf};
use toml::Spanned;

#[derive(Debug)]
pub struct Diagnostic {
    pub range: Range<usize>,
    pub message: String,
}

pub(super) struct Issue {
    pub service: Option<usize>,
    pub field: &'static str,
    pub error: Error,
}

#[derive(Deserialize)]
struct Locations {
    version: Spanned<IgnoredAny>,
    name: Spanned<IgnoredAny>,
    services: Spanned<Vec<BTreeMap<Spanned<String>, Spanned<IgnoredAny>>>>,
}

impl Locations {
    fn span(&self, issue: &Issue) -> Option<Range<usize>> {
        if let Some(index) = issue.service {
            let fields = self.services.get_ref().get(index)?;
            let (key, value) = fields
                .iter()
                .find(|(key, _)| key.get_ref() == issue.field)?;
            return Some(key.span().start..value.span().end);
        }
        match issue.field {
            "version" => Some(self.version.span()),
            "name" => Some(self.name.span()),
            "services" => Some(self.services.span()),
            _ => None,
        }
    }
}

fn visible_range(text: &str, span: Range<usize>) -> Range<usize> {
    let start = text.floor_char_boundary(span.start.min(text.len()));
    let end = text.ceil_char_boundary(span.end.min(text.len()));
    if start < end && !text[start..end].contains(['\r', '\n']) {
        return start..end;
    }
    let before = text[..start].trim_end();
    let anchor = if text[start..].starts_with(['\r', '\n']) || start == text.len() {
        before.len()
    } else {
        start
    };
    let left = text[..anchor].rfind('\n').map_or(0, |offset| offset + 1);
    let right = text[anchor..]
        .find(['\r', '\n'])
        .map_or(text.len(), |offset| anchor + offset);
    left..right
}

pub fn analyze(root: PathBuf, text: &str) -> Vec<Diagnostic> {
    if text.len() > super::MAX_BYTES {
        return vec![Diagnostic {
            range: 0..0,
            message: super::SIZE_LIMIT.into(),
        }];
    }
    let config: Config = match toml::from_str(text) {
        Ok(config) => config,
        Err(error) => {
            let range = visible_range(text, error.span().unwrap_or_default());
            return vec![Diagnostic {
                range,
                message: parse_error(text, error).message,
            }];
        }
    };
    let Err(issues) = Project::validate(root, config) else {
        return Vec::new();
    };
    let locations = toml::from_str::<Locations>(text).ok();
    let mut diagnostics: Vec<_> = issues
        .into_iter()
        .map(|issue| {
            let span = locations
                .as_ref()
                .and_then(|locations| locations.span(&issue));
            Diagnostic {
                range: span.map_or(0..0, |span| visible_range(text, span)),
                message: issue.error.message,
            }
        })
        .collect();
    diagnostics.sort_by_key(|issue| issue.range.start);
    diagnostics
}
