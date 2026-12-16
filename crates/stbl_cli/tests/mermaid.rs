use std::fs::{self, File, FileTimes};
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, UNIX_EPOCH};

use stbl_core::config::load_site_config;
use stbl_core::url::UrlMapper;

#[test]
fn flowcharts_use_site_theme_defaults_and_regenerate_when_the_theme_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("articles")).unwrap();
    let config_file = root.join("stbl.yaml");
    let config = "site:\n  id: diagrams\n  title: Diagrams\n  base_url: https://example.com/\n  language: en\n";
    fs::write(&config_file, config).unwrap();
    let article = root.join("articles/index.md");
    let diagram = "flowchart TD\nsubgraph APP[Application]\nA --> B\nend";
    let artifacts = root.join("out/artifacts/mermaid");
    let args = ["build", "--out", "out", "--cache-path", "cache.sqlite"];
    let render = |frontmatter: &str| {
        fs::write(
            &article,
            format!("```mermaid\n{frontmatter}{diagram}\n```\n"),
        )
        .unwrap();
        cli(root, &args);
        fs::read_to_string(artifacts.join(only_artifact(&artifacts, "svg"))).unwrap()
    };

    let default = render("");
    assert!(default.contains(".cluster rect{fill:#F9F9FB;"));
    assert!(!default.contains("fill:#FDF4FF"));
    let default_svg = only_artifact(&artifacts, "svg");
    let original = fs::read_to_string(&article).unwrap();

    fs::write(
        &config_file,
        format!("{config}mermaid:\n  theme: redux-color\n"),
    )
    .unwrap();
    cli(root, &args);
    let colored_svg = only_artifact(&artifacts, "svg");
    assert_ne!(default_svg, colored_svg);
    assert_eq!(fs::read_to_string(&article).unwrap(), original);
    let colored = fs::read_to_string(artifacts.join(&colored_svg)).unwrap();
    assert!(colored.contains(".cluster:not(.swimlane) rect{stroke:#E879F9;fill:#FDF4FF;"));
    let mapper = UrlMapper::new(&load_site_config(&config_file).unwrap());
    let html =
        fs::read_to_string(root.join("out").join(mapper.map("index").primary_output)).unwrap();
    assert!(html.contains(&colored_svg));

    let overridden = render("---\nconfig:\n  theme: redux\n---\n");
    assert!(!overridden.contains("fill:#FDF4FF"));
}

#[test]
fn plans_and_builds_mermaid_with_cached_and_changed_includes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("articles")).unwrap();
    fs::write(
        root.join("stbl.yaml"),
        "site:\n  id: diagrams\n  title: Diagrams\n  base_url: https://example.com/blog/\n  language: en\n  url_style: pretty\n  macros:\n    enabled: true\n",
    )
    .unwrap();
    let source = "---\ntitle: Diagrams\npublished: 2026-01-01\n---\n\n@[include](path=diagram.mmd)\n\n@[include](path=diagram.mmd)\n\n````text\n```mermaid\nignored\n```\n````\n";
    fs::write(root.join("articles/index.md"), source).unwrap();
    let included = root.join("articles/diagram.mmd");
    fs::write(
        &included,
        "~~~mermaid\ngraph LR\n    A --> B[\"<&>@[kbd](A)\"]\n~~~\n",
    )
    .unwrap();

    let planned = cli(root, &["plan"]);
    assert_eq!(planned.matches("task: GenerateMermaidSvg ").count(), 1);
    assert_eq!(planned.matches("task: GenerateMermaidScript ").count(), 1);
    assert!(!root.join("out").exists());

    let args = ["build", "--out", "out", "--cache-path", "cache.sqlite"];
    cli(root, &args);
    let artifacts = root.join("out/artifacts/mermaid");
    let svg = only_artifact(&artifacts, "svg");
    let svg_path = artifacts.join(&svg);
    check_svg(&svg_path);
    let script = only_artifact(&artifacts, "js");
    let config = load_site_config(&root.join("stbl.yaml")).unwrap();
    let html_path = root
        .join("out")
        .join(UrlMapper::new(&config).map("index").primary_output);
    let html = fs::read_to_string(&html_path).unwrap();
    assert_eq!(html.matches("data-stbl-mermaid").count(), 2);
    assert_eq!(
        html.matches(&format!("<img src=\"/blog/artifacts/mermaid/{svg}\""))
            .count(),
        2
    );
    assert!(html.contains(&format!(
        "type=\"module\" src=\"/blog/artifacts/mermaid/{script}\""
    )));
    assert!(html.contains("<template><pre"));
    assert!(html.contains("&lt;&amp;&gt;@[kbd](A)"));
    assert!(!html.contains("Show source"));
    assert!(!html.contains("Copy source"));
    let older = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    File::open(&svg_path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(older))
        .unwrap();
    cli(root, &args);
    assert_eq!(fs::metadata(svg_path).unwrap().modified().unwrap(), older);

    fs::write(
        &included,
        "```mermaid\nsequenceDiagram\n  Alice->>Bob: Hello\n```\n",
    )
    .unwrap();
    cli(root, &args);
    let updated_svg = only_artifact(&artifacts, "svg");
    assert_ne!(svg, updated_svg);
    check_svg(&artifacts.join(&updated_svg));
    let updated_html = fs::read_to_string(html_path).unwrap();
    assert!(updated_html.contains(&updated_svg));
    assert!(updated_html.contains("Alice-&gt;&gt;Bob"));
    assert_eq!(
        fs::read_to_string(root.join("articles/index.md")).unwrap(),
        source
    );

    fs::write(&included, "```mermaid\ninvalid diagram\n```\n").unwrap();
    let output = command(root, &args);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("failed to render Mermaid diagram from articles/index.md")
    );
}

fn check_svg(path: &Path) {
    let svg = fs::read_to_string(path).unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let root = doc.root_element();
    assert!(root.has_tag_name(("http://www.w3.org/2000/svg", "svg")));
    assert!(root.attribute("viewBox").is_some());
    for dimension in ["width", "height"] {
        let pixels: f64 = root.attribute(dimension).unwrap().parse().unwrap();
        assert!(pixels.is_finite() && pixels > 0.0);
    }
}

fn only_artifact(dir: &Path, extension: &str) -> String {
    let mut names = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut files = names
        .by_ref()
        .filter(|name| name.ends_with(&format!(".{extension}")));
    let artifact = files.next().expect("expected an artifact");
    assert!(files.next().is_none());
    artifact
}

fn cli(root: &Path, args: &[&str]) -> String {
    let output = command(root, args);
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn command(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_stbl_cli"))
        .args(["--no-writeback", "--source-dir"])
        .arg(root)
        .args(args)
        .env("PATH", "")
        .output()
        .unwrap()
}
