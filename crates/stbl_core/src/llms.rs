//! Plan Markdown exports and the llms.txt index from site content.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};

use crate::landing::strip_containers;
use crate::model::{
    BuildTask, ContentId, InputFingerprint, OutputArtifact, Project, TaskId, TaskKind,
};
use crate::templates::page_title_or_filename;
use crate::title::deduce_title_from_source_path;
use crate::url::{UrlMapper, UrlMapping, logical_key_from_source_path, map_series_index};
use crate::visibility::is_published_page;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct IndexLink<'a> {
    href: String,
    title: String,
    abstract_text: Option<&'a str>,
}

pub fn plan(
    project: &Project,
    template: &str,
    dedicated_files: Vec<(PathBuf, Vec<u8>)>,
) -> Vec<BuildTask> {
    let mapper = UrlMapper::new(&project.config);
    let mut tasks = Vec::new();
    let mut links = Vec::new();

    let content = &project.content;
    let pages = content
        .pages
        .iter()
        .chain(
            content
                .series
                .iter()
                .flat_map(|series| series.parts.iter().map(|part| &part.page)),
        )
        .filter(|page| page.header.llms_txt && is_published_page(page))
        .map(|page| {
            let logical_key = logical_key_from_source_path(&page.source_path);
            (page, mapper.map(&logical_key))
        });
    let series_indexes = content
        .series
        .iter()
        .filter(|series| series.index.header.llms_txt && is_published_page(&series.index))
        .map(|series| {
            let logical_key = logical_key_from_source_path(&series.dir_path);
            (&series.index, map_series_index(&logical_key))
        });

    for (page, html) in pages.chain(series_indexes) {
        let mapping = UrlMapper::llms_page(html);
        links.push(IndexLink {
            href: mapping.href.clone(),
            title: page_title_or_filename(project, page),
            abstract_text: page.header.abstract_text.as_deref(),
        });
        let mut markdown = strip_containers(&page.body_markdown);
        if page.body_markdown.ends_with('\n') && !markdown.is_empty() {
            markdown.push('\n');
        }
        tasks.push(publish(
            mapping,
            markdown.into_bytes(),
            vec![ContentId::Doc(page.id)],
        ));
    }
    for (path, contents) in dedicated_files {
        let mapping = UrlMapper::llms_dedicated_file(&path);
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        {
            let title = std::str::from_utf8(&contents)
                .ok()
                .and_then(|markdown| {
                    headings(markdown)
                        .into_iter()
                        .find(|heading| {
                            heading.level == HeadingLevel::H1 && !heading.text.is_empty()
                        })
                        .map(|heading| heading.text)
                })
                .or_else(|| deduce_title_from_source_path(&path.to_string_lossy()))
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            links.push(IndexLink {
                href: mapping.href.clone(),
                title,
                abstract_text: None,
            });
        }
        tasks.push(publish(mapping, contents, Vec::new()));
    }
    links.sort_unstable();
    tasks.sort_by(|a, b| a.id.cmp(&b.id));
    tasks.push(publish(
        UrlMapper::llms_index(),
        render_index(
            template,
            &project.config.site.base_url,
            &project.config.llms.section,
            &links,
        )
        .into_bytes(),
        Vec::new(),
    ));
    tasks
}

fn publish(mapping: UrlMapping, contents: Vec<u8>, inputs: Vec<ContentId>) -> BuildTask {
    BuildTask {
        id: TaskId::new("PublishLlmsFile", &[&mapping.href]),
        inputs_fingerprint: InputFingerprint(*blake3::hash(&contents).as_bytes()),
        kind: TaskKind::PublishLlmsFile {
            contents: contents.into(),
        },
        inputs,
        outputs: vec![OutputArtifact {
            path: mapping.primary_output,
        }],
    }
}

