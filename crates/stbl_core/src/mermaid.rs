use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

pub const VIEW_SCRIPT: &str = include_str!("mermaid.js");
pub const DEFAULT_THEME: &str = "redux";

pub(crate) fn source_hash(source: &str, theme: &str) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"stbl-merman-svg-v5\0");
    hasher.update(theme.as_bytes());
    hasher.update(b"\0");
    hasher.update(source.as_bytes());
    hasher.finalize()
}

pub(crate) fn script_hash() -> blake3::Hash {
    blake3::hash(VIEW_SCRIPT.as_bytes())
}

pub(crate) fn is_language(language: &str) -> bool {
    language.eq_ignore_ascii_case("mermaid")
}

pub(crate) fn may_contain_block(markdown: &str) -> bool {
    markdown
        .as_bytes()
        .windows(b"mermaid".len())
        .any(|word| word.eq_ignore_ascii_case(b"mermaid"))
}

pub(crate) fn blocks(markdown: &str) -> impl Iterator<Item = (Range<usize>, String)> + '_ {
    let mut parser = Parser::new_ext(markdown, Options::ENABLE_TABLES).into_offset_iter();
    std::iter::from_fn(move || {
        let (_, range) = parser.find(|(event, _)| {
            matches!(event, Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
                if info.split_whitespace().next().is_some_and(is_language))
        })?;
        let mut source = String::new();
        for (event, _) in parser.by_ref() {
            match event {
                Event::End(TagEnd::CodeBlock) => break,
                Event::Text(text) => source.push_str(&text),
                _ => {}
            }
        }
        Some((range, source))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_mermaid_fences_with_original_code() {
        let markdown = "    mermaid\n\n````text\n```mermaid\nignored\n```\n````\n\n> ~~~Mermaid title\n> graph TD\n>   A --> B[\"<&>\"]\n> ~~~\n\n```mermaid\nsequenceDiagram\n```";
        let diagrams: Vec<_> = blocks(markdown).collect();
        assert_eq!(diagrams.len(), 2);
        assert_eq!(diagrams[0].1, "graph TD\n  A --> B[\"<&>\"]\n");
        assert!(markdown[diagrams[0].0.clone()].ends_with("~~~"));
        assert_eq!(diagrams[1].1, "sequenceDiagram\n");
    }
}
