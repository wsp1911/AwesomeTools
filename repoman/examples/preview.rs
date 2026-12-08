//! Renders the window offscreen to target/preview-*.png, so the layout can be checked
//! without a display and without touching any real repository.

use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use cpui::{Context, Locale, Offscreen, Theme};
use repoman::app::{Phase, PreviewDialog, RepoMan};
use repoman::git::Status;
use repoman::model::Config;
use repoman::update::Work;

const HOME: &str = "/Users/you/projects/repos";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for (name, theme) in [("light", Theme::light()), ("dark", Theme::dark())] {
        let mut app = sample();
        render(&mut app, theme, &format!("target/preview-{name}.png"))?;

        // One row hovered, where the buttons a row keeps hidden come out.
        let mut hovered = sample();
        hovered.preview_hover(hovered.repos()[1].id);
        render(
            &mut hovered,
            theme,
            &format!("target/preview-{name}-hover.png"),
        )?;

        // The minimum window size, where the header is tightest.
        let mut narrow = sample();
        render_at(
            &mut narrow,
            theme,
            940.0,
            620.0,
            &format!("target/preview-{name}-narrow.png"),
        )?;

        let mut empty = RepoMan::from_config(Config::new(), storage());
        render(
            &mut empty,
            theme,
            &format!("target/preview-{name}-empty.png"),
        )?;

        let mut dialog = sample();
        dialog.preview_dialog(PreviewDialog::Add);
        render(
            &mut dialog,
            theme,
            &format!("target/preview-{name}-add.png"),
        )?;

        let mut dialog = sample();
        let dirty = dialog.repos()[2].id;
        dialog.preview_dialog(PreviewDialog::Edit(dirty));
        render(
            &mut dialog,
            theme,
            &format!("target/preview-{name}-edit.png"),
        )?;

        let mut dialog = sample();
        dialog.preview_dialog(PreviewDialog::Group);
        render(
            &mut dialog,
            theme,
            &format!("target/preview-{name}-group.png"),
        )?;

        let mut dialog = sample();
        let trash = dialog.repos()[5].id;
        dialog.preview_dialog(PreviewDialog::Delete(trash));
        render(
            &mut dialog,
            theme,
            &format!("target/preview-{name}-delete.png"),
        )?;

        let mut dialog = sample();
        dialog.preview_dialog(PreviewDialog::Purge(trash));
        render(
            &mut dialog,
            theme,
            &format!("target/preview-{name}-purge.png"),
        )?;

        let mut dialog = sample();
        let group = dialog.groups()[0].id;
        dialog.preview_dialog(PreviewDialog::GroupDelete(group));
        render(
            &mut dialog,
            theme,
            &format!("target/preview-{name}-group-delete.png"),
        )?;
    }
    Ok(())
}

/// The sample list: three groups, one loose clone, and every kind of status.
fn sample() -> RepoMan {
    let mut config = Config::new();
    let work = config.add_group("工作").expect("group");
    let open = config.add_group("开源").expect("group");
    config.add_group("学习").expect("group");
    for (group, name, branch) in [
        (Some(work), "codex", "main"),
        (Some(work), "deepseek-harness", "master"),
        (Some(work), "opencode", "dev"),
        (Some(open), "rig", "main"),
        (Some(open), "adk-rust", "main"),
        (Some(open), "octos", "main"),
        (Some(open), "vscode", "main"),
        (None, "clash-verge-rev", "main"),
    ] {
        config
            .add_repo(
                PathBuf::from(format!("{HOME}/{name}")),
                group,
                branch.to_string(),
                "origin".to_string(),
            )
            .expect("repo");
        let id = config.repos.last().expect("just added").id;
        let repo = config.repo_mut(id).expect("just added");
        repo.updated = Some("2025-12-08 09:41".to_string());
    }
    let ids: Vec<u64> = config.repos.iter().map(|repo| repo.id).collect();

    let mut app = RepoMan::from_config(config, storage());
    let mut show = |index: usize, status: Status, phase: Phase| {
        app.show(ids[index], status, phase);
    };
    show(0, behind(3), Phase::Idle);
    show(1, behind(0), Phase::Succeeded("更新 2 个提交".into()));
    show(2, dirty(1), Phase::Idle);
    show(3, ahead(2), Phase::Idle);
    show(4, behind(0), Phase::Idle);
    show(
        5,
        behind(0),
        Phase::Failed("有未完成的合并，请先处理".into()),
    );
    show(6, behind(1), Phase::Running(Work::Update));
    show(
        7,
        Status {
            missing: true,
            problem: Some("目录不存在".into()),
            ..Status::default()
        },
        Phase::Idle,
    );
    app
}

fn behind(count: u32) -> Status {
    Status {
        branch: Some("main".into()),
        behind: count,
        ..Status::default()
    }
}

fn ahead(count: u32) -> Status {
    Status {
        branch: Some("main".into()),
        ahead: count,
        ..Status::default()
    }
}

fn dirty(behind: u32) -> Status {
    Status {
        branch: Some("main".into()),
        behind,
        dirty: true,
        ..Status::default()
    }
}

fn storage() -> PathBuf {
    PathBuf::from("/Users/you/Library/Application Support/AwesomeTools/repoman/repos.json")
}

fn render(app: &mut RepoMan, theme: Theme, path: &str) -> Result<(), Box<dyn std::error::Error>> {
    render_at(app, theme, 1120.0, 800.0, path)
}

fn render_at(
    app: &mut RepoMan,
    theme: Theme,
    width: f32,
    height: f32,
    path: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut target = Offscreen::new(width, height, 2.0)?;
    let mut context = Context::new(theme);
    // The window installs the Chinese locale, so the previews must too.
    context.set_locale(Locale::zh_cn());
    for _ in 0..3 {
        context.frame(&mut target, app);
    }
    write_png(path, target.snapshot())?;
    Ok(())
}

fn write_png(path: &str, snapshot: &cpui::Snapshot) -> Result<(), Box<dyn std::error::Error>> {
    let file = File::create(path)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), snapshot.width, snapshot.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;

    let mut data = Vec::with_capacity((snapshot.width * snapshot.height * 4) as usize);
    for pixel in &snapshot.pixels {
        data.push((pixel >> 16) as u8);
        data.push((pixel >> 8) as u8);
        data.push(*pixel as u8);
        data.push((pixel >> 24) as u8);
    }
    writer.write_image_data(&data)?;
    Ok(())
}
