use super::{Command, Explorer};
use disksniffer_core::{
    scan::{KIND_CODE, RawNode},
    tree::ScanTree,
};
use disksniffer_desktop::model::Report;
use gpui_kit::{
    AppContext, Entity, TestAppContext, WindowHandle, base::Root, px, size, test::TestWindowExt,
};
use std::sync::Arc;

fn node(name: &str, children: Vec<RawNode>) -> RawNode {
    let is_dir = !children.is_empty();
    RawNode {
        name: name.into(),
        size: if is_dir {
            children.iter().map(|c| c.size).sum()
        } else {
            4096
        },
        is_dir,
        kind: KIND_CODE,
        dominant: KIND_CODE,
        children,
    }
}

fn fixture(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Explorer>) {
    cx.update(gpui_kit::init);
    let mut view = None;
    let handle = cx.open_window(size(px(900.), px(560.)), |window, cx| {
        let explorer = cx.new(|cx| {
            let mut explorer = Explorer::new(None, window, cx);
            let root = node(
                "test",
                vec![
                    node("代码", vec![node("main.rs", vec![])]),
                    node("other.rs", vec![]),
                ],
            );
            let tree = Arc::new(ScanTree::build(root, "test".into(), 0, 1));
            explorer.data = Some(Box::new(Report::new(tree.clone(), tree.root).unwrap()));
            explorer
        });
        view = Some(explorer.clone());
        Root::new(explorer, window, cx)
    });
    (handle, view.unwrap())
}

#[gpui_kit::test]
fn list_drill_and_back(cx: &mut TestAppContext) {
    let (window, view) = fixture(cx);
    cx.update_window(window.into(), |_, w, cx| {
        w.click("list", cx);
        assert!(view.read(cx).list);
        w.click(("entry", 0usize), cx);
        let data = view.read(cx).data.as_ref().unwrap();
        assert_eq!(data.dir.trail.last().unwrap().name, "代码");
        w.press("backspace", cx);
        let data = view.read(cx).data.as_ref().unwrap();
        assert_eq!(data.dir.id, data.tree.root);
        w.click("map", cx);
        assert!(!view.read(cx).list);
    })
    .unwrap();
}

#[gpui_kit::test]
fn search_result_selects_the_containing_row(cx: &mut TestAppContext) {
    let (window, view) = fixture(cx);
    cx.update_window(window.into(), |_, w, cx| {
        view.update(cx, |view, cx| {
            let data = view.data.as_mut().unwrap();
            data.hits = Some(data.tree.search("MAIN.RS", 500));
            cx.notify();
        });
        w.render_frame(cx);
        w.click(("entry", 0usize), cx);
        let explorer = view.read(cx);
        let data = explorer.data.as_ref().unwrap();
        assert!(explorer.list && data.hits.is_none());
        assert_eq!(data.selected.as_ref().unwrap().name, "main.rs");
        assert_eq!(data.dir.trail.last().unwrap().name, "代码");
        assert!(data.check_trash_target(data.tree.root).is_err());
    })
    .unwrap();
}

#[gpui_kit::test]
fn backspace_in_path_does_not_navigate(cx: &mut TestAppContext) {
    let (window, view) = fixture(cx);
    cx.update_window(window.into(), |_, w, cx| {
        view.update(cx, |view, cx| {
            let id = view.data.as_ref().unwrap().dir.rows[0].id;
            view.dispatch(Command::Enter(id), w, cx);
        });
        w.render_frame(cx);
        w.click("path", cx);
        w.input("abc", cx);
        w.press("backspace", cx);
        let explorer = view.read(cx);
        assert_eq!(explorer.path.read(cx).value().as_ref(), "ab");
        assert_eq!(explorer.data.as_ref().unwrap().dir.trail.len(), 2);
    })
    .unwrap();
}
