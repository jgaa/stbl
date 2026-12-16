use crate::model::{SiteConfig, UrlStyle};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlMapping {
    pub href: String,
    pub primary_output: PathBuf,
    pub fallback: Option<Redirect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub from: PathBuf,
    pub to_href: String,
}

#[derive(Debug, Clone, Copy)]
pub struct UrlMapper {
    style: UrlStyle,
}

impl UrlMapper {
    pub(crate) fn llms_index() -> UrlMapping {
        Self::generated_artifact("llms.txt".to_string())
    }

    pub(crate) fn llms_dedicated_file(relative: &std::path::Path) -> UrlMapping {
        Self::llms_file(PathBuf::from("llms").join(relative))
    }

    pub(crate) fn llms_page(page: UrlMapping) -> UrlMapping {
        Self::llms_file(page.primary_output.with_extension("md"))
    }

    fn llms_file(primary_output: PathBuf) -> UrlMapping {
        use std::fmt::Write as _;

        let mut href = String::new();
        for component in &primary_output {
            if !href.is_empty() {
                href.push('/');
            }
            for byte in component.to_string_lossy().bytes() {
                if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                    href.push(char::from(byte));
                } else {
                    write!(href, "%{byte:02X}").expect("writing to a string");
                }
            }
        }
        UrlMapping {
            primary_output,
            href,
            fallback: None,
        }
    }

    pub(crate) fn mermaid_svg(hash: blake3::Hash) -> UrlMapping {
        Self::generated_artifact(format!("artifacts/mermaid/{hash}.svg"))
    }

    pub(crate) fn mermaid_script(hash: blake3::Hash) -> UrlMapping {
        Self::generated_artifact(format!("artifacts/mermaid/view.{hash}.js"))
    }

    fn generated_artifact(href: String) -> UrlMapping {
        UrlMapping {
            primary_output: PathBuf::from(&href),
            href,
            fallback: None,
        }
    }

    /// Make a mapped, site-relative href absolute, preserving the site's mount path.
    pub fn absolute_href(base_url: &str, href: &str) -> String {
        format!(
            "{}/{}",
            base_url.trim_end_matches('/'),
            href.trim_start_matches('/')
        )
    }

    /// Resolve a link in the site-root index for comparison with a mapped export.
    pub(crate) fn llms_link_target(base_url: &str, href: &str) -> Option<String> {
        let path = href
            .split(['?', '#'])
            .next()
            .filter(|path| !path.is_empty())?;
        if let Some(authority) = path.strip_prefix("//") {
            let (scheme, _) = base_url.split_once("://")?;
            return Some(format!("{scheme}://{authority}"));
        }
        if path
            .split('/')
            .next()
            .is_some_and(|part| part.contains(':'))
        {
            return Some(path.to_owned());
        }
        if path.starts_with('/') {
            let (scheme, authority) = base_url.split_once("://")?;
            let host = authority.split('/').next()?;
            return Some(format!("{scheme}://{host}{path}"));
        }
        Some(Self::absolute_href(base_url, path.trim_start_matches("./")))
    }

    pub fn new(cfg: &SiteConfig) -> Self {
        Self {
            style: cfg.site.url_style,
        }
    }

    /// Resolve a page action against the site's URL style and mount path.
    /// External URLs, fragments and explicit root paths retain their meaning.
    pub fn action_href(&self, target: &str, root_prefix: &str) -> Option<String> {
        let target = target.trim();
        if target.is_empty() || target.chars().any(|ch| ch.is_control()) {
            return None;
        }
        if target.starts_with('#') || target.starts_with('/') || target.starts_with('?') {
            return Some(target.to_string());
        }
        if target.contains(':') {
            return ["https://", "http://", "mailto:", "tel:"]
                .iter()
                .any(|scheme| target.starts_with(scheme))
                .then(|| target.to_string());
        }
        let split = target.find(['?', '#']).unwrap_or(target.len());
        let (path, suffix) = target.split_at(split);
        let mapped = self.map(path.trim_start_matches("./"));
        Some(format!("{root_prefix}{}{suffix}", mapped.href))
    }

    /// Form receivers are endpoints, not logical pages: preserve their exact path.
    pub fn form_action(target: &str) -> Option<&str> {
        let valid_scheme =
            target.starts_with('/') && !target.starts_with("//") || target.starts_with("https://");
        (valid_scheme
            && !target
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '\\'))
        .then_some(target)
    }

    pub fn map(&self, logical_key: &str) -> UrlMapping {
        let logical = normalize_logical_key(logical_key);
        match self.style {
            UrlStyle::Html => UrlMapping {
                href: format!("{logical}.html"),
                primary_output: PathBuf::from(format!("{logical}.html")),
                fallback: None,
            },
            UrlStyle::Pretty => UrlMapping {
                href: format!("{logical}/"),
                primary_output: PathBuf::from(format!("{logical}/index.html")),
                fallback: None,
            },
            UrlStyle::PrettyWithFallback => UrlMapping {
                href: format!("{logical}/"),
                primary_output: PathBuf::from(format!("{logical}/index.html")),
                fallback: Some(Redirect {
                    from: PathBuf::from(format!("{logical}.html")),
                    to_href: format!("{logical}/"),
                }),
            },
        }
    }
}

pub fn map_series_index(logical_key: &str) -> UrlMapping {
    let logical = normalize_logical_key(logical_key);
    UrlMapping {
        href: format!("{logical}/"),
        primary_output: PathBuf::from(format!("{logical}/index.html")),
        fallback: None,
    }
}

fn normalize_logical_key(logical_key: &str) -> &str {
    let trimmed = logical_key.trim_matches('/');
    let normalized = trimmed.strip_suffix(".html").unwrap_or(trimmed);
    if normalized.is_empty() || normalized == "." {
        "index"
    } else {
        normalized
    }
}

pub fn logical_key_from_source_path(source_path: &str) -> String {
    let normalized = source_path.replace('\\', "/");
    let without_prefix = normalized
        .strip_prefix("articles/")
        .unwrap_or(normalized.as_str());
    logical_key_without_hidden_dirs(without_prefix)
}

fn without_extension(path: &str) -> String {
    let path = std::path::Path::new(path);
    if let Some(stem) = path.file_stem().and_then(|value| value.to_str()) {
        match path.parent().and_then(|value| value.to_str()) {
            Some(parent) if !parent.is_empty() => format!("{parent}/{stem}"),
            _ => stem.to_string(),
        }
    } else {
        path.to_string_lossy().to_string()
    }
}

fn logical_key_without_hidden_dirs(path: &str) -> String {
    let path = std::path::Path::new(path);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if stem.is_empty() {
        return without_extension(path.to_string_lossy().as_ref());
    }
    let parent = path.parent().and_then(|value| value.to_str()).unwrap_or("");
    let mut parts: Vec<&str> = parent.split('/').filter(|part| !part.is_empty()).collect();
    while matches!(parts.first(), Some(part) if part.starts_with('_')) {
        parts.remove(0);
    }
    if parts.is_empty() {
        stem.to_string()
    } else {
        format!("{}/{}", parts.join("/"), stem)
    }
}
