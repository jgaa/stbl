mod assets;
mod color_apply;
mod color_derive;
mod color_presets;
mod color_preview;
mod config_loader;
mod exec;
mod form_deployment;
mod init;
mod media;
mod precompress;
mod preview;
mod upgrade;
mod verify;
mod walk;

use std::collections::BTreeMap;
#[cfg(unix)]
use std::ffi::CString;
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use chrono::{Local, TimeZone};
use clap::{Parser, Subcommand, ValueEnum};
use serde_yaml::Value;
use stbl_cache::{CacheStore, SqliteCacheStore};
use stbl_core::assemble::assemble_site;
use stbl_core::header::UnknownKeyPolicy;
use stbl_core::model::{DiagnosticLevel, SiteConfig, SiteContent, SystemConfig, WriteBackEdit};
use stbl_core::model::{ThemeColorScheme, ThemeColorSchemeMode, ThemeColorSchemeSource};
use stbl_core::templates::normalize_timestamp;
use stbl_embedded_assets as embedded;
use std::process::Command as ProcessCommand;
use walkdir::WalkDir;

#[derive(Debug, Parser)]
#[command(name = "stbl_cli")]
struct Cli {
    #[arg(long = "source-dir", short = 's', global = true)]
    source_dir: Option<PathBuf>,
    #[arg(long, short = 'v', global = true)]
    verbose: bool,
    #[arg(long)]
    include_unpublished: bool,
    #[arg(long, value_enum, default_value = "error")]
    unknown_header_keys: UnknownHeaderKeys,
    #[arg(long)]
    no_writeback: bool,
    #[arg(long)]
    commit_writeback: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
enum WriteBackMode {
    DryRun,
    Apply,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum UnknownHeaderKeys {
    Error,
    Warn,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum InitKindArg {
    Blog,
    #[value(name = "landing-page")]
    LandingPage,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ApplyColorsModeArg {
    Auto,
    Light,
    Dark,
}

impl From<ApplyColorsModeArg> for ThemeColorSchemeMode {
    fn from(value: ApplyColorsModeArg) -> Self {
        match value {
            ApplyColorsModeArg::Auto => ThemeColorSchemeMode::Auto,
            ApplyColorsModeArg::Light => ThemeColorSchemeMode::Light,
            ApplyColorsModeArg::Dark => ThemeColorSchemeMode::Dark,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    Scan {
        #[arg(default_value = "articles")]
        articles_dir: PathBuf,
    },
    #[command(about = "Verify config and content without building.")]
    Verify {
        #[arg(default_value = "articles")]
        articles_dir: PathBuf,
        #[arg(long)]
        strict: bool,
    },
    #[command(about = "Remove cached outputs and database for this site.")]
    Clean,
    Plan {
        #[arg(default_value = "articles")]
        articles_dir: PathBuf,
        #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "stbl.dot")]
        dot: Option<PathBuf>,
    },
    #[command(about = "Build site from stbl.yaml.")]
    Build {
        #[arg(default_value = "articles")]
        articles_dir: PathBuf,
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
        #[arg(long, value_name = "NAME")]
        theme: Option<String>,
        #[arg(long, value_name = "NAME")]
        color_theme: Option<String>,
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
        #[arg(long, value_name = "DEST")]
        publish_to: Option<String>,
        #[arg(long)]
        no_cache: bool,
        #[arg(long, value_name = "PATH")]
        cache_path: Option<PathBuf>,
        #[arg(long)]
        fast_images: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        precompress: bool,
        #[arg(long)]
        fast_compress: bool,
        #[arg(long)]
        regenerate_content: bool,
        #[arg(long, value_name = "N")]
        jobs: Option<usize>,
        #[arg(long)]
        preview: bool,
        #[arg(long)]
        beep: bool,
        #[arg(long)]
        no_beep: bool,
        #[arg(long, default_value = "127.0.0.1")]
        preview_host: String,
        #[arg(long, default_value_t = 8080)]
        preview_port: u16,
        #[arg(long)]
        preview_open: bool,
        #[arg(long, default_value = "index.html")]
        preview_index: String,
    },
    #[command(about = "Generate stbl.yaml from legacy stbl.conf.")]
    Upgrade {
        #[arg(long)]
        force: bool,
    },
    #[command(about = "Initialize a new site.")]
    Init {
        #[arg(long, default_value = "Demo Site")]
        title: String,
        #[arg(long, default_value = "http://localhost:8080/")]
        url: String,
        #[arg(long, default_value = "en")]
        language: String,
        #[arg(long, value_enum, default_value = "blog")]
        kind: InitKindArg,
        #[arg(long, value_name = "NAME")]
        theme: Option<String>,
        #[arg(long, value_name = "NAME")]
        color_theme: Option<String>,
        #[arg(long)]
        copy_all: bool,
        target_dir: Option<PathBuf>,
    },
    #[command(about = "Apply a named color preset to theme colors.")]
    ApplyColors {
        name: Option<String>,
        #[arg(long)]
        list_presets: bool,
        #[arg(long)]
        from_base: bool,
        #[arg(long)]
        bg: Option<String>,
        #[arg(long)]
        fg: Option<String>,
        #[arg(long)]
        accent: Option<String>,
        #[arg(long)]
        link: Option<String>,
        #[arg(long)]
        heading: Option<String>,
        #[arg(long, value_enum, default_value = "auto")]
        mode: ApplyColorsModeArg,
        #[arg(long, value_name = "HEX")]
        brand: Vec<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        backup: bool,
    },
    #[command(about = "Generate an HTML preview of all color presets.")]
    ShowColorThemes {
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
        #[arg(long)]
        open: bool,
    },
    #[command(name = "list-themes", about = "List the embedded site themes.")]
    ListThemes,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    validate_flags(&cli)?;
    match &cli.command {
        Command::Scan { articles_dir } => run_scan(&cli, articles_dir),
        Command::Verify {
            articles_dir,
            strict,
        } => run_verify(&cli, articles_dir, *strict),
        Command::Clean => run_clean(&cli),
        Command::Plan { articles_dir, dot } => run_plan(&cli, articles_dir, dot.as_ref()),
        Command::Build {
            articles_dir,
            out,
            theme,
            color_theme,
            base_url,
            publish_to,
            no_cache,
            cache_path,
            fast_images,
            precompress,
            fast_compress,
            regenerate_content,
            jobs,
            preview,
            beep,
            no_beep,
            preview_host,
            preview_port,
            preview_open,
            preview_index,
        } => run_build(
            &cli,
            articles_dir,
            out.as_ref(),
            theme.as_deref(),
            color_theme.as_deref(),
            base_url.as_deref(),
            publish_to.as_ref(),
            *no_cache,
            cache_path.as_ref(),
            *fast_images,
            *precompress,
            *fast_compress,
            *regenerate_content,
            *jobs,
            *preview,
            *beep,
            *no_beep,
            preview_host,
            *preview_port,
            *preview_open,
            preview_index,
        ),
        Command::Upgrade { force } => run_upgrade(&cli, *force),
        Command::Init {
            title,
            url,
            language,
            kind,
            theme,
            color_theme,
            copy_all,
            target_dir,
        } => run_init(
            title,
            url,
            language,
            *kind,
            theme.as_ref(),
            color_theme.as_ref(),
            *copy_all,
            target_dir.as_ref(),
        ),
        Command::ApplyColors {
            name,
            list_presets,
            from_base,
            bg,
            fg,
            accent,
            link,
            heading,
            mode,
            brand,
            dry_run,
            backup,
        } => run_apply_colors(
            &cli,
            name.as_ref(),
            *list_presets,
            *from_base,
            bg.as_ref(),
            fg.as_ref(),
            accent.as_ref(),
            link.as_ref(),
            heading.as_ref(),
            *mode,
            brand,
            *dry_run,
            *backup,
        ),
        Command::ShowColorThemes { out, open } => run_show_color_themes(&cli, out.as_ref(), *open),
        Command::ListThemes => run_list_themes(),
    }
}

fn run_list_themes() -> Result<()> {
    for theme in embedded::template_names() {
        println!("{theme}");
    }
    Ok(())
}

fn run_scan(cli: &Cli, articles_dir: &PathBuf) -> Result<()> {
    let root = root_dir(cli)?;
    let _config =
        crate::config_loader::load_config(&root).with_context(|| "failed to load stbl.yaml")?;
    let docs = walk::walk_content(
        &root,
        articles_dir,
        cli.unknown_header_keys.into(),
        cli.verbose,
    )?;
    match assemble_site(docs) {
        Ok(site) => {
            println!("pages: {}", site.pages.len());
            println!("series: {}", site.series.len());
            let summary = handle_writeback(&root, cli, &site, WriteBackMode::DryRun)?;
            println!("{summary}");
            Ok(())
        }
        Err(diagnostics) => {
            for diag in diagnostics {
                let label = match diag.level {
                    DiagnosticLevel::Warning => "warning",
                    DiagnosticLevel::Error => "error",
                };
                if let Some(path) = diag.source_path {
                    eprintln!("{label}: {path}: {}", diag.message);
                } else {
                    eprintln!("{label}: {}", diag.message);
                }
            }
            std::process::exit(1);
        }
    }
}

fn run_plan(cli: &Cli, articles_dir: &PathBuf, dot: Option<&PathBuf>) -> Result<()> {
    let root = root_dir(cli)?;
    let config =
        crate::config_loader::load_config(&root).with_context(|| "failed to load stbl.yaml")?;
    let docs = walk::walk_content(
        &root,
        articles_dir,
        cli.unknown_header_keys.into(),
        cli.verbose,
    )?;
    let content = match assemble_site(docs) {
        Ok(site) => site,
        Err(diagnostics) => {
            for diag in diagnostics {
                let label = match diag.level {
                    DiagnosticLevel::Warning => "warning",
                    DiagnosticLevel::Error => "error",
                };
                if let Some(path) = diag.source_path {
                    eprintln!("{label}: {path}: {}", diag.message);
                } else {
                    eprintln!("{label}: {}", diag.message);
                }
            }
            std::process::exit(1);
        }
    };
    let mut project = stbl_core::model::Project {
        root: root.clone(),
        config,
        content,
        image_alpha: BTreeMap::new(),
        image_variants: Default::default(),
        video_variants: Default::default(),
    };
    let (mut asset_index, mut asset_lookup) =
        assets::discover_assets_for_theme(&root, &project.config.theme.variant)
            .with_context(|| format!("failed to discover assets under {}", root.display()))?;
    assets::include_site_logo(&root, &project.config, &mut asset_index, &mut asset_lookup)
        .with_context(|| "failed to resolve site.logo")?;
    assets::include_site_icon(&root, &project.config, &mut asset_index, &mut asset_lookup)
        .with_context(|| "failed to resolve site.icon")?;
    form_deployment::include_form_deployment(&project, &mut asset_index, &mut asset_lookup)?;
    let (image_plan, _image_lookup) =
        media::discover_images(&project).with_context(|| "failed to discover images")?;
    project.image_alpha = image_plan.alpha.clone();
    project.image_variants = stbl_core::media::build_image_variant_index(
        &image_plan,
        &project.config.media.images.widths,
        project.config.media.images.format_mode,
    );
    let (video_plan, _video_lookup) =
        media::discover_videos(&project).with_context(|| "failed to discover videos")?;
    project.video_variants = stbl_core::media::build_video_variant_index(
        &video_plan,
        &project.config.media.video.heights,
    );
    let plan = exec::plan_build(&project, &asset_index, &image_plan, &video_plan)?;

    if let Some(dot_path) = dot {
        let dot_contents = render_dot(&plan);
        let output_path = if dot_path.is_absolute() {
            dot_path.clone()
        } else {
            root.join(dot_path)
        };
        std::fs::write(&output_path, dot_contents)
            .with_context(|| format!("failed to write {}", output_path.display()))?;
        println!("wrote {}", output_path.display());
    } else {
        println!("tasks: {}", plan.tasks.len());
        println!("edges: {}", plan.edges.len());
        for task in &plan.tasks {
            println!("task: {} {}", kind_label(&task.kind), task.id.0);
        }
        for (from, to) in &plan.edges {
            println!("edge: {} -> {}", from.0, to.0);
        }
    }
    let summary = handle_writeback(&root, cli, &project.content, WriteBackMode::DryRun)?;
    println!("{summary}");
    Ok(())
}

fn run_verify(cli: &Cli, articles_dir: &PathBuf, strict: bool) -> Result<()> {
    let root = root_dir(cli)?;
    let exit_code = crate::verify::run_verify(&root, articles_dir, strict, cli.verbose)?;
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
    Ok(())
}

fn run_clean(cli: &Cli) -> Result<()> {
    let root = root_dir(cli)?;
    let config =
        crate::config_loader::load_config(&root).with_context(|| "failed to load stbl.yaml")?;
    let cache_dir = default_cache_dir_for_config(&config)?;
    if cache_dir.exists() {
        std::fs::remove_dir_all(&cache_dir)
            .with_context(|| format!("failed to remove {}", cache_dir.display()))?;
        println!("removed {}", cache_dir.display());
    } else {
        println!("cache not found: {}", cache_dir.display());
    }
    Ok(())
}

fn apply_build_overrides(
    root: &Path,
    config: &mut SiteConfig,
    theme_override: Option<&str>,
    color_theme_override: Option<&str>,
    base_url_override: Option<&str>,
) -> Result<()> {
    if let Some(theme) = theme_override {
        let theme = theme.trim();
        if theme.is_empty() {
            bail!("--theme must not be empty");
        }
        config.theme.variant = theme.to_string();
        eprintln!("warning: using build-only theme override '{theme}'; stbl.yaml was not modified");
    }

    if let Some(color_theme) = color_theme_override {
        let presets = color_presets::load_color_presets_for_root(root)?;
        let preset = presets.get(color_theme).ok_or_else(|| {
            anyhow::anyhow!(
                "unknown color preset '{color_theme}' (use apply-colors --list-presets)"
            )
        })?;
        color_presets::validate_preset(color_theme, preset)?;
        config.theme.colors = preset.colors.clone();
        config.theme.nav = preset.nav.clone();
        if let Some(wide_background) = preset.wide_background.clone() {
            config.theme.wide_background = wide_background;
        }
        config.theme.color_scheme = Some(ThemeColorScheme {
            name: Some(color_theme.to_string()),
            mode: Some(ThemeColorSchemeMode::Auto),
            source: Some(ThemeColorSchemeSource::Preset),
            base: None,
        });
        eprintln!(
            "warning: using build-only color theme '{color_theme}'; stbl.yaml was not modified"
        );
    }

    if let Some(base_url) = base_url_override {
        let base_url = base_url.trim();
        if base_url.is_empty() {
            bail!("--base-url must not be empty");
        }
        config.site.base_url = base_url.to_string();
        eprintln!(
            "warning: using build-only base URL override '{base_url}'; stbl.yaml was not modified"
        );
    }

    Ok(())
}

fn run_build(
    cli: &Cli,
    articles_dir: &PathBuf,
    out: Option<&PathBuf>,
    theme_override: Option<&str>,
    color_theme_override: Option<&str>,
    base_url_override: Option<&str>,
    publish_to: Option<&String>,
    no_cache: bool,
    cache_path_override: Option<&PathBuf>,
    fast_images: bool,
    precompress: bool,
    fast_compress: bool,
    regenerate_content: bool,
    jobs: Option<usize>,
    preview: bool,
    beep: bool,
    no_beep: bool,
    preview_host: &str,
    preview_port: u16,
    preview_open: bool,
    preview_index: &str,
) -> Result<()> {
    let root = root_dir(cli)?;
    let mut config = crate::config_loader::load_config_for_build(&root)
        .with_context(|| "failed to load stbl.yaml")?;
    apply_build_overrides(
        &root,
        &mut config,
        theme_override,
        color_theme_override,
        base_url_override,
    )?;
    let publish_command = require_publish_command(
        publish_to.map(|value| value.as_str()),
        config.publish.as_ref(),
    )?
    .map(|command| command.to_string());
    if fast_images {
        config.media.images.format_mode = stbl_core::model::ImageFormatMode::Fast;
    }
    let docs = walk::walk_content(
        &root,
        articles_dir,
        cli.unknown_header_keys.into(),
        cli.verbose,
    )?;
    let mut content = match assemble_site(docs) {
        Ok(site) => site,
        Err(diagnostics) => {
            for diag in diagnostics {
                let label = match diag.level {
                    DiagnosticLevel::Warning => "warning",
                    DiagnosticLevel::Error => "error",
                };
                if let Some(path) = diag.source_path {
                    eprintln!("{label}: {path}: {}", diag.message);
                } else {
                    eprintln!("{label}: {}", diag.message);
                }
            }
            std::process::exit(1);
        }
    };
    let effective_preview = preview || preview_open;
    assign_writeback_timestamps(&root, &mut content, &config)?;
    if effective_preview {
        content.write_back.edits.clear();
    }
    let mut project = stbl_core::model::Project {
        root: root.clone(),
        config,
        content,
        image_alpha: BTreeMap::new(),
        image_variants: Default::default(),
        video_variants: Default::default(),
    };
    let (mut asset_index, mut asset_lookup) =
        assets::discover_assets_for_theme(&root, &project.config.theme.variant)
            .with_context(|| format!("failed to discover assets under {}", root.display()))?;
    assets::include_site_logo(&root, &project.config, &mut asset_index, &mut asset_lookup)
        .with_context(|| "failed to resolve site.logo")?;
    assets::include_site_icon(&root, &project.config, &mut asset_index, &mut asset_lookup)
        .with_context(|| "failed to resolve site.icon")?;
    if !effective_preview {
        form_deployment::include_form_deployment(&project, &mut asset_index, &mut asset_lookup)?;
    }
    let (image_plan, image_lookup) =
        media::discover_images(&project).with_context(|| "failed to discover images")?;
    project.image_alpha = image_plan.alpha.clone();
    project.image_variants = stbl_core::media::build_image_variant_index(
        &image_plan,
        &project.config.media.images.widths,
        project.config.media.images.format_mode,
    );
    media::resolve_banner_paths(&mut project).with_context(|| "failed to resolve banners")?;
    let (video_plan, video_lookup) =
        media::discover_videos(&project).with_context(|| "failed to discover videos")?;
    project.video_variants = stbl_core::media::build_video_variant_index(
        &video_plan,
        &project.config.media.video.heights,
    );
    let asset_manifest =
        stbl_core::assets::build_asset_manifest(&asset_index, project.config.assets.cache_busting);
    let plan = exec::plan_build(&project, &asset_index, &image_plan, &video_plan)?;

    let out_dir = match out {
        Some(path) => {
            if path.is_absolute() {
                path.clone()
            } else {
                root.join(path)
            }
        }
        None => default_out_dir(&project.config)?,
    };

    let enable_brotli = precompress && !fast_compress;
    let files_expected = collect_files_outputs(&root)?;
    prune_out_dir(
        &out_dir,
        &plan,
        precompress,
        enable_brotli,
        cli.verbose,
        &files_expected,
    )?;

    let output_count: usize = plan.tasks.iter().map(|task| task.outputs.len()).sum();

    let (mut cache, cache_state, cache_path) =
        open_cache_store(&root, &project.config, no_cache, cache_path_override)?;
    let report = exec::execute_plan(
        &project,
        &plan,
        &out_dir,
        &asset_index,
        &asset_lookup,
        &image_lookup,
        &video_lookup,
        &asset_manifest,
        cache.as_mut().map(|store| store as &mut dyn CacheStore),
        jobs,
        regenerate_content,
    )?;
    let copied_files = copy_files_dir(&root, &out_dir)?;
    if cli.verbose && copied_files > 0 {
        println!("copied {} files", copied_files);
    }
    if precompress {
        let level = if fast_compress { 1 } else { 6 };
        crate::precompress::write_gzip_files(&out_dir, level, cli.verbose)?;
    }
    if enable_brotli {
        crate::precompress::write_brotli_files(&out_dir, 5, cli.verbose)?;
    }
    println!("tasks: {}", plan.tasks.len());
    println!("edges: {}", plan.edges.len());
    println!("outputs: {}", output_count);
    println!("executed: {}", report.executed);
    println!("skipped: {}", report.skipped);
    println!("cache: {}", cache_state);
    println!("out: {}", out_dir.display());
    if let Some(path) = cache_path {
        println!("cache_path: {}", path.display());
    }

    if let Some(destination) = publish_to {
        let command = render_publish_command(
            publish_command.as_deref().unwrap_or_default(),
            &out_dir,
            destination,
        );
        run_publish_command(&command, &root)?;
    }

    let writeback_mode = if effective_preview {
        WriteBackMode::DryRun
    } else {
        WriteBackMode::Apply
    };
    let summary = handle_writeback(&root, cli, &project.content, writeback_mode)?;
    println!("{summary}");
    if should_beep(effective_preview, beep, no_beep) {
        print!("\x07");
    }
    if preview && preview_open {
        eprintln!("notice: --preview-open implies --preview");
    }
    if effective_preview {
        let no_open = !preview_open;
        preview::run_preview(preview::PreviewOpts {
            site_dir: None,
            out_dir: Some(out_dir),
            host: preview_host.to_string(),
            port: preview_port,
            no_open,
            index: preview_index.to_string(),
        })?;
    }
    Ok(())
}

fn should_beep(preview: bool, beep: bool, no_beep: bool) -> bool {
    if no_beep {
        return false;
    }
    if preview {
        return true;
    }
    beep
}

fn require_publish_command<'a>(
    publish_to: Option<&str>,
    publish: Option<&'a stbl_core::model::PublishConfig>,
) -> Result<Option<&'a str>> {
    let Some(destination) = publish_to else {
        return Ok(None);
    };
    if destination.trim().is_empty() {
        anyhow::bail!("--publish-to requires a non-empty destination");
    }
    let command = publish
        .map(|config| config.command.trim())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("publish.command must be set when using --publish-to"))?;
    Ok(Some(command))
}

fn render_publish_command(command: &str, out_dir: &Path, destination: &str) -> String {
    let local_site = normalize_path(out_dir);
    command
        .replace("{{local-site}}", &local_site)
        .replace("{{destination}}", destination)
}

fn run_publish_command(command: &str, root: &Path) -> Result<()> {
    println!("publish: {}", command);
    let status = ProcessCommand::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(root)
        .status()
        .with_context(|| "failed to execute publish.command")?;
    if !status.success() {
        anyhow::bail!("publish.command failed with exit code {status}");
    }
    Ok(())
}

fn run_upgrade(cli: &Cli, force: bool) -> Result<()> {
    let root = root_dir(cli)?;
    let result = crate::upgrade::upgrade_site(&root, force)?;
    for warning in result.warnings {
        eprintln!("warning: {warning}");
    }
    println!("wrote {}", root.join("stbl.yaml").display());
    Ok(())
}

fn run_init(
    title: &str,
    url: &str,
    language: &str,
    kind: InitKindArg,
    theme: Option<&String>,
    color_theme: Option<&String>,
    copy_all: bool,
    target_dir: Option<&PathBuf>,
) -> Result<()> {
    let target_dir = match target_dir {
        Some(path) => path.clone(),
        None => std::env::current_dir().context("failed to resolve current directory")?,
    };
    let kind = match kind {
        InitKindArg::Blog => crate::init::InitKind::Blog,
        InitKindArg::LandingPage => crate::init::InitKind::LandingPage,
    };
    if let Some(theme) = color_theme {
        let presets = color_presets::load_color_presets_for_root(&target_dir)?;
        if !presets.contains_key(theme) {
            bail!("unknown color preset '{theme}' (use apply-colors --list-presets)");
        }
    }
    crate::init::init_site(crate::init::InitOptions {
        title: title.to_string(),
        base_url: url.to_string(),
        language: language.to_string(),
        kind,
        theme: theme.cloned(),
        color_theme: color_theme.cloned(),
        copy_all,
        target_dir,
    })
}

fn run_apply_colors(
    cli: &Cli,
    name: Option<&String>,
    list_presets: bool,
    from_base: bool,
    bg: Option<&String>,
    fg: Option<&String>,
    accent: Option<&String>,
    link: Option<&String>,
    heading: Option<&String>,
    mode: ApplyColorsModeArg,
    brand: &Vec<String>,
    dry_run: bool,
    backup: bool,
) -> Result<()> {
    let root = root_dir(cli)?;
    let presets = color_presets::load_color_presets_for_root(&root)?;
    if list_presets {
        for preset in presets.keys() {
            println!("{preset}");
        }
        return Ok(());
    }
    if from_base {
        if name.is_some() {
            bail!("cannot combine preset name with --from-base");
        }
        let bg = bg.ok_or_else(|| anyhow::anyhow!("--bg is required with --from-base"))?;
        let accent =
            accent.ok_or_else(|| anyhow::anyhow!("--accent is required with --from-base"))?;
        let derived = color_derive::derive_from_base(color_derive::BaseColorsInput {
            bg: bg.to_string(),
            fg: fg.cloned(),
            accent: accent.to_string(),
            link: link.cloned(),
            heading: heading.cloned(),
            mode: mode.into(),
            brand: brand.clone(),
        })?;
        let config_path = root.join("stbl.yaml");
        if !config_path.exists() {
            bail!("missing stbl.yaml in {}", root.display());
        }
        let raw = fs::read_to_string(&config_path)
            .with_context(|| format!("failed to read {}", config_path.display()))?;
        let mut doc: Value =
            serde_yaml::from_str(&raw).with_context(|| "failed to parse stbl.yaml")?;
        color_apply::apply_derived_to_yaml(&mut doc, &derived)?;
        let mut yaml = serde_yaml::to_string(&doc).context("failed to serialize stbl.yaml")?;
        if !yaml.ends_with('\n') {
            yaml.push('\n');
        }
        if dry_run {
            print!("{yaml}");
        } else {
            if backup {
                let backup_path = config_path.with_extension("yaml.bak");
                fs::copy(&config_path, &backup_path)
                    .with_context(|| format!("failed to write {}", backup_path.display()))?;
            }
            fs::write(&config_path, yaml)
                .with_context(|| format!("failed to write {}", config_path.display()))?;
            println!("updated {}", config_path.display());
        }
        return Ok(());
    }

    let Some(name) = name else {
        bail!("missing preset name (use --list-presets to see options)");
    };
    let preset = presets
        .get(name)
        .ok_or_else(|| anyhow::anyhow!("unknown preset '{name}' (use --list-presets)"))?;
    color_presets::validate_preset(name, preset)?;
    let config_path = root.join("stbl.yaml");
    if !config_path.exists() {
        bail!("missing stbl.yaml in {}", root.display());
    }
    let raw = fs::read_to_string(&config_path)
        .with_context(|| format!("failed to read {}", config_path.display()))?;
    let mut doc: Value = serde_yaml::from_str(&raw).with_context(|| "failed to parse stbl.yaml")?;
    color_apply::apply_preset_to_yaml(&mut doc, name, preset)?;
    let mut yaml = serde_yaml::to_string(&doc).context("failed to serialize stbl.yaml")?;
    if !yaml.ends_with('\n') {
        yaml.push('\n');
    }
    if dry_run {
        print!("{yaml}");
    } else {
        if backup {
            let backup_path = config_path.with_extension("yaml.bak");
            fs::copy(&config_path, &backup_path)
                .with_context(|| format!("failed to write {}", backup_path.display()))?;
        }
        fs::write(&config_path, yaml)
            .with_context(|| format!("failed to write {}", config_path.display()))?;
        println!("updated {}", config_path.display());
    }
    Ok(())
}

fn run_show_color_themes(cli: &Cli, out: Option<&PathBuf>, open: bool) -> Result<()> {
    let root = root_dir(cli)?;
    let presets = color_presets::load_color_presets_for_root(&root)?;
    let out_path = match out {
        Some(path) => path.to_path_buf(),
        None => color_preview::default_color_preview_path()?,
    };
    color_preview::write_color_theme_preview(&out_path, &presets)?;
    println!("Wrote color theme preview: {}", out_path.display());
    if open {
        let parent = out_path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("invalid output path {}", out_path.display()))?;
        let index = out_path
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("invalid output path {}", out_path.display()))?
            .to_string_lossy()
            .to_string();
        preview::run_preview(preview::PreviewOpts {
            site_dir: None,
            out_dir: Some(parent.to_path_buf()),
            host: "127.0.0.1".to_string(),
            port: 0,
            no_open: false,
            index,
        })?;
    }
    Ok(())
}

fn root_dir(cli: &Cli) -> Result<PathBuf> {
    match &cli.source_dir {
        Some(path) => {
            if path.is_absolute() {
                Ok(path.clone())
            } else {
                let cwd = std::env::current_dir().context("failed to read current directory")?;
                Ok(cwd.join(path))
            }
        }
        None => std::env::current_dir().context("failed to read current directory"),
    }
}

fn handle_writeback(
    root: &PathBuf,
    cli: &Cli,
    site: &stbl_core::model::SiteContent,
    mode: WriteBackMode,
) -> Result<String> {
    let ready_edits: Vec<_> = site
        .write_back
        .edits
        .iter()
        .filter(|edit| edit.new_header_text.is_some() && edit.new_body.is_some())
        .collect();
    let doc_count = ready_edits.len();
    if matches!(mode, WriteBackMode::DryRun) {
        return Ok(format!("would modify {} documents", doc_count));
    }
    if cli.no_writeback {
        return Ok(format!("would modify {} documents", doc_count));
    }
    if doc_count == 0 {
        return Ok("modified 0 documents".to_string());
    }
    for edit in &ready_edits {
        let path = root.join(&edit.path);
        let contents = format!(
            "{}{}",
            edit.new_header_text.as_ref().unwrap(),
            edit.new_body.as_ref().unwrap()
        );
        write_markdown_preserving_mtime(&path, &contents)
            .with_context(|| format!("failed to write {}", path.display()))?;
    }
    if cli.commit_writeback {
        let touched = ready_edits
            .iter()
            .map(|edit| edit.path.as_str())
            .filter(|path| path.ends_with(".md"))
            .collect::<Vec<_>>();
        commit_writeback(root, &touched)?;
        return Ok(format!("modified and committed {} documents", doc_count));
    }
    Ok(format!("modified {} documents", doc_count))
}

fn write_markdown_preserving_mtime(path: &Path, contents: &str) -> Result<()> {
    let original_mtime = fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok();
    fs::write(path, contents)?;
    if let Some(mtime) = original_mtime {
        restore_file_mtime(path, mtime)?;
    }
    Ok(())
}

fn restore_file_mtime(path: &Path, mtime: SystemTime) -> Result<()> {
    #[cfg(unix)]
    {
        restore_file_mtime_unix(path, mtime)
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mtime);
        Ok(())
    }
}

