// Copied only into the two scratch builds. All samples live in memory until the end.
use filedeck_core::app::{PaneIndex, Workspace};
use std::{
    cell::RefCell,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
unsafe extern "C" {
    fn counters(pid: i32, out: *mut u64) -> i32;
}
pub enum Action {
    Wait,
    Wake(Duration),
    NextFrame,
    Sort,
    Reload,
    Select(usize),
    Scroll(usize),
    Search(PathBuf),
    Copy(Vec<PathBuf>, PathBuf),
}
enum Stage {
    Start,
    Load,
    Preview,
    Pause(Instant),
    Sort,
    Reload,
    Watch,
    Select,
    Scroll,
    Copy,
    Search,
    Done,
}
struct Driver {
    scene: String,
    count: usize,
    stage: Stage,
    schedule: Option<Instant>,
    inactive: usize,
    step: usize,
    marks: Vec<(&'static str, u128, [u64; 5])>,
    intervals: Vec<(u128, usize)>,
}
thread_local! {
    static RUN: RefCell<Driver> = RefCell::new(Driver {
        scene: std::env::var("FD_CASE").unwrap(),
        count: std::env::var("FD_N").unwrap().parse().unwrap(),
        stage: Stage::Start, schedule: None, inactive: 0, step: 0, marks: Vec::with_capacity(20),
        intervals: Vec::with_capacity(STEPS+1),
    });
}
fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}
pub fn run(ws: &Workspace, image: bool, top: usize, active: bool) -> Action {
    RUN.with_borrow_mut(|d| {
        if matches!(d.stage, Stage::Select | Stage::Scroll) && !active {
            d.inactive += 1;
        }
        d.tick(ws, image, top)
    })
}
pub fn results(count: usize, complete: bool) {
    RUN.with_borrow_mut(|d| {
        if matches!(d.stage, Stage::Search) {
            if count > 0 && !d.marks.iter().any(|x| x.0 == "hit") {
                d.mark("hit");
            }
            if complete {
                assert_eq!(count, 100);
                d.mark("found");
                d.finish();
            }
        }
    })
}
const SKIP: usize = 12;
const STEPS: usize = 180;
impl Driver {
    fn mark(&mut self, name: &'static str) {
        let mut values = [0; 5];
        // SAFETY: probe.c fills precisely five u64 counters for this live process.
        assert_eq!(
            unsafe { counters(std::process::id() as i32, values.as_mut_ptr()) },
            1
        );
        self.marks.push((name, stamp(), values));
    }
    fn finish(&mut self) {
        use std::fmt::Write;
        self.stage = Stage::Done;
        let mut text = format!("inactive,{}\n", self.inactive);
        for (key, ts, v) in &self.marks {
            writeln!(
                text,
                "{key},{ts},{},{},{},{},{}",
                v[0], v[1], v[2], v[3], v[4]
            )
            .unwrap();
        }
        for (ts, top) in &self.intervals {
            writeln!(text, "step,{ts},{top}").unwrap();
        }
        let root = PathBuf::from(std::env::var_os("HOME").unwrap());
        std::fs::write(root.join("working"), text).unwrap();
        std::fs::rename(root.join("working"), root.join("done")).unwrap();
    }
    fn pause(&mut self) -> Action {
        let time = Duration::from_millis(450);
        self.stage = Stage::Pause(Instant::now() + time);
        Action::Wake(time)
    }
    fn tick(&mut self, ws: &Workspace, image: bool, top: usize) -> Action {
        let tab = ws[PaneIndex(0)].tab();
        let ready = || {
            ws.visible()
                .iter()
                .all(|p| !p.tab().is_loading() && p.tab().error.is_none())
        };
        loop {
            match self.stage {
                Stage::Start => {
                    self.mark("render");
                    self.stage = Stage::Load;
                }
                Stage::Load => {
                    if !ready() {
                        return Action::Wait;
                    }
                    assert_eq!(tab.entries.len(), self.count);
                    assert_eq!(ws.visible().len(), if self.scene == "quad" { 4 } else { 2 });
                    for p in &ws.visible()[1..] {
                        assert_eq!(
                            p.tab().entries.len(),
                            match self.scene.as_str() {
                                "quad" => 10000,
                                "copy" => 0,
                                _ => 128,
                            }
                        );
                    }
                    self.mark("loaded");
                    if self.scene == "preview" {
                        self.stage = Stage::Preview;
                        continue;
                    }
                    return self.pause();
                }
                Stage::Preview => {
                    if !image {
                        return Action::Wait;
                    }
                    self.mark("decoded");
                    return self.pause();
                }
                Stage::Pause(deadline) => {
                    if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
                        return Action::Wake(wait);
                    }
                    self.mark("settled");
                    match self.scene.as_str() {
                        "preview" => {
                            self.finish();
                            return Action::Wait;
                        }
                        "search" => {
                            self.stage = Stage::Search;
                            return Action::Search(tab.location.folder().unwrap().to_owned());
                        }
                        "copy" => {
                            self.stage = Stage::Copy;
                            return Action::Copy(
                                tab.entries.iter().map(|e| e.path.clone()).collect(),
                                ws[PaneIndex(1)].tab().location.folder().unwrap().to_owned(),
                            );
                        }
                        "icons" | "icons60" | "compact" => self.stage = Stage::Scroll,
                        "small" => self.stage = Stage::Select,
                        _ => {
                            self.stage = Stage::Sort;
                            return Action::Sort;
                        }
                    }
                }
                Stage::Sort => {
                    if !ready() {
                        return Action::Wait;
                    }
                    assert_eq!(tab.entries.len(), self.count);
                    self.mark("sorted");
                    self.stage = Stage::Reload;
                    return Action::Reload;
                }
                Stage::Reload => {
                    if !ready() {
                        return Action::Wait;
                    }
                    assert_eq!(tab.entries.len(), self.count);
                    self.mark("reloaded");
                    self.stage = Stage::Watch;
                    // Never write to a directory supplied by the user's own session.
                    let root = PathBuf::from(std::env::var_os("HOME").unwrap());
                    let dir = tab.location.folder().unwrap();
                    assert!(dir.starts_with(root.parent().unwrap().join("data")));
                    let marker = dir.join("watch-probe.tmp");
                    std::fs::File::create_new(marker).unwrap();
                    return Action::Wait;
                }
                Stage::Watch => {
                    if !ready() || tab.entries.len() != self.count + 1 {
                        return Action::Wait;
                    }
                    self.mark("changed");
                    self.stage = Stage::Scroll;
                }
                Stage::Copy => {
                    if !ready() || ws[PaneIndex(1)].tab().entries.len() != self.count {
                        return Action::Wait;
                    }
                    self.mark("copied");
                    self.finish();
                    return Action::Wait;
                }
                Stage::Select | Stage::Scroll => {
                    // Decode completions can trigger updates between display refreshes.
                    // Hold the same row until the next 60 Hz deadline, keeping both
                    // frameworks on their regular animation loop.
                    if self.scene == "icons60" {
                        let start = *self.schedule.get_or_insert_with(Instant::now);
                        let due = Duration::from_secs_f64(self.step as f64 / 60.);
                        if start.elapsed() + Duration::from_millis(1) < due {
                            return Action::NextFrame;
                        }
                    }
                    if self.step == SKIP {
                        self.mark("begin");
                    }
                    if self.step >= SKIP {
                        let observed = if matches!(self.stage, Stage::Select) {
                            tab.selected.lead().unwrap()
                        } else {
                            top
                        };
                        self.intervals.push((stamp(), observed));
                    }
                    if self.step == SKIP + STEPS {
                        self.mark("end");
                        self.finish();
                        return Action::Wait;
                    }
                    self.step += 1;
                    return if matches!(self.stage, Stage::Select) {
                        Action::Select(self.step % 2)
                    } else {
                        Action::Scroll(self.step)
                    };
                }
                Stage::Done | Stage::Search => return Action::Wait,
            }
        }
    }
}
