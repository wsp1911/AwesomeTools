use crate::{
    App,
    explorer::{Browser, Nav},
    map::aggregate_parent,
};
use disksniffer_core::{
    scan::{KIND_CODE, RawNode},
    tree::ScanTree,
};
use disksniffer_desktop::{
    layout::AGGREGATED_ID,
    model::{Report, Update},
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use std::{sync::Arc, time::Duration};

fn node(name: &str, children: Vec<RawNode>) -> RawNode {
    RawNode {
        name: name.into(),
        size: if children.is_empty() {
            4096
        } else {
            children.iter().map(|c| c.size).sum()
        },
        is_dir: !children.is_empty(),
        kind: KIND_CODE,
        dominant: KIND_CODE,
        children,
    }
}
#[test]
fn folded_tiles_open_the_parent_list_instead_of_a_synthetic_node() {
    let files = (0..260).map(|i| node(&format!("{i}.rs"), vec![])).collect();
    let root = node("root", vec![node("代码", files)]);
    let tree = Arc::new(ScanTree::build(root, "root".into(), 0, 1));
    let mut report = Report::new(tree.clone(), tree.root).unwrap();
    let folder = report.dir.rows[0].id;
    let tile = report
        .dir
        .cells((900., 600.))
        .iter()
        .find(|cell| cell.id == AGGREGATED_ID)
        .unwrap();
    let parent = aggregate_parent(tile).unwrap();
    assert_eq!(parent, folder);
    let mut browser = Browser {
        report: Some(Box::new(report)),
        list: false,
    };
    let job = browser.navigate(Nav::List(parent)).unwrap().unwrap();
    assert!(browser.list);
    let Update::List(rows) = job
        .result
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap()
    else {
        panic!("expected rows")
    };
    assert_eq!(rows.len(), 260);
    assert!(rows.iter().all(|row| row.id != AGGREGATED_ID));
}

#[test]
fn search_enters_the_containing_directory() {
    let root = node("root", vec![node("子目录", vec![node("file.rs", vec![])])]);
    let tree = Arc::new(ScanTree::build(root, "root".into(), 0, 1));
    let mut report = Report::new(tree.clone(), tree.root).unwrap();
    let hits = tree.search("FILE.RS", 500);
    let id = hits[0].id;
    report.hits = Some(hits);
    let mut browser = Browser {
        report: Some(Box::new(report)),
        list: false,
    };
    browser.navigate(Nav::Enter(id)).unwrap();
    let data = browser.report.as_ref().unwrap();
    assert!(data.hits.is_none() && browser.list);
    assert_eq!(data.dir.trail.last().unwrap().name, "子目录");
    assert_eq!(data.jump, Some(id));
    assert!(data.check_trash_target(tree.root).is_err());
    browser.navigate(Nav::Up).unwrap();
    assert_eq!(browser.report.unwrap().dir.id, tree.root);
}

#[test]
fn native_scan_and_view_switch() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("example.txt"), "data").unwrap();
    let mut app = Headless::start(EngineConfig::new(Root::of::<App>())).unwrap();
    app.wait_for("选择文件夹").unwrap();
    app.type_text(
        "text:输入文件夹路径，按回车扫描",
        folder.path().to_str().unwrap(),
    )
    .unwrap();
    app.press("role:button[扫描]").unwrap();
    app.wait_for("role:button[列表]").unwrap();
    app.press("role:button[列表]").unwrap();
    app.wait_for("占当前目录").unwrap();
    app.press("role:button[树图]").unwrap();
    app.wait_for("最大文件").unwrap();
    assert!(!app.screen().shows("占当前目录"));
    app.type_text("text:搜索全部名称，按回车", "example.txt")
        .unwrap();
    app.submit("text:example.txt").unwrap();
    app.wait_for("搜索结果 · 1 项").unwrap();
}