#[cfg(unix)]
fn restore_file_mtime_unix(path: &Path, mtime: SystemTime) -> Result<()> {
    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }

    unsafe extern "C" {
        fn utimensat(
            dirfd: i32,
            pathname: *const std::os::raw::c_char,
            times: *const Timespec,
            flags: i32,
        ) -> i32;
    }

    const AT_FDCWD: i32 = -100;
    const UTIME_OMIT: i64 = (1_i64 << 30) - 2;

    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| anyhow::anyhow!("path contains interior NUL byte"))?;
    let modified = system_time_to_timespec(mtime);
    let times = [
        Timespec {
            tv_sec: 0,
            tv_nsec: UTIME_OMIT,
        },
        Timespec {
            tv_sec: modified.tv_sec,
            tv_nsec: modified.tv_nsec,
        },
    ];
    let rc = unsafe { utimensat(AT_FDCWD, c_path.as_ptr(), times.as_ptr(), 0) };
    if rc == 0 {
        return Ok(());
    }
    Err(io::Error::last_os_error()).context("failed to restore file mtime")
}

#[cfg(unix)]
struct TimespecRepr {
    tv_sec: i64,
    tv_nsec: i64,
}

#[cfg(unix)]
fn system_time_to_timespec(time: SystemTime) -> TimespecRepr {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => TimespecRepr {
            tv_sec: duration.as_secs() as i64,
            tv_nsec: i64::from(duration.subsec_nanos()),
        },
        Err(err) => {
            let duration = err.duration();
            let (secs, nanos) = system_time_before_epoch(duration);
            TimespecRepr {
                tv_sec: secs,
                tv_nsec: nanos,
            }
        }
    }
}

