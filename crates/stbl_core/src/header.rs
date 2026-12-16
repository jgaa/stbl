//! STBL header block parsing

use chrono::{DateTime, FixedOffset, Local, LocalResult, NaiveDate, NaiveDateTime, TimeZone};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub uuid: Option<Uuid>,
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub updated: Option<i64>,
    pub updated_disabled: bool,
    pub updated_fallback: Option<i64>,
    pub abstract_text: Option<String>,
    pub description: Option<String>,
    pub social_image: Option<String>,
    pub template: Option<TemplateId>,
    pub template_raw: Option<String>,
    /// Explicit page layout. Layout is intentionally independent from templates:
    /// a template may select a default layout, but an explicit layout wins.
    pub layout: Option<String>,
    pub content_type: Option<String>,
    pub menu: Option<String>,
    pub icon: Option<String>,
    pub banner: Option<String>,
    pub banner_credits: Option<String>,
    pub comments: Option<String>,
    pub part: Option<String>,
    pub sitemap_priority: Option<String>,
    pub sitemap_changefreq: Option<String>,
    pub llms_txt: bool,
    pub published: Option<i64>,
    pub is_published: bool,
    pub published_needs_writeback: bool,
    pub expires: Option<i64>,
    pub authors: Option<Vec<String>>,
    pub exclude_from_blog: bool,
}

impl Default for Header {
    fn default() -> Self {
        Self {
            uuid: None,
            title: None,
            tags: Vec::new(),
            updated: None,
            updated_disabled: false,
            updated_fallback: None,
            abstract_text: None,
            description: None,
            social_image: None,
            template: None,
            template_raw: None,
            layout: None,
            content_type: None,
            menu: None,
            icon: None,
            banner: None,
            banner_credits: None,
            comments: None,
            part: None,
            sitemap_priority: None,
            sitemap_changefreq: None,
            llms_txt: false,
            published: None,
            is_published: true,
            published_needs_writeback: false,
            expires: None,
            authors: None,
            exclude_from_blog: false,
        }
    }
}

