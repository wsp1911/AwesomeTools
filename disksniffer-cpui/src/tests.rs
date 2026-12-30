use super::*;
use cpui::{Context, Offscreen};
use disksniffer_core::{
    scan::{KIND_CODE, RawNode},
    tree::{NULL, ScanTree},
};
use disksniffer_desktop::layout::MAX_ITEMS;
use std::sync::Arc;

fn node(name: &str, children: Vec<RawNode>) -> RawNode {
    let is_dir = !children.is_empty();
    RawNode {
        name: name.into(),
        size: if is_dir {
            children.iter().map(|kid| kid.size).sum()
        } else {
            4096
        },
        is_dir,
        kind: KIND_CODE,
        dominant: KIND_CODE,
        children,
    }
}

fn sample(files: usize) -> Box<Report> {
    let children = (0..files)
        .map(|i| node(&format!("文件-{i}.rs"), vec![]))
        .collect();
    let raw = node(
        "workspace",
        vec![node("src", children), node("other.rs", vec![])],
    );
    let tree = Arc::new(ScanTree::build(raw, "workspace".into(), 0, 8));
    let root = tree.root;
    Box::new(Report::new(tree, root).unwrap())
}

#[test]
fn aggregated_entries_conserve_bytes_at_both_levels() {
    let mut r = sample(MAX_ITEMS + 20);
    let id = r.dir.rows[0].id;
    let nested = r.dir.cells((960., 600.));
    assert!(nested.iter().any(|r| r.parent_id == id && r.id == NULL));
    r.enter(id).unwrap();
    assert_eq!(r.dir.count, MAX_ITEMS + 20);
    assert_eq!(r.dir.rows.len(), MAX_ITEMS);
    assert_eq!(r.dir.rows.last().unwrap().child_count, 21);
    assert_eq!(r.dir.rows.iter().map(|c| c.size).sum::<u64>(), r.dir.size);
    assert_eq!(
        r.tree.children_page(id, usize::MAX).unwrap().children.len(),
        r.dir.count
    );
}

#[test]
fn search_enters_parent_and_selects_file() {
    let mut r = sample(8);
    let hit = r.tree.search("文件-6.RS", SEARCH_LIMIT).pop().unwrap();
    r.hits = Some(vec![hit.clone()]);
    r.enter(hit.id).unwrap();
    assert!(r.hits.is_none());
    assert_eq!(r.dir.trail.len(), 2);
    assert_eq!(r.dir.id, hit.parent);
    assert_eq!(r.selected.as_ref().unwrap().path, hit.path);
    assert_eq!(r.jump, Some(hit.id));
    r.enter(r.tree.root).unwrap();
    assert!(r.selected.is_none());
}

#[test]
fn scan_worker_accepts_directories_and_rejects_files() {
    let scan = |path: &str| {
        Job::scan(path.into())
            .result
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
    };
    assert!(scan("Cargo.toml").is_err());
    let Ok(Update::Report(report)) = scan("src") else {
        panic!("scan failed");
    };
    assert!(report.summary.total_files >= 4);
    assert!(!report.tree.search("main.rs", 1).is_empty());
}

#[test]
fn small_window_renders_welcome_map_list_and_search() {
    let mut target = Offscreen::new(900., 560., 1.).unwrap();
    let mut ctx = Context::new(theme());
    let mut app = Explorer::default();
    let mut render = |app: &mut Explorer| {
        ctx.frame(&mut target, app);
        ctx.frame(&mut target, app);
        target.snapshot().pixels.clone()
    };
    let welcome = render(&mut app);
    app.report = Some(sample(40));
    let map = render(&mut app);
    assert!(map != welcome);
    app.list = true;
    let list = render(&mut app);
    assert!(list != map);
    let data = app.report.as_mut().unwrap();
    data.hits = Some(data.tree.search("文件", SEARCH_LIMIT));
    assert!(render(&mut app) != list);
}