#[cfg(unix)]
fn system_time_before_epoch(duration: Duration) -> (i64, i64) {
    let secs = duration.as_secs() as i64;
    let nanos = i64::from(duration.subsec_nanos());
    if nanos == 0 {
        (-secs, 0)
    } else {
        (-secs - 1, 1_000_000_000 - nanos)
    }
}

fn assign_writeback_timestamps(
    root: &Path,
    site: &mut SiteContent,
    config: &SiteConfig,
) -> Result<()> {
    let now_ts = current_writeback_timestamp(config.system.as_ref());

    for page in &mut site.pages {
        assign_page_writeback_timestamps(
            root,
            &mut site.write_back.edits,
            &page.source_path,
            &mut page.header,
            now_ts,
            config.system.as_ref(),
        )?;
    }
    for series in &mut site.series {
        assign_page_writeback_timestamps(
            root,
            &mut site.write_back.edits,
            &series.index.source_path,
            &mut series.index.header,
            now_ts,
            config.system.as_ref(),
        )?;
        for part in &mut series.parts {
            assign_page_writeback_timestamps(
                root,
                &mut site.write_back.edits,
                &part.page.source_path,
                &mut part.page.header,
                now_ts,
                config.system.as_ref(),
            )?;
        }
    }
    Ok(())
}

