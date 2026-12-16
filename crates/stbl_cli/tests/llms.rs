use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn plans_and_publishes_llms_outputs_and_prunes_stale_exports() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("articles/series")).unwrap();
    fs::create_dir_all(root.join("llms/details")).unwrap();
    fs::write(
        root.join("stbl.yaml"),
        "site:\n  id: docs\n  title: Docs\n  base_url: https://example.com/docs/\n  language: en\n  url_style: pretty_with_fallback\nllms:\n  section: Curated documentation\n",
    )
    .unwrap();
    let landing = "title: Guide\nlayout: landing\npublished: 2025-01-01\nllms.txt: true\n\n::: hero\n# Welcome\n\nStart here.\n:::\n\n```text\n::: hero\n```\n";
    fs::write(root.join("articles/guide.md"), landing).unwrap();
    fs::write(
        root.join("articles/series/index.md"),
        "---\ntitle: Series\npublished: 2025-01-01\nllms.txt: true\n---\n\nAn introduction.\n",
    )
    .unwrap();
    fs::write(
        root.join("articles/series/part.md"),
        "---\ntitle: First part\npart: 1\npublished: 2025-01-01\nllms.txt: true\n---\n\nFirst chapter.\n",
    )
    .unwrap();
    fs::write(
        root.join("articles/draft.md"),
        "---\ntitle: Draft\npublished: no\nllms.txt: true\n---\n\nPrivate draft.\n",
    )
    .unwrap();
    fs::write(root.join("articles/other.md"), "# Other\n").unwrap();
    let dedicated = "# More *details*\n\n![Image](asset.png)\n";
    fs::write(root.join("llms/details/More & data.md"), dedicated).unwrap();
    fs::write(root.join("llms/details/asset.png"), [0, 159, 255]).unwrap();

    let build = ["build", "--out", "out", "--cache-path", "cache.sqlite"];
    cli(root, &build);
    let out = root.join("out");
    assert!(!out.join("llms.txt").exists());
    assert!(!out.join("llms").exists());

    let index = "# Docs\n\n## Curated documentation\n\nCurated pages.\n\n## External\n\n- [Example](https://example.org)\n";
    fs::write(root.join("llms.md"), index).unwrap();
    let plan = cli(root, &["plan"]);
    assert_eq!(plan.matches("task: PublishLlmsFile ").count(), 6);
    assert!(!out.join("llms.txt").exists());
    cli(root, &build);

    let published_index = fs::read_to_string(out.join("llms.txt")).unwrap();
    assert_eq!(
        published_index,
        "# Docs\n\n## Curated documentation\n\nCurated pages.\n\n- [Guide](https://example.com/docs/guide/index.md)\n- [More details](https://example.com/docs/llms/details/More%20%26%20data.md)\n- [Series](https://example.com/docs/series/index.md)\n- [First part](https://example.com/docs/series/part/index.md)\n\n## External\n\n- [Example](https://example.org)\n"
    );
    assert_eq!(
        fs::read_to_string(out.join("guide/index.md")).unwrap(),
        "# Welcome\n\nStart here.\n\n```text\n::: hero\n```\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("articles/guide.md")).unwrap(),
        landing
    );
    assert!(out.join("guide/index.html").is_file());
    assert!(out.join("guide.html").is_file());
    assert!(!out.join("guide.md").exists());
    assert!(!out.join("draft/index.md").exists());
    assert!(!out.join("other/index.md").exists());
    assert!(out.join("series/index.md").is_file());
    assert!(out.join("series/part/index.md").is_file());
    assert_eq!(
        fs::read_to_string(out.join("llms/details/More & data.md")).unwrap(),
        dedicated
    );
    assert_eq!(
        fs::read(out.join("llms/details/asset.png")).unwrap(),
        [0, 159, 255]
    );

    fs::write(
        root.join("articles/guide.md"),
        landing.replace("llms.txt: true", "llms.txt: false"),
    )
    .unwrap();
    fs::remove_file(root.join("llms/details/More & data.md")).unwrap();
    cli(root, &build);
    assert!(!out.join("guide/index.md").exists());
    assert!(!out.join("llms/details/More & data.md").exists());
    assert!(
        !fs::read_to_string(out.join("llms.txt"))
            .unwrap()
            .contains("[Guide]")
    );

    fs::remove_file(root.join("llms.md")).unwrap();
    cli(root, &build);
    assert!(!out.join("llms.txt").exists());
    assert!(!out.join("llms").exists());
    assert!(!out.join("series/index.md").exists());
}

#[test]
fn exports_flat_markdown_next_to_html() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("articles/guides")).unwrap();
    fs::write(
        root.join("stbl.yaml"),
        "site:\n  id: docs\n  title: Docs\n  base_url: https://example.com/\n  language: en\n  url_style: html\n",
    )
    .unwrap();
    fs::write(root.join("llms.md"), "# Docs\n").unwrap();
    fs::write(
        root.join("articles/guides/setup.md"),
        "---\ntitle: Setup\nabstract: Configure and run the site.\nllms.txt: true\n---\nFollow these steps.\n",
    )
    .unwrap();
    cli(root, &["build", "--out", "out", "--no-cache"]);
    assert_eq!(
        fs::read_to_string(root.join("out/llms.txt")).unwrap(),
        "# Docs\n\n## Relevant material\n\n- [Setup](https://example.com/guides/setup.md): Configure and run the site.\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("out/guides/setup.md")).unwrap(),
        "Follow these steps.\n"
    );
    assert!(root.join("out/guides/setup.html").is_file());
    let manual_index =
        "# Docs\n\n## Relevant material\n\n- [Quickstart](guides/setup.md): Start here.\n";
    fs::write(root.join("llms.md"), manual_index).unwrap();
    cli(root, &["build", "--out", "out", "--no-cache"]);
    assert_eq!(
        fs::read_to_string(root.join("out/llms.txt")).unwrap(),
        manual_index
    );
    assert!(root.join("out/guides/setup.md").is_file());
}

fn cli(root: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_stbl_cli"))
        .args(["--no-writeback", "--source-dir"])
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