impl Header {
    pub fn resolved_description(&self) -> Option<&str> {
        self.description
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                self.abstract_text
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
            })
    }

    pub fn resolved_updated(&self) -> Option<i64> {
        if self.updated_disabled {
            None
        } else {
            match (self.updated, self.updated_fallback) {
                (Some(updated), Some(fallback)) => Some(updated.max(fallback)),
                (Some(updated), None) => Some(updated),
                (None, Some(fallback)) => Some(fallback),
                (None, None) => None,
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownKeyPolicy {
    Error,
    Warn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderWarning {
    UnknownKey(String),
    InvalidSitemapPriority(String),
}

impl HeaderWarning {
    pub fn message(&self) -> String {
        match self {
            HeaderWarning::UnknownKey(key) => format!("unknown header key: {key}"),
            HeaderWarning::InvalidSitemapPriority(value) => {
                format!("invalid sitemap priority: {value}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderNotice {
    SitemapPriorityDefault,
}

impl HeaderNotice {
    pub fn message(&self) -> String {
        match self {
            HeaderNotice::SitemapPriorityDefault => {
                "sitemap-priority=-1 treated as default (unset)".to_string()
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateId {
    Landing,
    BlogIndex,
    Page,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderParseResult {
    pub header: Header,
    pub warnings: Vec<HeaderWarning>,
    pub notices: Vec<HeaderNotice>,
}

#[derive(Debug, Error)]
pub enum HeaderError {
    #[error("invalid social-image: {0}")]
    InvalidSocialImage(String),
    #[error("invalid header line: {0}")]
    InvalidLine(String),
    #[error("invalid header key: {0}")]
    InvalidKey(String),
    #[error("unknown header key: {0}")]
    UnknownKey(String),
    #[error("invalid uuid: {0}")]
    InvalidUuid(#[from] uuid::Error),
    #[error("invalid datetime for {key}: {value}")]
    InvalidDatetime { key: String, value: String },
    #[error("invalid sitemap priority: {0}")]
    InvalidSitemapPriority(String),
    #[error("invalid sitemap changefreq: {0}")]
    InvalidSitemapChangefreq(String),
    #[error("invalid boolean for {key}: {value}")]
    InvalidBool { key: String, value: String },
}

pub fn parse_header(
    input: &str,
    unknown_key_policy: UnknownKeyPolicy,
) -> Result<HeaderParseResult, HeaderError> {
    let mut header = Header::default();
    let mut warnings = Vec::new();
    let mut notices = Vec::new();
    let mut saw_published = false;
    for raw_line in input.lines() {
        if raw_line.trim().is_empty() {
            continue;
        }
        let trimmed_start = raw_line.trim_start();
        if trimmed_start.starts_with('#') {
            continue;
        }
        let line = strip_inline_comment(raw_line);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| HeaderError::InvalidLine(line.to_string()))?;
        let key = key.trim();
        if key != "llms.txt"
            && (key.is_empty()
                || !key
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'))
        {
            return Err(HeaderError::InvalidKey(key.to_string()));
        }
        let value = value.trim();
        match key {
            "uuid" => {
                if !value.is_empty() {
                    header.uuid = Some(Uuid::parse_str(value)?);
                }
            }
            "title" => header.title = non_empty(value),
            "tags" => header.tags = split_list(value),
            "updated" => {
                if value == "false" || value == "no" {
                    header.updated = None;
                    header.updated_disabled = true;
                } else {
                    header.updated = parse_datetime(value, key)?;
                    header.updated_disabled = false;
                }
            }
            "abstract" => header.abstract_text = non_empty(value),
            "description" => header.description = non_empty(value),
            "social-image" => {
                header.social_image = non_empty(value)
                    .map(|value| crate::open_graph::normalize_social_image(&value))
                    .transpose()
                    .map_err(|error| HeaderError::InvalidSocialImage(error.to_string()))?;
            }
            "template" => header.template_raw = non_empty(value),
            "layout" => header.layout = non_empty(value),
            "type" => header.content_type = non_empty(value),
            "menu" => header.menu = non_empty(value),
            "icon" => header.icon = non_empty(value),
            "banner" => header.banner = non_empty(value),
            "banner-credits" => header.banner_credits = non_empty(value),
            "comments" => header.comments = non_empty(value),
            "part" => header.part = non_empty(value),
            "sitemap-priority" => {
                header.sitemap_priority = parse_sitemap_priority(value, &mut warnings, &mut notices)
            }
            "sitemap-changefreq" => header.sitemap_changefreq = parse_sitemap_changefreq(value)?,
            "llms.txt" => header.llms_txt = parse_bool(value, key)?,
            "published" => {
                saw_published = true;
                if value.is_empty() {
                    header.published = None;
                    header.is_published = true;
                    header.published_needs_writeback = true;
                } else if value == "false" || value == "no" {
                    header.is_published = false;
                    header.published = None;
                    header.published_needs_writeback = false;
                } else {
                    header.published = parse_datetime(value, key)?;
                    header.is_published = true;
                    header.published_needs_writeback = false;
                }
            }
            "expires" => header.expires = parse_datetime(value, key)?,
            "author" => {
                let authors = split_list(value);
                header.authors = if authors.is_empty() {
                    None
                } else {
                    Some(authors)
                };
            }
            "exclude_from_blog" => {
                header.exclude_from_blog = parse_bool(value, key)?;
            }
            _ => {
                if unknown_key_policy == UnknownKeyPolicy::Warn {
                    warnings.push(HeaderWarning::UnknownKey(key.to_string()));
                } else {
                    return Err(HeaderError::UnknownKey(key.to_string()));
                }
            }
        }
    }

    if !saw_published {
        header.published_needs_writeback = true;
    }

    Ok(HeaderParseResult {
        header,
        warnings,
        notices,
    })
}

fn strip_inline_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    for (idx, byte) in bytes.iter().enumerate() {
        if *byte == b'#' && idx > 0 && bytes[idx - 1].is_ascii_whitespace() {
            return line[..idx].trim_end();
        }
    }
    line
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn parse_datetime(value: &str, key: &str) -> Result<Option<i64>, HeaderError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if let Ok(parsed) = DateTime::parse_from_rfc3339(trimmed) {
        return Ok(Some(parsed.timestamp()));
    }
    if let Ok(parsed) = DateTime::parse_from_rfc2822(trimmed) {
        return Ok(Some(parsed.timestamp()));
    }
    let explicit_offset_formats = [
        "%Y-%m-%d %H:%M:%S %:z",
        "%Y-%m-%d %H:%M:%S %z",
        "%Y-%m-%d %H:%M %:z",
        "%Y-%m-%d %H:%M %z",
        "%Y-%m-%dT%H:%M:%S%:z",
        "%Y-%m-%dT%H:%M:%S%z",
        "%Y-%m-%dT%H:%M%:z",
        "%Y-%m-%dT%H:%M%z",
    ];
    for format in explicit_offset_formats {
        if let Ok(parsed) = DateTime::parse_from_str(trimmed, format) {
            return Ok(Some(parsed.timestamp()));
        }
    }
    let naive_formats = [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
    ];
    if let Some((base, suffix)) = split_datetime_tz_suffix(trimmed) {
        if let Some(offset) = parse_tz_suffix(suffix) {
            for format in naive_formats {
                if let Ok(parsed) = NaiveDateTime::parse_from_str(base, format) {
                    let timestamp = match offset.from_local_datetime(&parsed) {
                        LocalResult::Single(value) => value.timestamp(),
                        LocalResult::Ambiguous(first, _) => first.timestamp(),
                        LocalResult::None => {
                            return Err(HeaderError::InvalidDatetime {
                                key: key.to_string(),
                                value: trimmed.to_string(),
                            });
                        }
                    };
                    return Ok(Some(timestamp));
                }
            }
            if let Ok(parsed) = NaiveDate::parse_from_str(base, "%Y-%m-%d") {
                let parsed =
                    parsed
                        .and_hms_opt(0, 0, 0)
                        .ok_or_else(|| HeaderError::InvalidDatetime {
                            key: key.to_string(),
                            value: trimmed.to_string(),
                        })?;
                let timestamp = match offset.from_local_datetime(&parsed) {
                    LocalResult::Single(value) => value.timestamp(),
                    LocalResult::Ambiguous(first, _) => first.timestamp(),
                    LocalResult::None => {
                        return Err(HeaderError::InvalidDatetime {
                            key: key.to_string(),
                            value: trimmed.to_string(),
                        });
                    }
                };
                return Ok(Some(timestamp));
            }
        }
    }
    for format in naive_formats {
        if let Ok(parsed) = NaiveDateTime::parse_from_str(trimmed, format) {
            return local_timestamp_from_naive(parsed, key, trimmed).map(Some);
        }
    }
    if let Ok(parsed) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        let parsed = parsed
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| HeaderError::InvalidDatetime {
                key: key.to_string(),
                value: trimmed.to_string(),
            })?;
        return local_timestamp_from_naive(parsed, key, trimmed).map(Some);
    }
    Err(HeaderError::InvalidDatetime {
        key: key.to_string(),
        value: trimmed.to_string(),
    })
}

fn local_timestamp_from_naive(
    parsed: NaiveDateTime,
    key: &str,
    original: &str,
) -> Result<i64, HeaderError> {
    match Local.from_local_datetime(&parsed) {
        LocalResult::Single(value) => Ok(value.timestamp()),
        LocalResult::Ambiguous(first, _) => Ok(first.timestamp()),
        LocalResult::None => Err(HeaderError::InvalidDatetime {
            key: key.to_string(),
            value: original.to_string(),
        }),
    }
}

fn split_datetime_tz_suffix(value: &str) -> Option<(&str, &str)> {
    let split_idx = value.rfind(char::is_whitespace)?;
    let (base, suffix) = value.split_at(split_idx);
    let base = base.trim_end();
    let suffix = suffix.trim_start();
    if base.is_empty() || suffix.is_empty() {
        return None;
    }
    let starts_like_tz = suffix.starts_with('+')
        || suffix.starts_with('-')
        || suffix.eq_ignore_ascii_case("utc")
        || suffix.eq_ignore_ascii_case("gmt")
        || suffix.to_ascii_uppercase().starts_with("UTC+")
        || suffix.to_ascii_uppercase().starts_with("UTC-")
        || suffix.to_ascii_uppercase().starts_with("GMT+")
        || suffix.to_ascii_uppercase().starts_with("GMT-")
        || suffix.chars().all(|ch| ch.is_ascii_alphabetic());
    if !starts_like_tz {
        return None;
    }
    Some((base, suffix))
}

fn parse_tz_suffix(value: &str) -> Option<FixedOffset> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    if matches!(upper.as_str(), "Z" | "UTC" | "GMT") {
        return FixedOffset::east_opt(0);
    }
    if let Some(rest) = upper.strip_prefix("UTC") {
        return parse_signed_offset(rest);
    }
    if let Some(rest) = upper.strip_prefix("GMT") {
        return parse_signed_offset(rest);
    }
    if upper.starts_with('+') || upper.starts_with('-') {
        return parse_signed_offset(&upper);
    }
    let seconds = match upper.as_str() {
        "UTC" | "GMT" => 0,
        "EST" => -5 * 3600,
        "EDT" => -4 * 3600,
        "CST" => -6 * 3600,
        "CDT" => -5 * 3600,
        "MST" => -7 * 3600,
        "MDT" => -6 * 3600,
        "PST" => -8 * 3600,
        "PDT" => -7 * 3600,
        "CET" => 1 * 3600,
        "CEST" => 2 * 3600,
        "EET" => 2 * 3600,
        "EEST" | "ESDT" => 3 * 3600,
        _ => return None,
    };
    FixedOffset::east_opt(seconds)
}

fn parse_signed_offset(value: &str) -> Option<FixedOffset> {
    if value.is_empty() {
        return FixedOffset::east_opt(0);
    }
    let sign = match value.as_bytes().first().copied() {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => return None,
    };
    let rest = &value[1..];
    if rest.is_empty() {
        return FixedOffset::east_opt(0);
    }
    let (hours, minutes) = if let Some((h, m)) = rest.split_once(':') {
        (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?)
    } else if rest.len() <= 2 {
        (rest.parse::<i32>().ok()?, 0)
    } else if rest.len() == 3 {
        (
            rest[..1].parse::<i32>().ok()?,
            rest[1..].parse::<i32>().ok()?,
        )
    } else if rest.len() == 4 {
        (
            rest[..2].parse::<i32>().ok()?,
            rest[2..].parse::<i32>().ok()?,
        )
    } else {
        return None;
    };
    if !(0..=23).contains(&hours) || !(0..=59).contains(&minutes) {
        return None;
    }
    let total = sign * ((hours * 3600) + (minutes * 60));
    FixedOffset::east_opt(total)
}

fn parse_sitemap_priority(
    value: &str,
    warnings: &mut Vec<HeaderWarning>,
    notices: &mut Vec<HeaderNotice>,
) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "-1" {
        notices.push(HeaderNotice::SitemapPriorityDefault);
        return None;
    }
    let parsed = trimmed
        .parse::<f32>()
        .map_err(|_| HeaderError::InvalidSitemapPriority(trimmed.to_string()));
    let Ok(parsed) = parsed else {
        warnings.push(HeaderWarning::InvalidSitemapPriority(trimmed.to_string()));
        return None;
    };
    if !(0.0..=1.0).contains(&parsed) {
        warnings.push(HeaderWarning::InvalidSitemapPriority(trimmed.to_string()));
        return None;
    }
    Some(trimmed.to_string())
}

fn parse_sitemap_changefreq(value: &str) -> Result<Option<String>, HeaderError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let allowed = [
        "always", "hourly", "daily", "weekly", "monthly", "yearly", "never",
    ];
    if !allowed.contains(&trimmed) {
        return Err(HeaderError::InvalidSitemapChangefreq(trimmed.to_string()));
    }
    Ok(Some(trimmed.to_string()))
}

fn parse_bool(value: &str, key: &str) -> Result<bool, HeaderError> {
    let trimmed = value.trim();
    match trimmed {
        "" => Ok(false),
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        _ => Err(HeaderError::InvalidBool {
            key: key.to_string(),
            value: trimmed.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_header_social_image_accepts_local_and_external_images() {
        for (input, expected) in [
            ("social-image: card.jpg\n", Some("images/card.jpg")),
            (
                "social-image: images/social/card.png\n",
                Some("images/social/card.png"),
            ),
            (
                "social-image: https://cdn.example.com/card.jpg\n",
                Some("https://cdn.example.com/card.jpg"),
            ),
            ("social-image: \n", None),
        ] {
            let parsed = parse_header(input, UnknownKeyPolicy::Error).unwrap();
            assert_eq!(parsed.header.social_image.as_deref(), expected);
        }
        assert!(matches!(
            parse_header(
                "social-image: images/../secret.jpg\n",
                UnknownKeyPolicy::Error
            ),
            Err(HeaderError::InvalidSocialImage(_))
        ));
    }

    #[test]
    fn parse_header_description_uses_abstract_only_when_unset() {
        for (input, expected) in [
            (
                "description: Search summary\nabstract: Listing summary\n",
                Some("Search summary"),
            ),
            (
                "description:   \nabstract: Listing summary\n",
                Some("Listing summary"),
            ),
            ("abstract: Listing summary\n", Some("Listing summary")),
            ("description:   \nabstract:   \n", None),
            ("title: No description\n", None),
        ] {
            let parsed = parse_header(input, UnknownKeyPolicy::Error).expect("parse header");
            assert_eq!(parsed.header.resolved_description(), expected, "{input}");
            assert!(parsed.warnings.is_empty());
        }
        let parsed = parse_header("description:   \n", UnknownKeyPolicy::Error).unwrap();
        assert_eq!(parsed.header.description, None);
    }

    #[test]
    fn parses_all_fields() {
        let input = "\
uuid: 4f234d4a-5c88-4fb8-9f55-3f75a8efc2c0
title: My Title
tags: rust, yaml
updated: 2024-01-02 03:04
abstract: Summary
description: Search summary
template: post
type: article
menu: main
banner: hero.png
banner-credits: Jane Doe
comments: on
part: 2
sitemap-priority: 0.5
sitemap-changefreq: weekly
published: 2024-01-03 04:05
expires: 2024-02-03 04:05
author: Alice, Bob
exclude_from_blog: true
";
        let parsed = parse_header(input, UnknownKeyPolicy::Error).expect("parse should succeed");
        let header = parsed.header;
        assert_eq!(
            header.uuid,
            Some(Uuid::parse_str("4f234d4a-5c88-4fb8-9f55-3f75a8efc2c0").unwrap())
        );
        assert_eq!(header.title.as_deref(), Some("My Title"));
        assert_eq!(header.tags, vec!["rust".to_string(), "yaml".to_string()]);
        assert_eq!(header.abstract_text.as_deref(), Some("Summary"));
        assert_eq!(header.description.as_deref(), Some("Search summary"));
        assert_eq!(header.template_raw.as_deref(), Some("post"));
        assert_eq!(header.content_type.as_deref(), Some("article"));
        assert_eq!(header.menu.as_deref(), Some("main"));
        assert_eq!(header.banner.as_deref(), Some("hero.png"));
        assert_eq!(header.banner_credits.as_deref(), Some("Jane Doe"));
        assert_eq!(header.comments.as_deref(), Some("on"));
        assert_eq!(header.part.as_deref(), Some("2"));
        assert_eq!(header.sitemap_priority.as_deref(), Some("0.5"));
        assert_eq!(header.sitemap_changefreq.as_deref(), Some("weekly"));
        assert!(header.is_published);
        assert_eq!(
            header.authors,
            Some(vec!["Alice".to_string(), "Bob".to_string()])
        );
        assert!(header.published.is_some());
        assert!(header.updated.is_some());
        assert!(header.expires.is_some());
        assert!(header.exclude_from_blog);
    }

    #[test]
    fn list_parsing_trims_correctly() {
        let input = "\
tags:  rust,  yaml , ,  cli
author: Alice,  Bob,Charlie  , 
";
        let parsed = parse_header(input, UnknownKeyPolicy::Error).expect("parse should succeed");
        let header = parsed.header;
        assert_eq!(
            header.tags,
            vec!["rust".to_string(), "yaml".to_string(), "cli".to_string()]
        );
        assert_eq!(
            header.authors,
            Some(vec![
                "Alice".to_string(),
                "Bob".to_string(),
                "Charlie".to_string()
            ])
        );
    }

    #[test]
    fn comment_behavior() {
        let input = "\
# full line comment
title: Hello # inline comment
banner: https://example.com/#frag
";
        let parsed = parse_header(input, UnknownKeyPolicy::Error).expect("parse should succeed");
        let header = parsed.header;
        assert_eq!(header.title.as_deref(), Some("Hello"));
        assert_eq!(header.banner.as_deref(), Some("https://example.com/#frag"));
    }

    #[test]
    fn published_false_and_no() {
        let parsed_false = parse_header("published: false\n", UnknownKeyPolicy::Error)
            .expect("parse should succeed");
        let header_false = parsed_false.header;
        assert!(!header_false.is_published);
        assert!(header_false.published.is_none());
        assert!(!header_false.published_needs_writeback);

        let parsed_no =
            parse_header("published: no\n", UnknownKeyPolicy::Error).expect("parse should succeed");
        let header_no = parsed_no.header;
        assert!(!header_no.is_published);
        assert!(header_no.published.is_none());
        assert!(!header_no.published_needs_writeback);
    }

    #[test]
    fn missing_published_marks_writeback() {
        let parsed =
            parse_header("title: Hello\n", UnknownKeyPolicy::Error).expect("parse should succeed");
        let header = parsed.header;
        assert!(header.is_published);
        assert!(header.published.is_none());
        assert!(header.published_needs_writeback);
    }

    #[test]
    fn empty_published_marks_writeback() {
        let parsed =
            parse_header("published:\n", UnknownKeyPolicy::Error).expect("parse should succeed");
        let header = parsed.header;
        assert!(header.is_published);
        assert!(header.published.is_none());
        assert!(header.published_needs_writeback);
    }

    #[test]
    fn resolved_updated_prefers_newer_fallback() {
        let header = Header {
            updated: Some(100),
            updated_fallback: Some(200),
            ..Header::default()
        };
        assert_eq!(header.resolved_updated(), Some(200));

        let header = Header {
            updated: Some(300),
            updated_fallback: Some(200),
            ..Header::default()
        };
        assert_eq!(header.resolved_updated(), Some(300));
    }

    #[test]
    fn unknown_key_errors_by_default() {
        let err =
            parse_header("mystery: value\n", UnknownKeyPolicy::Error).expect_err("expected error");
        assert!(err.to_string().contains("mystery"));
    }

    #[test]
    fn unknown_key_warns_when_enabled() {
        let parsed =
            parse_header("mystery: value\n", UnknownKeyPolicy::Warn).expect("parse should succeed");
        assert_eq!(
            parsed.warnings,
            vec![HeaderWarning::UnknownKey("mystery".to_string())]
        );
    }

    #[test]
    fn updated_parses_flexible_datetime() {
        let parsed = parse_header("updated: 2024-01-02T03:04:05\n", UnknownKeyPolicy::Error)
            .expect("parse should succeed");
        assert!(parsed.header.updated.is_some());
        assert!(!parsed.header.updated_disabled);
    }

    #[test]
    fn updated_false_and_no_disable_timestamp() {
        let parsed_false = parse_header("updated: false\n", UnknownKeyPolicy::Error)
            .expect("parse should succeed");
        assert!(parsed_false.header.updated.is_none());
        assert!(parsed_false.header.updated_disabled);

        let parsed_no =
            parse_header("updated: no\n", UnknownKeyPolicy::Error).expect("parse should succeed");
        assert!(parsed_no.header.updated.is_none());
        assert!(parsed_no.header.updated_disabled);
    }

    #[test]
    fn resolved_updated_uses_fallback_when_not_disabled() {
        let mut header = Header::default();
        header.updated_fallback = Some(123);
        assert_eq!(header.resolved_updated(), Some(123));

        header.updated = Some(456);
        assert_eq!(header.resolved_updated(), Some(456));

        header.updated_disabled = true;
        assert_eq!(header.resolved_updated(), None);
    }

    #[test]
    fn datetimes_with_timezone_suffix_parse() {
        let gmt = parse_header(
            "published: 2024-01-02 03:04 GMT-3\n",
            UnknownKeyPolicy::Error,
        )
        .expect("parse should succeed");
        let iso = parse_header(
            "published: 2024-01-02T03:04:00-03:00\n",
            UnknownKeyPolicy::Error,
        )
        .expect("parse should succeed");
        assert_eq!(gmt.header.published, iso.header.published);

        let abbr = parse_header(
            "published: 2024-01-02 03:04 ESDT\n",
            UnknownKeyPolicy::Error,
        )
        .expect("parse should succeed");
        let abbr_iso = parse_header(
            "published: 2024-01-02T03:04:00+03:00\n",
            UnknownKeyPolicy::Error,
        )
        .expect("parse should succeed");
        assert_eq!(abbr.header.published, abbr_iso.header.published);
    }

    #[test]
    fn naive_datetime_uses_local_timezone() {
        let parsed = parse_header("updated: 2024-02-01 12:34\n", UnknownKeyPolicy::Error)
            .expect("parse should succeed");
        let naive = NaiveDateTime::parse_from_str("2024-02-01 12:34", "%Y-%m-%d %H:%M")
            .expect("parse naive");
        let expected = match Local.from_local_datetime(&naive) {
            LocalResult::Single(value) => value.timestamp(),
            LocalResult::Ambiguous(first, _) => first.timestamp(),
            LocalResult::None => panic!("expected valid local datetime"),
        };
        assert_eq!(parsed.header.updated, Some(expected));
    }

    #[test]
    fn sitemap_invalid_values_fail() {
        let parsed =
            parse_header("sitemap-priority: 1.5\n", UnknownKeyPolicy::Error).expect("parse");
        assert_eq!(
            parsed.warnings,
            vec![HeaderWarning::InvalidSitemapPriority("1.5".to_string())]
        );
        assert!(parsed.notices.is_empty());
        assert!(parsed.header.sitemap_priority.is_none());

        let err = parse_header("sitemap-changefreq: often\n", UnknownKeyPolicy::Error)
            .expect_err("expected error");
        assert!(err.to_string().contains("sitemap"));
    }

    #[test]
    fn sitemap_priority_default_minus_one_is_ignored() {
        let parsed =
            parse_header("sitemap-priority: -1\n", UnknownKeyPolicy::Error).expect("parse");
        assert!(parsed.warnings.is_empty());
        assert_eq!(parsed.notices, vec![HeaderNotice::SitemapPriorityDefault]);
        assert!(parsed.header.sitemap_priority.is_none());
    }

    #[test]
    fn llms_txt_parses_as_an_opt_in_boolean() {
        let parse = |text| parse_header(text, UnknownKeyPolicy::Error);
        assert!(parse("llms.txt: true\n").unwrap().header.llms_txt);
        assert!(!parse("llms.txt: false\n").unwrap().header.llms_txt);
        assert!(!parse("title: Normal page\n").unwrap().header.llms_txt);
        assert!(matches!(
            parse("llms.txt: maybe\n"),
            Err(HeaderError::InvalidBool { key, .. }) if key == "llms.txt"
        ));
    }

    #[test]
    fn exclude_from_blog_parses_bool() {
        let parsed =
            parse_header("exclude_from_blog: no\n", UnknownKeyPolicy::Error).expect("parse");
        assert!(!parsed.header.exclude_from_blog);

        let parsed =
            parse_header("exclude_from_blog: yes\n", UnknownKeyPolicy::Error).expect("parse");
        assert!(parsed.header.exclude_from_blog);
    }
}