fn assign_page_writeback_timestamps(
    root: &Path,
    edits: &mut Vec<WriteBackEdit>,
    source_path: &str,
    header: &mut stbl_core::header::Header,
    now_ts: i64,
    system: Option<&SystemConfig>,
) -> Result<()> {
    if !header.is_published {
        return Ok(());
    }

    let mut updates = Vec::new();
    let published_baseline = normalized_published_baseline(header, now_ts, system);
    if header.published_needs_writeback && header.published.is_none() {
        header.published = Some(published_baseline);
        updates.push(("published", format_writeback_timestamp(published_baseline)));
    }

    if !header.updated_disabled {
        let published = header.published.or(Some(published_baseline));
        let current_updated = normalize_timestamp(header.updated, system);
        let fallback_updated = normalized_existing_or_now(header.updated_fallback, now_ts, system);
        let candidate_updated = match current_updated {
            Some(current) if fallback_updated > Some(current) => fallback_updated,
            Some(current) => Some(current),
            None => fallback_updated,
        };

        match stbl_core::templates::effective_updated_timestamp(published, candidate_updated) {
            Some(updated_ts) => {
                if header.updated != Some(updated_ts) {
                    header.updated = Some(updated_ts);
                    updates.push(("updated", format_writeback_timestamp(updated_ts)));
                }
            }
            None => {}
        }
    }

    if updates.is_empty() {
        return Ok(());
    }

    apply_header_updates(root, edits, source_path, &updates)
}