fn render_index(template: &str, base_url: &str, section: &str, links: &[IndexLink<'_>]) -> String {
    let existing: HashSet<_> = Parser::new(template)
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                UrlMapper::llms_link_target(base_url, &dest_url)
            }
            _ => None,
        })
        .collect();
    let links: Vec<_> = links
        .iter()
        .filter_map(|link| {
            let href = UrlMapper::absolute_href(base_url, &link.href);
            (!existing.contains(&href)).then_some((href, link))
        })
        .collect();

    let headings = headings(template);
    let insert_at = headings
        .iter()
        .position(|heading| heading.level == HeadingLevel::H2 && heading.text == section);
    if insert_at.is_some() && links.is_empty() {
        return template.to_owned();
    }

    let offset = insert_at
        .and_then(|index| headings.get(index + 1))
        .map_or(template.len(), |heading| heading.start);
    let (before, after) = template.split_at(offset);
    let mut result = before.trim_end_matches(['\r', '\n']).to_owned();
    if !result.is_empty() {
        result.push_str("\n\n");
    }
    if insert_at.is_none() {
        writeln!(result, "## {section}").expect("writing to a string");
        if !links.is_empty() {
            result.push('\n');
        }
    }

    for (href, link) in links {
        result.push_str("- [");
        for ch in link.title.chars() {
            if matches!(
                ch,
                '\\' | '[' | ']' | '*' | '_' | '\x60' | '<' | '>' | '&' | '~'
            ) {
                result.push('\\');
            }
            result.push(ch);
        }
        write!(result, "]({href})").expect("writing to a string");
        if let Some(abstract_text) = link.abstract_text {
            let description = abstract_text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !description.is_empty() {
                write!(result, ": {description}").expect("writing to a string");
            }
        }
        result.push('\n');
    }
    if !after.is_empty() {
        result.push('\n');
        result.push_str(after);
    }
    result
}

struct Heading {
    level: HeadingLevel,
    start: usize,
    text: String,
}

fn headings(markdown: &str) -> Vec<Heading> {
    let mut result = Vec::new();
    let mut depth = 0;
    let mut heading: Option<Heading> = None;
    for (event, range) in Parser::new(markdown).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0
                    && let Tag::Heading {
                        level: level @ (HeadingLevel::H1 | HeadingLevel::H2),
                        ..
                    } = tag
                {
                    heading = Some(Heading {
                        level,
                        start: markdown[..range.start].rfind('\n').map_or(0, |i| i + 1),
                        text: String::new(),
                    });
                }
                depth += 1;
            }
            Event::End(tag) => {
                depth -= 1;
                if depth == 0
                    && matches!(tag, TagEnd::Heading(_))
                    && let Some(mut item) = heading.take()
                {
                    item.text = item.text.split_whitespace().collect::<Vec<_>>().join(" ");
                    result.push(item);
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(item) = &mut heading {
                    item.text.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(item) = &mut heading {
                    item.text.push(' ');
                }
            }
            _ => {}
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_links_into_existing_top_level_section() {
        let template = "# My site\n\n```md\n## Guide pages\n```\n\n  ## Guide pages\n\nAn introduction.\n\n- [Manual](manual.md)\n\n## Other\n\nOther content.\n";
        let result = render_index(
            template,
            "https://example.com/sub/",
            "Guide pages",
            &[IndexLink {
                href: "a.md".into(),
                title: "A [title]".into(),
                abstract_text: Some("First line.\nSecond line."),
            }],
        );
        assert_eq!(
            result,
            template.replacen(
                "## Other",
                "- [A \\[title\\]](https://example.com/sub/a.md): First line. Second line.\n\n## Other",
                1
            )
        );
    }

    #[test]
    fn keeps_manual_links_to_the_same_export() {
        let link = IndexLink {
            href: "guide/index.md".into(),
            title: "Generated title".into(),
            abstract_text: Some("Generated description."),
        };
        let base_url = "https://example.com/docs/";
        for href in [
            "guide/index.md",
            "./guide/index.md",
            "/docs/guide/index.md",
            "https://example.com/docs/guide/index.md?view=full#intro",
            "//example.com/docs/guide/index.md",
        ] {
            let template = format!(
                "# Site\n\n## Relevant material\n\n## Manual\n\n- [Custom title][guide]: Custom description.\n\n[guide]: {href}\n"
            );
            assert_eq!(
                render_index(
                    &template,
                    base_url,
                    "Relevant material",
                    std::slice::from_ref(&link)
                ),
                template
            );
        }
        let template = "# Site\n\n## Relevant material\n\n- [Different site](https://other.example/docs/guide/index.md)\n\n```md\n- [Example](guide/index.md)\n```\n";
        assert!(
            render_index(template, base_url, "Relevant material", &[link])
                .contains("- [Generated title](https://example.com/docs/guide/index.md)")
        );
    }

    #[test]
    fn adds_section_even_when_there_are_no_links() {
        assert_eq!(
            render_index(
                "# My site\n\n> Overview\n",
                "https://example.com",
                "Relevant material",
                &[]
            ),
            "# My site\n\n> Overview\n\n## Relevant material\n"
        );
    }
}
