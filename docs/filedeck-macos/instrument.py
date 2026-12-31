"""Patch scratch source trees only. Run in an isolated copy of the two crates."""

import shutil
import subprocess
import sys
from pathlib import Path

from workload import APPS

DOC = Path(__file__).resolve().parent
ROOT = DOC.parent.parent
WORK = Path.cwd().resolve()
assert WORK != ROOT and (WORK / "complete").exists()


def replace(path, needle, text):
    source = path.read_text()
    assert source.count(needle) == 1, (path, needle)
    path.write_text(source.replace(needle, text))


def patch_gpui(src):
    replace(
        src / "view.rs",
        "        self.check_edit(window, cx);",
        """
        use crate::driver::Action as Step;
        let left=PaneIndex(0);
        let tab=self.workspace[left].tab();
        let ui=&self.tab_ui[&tab.id];
        let image=matches!(ui.preview.result(),Some(Ok(Preview::Image(_))));
        let handle=ui.scroll.0.borrow().base_handle.clone();
        let height=ui.file_layout(tab).row_height;
        let top=(-handle.offset().y / height).round() as usize;
        match crate::driver::run(&self.workspace,image,top,window.is_window_active()) {
            Step::Wait=>{},
            Step::NextFrame=>window.request_animation_frame(),
            Step::Wake(delay)=>{
                let delay=cx.background_executor().timer(delay);
                cx.spawn(async move |this,cx|{
                    delay.await;
                    let _=this.update(cx,|_,cx|cx.notify());
                }).detach();
            }
            Step::Sort=>self.sort(left,Column::Size,cx),
            Step::Reload=>self.refresh_tab(tab.id,cx),
            Step::Select(i)=>{
                self.select(left,Select::Only(i),cx);
                window.request_animation_frame();
            }
            Step::Scroll(row)=>{
                handle.set_offset(point(px(0.),-(height*row)));
                window.request_animation_frame();
            }
            Step::Copy(paths,to)=>self.batch(paths,filedeck_core::app::operations::Batch::Copy(to),cx),
            Step::Search(path)=>{
                let deck=cx.entity();
                window.defer(cx,move|window,cx|deck.update(cx,|d,cx|d.open_search(left,Some(path),window,cx)));
            }
        }
        self.check_edit(window, cx);""",
    )
    replace(
        src / "app/operations.rs",
        "    fn batch(&mut self,",
        "    pub(crate) fn batch(&mut self,",
    )
    path = src / "search_dialog.rs"
    replace(
        path,
        "        let first = Cell::new(true);",
        """        search.update(cx,|s,cx| s.restart(cx));
        let first = Cell::new(true);""",
    )
    replace(
        path,
        "let query = self.input.read(cx).value().trim().to_owned();",
        'let query = "needle".to_owned();',
    )
    replace(
        path,
        "        let scope = match &self.scope {",
        """        crate::driver::results(self.hits.len(),self.status==t!("search.count",n=100).as_ref());
        let scope = match &self.scope {""",
    )


def patch_cpui(src):
    replace(
        src / "main.rs",
        "        self.poll(ui);",
        """        self.poll(ui);
        // The immediate-mode layout engine may call App::ui several times in
        // one frame. Advance the trace once per frame, never per layout pass.
        if self.state.bench_time.replace(ui.elapsed())!=Some(ui.elapsed()){
        use crate::driver::Action as Step;
        let id=self.workspace[LEFT].tab().id;
        let image=matches!(self.state.media.previews.get(&id),Some((_,Some(Ok(files::Preview::Image(_))))));
        let w=ui.waker();
        match driver::run(&self.workspace,image,self.state.bench_top,ui.window_focused()){
            Step::Wait=>{},
            Step::NextFrame=>ui.request_repaint(),
            Step::Wake(delay)=>ui.request_repaint_after(delay),
            Step::Sort=>self.apply(LEFT,Action::Sort(Column::Size),&w),
            Step::Reload=>self.apply(LEFT,Action::Refresh,&w),
            Step::Select(i)=>{
                self.apply(LEFT,Action::Select(Select::Only(i)),&w);
                ui.request_repaint();
            }
            Step::Scroll(row)=>{
                self.state.bench_row=Some(row);
                ui.request_repaint();
            }
            Step::Search(path)=>self.apply(LEFT,Action::Search(Some(path)),&w),
            Step::Copy(paths,to)=>self.run(Operation::Batch(paths,Batch::Copy(to)),&w),
        }}else{ui.request_repaint();}""",
    )
    replace(
        src / "view.rs",
        "pub struct State {",
        """pub struct State {
    pub bench_time:Option<std::time::Duration>, pub bench_row: Option<usize>, pub bench_top:usize,""",
    )
    replace(
        src / "view/list.rs",
        "        if list.hovered()",
        """        if p==LEFT {
            self.s.bench_top=ui.top_row(&list).0;
            if let Some(row)=self.s.bench_row.take(){ui.set_top_row(&list,row,0.);}
        }
        if list.hovered()""",
    )
    replace(
        src / "dialogs.rs",
        "        self.update(ui);",
        """        if self.query.is_empty() {
            self.query="needle".into();
            self.restart(d.settings.search_threads,ui.waker());
        }
        self.update(ui);
        crate::driver::results(self.hits.len(),self.results.is_none());""",
    )


def build(version):
    name = APPS[version][0]
    folder = WORK / name
    src = folder / "src"
    shutil.copytree(ROOT / name / "src", src, dirs_exist_ok=True)
    shutil.copyfile(DOC / "driver.rs", src / "driver.rs")
    replace(src / "main.rs", "mod view;", "mod driver;\nmod view;")
    (patch_gpui if version == "GPUI" else patch_cpui)(src)
    subprocess.run(
        [
            "cargo",
            "rustc",
            "--locked",
            "--release",
            "--bin",
            name,
            "--",
            "-C",
            "link-arg=" + str(WORK / "probe.o"),
        ],
        cwd=folder,
        check=True,
    )

    package = folder / "target" / (APPS[version][1] + ".app")
    shutil.copytree(ROOT / name / "target" / package.name, package, dirs_exist_ok=True)
    shutil.copy2(folder / "target/release" / name, package / "Contents/MacOS" / name)
    subprocess.run(["codesign", "--force", "--sign", "-", package], check=True)
    subprocess.run(["codesign", "--verify", "--strict", package], check=True)


if __name__ == "__main__":
    subprocess.run(["clang", "-O2", "-c", DOC / "probe.c", "-o", "probe.o"], check=True)
    for version in sys.argv[1:] or APPS:
        build(version)