fn current_writeback_timestamp(system: Option<&SystemConfig>) -> i64 {
    let now = Local::now().timestamp();
    normalize_timestamp(Some(now), system).unwrap_or(now)
}

fn normalized_published_baseline(
    header: &stbl_core::header::Header,
    now_ts: i64,
    system: Option<&SystemConfig>,
) -> i64 {
    normalized_existing_or_now(header.updated_fallback, now_ts, system).unwrap_or(now_ts)
}

fn normalized_existing_or_now(
    timestamp: Option<i64>,
    now_ts: i64,
    system: Option<&SystemConfig>,
) -> Option<i64> {
    let value = timestamp?;
    if value <= 0 || value > now_ts {
        return Some(now_ts);
    }
    normalize_timestamp(Some(value), system).or(Some(now_ts))
}

fn format_writeback_timestamp(timestamp: i64) -> String {
    let dt = Local
        .timestamp_opt(timestamp, 0)
        .single()
        .unwrap_or_else(Local::now);
    dt.format("%Y-%m-%d %H:%M").to_string()
}

fn apply_header_updates(
    root: &Path,
    edits: &mut Vec<WriteBackEdit>,
    source_path: &str,
    updates: &[(&str, String)],
) -> Result<()> {
    if let Some(edit) = edits.iter_mut().find(|edit| edit.path == source_path) {
        if let Some(header_text) = edit.new_header_text.as_mut() {
            let style = detect_header_block_style(header_text);
            for (key, value) in updates {
                rewrite_header_line(header_text, style, key, value);
            }
        }
        return Ok(());
    }

    let raw = fs::read_to_string(root.join(source_path))
        .with_context(|| format!("failed to read {}", root.join(source_path).display()))?;
    let (mut new_header_text, new_body, style) = split_header_and_body(&raw)
        .with_context(|| format!("failed to prepare header writeback for {}", source_path))?;
    for (key, value) in updates {
        rewrite_header_line(&mut new_header_text, style, key, value);
    }
    edits.push(WriteBackEdit {
        path: source_path.to_string(),
        new_header_text: Some(new_header_text),
        new_body: Some(new_body),
    });
    Ok(())
}

fn rewrite_header_line(header_text: &mut String, style: HeaderBlockStyle, key: &str, value: &str) {
    let mut lines = header_text.lines().map(str::to_string).collect::<Vec<_>>();
    let mut replaced = false;
    for line in &mut lines {
        let Some((found_key, _)) = line.split_once(':') else {
            continue;
        };
        if found_key.trim() == key {
            *line = format!("{key}: {value}");
            replaced = true;
            break;
        }
    }
    if !replaced {
        match style {
            HeaderBlockStyle::Plain => lines.push(format!("{key}: {value}")),
            HeaderBlockStyle::FrontMatter => {
                let insert_at = lines
                    .iter()
                    .rposition(|line| line.trim() == "---")
                    .unwrap_or(lines.len());
                lines.insert(insert_at, format!("{key}: {value}"));
            }
        }
    }
    let mut updated = lines.join("\n");
    if !updated.ends_with('\n') {
        updated.push('\n');
    }
    if matches!(style, HeaderBlockStyle::Plain) && !updated.ends_with("\n\n") {
        updated.push('\n');
    }
    *header_text = updated;
}

#[derive(Debug, Clone, Copy)]
enum HeaderBlockStyle {
    Plain,
    FrontMatter,
}

fn detect_header_block_style(header_text: &str) -> HeaderBlockStyle {
    if header_text
        .lines()
        .next()
        .is_some_and(|line| line.trim() == "---")
    {
        HeaderBlockStyle::FrontMatter
    } else {
        HeaderBlockStyle::Plain
    }
}

fn split_header_and_body(raw: &str) -> Option<(String, String, HeaderBlockStyle)> {
    if let Some((header_text, body)) = split_frontmatter_header_and_body(raw) {
        return Some((header_text, body.to_string(), HeaderBlockStyle::FrontMatter));
    }
    let header_end = header_end_index(raw)?;
    let (header_text, body) = raw.split_at(header_end);
    Some((
        header_text.to_string(),
        body.to_string(),
        HeaderBlockStyle::Plain,
    ))
}

fn split_frontmatter_header_and_body(raw: &str) -> Option<(String, &str)> {
    let mut offset = 0;
    let mut iter = raw.split_inclusive('\n');
    let first = iter.next()?;
    if first.trim() != "---" {
        return None;
    }
    offset += first.len();
    for line in iter {
        offset += line.len();
        if line.trim() == "---" {
            let (header_text, body) = raw.split_at(offset);
            return Some((header_text.to_string(), body));
        }
    }
    None
}

fn header_end_index(raw: &str) -> Option<usize> {
    let mut offset = 0;
    let mut saw_header_line = false;
    let mut header_end = 0;
    for line in raw.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            header_end = offset + line.len();
            break;
        }
        if is_full_line_comment(line) {
            offset += line.len();
            header_end = offset;
            continue;
        }
        if !looks_like_header_line(line) {
            return None;
        }
        saw_header_line = true;
        offset += line.len();
        header_end = offset;
    }
    if !saw_header_line {
        return None;
    }
    if header_end == 0 {
        header_end = raw.len();
    }
    Some(header_end)
}

fn is_full_line_comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

fn looks_like_header_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    let (key, _) = match trimmed.split_once(':') {
        Some(value) => value,
        None => return false,
    };
    let key = key.trim_end();
    key == "llms.txt"
        || (!key.is_empty()
            && key
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-'))
}

fn validate_flags(cli: &Cli) -> Result<()> {
    let is_preview = match &cli.command {
        Command::Build {
            preview,
            preview_open,
            ..
        } => *preview || *preview_open,
        _ => false,
    };
    if cli.include_unpublished && !is_preview {
        anyhow::bail!("--include-unpublished requires --preview");
    }
    if cli.commit_writeback && cli.no_writeback {
        anyhow::bail!("--commit-writeback cannot be used with --no-writeback");
    }
    if let Command::Build {
        jobs: Some(value), ..
    } = &cli.command
    {
        if *value == 0 {
            anyhow::bail!("--jobs must be at least 1");
        }
    }
    Ok(())
}

