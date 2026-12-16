//! The background queue, so the window never waits on `git fetch`.
//!
//! A batch is a list of jobs walked by [`WORKERS`] threads. Every step arrives as an
//! [`Event`] on a channel the app drains each frame; a [`Waker`] asks for that frame as soon
//! as an event is posted, so the list updates while the batch runs.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpui::Waker;

use crate::git::{self, Report, Spec, Status};

/// How many repositories are worked on at once. Higher mostly queues on the network.
pub const WORKERS: usize = 4;

/// What to do with one repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// Fetch and fast-forward it, then look at it again.
    Update,
    /// Fetch its remote branch without merging, then look at it again.
    Fetch,
    /// Only look at it: no network, no writes.
    Inspect,
}

impl Work {
    /// How the interface refers to it while it runs, as in 「正在更新 2/5」.
    pub fn verb(self) -> &'static str {
        match self {
            Work::Update => "正在更新",
            Work::Fetch => "正在刷新远端",
            Work::Inspect => "正在检查",
        }
    }

    /// The same in the progressive form the footer uses.
    pub fn progressive(self) -> &'static str {
        match self {
            Work::Update => "更新中",
            Work::Fetch => "刷新中",
            Work::Inspect => "检查中",
        }
    }
}

/// One repository to work on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub id: u64,
    pub spec: Spec,
    pub work: Work,
}

/// Something that happened to one repository, or to the whole batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The job started, carrying what it is going to do, since only an update is worth a
    /// spinner: an inspection is silent and quick.
    Started(u64, Work),
    /// A step of the job, for the run log.
    Line(u64, String),
    /// The update finished or refused.
    Updated(u64, Result<Report, String>),
    /// The fetch finished or refused; the count is what an update would bring in, and the
    /// duration says how long the network took.
    Fetched(u64, Result<u32, String>, Duration),
    /// The repository as it stands after the job.
    Inspected(u64, Status),
    /// A clone is a batch of its own. It has no repository id until it succeeds.
    Cloned(Result<git::Detected, String>),
    /// Every job of the batch has reported.
    Done,
}

/// Owns the channel of the one running batch.
#[derive(Default)]
pub struct Runner {
    receiver: Option<Receiver<Event>>,
}

impl Runner {
    pub fn new() -> Runner {
        Runner::default()
    }

    pub fn busy(&self) -> bool {
        self.receiver.is_some()
    }

    fn begin(&mut self) -> mpsc::Sender<Event> {
        debug_assert!(!self.busy());
        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        sender
    }

    pub(crate) fn start_clone(&mut self, request: git::CloneRequest, waker: Waker) {
        let sender = self.begin();
        thread::spawn(move || {
            let _ = sender.send(Event::Cloned(request.run()));
            waker.wake();
        });
    }

    /// Starts a batch, replacing any finished channel. Callers keep one batch at a time.
    pub fn start(&mut self, jobs: Vec<Job>, waker: Waker) {
        if jobs.is_empty() {
            return;
        }
        let sender = self.begin();

        let workers = WORKERS.min(jobs.len());
        let queue = Arc::new(Mutex::new(VecDeque::from(jobs)));
        thread::spawn(move || {
            let mut threads = Vec::with_capacity(workers);
            for _ in 0..workers {
                let queue = Arc::clone(&queue);
                let sender = sender.clone();
                let waker = waker.clone();
                threads.push(thread::spawn(move || work(&queue, &sender, &waker)));
            }
            for thread in threads {
                let _ = thread.join();
            }
            let _ = sender.send(Event::Done);
            waker.wake();
        });
    }

    /// Takes everything that arrived since the last call.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some(receiver) = &self.receiver {
            loop {
                match receiver.try_recv() {
                    Ok(event @ (Event::Done | Event::Cloned(_))) => {
                        events.push(event);
                        self.receiver = None;
                        break;
                    }
                    Ok(event) => {
                        events.push(event);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.receiver = None;
                        break;
                    }
                }
            }
        }
        events
    }
}

