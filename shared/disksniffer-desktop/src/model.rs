use std::{
    collections::HashMap,
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver},
        Arc,
    },
    time::Instant,
};

use crate::layout::{self, LaidOutRect, MAX_ITEMS};
use disksniffer_core::{
    scan::{self, ScanProgress},
    tree::{Candidate, ChildInfo, ChildrenPage, PathEntry, ScanTree, Summary, NULL},
};

pub const SEARCH_LIMIT: usize = 500;

pub struct Report {
    pub tree: Arc<ScanTree>,
    pub summary: Summary,
    pub largest: Vec<Candidate>,
    pub dir: Directory,
    pub selected: Option<Candidate>,
    pub jump: Option<u32>,
    pub hits: Option<Vec<Candidate>>,
}

impl Report {
    pub fn new(tree: Arc<ScanTree>, folder: u32) -> Result<Self, String> {
        let mut summary = tree.summary();
        summary.kinds.retain(|k| k.count > 0);
        summary.kinds.sort_by_key(|k| std::cmp::Reverse(k.size));
        Ok(Self {
            largest: tree.top_files(10),
            dir: Directory::load(&tree, folder)?,
            tree,
            summary,
            selected: None,
            jump: None,
            hits: None,
        })
    }

    pub fn check_trash_target(&self, id: u32) -> Result<(), String> {
        if id == self.tree.root {
            return Err("不能删除扫描根目录".into());
        }
        if self.tree.path_string(id).contains('\u{fffd}') {
            return Err("路径含有无法确认的字符，请在文件管理器中操作".into());
        }
        Ok(())
    }

    /// Call after the user confirms the target. Keep the index and the UI in sync.
    pub fn trash(&self, id: u32) -> Job {
        let tree = self.tree.clone();
        let item = tree.candidate(id);
        let folder = if self.dir.trail.iter().any(|entry| entry.id == id) {
            item.parent
        } else {
            self.dir.id
        };
        Job::spawn("正在移到回收站", move || {
            #[cfg(target_os = "macos")]
            {
                use trash::macos::{DeleteMethod, TrashContextExtMacos};
                // Avoid a Finder automation permission prompt on the worker thread.
                let mut context = trash::TrashContext::new();
                context.set_delete_method(DeleteMethod::NsFileManager);
                tree.remove_subtree_with_context(id, &context)?;
            }
            #[cfg(not(target_os = "macos"))]
            tree.remove_subtree(id)?;
            Report::new(tree, folder).map(Box::new).map(Update::Report)
        })
    }

    pub fn enter(&mut self, id: u32) -> Result<(), String> {
        let item = self.tree.candidate(id);
        let folder = if item.is_dir { id } else { item.parent };
        if self.dir.id != folder {
            self.dir = Directory::load(&self.tree, folder)?;
        }
        self.selected = (!item.is_dir).then_some(item);
        self.jump = self.selected.as_ref().map(|s| s.id);
        self.hits = None;
        Ok(())
    }
}

pub struct Directory {
    pub id: u32,
    pub size: u64,
    pub trail: Vec<PathEntry>,
    pub rows: Vec<ChildInfo>,
    pub list: Option<Vec<ChildInfo>>,
    pub count: usize,
    nested: HashMap<u32, Vec<ChildInfo>>,
    dimensions: (f32, f32),
    cells: Vec<LaidOutRect>,
}

// Preserve the area of the long tail even when the index returns a bounded page.
fn tiles(mut page: ChildrenPage) -> Vec<ChildInfo> {
    if page.omitted_size > 0 {
        page.children.push(ChildInfo {
            id: NULL,
            name: format!("其他 {} 项", page.omitted),
            size: page.omitted_size,
            is_dir: false,
            child_count: page.omitted,
            kind: "other".into(),
        });
    }
    page.children
}

impl Directory {
    fn load(tree: &ScanTree, id: u32) -> Result<Self, String> {
        let page = tree.children_page(id, MAX_ITEMS - 1)?;
        let count = page.total_children as usize;
        let size = tree.size_of(id);
        let rows = tiles(page);
        let mut nested = HashMap::new();
        for dir in rows
            .iter()
            .filter(|c| c.is_dir && c.size > size / 100)
            .take(20)
        {
            nested.insert(dir.id, tiles(tree.children_page(dir.id, 32)?));
        }
        Ok(Self {
            id,
            size,
            trail: tree.chain(id),
            count,
            rows,
            nested,
            list: None,
            dimensions: (0., 0.),
            cells: Vec::new(),
        })
    }

    pub fn cells(&mut self, dimensions: (f32, f32)) -> &[LaidOutRect] {
        if self.dimensions != dimensions {
            self.dimensions = dimensions;
            self.cells = layout::layout_treemap(
                &self.rows,
                &self.nested,
                &self.trail.last().unwrap().path,
                self.id,
                dimensions.0,
                dimensions.1,
            );
        }
        &self.cells
    }
}

pub enum Update {
    Report(Box<Report>),
    Search(Vec<Candidate>),
    List(Vec<ChildInfo>),
    Opened,
}

pub struct Job {
    pub progress: Option<Arc<ScanProgress>>,
    pub label: &'static str,
    pub result: Receiver<Result<Update, String>>,
}

impl Job {
    pub fn spawn(
        label: &'static str,
        task: impl FnOnce() -> Result<Update, String> + Send + 'static,
    ) -> Self {
        let (tx, result) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(task());
        });
        Self {
            progress: None,
            label,
            result,
        }
    }

    pub fn scan(path: String) -> Self {
        let p = Arc::new(ScanProgress::new(Arc::default()));
        let progress = Some(p.clone());
        let mut job = Self::spawn("正在扫描", move || {
            let root = scan::normalize_path(&path)?;
            if !root.is_dir() {
                return Err("请选择文件夹，不能扫描单个文件".into());
            }
            std::fs::read_dir(&root).map_err(|e| format!("无法读取文件夹：{e}"))?;
            let start = Instant::now();
            let raw = scan::scan_dir(&root, root.to_string_lossy().into(), &p, 0);
            if p.is_cancelled() {
                return Err("扫描已取消".into());
            }
            let tree = Arc::new(ScanTree::build(
                raw,
                root,
                p.errors.load(Ordering::Relaxed),
                start.elapsed().as_millis() as u64,
            ));
            let root = tree.root;
            Report::new(tree, root).map(Box::new).map(Update::Report)
        });
        job.progress = progress;
        job
    }
}