fn commit_writeback(root: &PathBuf, touched: &[&str]) -> Result<()> {
    let repo_check = ProcessCommand::new("git")
        .arg("rev-parse")
        .arg("--is-inside-work-tree")
        .current_dir(root)
        .output();
    let repo_check = match repo_check {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            anyhow::bail!("git is not available on PATH")
        }
        Err(err) => return Err(err.into()),
    };
    if !repo_check.status.success() || String::from_utf8_lossy(&repo_check.stdout).trim() != "true"
    {
        anyhow::bail!("not a git repository: {}", root.display());
    }

    let status = ProcessCommand::new("git")
        .arg("status")
        .arg("--porcelain")
        .current_dir(root)
        .output()
        .context("failed to run git status")?;
    if !status.status.success() {
        anyhow::bail!(
            "git status failed: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    }

    if !touched.is_empty() {
        let add_status = ProcessCommand::new("git")
            .arg("add")
            .args(touched)
            .current_dir(root)
            .output()
            .context("failed to run git add")?;
        if !add_status.status.success() {
            anyhow::bail!(
                "git add failed: {}",
                String::from_utf8_lossy(&add_status.stderr)
            );
        }
    }

    let commit_status = ProcessCommand::new("git")
        .arg("commit")
        .arg("-m")
        .arg("stbl: write back header metadata")
        .current_dir(root)
        .output()
        .context("failed to run git commit")?;
    if !commit_status.status.success() {
        anyhow::bail!(
            "git commit failed: {}",
            String::from_utf8_lossy(&commit_status.stderr)
        );
    }
    Ok(())
}

fn open_cache_store(
    root: &PathBuf,
    config: &stbl_core::model::SiteConfig,
    no_cache: bool,
    cache_path_override: Option<&PathBuf>,
) -> Result<(Option<SqliteCacheStore>, &'static str, Option<PathBuf>)> {
    if no_cache {
        return Ok((None, "off", None));
    }
    let cache_path = match cache_path_override {
        Some(path) => {
            if path.is_absolute() {
                path.clone()
            } else {
                root.join(path)
            }
        }
        None => default_cache_dir_for_config(config)?.join("cache.sqlite"),
    };
    if let Some(parent) = cache_path.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            eprintln!(
                "warning: failed to create cache directory {}: {}",
                parent.display(),
                err
            );
            return Ok((None, "off", Some(cache_path)));
        }
    }
    match SqliteCacheStore::open(&cache_path) {
        Ok(store) => Ok((Some(store), "on", Some(cache_path))),
        Err(err) => {
            eprintln!(
                "warning: failed to open cache at {}: {}",
                cache_path.display(),
                err
            );
            Ok((None, "off", Some(cache_path)))
        }
    }
}

fn default_out_dir(config: &stbl_core::model::SiteConfig) -> Result<PathBuf> {
    Ok(default_cache_dir_for_config(config)?.join("out"))
}

fn default_cache_dir_for_config(config: &stbl_core::model::SiteConfig) -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME not set for default cache dir")?;
    Ok(PathBuf::from(home)
        .join(".cache")
        .join("stbl")
        .join(&config.site.id))
}

fn kind_label(kind: &stbl_core::model::TaskKind) -> &'static str {
    match kind {
        stbl_core::model::TaskKind::RenderPage { .. } => "RenderPage",
        stbl_core::model::TaskKind::RenderBlogIndex { .. } => "RenderBlogIndex",
        stbl_core::model::TaskKind::RenderSeries { .. } => "RenderSeries",
        stbl_core::model::TaskKind::RenderTagIndex { .. } => "RenderTagIndex",
        stbl_core::model::TaskKind::RenderTagsIndex => "RenderTagsIndex",
        stbl_core::model::TaskKind::RenderFrontPage => "RenderFrontPage",
        stbl_core::model::TaskKind::GenerateVarsCss { .. } => "GenerateVarsCss",
        stbl_core::model::TaskKind::GenerateMermaidSvg { .. } => "GenerateMermaidSvg",
        stbl_core::model::TaskKind::GenerateMermaidScript => "GenerateMermaidScript",
        stbl_core::model::TaskKind::PublishLlmsFile { .. } => "PublishLlmsFile",
        stbl_core::model::TaskKind::CopyImageOriginal { .. } => "CopyImageOriginal",
        stbl_core::model::TaskKind::ResizeImage { .. } => "ResizeImage",
        stbl_core::model::TaskKind::CopyVideoOriginal { .. } => "CopyVideoOriginal",
        stbl_core::model::TaskKind::TranscodeVideoMp4 { .. } => "TranscodeVideoMp4",
        stbl_core::model::TaskKind::ExtractVideoPoster { .. } => "ExtractVideoPoster",
        stbl_core::model::TaskKind::GenerateRss => "GenerateRss",
        stbl_core::model::TaskKind::GenerateSitemap => "GenerateSitemap",
        stbl_core::model::TaskKind::GenerateRobots => "GenerateRobots",
        stbl_core::model::TaskKind::CopyAsset { .. } => "CopyAsset",
    }
}

fn render_dot(plan: &stbl_core::model::BuildPlan) -> String {
    let mut output = String::from("digraph stbl {\n");
    for task in &plan.tasks {
        output.push_str(&format!(
            "  \"{}\" [label=\"{}\"];\n",
            task.id.0,
            kind_label(&task.kind)
        ));
    }
    for (from, to) in &plan.edges {
        output.push_str(&format!("  \"{}\" -> \"{}\";\n", from.0, to.0));
    }
    output.push_str("}\n");
    output
}

fn prune_out_dir(
    out_dir: &PathBuf,
    plan: &stbl_core::model::BuildPlan,
    precompress: bool,
    brotli: bool,
    verbose: bool,
    extra_expected: &std::collections::HashSet<String>,
) -> Result<()> {
    if !out_dir.exists() {
        return Ok(());
    }
    let mut expected = collect_expected_outputs(plan);
    expected.extend(extra_expected.iter().cloned());
    if precompress {
        expected.extend(crate::precompress::expected_gzip_outputs(plan));
    }
    if brotli {
        expected.extend(crate::precompress::expected_brotli_outputs(plan));
    }
    let mut removed_files = 0usize;
    let mut dirs = Vec::new();
    for entry in WalkDir::new(out_dir).min_depth(1) {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type().is_dir() {
            dirs.push(path.to_path_buf());
            continue;
        }
        let rel = path.strip_prefix(out_dir).unwrap_or(path);
        let key = normalize_path(rel);
        if !expected.contains(&key) {
            std::fs::remove_file(path)
                .with_context(|| format!("failed to remove {}", path.display()))?;
            removed_files += 1;
        }
    }
    dirs.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
    for dir in dirs {
        if dir == *out_dir {
            continue;
        }
        if is_dir_empty(&dir)? {
            std::fs::remove_dir(&dir)
                .with_context(|| format!("failed to remove {}", dir.display()))?;
        }
    }
    if verbose && removed_files > 0 {
        println!("pruned {} stale outputs", removed_files);
    }
    Ok(())
}

fn collect_expected_outputs(
    plan: &stbl_core::model::BuildPlan,
) -> std::collections::HashSet<String> {
    let mut expected = std::collections::HashSet::new();
    for task in &plan.tasks {
        for output in &task.outputs {
            expected.insert(normalize_path(&output.path));
        }
    }
    expected
}

fn collect_files_outputs(source_dir: &Path) -> Result<std::collections::HashSet<String>> {
    let mut expected = std::collections::HashSet::new();
    let files_dir = source_dir.join("files");
    if !files_dir.exists() {
        return Ok(expected);
    }
    for entry in WalkDir::new(&files_dir).min_depth(1) {
        let entry = entry?;
        if entry.file_type().is_dir() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(source_dir)
            .unwrap_or(entry.path());
        expected.insert(normalize_path(rel));
    }
    Ok(expected)
}

fn copy_files_dir(source_dir: &Path, out_dir: &Path) -> Result<usize> {
    let files_dir = source_dir.join("files");
    if !files_dir.exists() {
        return Ok(0);
    }
    let mut copied = 0usize;
    for entry in WalkDir::new(&files_dir).min_depth(0) {
        let entry = entry?;
        let rel = entry
            .path()
            .strip_prefix(source_dir)
            .unwrap_or(entry.path());
        let out_path = out_dir.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&out_path)
                .with_context(|| format!("failed to create {}", out_path.display()))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        fs::copy(entry.path(), &out_path)
            .with_context(|| format!("failed to copy {}", entry.path().display()))?;
        copied += 1;
    }
    Ok(copied)
}