/// One worker: take a job, run it, report it, repeat until the queue is empty.
fn work(queue: &Arc<Mutex<VecDeque<Job>>>, sender: &mpsc::Sender<Event>, waker: &Waker) {
    loop {
        let job = {
            let mut queue = queue.lock().expect("the job queue");
            queue.pop_front()
        };
        let Some(job) = job else {
            return;
        };
        let _ = sender.send(Event::Started(job.id, job.work));
        waker.wake();

        match job.work {
            Work::Update => {
                let result = git::update(&job.spec, &mut |line| {
                    let _ = sender.send(Event::Line(job.id, line.to_string()));
                    waker.wake();
                });
                let _ = sender.send(Event::Updated(job.id, result));
            }
            Work::Fetch => {
                let started = Instant::now();
                let result = git::fetch(&job.spec);
                let _ = sender.send(Event::Fetched(job.id, result, started.elapsed()));
            }
            Work::Inspect => {}
        }
        let _ = sender.send(Event::Inspected(job.id, git::inspect(&job.spec)));
        waker.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;

    /// A clone of a bare origin, with the origin pushed one commit ahead.
    fn behind_clone(tag: &str) -> (PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("repoman-runner-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("the root");
        let git = |dir: &PathBuf, args: &[&str]| {
            let output = Command::new("git")
                .current_dir(dir)
                .env("GIT_AUTHOR_NAME", "test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .args(args)
                .output()
                .expect("git runs");
            assert!(output.status.success(), "git {args:?}");
        };

        let origin = root.join("origin.git");
        fs::create_dir_all(&origin).expect("origin");
        git(&origin, &["init", "--bare", "--quiet"]);
        let seed = root.join("seed");
        fs::create_dir_all(&seed).expect("seed");
        git(&seed, &["init", "--quiet", "-b", "main"]);
        fs::write(seed.join("a.txt"), "one\n").expect("write");
        git(&seed, &["add", "a.txt"]);
        git(&seed, &["commit", "--quiet", "-m", "one"]);
        git(
            &seed,
            &["remote", "add", "origin", origin.to_str().expect("utf-8")],
        );
        git(&seed, &["push", "--quiet", "-u", "origin", "main"]);
        let repo = root.join("repo");
        git(
            &root,
            &["clone", "--quiet", origin.to_str().expect("utf-8"), "repo"],
        );
        fs::write(seed.join("a.txt"), "two\n").expect("write");
        git(&seed, &["commit", "--quiet", "-am", "two"]);
        git(&seed, &["push", "--quiet", "origin", "main"]);
        (root, repo)
    }

    fn spec(path: PathBuf) -> Spec {
        Spec {
            path,
            remote: "origin".into(),
            branch: "main".into(),
            stash: false,
        }
    }

    #[test]
    fn a_batch_reports_every_job_and_then_finishes() {
        let (root, repo) = behind_clone("update");
        let waker = Waker::new(|| ());
        let mut runner = Runner::new();
        assert!(!runner.busy());
        runner.start(
            vec![Job {
                id: 7,
                spec: spec(repo.clone()),
                work: Work::Update,
            }],
            waker,
        );
        assert!(runner.busy());

        let mut events = Vec::new();
        for _ in 0..2000 {
            events.extend(runner.poll());
            if events.iter().any(|event| matches!(event, Event::Done)) {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!runner.busy(), "the batch finished");

        assert!(events.contains(&Event::Started(7, Work::Update)));
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Line(id, _) if *id == 7))
        );
        let updated = events
            .iter()
            .find_map(|event| match event {
                Event::Updated(id, result) if *id == 7 => Some(result.clone()),
                _ => None,
            })
            .expect("the update reported");
        assert_eq!(updated.expect("a fast-forward").gained, 1);
        let status = events
            .iter()
            .find_map(|event| match event {
                Event::Inspected(id, status) if *id == 7 => Some(status.clone()),
                _ => None,
            })
            .expect("the status came after the update");
        assert_eq!(status.behind, 0);
        assert_eq!(status.ahead, 0);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_fetch_job_brings_the_count_in_without_moving_the_branch() {
        let (root, repo) = behind_clone("fetch");
        let waker = Waker::new(|| ());
        let mut runner = Runner::new();
        runner.start(
            vec![Job {
                id: 3,
                spec: spec(repo.clone()),
                work: Work::Fetch,
            }],
            waker,
        );
        let mut events = Vec::new();
        for _ in 0..2000 {
            events.extend(runner.poll());
            if events.iter().any(|event| matches!(event, Event::Done)) {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }

        assert!(events.contains(&Event::Started(3, Work::Fetch)));
        let fetched = events
            .iter()
            .find_map(|event| match event {
                Event::Fetched(id, result, _) if *id == 3 => Some(result.clone()),
                _ => None,
            })
            .expect("the fetch reported");
        assert_eq!(fetched.expect("a fetch"), 1, "one commit to bring in");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Updated(..))),
            "a fetch never merges"
        );

        let behind = events
            .iter()
            .find_map(|event| match event {
                Event::Inspected(id, status) if *id == 3 => Some(status.clone()),
                _ => None,
            })
            .expect("the status came after the fetch");
        assert_eq!(behind.behind, 1, "the numbers are current now");
        assert_eq!(
            fs::read_to_string(repo.join("a.txt")).expect("read"),
            "one\n",
            "the branch stayed where it was"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_inspect_only_job_reports_the_status_and_not_an_update() {
        let (root, repo) = behind_clone("inspect");
        let waker = Waker::new(|| ());
        let mut runner = Runner::new();
        runner.start(
            vec![Job {
                id: 1,
                spec: spec(repo),
                work: Work::Inspect,
            }],
            waker,
        );
        let mut events = Vec::new();
        for _ in 0..2000 {
            events.extend(runner.poll());
            if events.iter().any(|event| matches!(event, Event::Done)) {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Inspected(1, _)))
        );
        assert!(
            events.contains(&Event::Started(1, Work::Inspect)),
            "an inspection says so, so the row knows not to show a spinner"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Updated(..)))
        );
        assert_eq!(
            fs::read_to_string(root.join("repo/a.txt")).expect("read"),
            "one\n",
            "an inspect does not move the branch"
        );
        let _ = fs::remove_dir_all(root);
    }
}