fn normalize_path(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn is_dir_empty(path: &std::path::Path) -> Result<bool> {
    Ok(std::fs::read_dir(path)?.next().is_none())
}

impl From<UnknownHeaderKeys> for UnknownKeyPolicy {
    fn from(value: UnknownHeaderKeys) -> Self {
        match value {
            UnknownHeaderKeys::Error => UnknownKeyPolicy::Error,
            UnknownHeaderKeys::Warn => UnknownKeyPolicy::Warn,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    fn base_cli() -> Cli {
        Cli {
            include_unpublished: false,
            unknown_header_keys: UnknownHeaderKeys::Error,
            no_writeback: false,
            commit_writeback: false,
            source_dir: None,
            verbose: false,
            command: Command::Scan {
                articles_dir: PathBuf::from("articles"),
            },
        }
    }

    #[test]
    fn include_unpublished_requires_preview() {
        let mut cli = base_cli();
        cli.include_unpublished = true;
        let err = validate_flags(&cli).expect_err("expected error");
        assert!(err.to_string().contains("include-unpublished"));
    }

    #[test]
    fn list_themes_command_uses_embedded_theme_registry() {
        let cli = Cli::try_parse_from(["stbl_cli", "list-themes"]).expect("parse command");
        assert!(matches!(cli.command, Command::ListThemes));
        assert_eq!(
            embedded::template_names(),
            &["liberty", "minimal", "mono", "paper", "product", "stbl"]
        );
    }

    #[test]
    fn build_overrides_are_applied_without_changing_config_file() {
        let temp = TempDir::new().expect("tempdir");
        let config_path = temp.path().join("stbl.yaml");
        let original =
            "site:\n  id: demo\n  title: Demo\n  base_url: https://example.com/\n  language: en\n";
        fs::write(&config_path, original).expect("write config");
        let mut config = crate::config_loader::load_config(temp.path()).expect("load config");

        apply_build_overrides(
            temp.path(),
            &mut config,
            Some("minimal"),
            Some("slate"),
            Some("https://nextapp.org/sites/a/b/c/demo/"),
        )
        .expect("apply overrides");

        assert_eq!(config.theme.variant, "minimal");
        assert_eq!(config.theme.colors.bg.as_deref(), Some("#f8fafc"));
        assert_eq!(
            config
                .theme
                .color_scheme
                .as_ref()
                .and_then(|s| s.name.as_deref()),
            Some("slate")
        );
        assert_eq!(
            config.site.base_url,
            "https://nextapp.org/sites/a/b/c/demo/"
        );
        assert_eq!(
            fs::read_to_string(config_path).expect("read config"),
            original
        );
    }

    #[test]
    fn no_writeback_allowed_without_preview() {
        let mut cli = base_cli();
        cli.command = Command::Build {
            articles_dir: PathBuf::from("articles"),
            out: Some(PathBuf::from("out")),
            theme: None,
            color_theme: None,
            base_url: None,
            publish_to: None,
            no_cache: false,
            cache_path: None,
            fast_images: false,
            precompress: true,
            fast_compress: false,
            regenerate_content: false,
            jobs: None,
            preview: false,
            beep: false,
            no_beep: false,
            preview_host: "127.0.0.1".to_string(),
            preview_port: 8080,
            preview_open: false,
            preview_index: "index.html".to_string(),
        };
        cli.no_writeback = true;
        validate_flags(&cli).expect("no-writeback should be allowed");
    }

    #[test]
    fn commit_writeback_conflicts_with_no_writeback() {
        let mut cli = base_cli();
        cli.command = Command::Build {
            articles_dir: PathBuf::from("articles"),
            out: Some(PathBuf::from("out")),
            theme: None,
            color_theme: None,
            base_url: None,
            publish_to: None,
            no_cache: false,
            cache_path: None,
            fast_images: false,
            precompress: true,
            fast_compress: false,
            regenerate_content: false,
            jobs: None,
            preview: true,
            beep: false,
            no_beep: false,
            preview_host: "127.0.0.1".to_string(),
            preview_port: 8080,
            preview_open: false,
            preview_index: "index.html".to_string(),
        };
        cli.no_writeback = true;
        cli.commit_writeback = true;
        let err = validate_flags(&cli).expect_err("expected error");
        assert!(err.to_string().contains("commit-writeback"));
    }

    #[test]
    fn publish_requires_command() {
        let publish = stbl_core::model::PublishConfig {
            command: "  ".to_string(),
        };
        let err = require_publish_command(Some("dest"), Some(&publish)).expect_err("error");
        assert!(err.to_string().contains("publish.command"));
    }

    #[test]
    fn publish_requires_destination() {
        let publish = stbl_core::model::PublishConfig {
            command: "rsync {{local-site}} {{destination}}".to_string(),
        };
        let err = require_publish_command(Some("   "), Some(&publish)).expect_err("error");
        assert!(err.to_string().contains("publish-to"));
    }

    #[test]
    fn render_publish_command_replaces_tokens() {
        let command = render_publish_command(
            "rsync {{local-site}} {{destination}}",
            Path::new("out"),
            "dest",
        );
        assert!(command.contains("out"));
        assert!(command.contains("dest"));
        assert!(!command.contains("{{local-site}}"));
        assert!(!command.contains("{{destination}}"));
    }

    #[test]
    fn source_dir_resolves_relative_path() {
        let mut cli = base_cli();
        cli.source_dir = Some(PathBuf::from("examples/default"));
        let root = root_dir(&cli).expect("root dir");
        let expected = std::env::current_dir()
            .expect("cwd")
            .join("examples/default");
        assert_eq!(root, expected);
    }

    #[test]
    fn scan_dry_run_does_not_modify_files() {
        let temp = TempDir::new().expect("tempdir");
        write_fixture(temp.path());
        let before = read_fixture(temp.path());

        let mut cli = base_cli();
        cli.source_dir = Some(temp.path().to_path_buf());
        run_scan(&cli, &PathBuf::from("articles")).expect("scan");

        let after = read_fixture(temp.path());
        assert_eq!(before, after);
    }

    #[test]
    fn plan_dry_run_does_not_modify_files() {
        let temp = TempDir::new().expect("tempdir");
        write_fixture(temp.path());
        let before = read_fixture(temp.path());

        let mut cli = base_cli();
        cli.source_dir = Some(temp.path().to_path_buf());
        run_plan(&cli, &PathBuf::from("articles"), None).expect("plan");

        let after = read_fixture(temp.path());
        assert_eq!(before, after);
    }

    #[test]
    fn copy_files_dir_copies_recursively() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();
        let out_dir = root.join("out");
        fs::create_dir_all(root.join("files/subdir")).expect("create files");
        fs::create_dir_all(root.join("files/empty")).expect("create empty dir");
        fs::write(root.join("files/a.txt"), "a").expect("write a");
        fs::write(root.join("files/subdir/b.txt"), "b").expect("write b");

        let copied = copy_files_dir(root, &out_dir).expect("copy files");
        assert_eq!(copied, 2);
        assert!(out_dir.join("files/a.txt").exists());
        assert!(out_dir.join("files/subdir/b.txt").exists());
        assert!(out_dir.join("files/empty").is_dir());
    }

    #[test]
    fn timestamp_writeback_uses_configured_rounding_for_missing_dates() {
        let temp = TempDir::new().expect("tempdir");
        fs::create_dir_all(temp.path().join("articles")).expect("create articles");
        fs::write(
            temp.path().join("stbl.yaml"),
            "site:\n  id: \"fixture\"\n  title: \"Fixture\"\n  base_url: \"https://example.com/\"\n  language: \"en\"\nsystem:\n  date:\n    format: \"%Y-%m-%d %H:%M\"\n    roundup_seconds: 3600\n",
        )
        .expect("write config");
        fs::write(
            temp.path().join("articles/page.md"),
            "title: Page\n\nBody\n",
        )
        .expect("write page");

        let mut header = stbl_core::header::Header::default();
        header.title = Some("Page".to_string());
        header.published_needs_writeback = true;
        header.updated_fallback = Some(1_700_000_000);
        let mut site = SiteContent {
            pages: vec![stbl_core::model::Page {
                id: stbl_core::model::DocId(blake3::hash(b"page")),
                source_path: "articles/page.md".to_string(),
                header,
                body_markdown: "Body".to_string(),
                banner_name: None,
                media_refs: Vec::new(),
                url_path: "page".to_string(),
                content_hash: blake3::hash(b"content"),
            }],
            ..SiteContent::default()
        };
        let config = crate::config_loader::load_config_for_build(temp.path()).expect("load config");

        let now_ts = 1_720_006_949;
        let expected_published = normalize_timestamp(
            site.pages[0].header.updated_fallback,
            config.system.as_ref(),
        )
        .unwrap();
        assign_page_writeback_timestamps(
            temp.path(),
            &mut site.write_back.edits,
            "articles/page.md",
            &mut site.pages[0].header,
            normalize_timestamp(Some(now_ts), config.system.as_ref()).unwrap(),
            config.system.as_ref(),
        )
        .expect("assign timestamps");

        assert_eq!(site.pages[0].header.published, Some(expected_published));
        assert_eq!(site.pages[0].header.updated, None);
        let header = site.write_back.edits[0]
            .new_header_text
            .as_deref()
            .expect("header text");
        let expected = format_writeback_timestamp(expected_published);
        assert!(header.contains(&format!("published: {expected}")));
        assert!(!header.contains("updated: "));
    }

    #[test]
    fn timestamp_writeback_updates_stale_updated_from_newer_fallback() {
        let temp = TempDir::new().expect("tempdir");
        fs::create_dir_all(temp.path().join("articles")).expect("create articles");
        fs::write(
            temp.path().join("articles/page.md"),
            "title: Page\npublished: 2024-01-01 10:00\nupdated: 2024-01-01 10:00\n\nBody\n",
        )
        .expect("write page");
        fs::write(
            temp.path().join("stbl.yaml"),
            "site:\n  id: \"fixture\"\n  title: \"Fixture\"\n  base_url: \"https://example.com/\"\n  language: \"en\"\nsystem:\n  date:\n    format: \"%Y-%m-%d %H:%M\"\n    roundup_seconds: 3600\n",
        )
        .expect("write config");

        let mut header = stbl_core::header::Header::default();
        header.title = Some("Page".to_string());
        header.published = Some(1_704_103_200);
        header.updated = Some(1_704_103_200);
        header.updated_fallback = Some(1_704_110_500);
        let mut edits = Vec::new();
        let config = crate::config_loader::load_config_for_build(temp.path()).expect("load config");

        assign_page_writeback_timestamps(
            temp.path(),
            &mut edits,
            "articles/page.md",
            &mut header,
            1_704_103_200,
            config.system.as_ref(),
        )
        .expect("assign timestamps");

        assert_eq!(header.updated, Some(1_704_103_200));
        assert!(edits.is_empty());
    }

    #[test]
    fn timestamp_writeback_uses_now_when_mtime_is_invalid_or_future() {
        let mut header = stbl_core::header::Header::default();
        header.published_needs_writeback = true;
        header.updated_fallback = Some(9_999_999_999);
        let now_ts = normalize_timestamp(Some(1_720_006_949), None).unwrap();

        let published = normalized_published_baseline(&header, now_ts, None);
        assert_eq!(published, now_ts);

        header.updated_fallback = Some(0);
        let published = normalized_published_baseline(&header, now_ts, None);
        assert_eq!(published, now_ts);
    }

    #[test]
    fn timestamp_writeback_supports_frontmatter_headers() {
        let temp = TempDir::new().expect("tempdir");
        fs::create_dir_all(temp.path().join("articles")).expect("create articles");
        fs::write(
            temp.path().join("articles/page.md"),
            "---\ntitle: Page\ntype: info\n---\n\nBody\n",
        )
        .expect("write page");
        fs::write(
            temp.path().join("stbl.yaml"),
            "site:\n  id: \"fixture\"\n  title: \"Fixture\"\n  base_url: \"https://example.com/\"\n  language: \"en\"\n",
        )
        .expect("write config");

        let config = crate::config_loader::load_config_for_build(temp.path()).expect("load config");
        let mut header = stbl_core::header::Header::default();
        header.title = Some("Page".to_string());
        header.published_needs_writeback = true;
        let mut edits = Vec::new();

        assign_page_writeback_timestamps(
            temp.path(),
            &mut edits,
            "articles/page.md",
            &mut header,
            1_704_103_200,
            config.system.as_ref(),
        )
        .expect("assign timestamps");

        let header_text = edits[0].new_header_text.as_deref().expect("header text");
        assert!(header_text.starts_with("---\n"));
        assert!(header_text.contains("published: "));
        assert!(!header_text.contains("updated: "));
        assert!(header_text.contains("\n---\n"));
    }

    #[test]
    fn preview_build_assigns_timestamps_without_preparing_writeback() {
        let temp = TempDir::new().expect("tempdir");
        write_fixture(temp.path());

        let mut cli = base_cli();
        cli.source_dir = Some(temp.path().to_path_buf());
        cli.command = Command::Build {
            articles_dir: PathBuf::from("articles"),
            out: Some(PathBuf::from("out")),
            theme: None,
            color_theme: None,
            base_url: None,
            publish_to: None,
            no_cache: false,
            cache_path: None,
            fast_images: false,
            precompress: false,
            fast_compress: false,
            regenerate_content: false,
            jobs: None,
            preview: true,
            beep: false,
            no_beep: false,
            preview_host: "127.0.0.1".to_string(),
            preview_port: 8080,
            preview_open: false,
            preview_index: "index.html".to_string(),
        };

        let docs = walk::walk_content(
            temp.path(),
            &PathBuf::from("articles"),
            cli.unknown_header_keys.into(),
            cli.verbose,
        )
        .expect("walk content");
        let mut content = assemble_site(docs).expect("assemble site");
        let config = crate::config_loader::load_config_for_build(temp.path()).expect("load config");
        let effective_preview = match &cli.command {
            Command::Build {
                preview,
                preview_open,
                ..
            } => *preview || *preview_open,
            _ => false,
        };
        assign_writeback_timestamps(temp.path(), &mut content, &config).expect("assign timestamps");
        if effective_preview {
            content.write_back.edits.clear();
        }

        assert!(effective_preview);
        assert!(content.pages[0].header.published.is_some());
        assert!(content.pages[0].header.updated.is_none());
        assert!(content.write_back.edits.is_empty());
    }

    #[test]
    fn writeback_preserves_file_mtime() {
        let temp = TempDir::new().expect("tempdir");
        let path = temp.path().join("page.md");
        fs::write(&path, "title: Page\n\nBody\n").expect("write page");
        let before = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .expect("mtime before");

        std::thread::sleep(Duration::from_secs(1));
        write_markdown_preserving_mtime(
            &path,
            "title: Page\npublished: 2024-01-01 10:00\n\nBody\n",
        )
        .expect("write with preserved mtime");

        let after = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .expect("mtime after");
        assert_eq!(after, before);
    }

    fn write_fixture(root: &Path) {
        fs::create_dir_all(root.join("articles/series")).expect("create dirs");
        fs::write(
            root.join("stbl.yaml"),
            "site:\n  id: \"fixture\"\n  title: \"Fixture\"\n  base_url: \"https://example.com/\"\n  language: \"en\"\n",
        )
        .expect("write config");
        fs::write(root.join("articles/page1.md"), "title: Page One\n\nBody\n")
            .expect("write page1");
        fs::write(
            root.join("articles/series/index.md"),
            "title: Series Index\npublished: 2024-01-01 10:00\n\nSeries\n",
        )
        .expect("write series index");
        fs::write(
            root.join("articles/series/part1.md"),
            "title: Series Part\npublished: 2024-01-02 10:00\n\nPart\n",
        )
        .expect("write series part");
    }

    fn read_fixture(root: &Path) -> Vec<(PathBuf, String)> {
        let mut files = Vec::new();
        let paths = [
            root.join("articles/page1.md"),
            root.join("articles/series/index.md"),
            root.join("articles/series/part1.md"),
        ];
        for path in paths {
            let contents = fs::read_to_string(&path).expect("read file");
            files.push((path, contents));
        }
        files
    }
}
