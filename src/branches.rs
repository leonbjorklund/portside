//! Checkout labels, worktree roots and line counts, read off the UI thread.

use crate::changes::{ChangeWatch, Wake};
use std::{
    collections::HashMap,
    env,
    ffi::{OsStr, OsString},
    io::Read,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    ptr::null_mut,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, GetLastError},
    System::{
        IO::CancelSynchronousIo,
        Pipes::PeekNamedPipe,
        Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
    },
};

const TIMEOUT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(10);
const MAX_OUTPUT: usize = 64 * 1024;

// Fallback for folders without a confirmed diff, including past runs in Defaults.
const BRANCH_RETRY: Duration = Duration::from_secs(3);

struct BranchRow {
    dir: String,
    name: Option<String>,
    pending: Option<Arc<AtomicBool>>,
    retry_at: Instant,
}

impl Drop for BranchRow {
    fn drop(&mut self) {
        if let Some(stop) = &self.pending {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

pub struct Branches {
    rows: Vec<BranchRow>,
    requests: Option<Sender<(String, Arc<AtomicBool>)>>,
    results: Receiver<(Arc<AtomicBool>, Option<String>)>,
    worker: Option<JoinHandle<()>>,
}

impl Branches {
    pub fn new(ready: impl Fn() + Send + 'static) -> Self {
        let (requests, folders) = mpsc::channel::<(String, Arc<AtomicBool>)>();
        let (results, receiver) = mpsc::channel();
        let worker = thread::spawn(move || {
            while let Ok((dir, stop)) = folders.recv() {
                if stop.load(Ordering::Relaxed) {
                    continue;
                }
                let branch = read(&dir, &stop);
                if results.send((stop, branch)).is_err() {
                    break;
                }
                ready();
            }
        });
        Self {
            rows: Vec::new(),
            requests: Some(requests),
            results: receiver,
            worker: Some(worker),
        }
    }

    /// Deliver each label as it arrives, even if another folder is slow or offline.
    pub fn refresh(&mut self, dirs: &[&str], diffs: &Diffs) -> bool {
        let now = Instant::now();
        self.rows
            .retain(|row| dirs.iter().any(|d| d.eq_ignore_ascii_case(&row.dir)));
        let mut changed = false;
        while let Ok((stop, name)) = self.results.try_recv() {
            if let Some(row) = self.rows.iter_mut().find(|row| {
                row.pending
                    .as_ref()
                    .is_some_and(|job| Arc::ptr_eq(job, &stop))
            }) {
                row.pending = None;
                row.retry_at = now + BRANCH_RETRY;
                changed |= row.name != name;
                row.name = name;
            }
        }
        for &dir in dirs {
            if self.row(dir).is_none() {
                self.rows.push(BranchRow {
                    dir: dir.to_owned(),
                    name: None,
                    pending: None,
                    retry_at: now,
                });
            }
        }
        for row in &mut self.rows {
            if let Some(name) = diffs.confirmed_branch(&row.dir) {
                if row.name.as_deref() != Some(name) {
                    row.name = Some(name.to_owned());
                    changed = true;
                }
                row.retry_at = now + BRANCH_RETRY;
            } else if row.pending.is_none() && now >= row.retry_at {
                let stop = Arc::new(AtomicBool::new(false));
                if self
                    .requests
                    .as_ref()
                    .is_some_and(|tx| tx.send((row.dir.clone(), Arc::clone(&stop))).is_ok())
                {
                    row.pending = Some(stop);
                }
            }
        }
        changed
    }

    fn row(&self, dir: &str) -> Option<&BranchRow> {
        self.rows
            .iter()
            .find(|row| row.dir.eq_ignore_ascii_case(dir))
    }

    pub fn get(&self, dir: &str) -> Option<&str> {
        self.row(dir)?.name.as_deref()
    }

    pub fn pending(&self) -> bool {
        self.rows.iter().any(|row| row.pending.is_some())
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }
}

impl Drop for Branches {
    fn drop(&mut self) {
        self.clear();
        self.requests.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DiffCounts {
    pub added: u64,
    pub removed: u64,
}

// Limit repeated Git reads during bursts of saves or build output. A change after an
// idle period starts a read immediately. The server poll retries unwatchable folders.
const DIFF_DEBOUNCE: Duration = Duration::from_millis(150);
const DIFF_RETRY: Duration = Duration::from_secs(1);
const FAILED_RETRY: Duration = Duration::from_secs(5);

struct DiffSnapshot {
    started: Instant,
    watches: Option<Vec<ChangeWatch>>,
    result: Option<(String, DiffCounts)>,
    changed_during_read: bool,
}

impl DiffSnapshot {
    /// None means the filesystem could not be watched.
    fn unchanged(&self) -> Option<bool> {
        self.watches
            .as_ref()
            .map(|w| w.iter().all(ChangeWatch::unchanged))
    }

    fn counts(&self, branch: &str) -> Option<DiffCounts> {
        let (name, counts) = self.result.as_ref()?;
        (name == branch).then_some(*counts)
    }
}

struct DiffRow {
    dir: String,
    branch: String,
    shown: DiffCounts,
    snapshot: Option<Arc<DiffSnapshot>>,
    retry_at: Instant,
    pending: Option<Arc<AtomicBool>>,
}

impl DiffRow {
    fn next_read(&self, guarded: Option<bool>, opened: Instant, now: Instant) -> Option<Instant> {
        let Some(last) = &self.snapshot else {
            return Some(now);
        };
        let due = match guarded {
            Some(true) => last.result.is_none() && now >= self.retry_at,
            _ => {
                last.started < opened
                    || (guarded == Some(false) && !last.changed_during_read)
                    || now >= self.retry_at
            }
        };
        due.then(|| now.max(last.started + DIFF_DEBOUNCE))
    }

    fn finish(&mut self, snapshot: Arc<DiffSnapshot>, opened: Instant, now: Instant) -> bool {
        self.pending = None;
        let previous_race = self
            .snapshot
            .as_ref()
            .filter(|last| last.changed_during_read && last.started >= opened);
        self.retry_at = now
            + if snapshot.changed_during_read && previous_race.is_none() {
                Duration::ZERO
            } else if snapshot.result.is_none() && !snapshot.changed_during_read {
                FAILED_RETRY
            } else {
                DIFF_RETRY
            };
        let current = match snapshot.unchanged() {
            Some(true) => true,
            None => snapshot.started >= opened,
            // A dev server can write ignored output throughout every read. Two
            // independent observations can still confirm its live branch and totals.
            Some(false) => {
                snapshot.changed_during_read
                    && previous_race.is_some_and(|last| {
                        snapshot.started > last.started && snapshot.result == last.result
                    })
            }
        };
        let before = self.shown;
        if current {
            self.shown = snapshot.counts(&self.branch).unwrap_or_default();
        }
        self.snapshot = Some(snapshot);
        self.shown != before
    }
}

impl Drop for DiffRow {
    fn drop(&mut self) {
        if let Some(stop) = &self.pending {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

struct DiffJob {
    dir: String,
    stop: Arc<AtomicBool>,
    after: Instant,
}

impl DiffJob {
    fn read(
        &self,
        roots: &mut HashMap<OsString, Weak<DiffSnapshot>>,
        wake: &Wake,
    ) -> Arc<DiffSnapshot> {
        let started = Instant::now();
        let deadline = started + TIMEOUT;
        let mut snapshot = DiffSnapshot {
            started,
            watches: None,
            result: None,
            changed_during_read: false,
        };
        let dir = Path::new(&self.dir);
        let Some(paths) = checkout_paths(dir, &self.stop, deadline) else {
            return Arc::new(snapshot);
        };
        let root = &paths[0];
        let key = root.as_os_str().to_ascii_lowercase();
        if let Some(previous) = roots.get(&key).and_then(Weak::upgrade) {
            let guarded = previous.unchanged();
            // Rows requested together share one actual Git read, even during a burst of writes.
            if (guarded == Some(true) && previous.result.is_some())
                || previous.started >= self.after
            {
                return previous;
            }
        }

        snapshot.watches = watch_checkout(&paths, wake);
        // A nested project can gain its own checkout between discovery and arming.
        if checkout_paths(dir, &self.stop, deadline).as_ref() == Some(&paths)
            && let Some(counts) = read_diff(root, &self.stop, deadline)
        {
            snapshot.result =
                read_branch(root, &self.stop, deadline).map(|branch| (branch, counts));
        }
        snapshot.changed_during_read = snapshot.unchanged() == Some(false);
        let snapshot = Arc::new(snapshot);
        if !self.stop.load(Ordering::Relaxed) {
            roots.insert(key, Arc::downgrade(&snapshot));
        }
        snapshot
    }
}

/// A linked worktree's index and shared refs can both live outside its working tree.
fn watch_checkout(paths: &[PathBuf; 3], wake: &Wake) -> Option<Vec<ChangeWatch>> {
    let mut paths = paths.each_ref();
    paths.sort_by_key(|p| p.components().count());
    let mut covered = Vec::<PathBuf>::new();
    let mut parents = Vec::new();
    let mut watches = Vec::new();
    for path in paths {
        let key = PathBuf::from(path.as_os_str().to_ascii_lowercase());
        if !covered.iter().any(|parent| key.starts_with(parent)) {
            // A subtree handle follows the old directory if it is renamed or replaced.
            if let Some(parent) = path.parent() {
                let parent_key = PathBuf::from(parent.as_os_str().to_ascii_lowercase());
                if !parents.contains(&parent_key) {
                    watches.push(ChangeWatch::new(parent, false, wake)?);
                    parents.push(parent_key);
                }
            }
            watches.push(ChangeWatch::new(path, true, wake)?);
            covered.push(key);
        }
    }
    Some(watches)
}

pub struct Diffs {
    rows: Vec<DiffRow>,
    opened: Instant,
    requests: Option<Sender<Vec<DiffJob>>>,
    results: Receiver<(Arc<AtomicBool>, Arc<DiffSnapshot>)>,
    worker: JoinHandle<()>,
}

impl Diffs {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (requests, jobs) = mpsc::channel::<Vec<DiffJob>>();
        let (results, receiver) = mpsc::channel();
        let wake: Wake = Arc::new(wake);
        let worker = thread::spawn(move || {
            let mut roots = HashMap::<OsString, Weak<DiffSnapshot>>::new();
            while let Ok(mut jobs) = jobs.recv() {
                roots.retain(|_, entry| entry.strong_count() > 0);
                jobs.sort_by_key(|job| job.after);
                for job in jobs {
                    thread::sleep(job.after.saturating_duration_since(Instant::now()));
                    if job.stop.load(Ordering::Relaxed) {
                        continue;
                    }
                    let snapshot = job.read(&mut roots, &wake);
                    if results.send((job.stop, snapshot)).is_err() {
                        return;
                    }
                    wake();
                }
            }
        });
        Self {
            rows: Vec::new(),
            opened: Instant::now(),
            requests: Some(requests),
            results: receiver,
            worker,
        }
    }

    /// Dropping unfinished rows cancels their jobs. Keep confirmed snapshots for reopening.
    pub fn pause(&mut self) {
        self.rows.retain(|row| row.pending.is_none());
    }

    fn row(&self, dir: &str) -> Option<&DiffRow> {
        self.rows
            .iter()
            .find(|row| row.dir.eq_ignore_ascii_case(dir))
    }

    fn confirmed_branch(&self, dir: &str) -> Option<&str> {
        let snapshot = self.row(dir)?.snapshot.as_ref()?;
        let (name, _) = snapshot.result.as_ref()?;
        (snapshot.unchanged() == Some(true)).then_some(name)
    }

    pub fn get(&self, dir: &str, branch: &str) -> Option<DiffCounts> {
        let row = self.row(dir)?;
        (row.branch == branch && row.shown != DiffCounts::default()).then_some(row.shown)
    }

    pub fn refresh(&mut self, dirs: &[(&str, &str)], opening: bool) -> bool {
        let now = Instant::now();
        let mut changed = false;
        if opening {
            self.opened = now;
        }
        while let Ok((stop, snapshot)) = self.results.try_recv() {
            if let Some(row) = self.rows.iter_mut().find(|row| {
                row.pending
                    .as_ref()
                    .is_some_and(|job| Arc::ptr_eq(job, &stop))
            }) {
                changed |= row.finish(snapshot, self.opened, now);
            }
        }
        self.rows.retain_mut(|row| {
            if let Some(&(_, branch)) = dirs
                .iter()
                .find(|(dir, _)| row.dir.eq_ignore_ascii_case(dir))
            {
                if row.branch == branch {
                    return true;
                }
                // Git can see the new branch before the menu label catches up.
                if let Some(counts) = row
                    .snapshot
                    .as_ref()
                    .filter(|s| s.unchanged() == Some(true))
                    .and_then(|s| s.counts(branch))
                {
                    changed |= row.shown != counts;
                    row.shown = counts;
                    branch.clone_into(&mut row.branch);
                    return true;
                }
            }
            changed |= row.shown != DiffCounts::default();
            false
        });
        for &(dir, branch) in dirs {
            if self.row(dir).is_none() {
                self.rows.push(DiffRow {
                    dir: dir.to_owned(),
                    branch: branch.to_owned(),
                    shown: DiffCounts::default(),
                    snapshot: None,
                    retry_at: now,
                    pending: None,
                });
            }
        }

        let mut jobs = Vec::new();
        for row in &mut self.rows {
            let guarded = row.snapshot.as_ref().and_then(|s| s.unchanged());
            // A visible menu keeps its layout until the replacement is ready. A fresh
            // opening must never borrow that old display when the worktree changed.
            if opening && guarded != Some(true) {
                changed |= std::mem::take(&mut row.shown) != DiffCounts::default();
            }
            if row.pending.is_none()
                && let Some(after) = row.next_read(guarded, self.opened, now)
            {
                let stop = Arc::new(AtomicBool::new(false));
                row.pending = Some(Arc::clone(&stop));
                jobs.push(DiffJob {
                    dir: row.dir.clone(),
                    stop,
                    after,
                });
            }
        }
        if !jobs.is_empty()
            && self
                .requests
                .as_ref()
                .is_none_or(|tx| tx.send(jobs).is_err())
        {
            for row in &mut self.rows {
                if row.pending.take().is_some() {
                    changed |= std::mem::take(&mut row.shown) != DiffCounts::default();
                    row.snapshot = None;
                }
            }
        }
        changed
    }
}

impl Drop for Diffs {
    fn drop(&mut self) {
        self.rows.clear();
        self.requests.take();
        // A stalled share can be inside a synchronous directory open during shutdown.
        let thread = self.worker.as_raw_handle();
        unsafe {
            CancelSynchronousIo(thread);
            WaitForSingleObject(thread, TIMEOUT.as_millis() as u32);
        }
    }
}

fn read(dir: &str, stop: &AtomicBool) -> Option<String> {
    read_branch(Path::new(dir), stop, Instant::now() + TIMEOUT)
}

fn read_branch(dir: &Path, stop: &AtomicBool, deadline: Instant) -> Option<String> {
    let run = |args: &[&str]| {
        let (status, bytes) = output(git(dir).args(args), stop, deadline)?;
        Some((status, String::from_utf8(bytes).ok()?))
    };
    let (status, text) = run(&["symbolic-ref", "--quiet", "HEAD"])?;
    if status.success() {
        let branch = text
            .trim_end_matches(['\r', '\n'])
            .strip_prefix("refs/heads/")?;
        return (!branch.is_empty()).then(|| branch.to_owned());
    }
    if status.code() != Some(1) {
        return None;
    }
    let (status, text) = run(&[
        "for-each-ref",
        "--points-at=HEAD",
        "--count=2",
        "--format=%(refname:strip=2)",
        "refs/heads/",
    ])?;
    if !status.success() {
        return None;
    }
    let mut names = text.lines();
    Some(match (names.next(), names.next()) {
        (Some(name), None) if !name.is_empty() => name.to_owned(),
        _ => "detached".to_owned(),
    })
}

/// The root of this checkout, including when it is a linked Git worktree.
pub fn worktree_root(dir: &Path) -> Option<PathBuf> {
    git_paths(
        dir,
        &["--show-toplevel"],
        &AtomicBool::new(false),
        Instant::now() + TIMEOUT,
    )?
    .pop()
}

fn checkout_paths(dir: &Path, stop: &AtomicBool, deadline: Instant) -> Option<[PathBuf; 3]> {
    git_paths(
        dir,
        &[
            "--path-format=absolute",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
        ],
        stop,
        deadline,
    )?
    .try_into()
    .ok()
}

fn git_paths(
    dir: &Path,
    args: &[&str],
    stop: &AtomicBool,
    deadline: Instant,
) -> Option<Vec<PathBuf>> {
    let (status, bytes) = output(git(dir).arg("rev-parse").args(args), stop, deadline)?;
    if !status.success() {
        return None;
    }
    let paths: Vec<_> = std::str::from_utf8(&bytes)
        .ok()?
        .lines()
        .map(PathBuf::from)
        .collect();
    paths.iter().all(|p| p.is_absolute()).then_some(paths)
}

fn read_diff(root: &Path, stop: &AtomicBool, deadline: Instant) -> Option<DiffCounts> {
    let (status, bytes) = output(
        git(root).env("LC_ALL", "C").args([
            "--no-optional-locks",
            "--no-lazy-fetch",
            "-c",
            "diff.autoRefreshIndex=false",
            "diff",
            "--shortstat",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames",
            "HEAD",
            "--",
        ]),
        stop,
        deadline,
    )?;
    if !status.success() {
        // An unborn branch stays count-free until its first commit changes the watch.
        let (head, _) = output(
            git(root).args(["rev-parse", "--verify", "--quiet", "HEAD"]),
            stop,
            deadline,
        )?;
        return (head.code() == Some(1)).then(DiffCounts::default);
    }
    let mut counts = DiffCounts::default();
    for field in std::str::from_utf8(&bytes).ok()?.split(',').skip(1) {
        let (number, unit) = field.trim().split_once(' ')?;
        if unit.ends_with("(+)") {
            counts.added = number.parse().ok()?;
        } else if unit.ends_with("(-)") {
            counts.removed = number.parse().ok()?;
        } else {
            return None;
        }
    }
    Some(counts)
}

fn git(dir: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    // An agent or terminal may have selected a different repository through
    // its environment. The project's folder is the sole source here.
    for (key, _) in env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
}

/// Drains available pipe bytes while checking both deadline and cancellation.
/// Waiting for exit before reading can deadlock if stdout fills the pipe.
fn output(
    command: &mut Command,
    stop: &AtomicBool,
    deadline: Instant,
) -> Option<(ExitStatus, Vec<u8>)> {
    if stop.load(Ordering::Relaxed) || Instant::now() >= deadline {
        return None;
    }
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take().expect("stdout was piped");
    let mut bytes = Vec::new();
    let result = loop {
        if stop.load(Ordering::Relaxed) || Instant::now() >= deadline {
            break None;
        }
        // Check exit before the pipe so the final read includes all output.
        let Ok(status) = child.try_wait() else {
            break None;
        };
        let mut available = 0;
        let peeked = unsafe {
            PeekNamedPipe(
                stdout.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            )
        };
        if peeked == 0 && unsafe { GetLastError() } != ERROR_BROKEN_PIPE {
            break None;
        }
        if available > 0 {
            let mut buffer = [0; 4096];
            let length = (available as usize).min(buffer.len());
            if bytes.len() + length > MAX_OUTPUT
                || stdout.read_exact(&mut buffer[..length]).is_err()
            {
                break None;
            }
            bytes.extend_from_slice(&buffer[..length]);
        } else if let Some(status) = status {
            break Some((status, bytes));
        } else {
            thread::sleep(POLL);
        }
    };
    if result.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::SystemTime};

    struct Repo(PathBuf);

    impl Repo {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let repo = Self(
                env::temp_dir().join(format!("portside-branches-{}-{unique}", std::process::id())),
            );
            fs::create_dir(&repo.0).unwrap();
            repo.git(&["init", "--initial-branch=main"]);
            repo
        }

        fn dir(&self) -> String {
            self.0.to_str().unwrap().to_owned()
        }

        fn git(&self, args: &[&str]) {
            let output = git(&self.0)
                .env("GIT_CONFIG_GLOBAL", "NUL")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args([
                    "-c",
                    "user.name=Portside Test",
                    "-c",
                    "user.email=test@example.invalid",
                ])
                .args(args)
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn reads_branches_and_roots_in_nested_folders_and_linked_worktrees() {
        let repo = Repo::new();
        let stop = AtomicBool::new(false);
        let nested = repo.0.join("preview & menü");
        fs::create_dir(&nested).unwrap();
        assert_eq!(
            read(nested.to_str().unwrap(), &stop).as_deref(),
            Some("main")
        );
        assert_eq!(
            worktree_root(&nested).unwrap().canonicalize().unwrap(),
            repo.0.canonicalize().unwrap()
        );
        repo.git(&["commit", "--allow-empty", "-m", "initial"]);
        let worktree = repo.0.join("worktree & menü");
        repo.git(&[
            "worktree",
            "add",
            "-b",
            "feature/menü",
            worktree.to_str().unwrap(),
        ]);
        let nested = worktree.join("preview");
        fs::create_dir(&nested).unwrap();
        assert_eq!(
            worktree_root(&nested).unwrap().canonicalize().unwrap(),
            worktree.canonicalize().unwrap()
        );
        assert_eq!(
            read(worktree.to_str().unwrap(), &stop).as_deref(),
            Some("feature/menü")
        );
        assert_eq!(read(&repo.dir(), &stop).as_deref(), Some("main"));
        repo.git(&["switch", "--detach"]);
        assert_eq!(read(&repo.dir(), &stop).as_deref(), Some("detached"));
        assert_eq!(read(repo.0.join("missing").to_str().unwrap(), &stop), None);
        assert_eq!(read(env::temp_dir().to_str().unwrap(), &stop), None);
    }

    #[test]
    fn names_detached_checkouts_only_for_one_exact_local_branch() {
        let repo = Repo::new();
        let stop = AtomicBool::new(false);
        repo.git(&["commit", "--allow-empty", "-m", "initial"]);
        repo.git(&["commit", "--allow-empty", "-m", "newer"]);
        repo.git(&["switch", "--detach", "HEAD~1"]);
        assert_eq!(read(&repo.dir(), &stop).as_deref(), Some("detached"));

        repo.git(&["update-ref", "refs/remotes/origin/design-work", "HEAD"]);
        repo.git(&["tag", "saved-version"]);
        assert_eq!(read(&repo.dir(), &stop).as_deref(), Some("detached"));

        repo.git(&["branch", "feature/menü"]);
        assert_eq!(read(&repo.dir(), &stop).as_deref(), Some("feature/menü"));
        repo.git(&["branch", "another"]);
        assert_eq!(read(&repo.dir(), &stop).as_deref(), Some("detached"));
        repo.git(&["branch", "-D", "another"]);
        assert_eq!(read(&repo.dir(), &stop).as_deref(), Some("feature/menü"));

        // Moving the matching branch changes the label without moving HEAD.
        repo.git(&["branch", "-f", "feature/menü", "main"]);
        assert_eq!(read(&repo.dir(), &stop).as_deref(), Some("detached"));
    }

    #[test]
    fn closing_the_menu_cancels_unfinished_lookups() {
        let repo = Repo::new();
        let dir = repo.dir();
        let mut branches = Branches::new(|| {});
        let mut diffs = Diffs::new(|| {});
        branches.refresh(&[&dir], &diffs);
        diffs.refresh(&[(&dir, "main")], true);
        let branch = branches.rows[0].pending.clone().unwrap();
        let diff = diffs.rows[0].pending.clone().unwrap();
        branches.clear();
        diffs.pause();
        assert!(branch.load(Ordering::Relaxed));
        assert!(diff.load(Ordering::Relaxed));
        assert!(!branches.pending());
    }

    #[test]
    fn refreshes_branches_and_discards_removed_folders() {
        let repo = Repo::new();
        let mut branches = Branches::new(|| {});
        let diffs = Diffs::new(|| {});
        let dir = repo.dir();
        let uppercase = dir.to_ascii_uppercase();
        let dirs = [dir.as_str(), uppercase.as_str()];
        let wait = |branches: &mut Branches, expected: Option<&str>| {
            let started = Instant::now();
            for row in &mut branches.rows {
                row.retry_at = started;
            }
            while branches.get(&dir) != expected {
                branches.refresh(&dirs, &diffs);
                assert!(started.elapsed() < Duration::from_secs(10));
                thread::sleep(POLL);
            }
        };
        wait(&mut branches, Some("main"));
        assert_eq!(branches.rows.len(), 1);
        repo.git(&["symbolic-ref", "HEAD", "refs/heads/feature/menu"]);
        wait(&mut branches, Some("feature/menu"));
        let head = repo.0.join(".git/HEAD");
        let backup = repo.0.join(".git/HEAD.before");
        fs::rename(&head, &backup).unwrap();
        wait(&mut branches, None);
        branches.refresh(&dirs, &diffs);
        assert!(!branches.pending());
        fs::rename(&backup, &head).unwrap();
        wait(&mut branches, Some("feature/menu"));
        branches.refresh(&[], &diffs);
        assert_eq!(branches.get(&dir), None);
        assert!(branches.rows.is_empty());
    }

    #[test]
    fn counts_net_lines_from_head_for_tracked_files() {
        let repo = Repo::new();
        let stop = AtomicBool::new(false);
        let counts =
            || read_diff(&repo.0, &stop, Instant::now() + TIMEOUT).map(|c| (c.added, c.removed));
        let tracked = repo.0.join("tracked.txt");
        let new = repo.0.join("new.txt");
        fs::write(&tracked, "keep\nremove\n").unwrap();
        repo.git(&["add", "tracked.txt"]);
        assert_eq!(counts(), Some((0, 0))); // No first commit.
        repo.git(&["commit", "-m", "initial"]);

        fs::write(&tracked, "keep\nstaged\nextra\n").unwrap();
        repo.git(&["add", "tracked.txt"]);
        fs::write(&tracked, "keep\nremove\n").unwrap();
        fs::write(&new, "first\nsecond\n").unwrap();
        assert_eq!(counts(), Some((0, 0))); // The staged edit was undone on disk.
        fs::write(&tracked, "keep\n").unwrap();
        assert_eq!(counts(), Some((0, 1)));
        repo.git(&["add", "new.txt"]);
        fs::write(&new, "first\nsecond\nthird\n").unwrap();
        assert_eq!(counts(), Some((3, 1)));

        repo.git(&["commit", "-am", "all"]);
        assert_eq!(counts(), Some((0, 0)));
        repo.git(&["mv", "new.txt", "renamed.txt"]);
        fs::write(repo.0.join("binary.dat"), [0, 1, 2, 3]).unwrap();
        repo.git(&["add", "binary.dat"]);
        assert_eq!(counts(), Some((0, 0)));
    }

    #[test]
    fn keeps_worktree_counts_ready_for_current_menu_rows() {
        let repo = Repo::new();
        repo.git(&["commit", "--allow-empty", "-m", "initial"]);
        let tree = repo.0.join("linked");
        let linked = tree.to_str().unwrap();
        repo.git(&["worktree", "add", "-b", "topic", linked]);
        let nested = tree.join("preview");
        fs::create_dir(&nested).unwrap();
        let nested = nested.to_str().unwrap();
        let file = tree.join("source.txt");
        fs::write(&file, "one\n").unwrap();
        repo.git(&["-C", linked, "add", "source.txt"]);
        let mut diffs = Diffs::new(|| {});
        let additions = |added| DiffCounts { added, removed: 0 };
        let wait = |diffs: &mut Diffs, dirs: &[(&str, &str)], branch: &str, added: Option<u64>| {
            let started = Instant::now();
            loop {
                diffs.refresh(dirs, false);
                let wanted = added.map(additions);
                if diffs.get(linked, branch) == wanted
                    && diffs.rows.iter().all(|r| r.pending.is_none())
                {
                    break;
                }
                assert!(started.elapsed() < Duration::from_secs(10));
                thread::sleep(POLL);
            }
        };
        let dir = repo.dir();
        let uppercase = nested.to_ascii_uppercase();
        let dirs = [
            (dir.as_str(), "main"),
            (linked, "topic"),
            (nested, "topic"),
            (&uppercase, "topic"),
        ];
        wait(&mut diffs, &dirs, "topic", Some(1));
        let mut branches = Branches::new(|| {});
        diffs.pause();
        branches.refresh(&[linked], &diffs);
        diffs.refresh(&dirs, true);
        assert_eq!(branches.get(linked), Some("topic"));
        assert!(!branches.pending());
        assert!(diffs.row(linked).unwrap().pending.is_none());
        assert_eq!(diffs.get(linked, "topic"), Some(additions(1)));
        assert_eq!(diffs.get(nested, "topic"), diffs.get(linked, "topic"));
        assert_eq!(diffs.get(&dir, "main"), None);

        branches.clear();
        diffs.pause();
        repo.git(&["-C", linked, "switch", "-c", "next"]);
        fs::write(&file, "one\ntwo\n").unwrap();
        branches.refresh(&[linked], &diffs);
        assert_eq!(branches.get(linked), None);
        assert!(branches.pending());
        // The diff reader can finish a checkout change before the branch label catches up.
        wait(&mut diffs, &dirs, "topic", None);
        let dirs = [(linked, "next")];
        assert!(diffs.refresh(&dirs, true));
        assert_eq!(diffs.get(nested, "topic"), None);
        assert_eq!(diffs.get(linked, "topic"), None);
        assert_eq!(diffs.get(linked, "next"), Some(additions(2)));

        fs::write(file, "one\ntwo\nthree\n").unwrap();
        // The menu can still have the old branch label for a folder in the same worktree.
        let dirs = [(linked, "next"), (nested, "topic")];
        diffs.refresh(&dirs, false);
        diffs.refresh(&dirs, true);
        assert_ne!(diffs.get(linked, "next"), Some(additions(2)));
        wait(&mut diffs, &dirs, "next", Some(3));
        diffs.refresh(&dirs, true);
        assert_eq!(diffs.get(linked, "next"), Some(additions(3)));
        assert_eq!(diffs.get(nested, "topic"), None);
        // A commit in a linked worktree changes Git files outside the working tree.
        repo.git(&["-C", linked, "commit", "-am", "all"]);
        wait(&mut diffs, &dirs, "next", None);
    }

    #[test]
    fn live_counts_settle_when_ignored_output_changes_during_every_diff() {
        let repo = Repo::new();
        let noise = repo.0.join("noise.txt");
        let source = repo.0.join("source.txt");
        fs::write(&noise, "base\n").unwrap();
        fs::write(&source, "base\n").unwrap();
        fs::write(repo.0.join(".gitattributes"), "noise.txt filter=churn\n").unwrap();
        fs::write(repo.0.join(".gitignore"), "ignored.log\n").unwrap();
        // Leave tracked text intact and trigger an actual worktree notification inside Git.
        repo.git(&[
            "config",
            "filter.churn.clean",
            "echo tick >> ignored.log && cat",
        ]);
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", "initial"]);
        fs::write(noise, "base\nlog source\n").unwrap();
        fs::write(source, "base\none\ntwo\n").unwrap();

        let dir = repo.dir();
        let dirs = [(dir.as_str(), "main")];
        let mut diffs = Diffs::new(|| {});
        let next = |diffs: &mut Diffs, after: Instant| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                diffs.refresh(&dirs, false);
                if let Some(read) = &diffs.rows[0].snapshot
                    && read.started > after
                {
                    assert!(read.changed_during_read);
                    return read.started;
                }
                assert!(Instant::now() < deadline);
                thread::sleep(POLL);
            }
        };
        let added = |diffs: &Diffs| diffs.get(&dir, "main").map(|counts| counts.added);
        let opened = Instant::now();
        diffs.refresh(&dirs, true);
        let first = next(&mut diffs, opened);
        assert_eq!(added(&diffs), None);
        let second = next(&mut diffs, first);
        assert_eq!(added(&diffs), Some(3));

        repo.git(&["commit", "-m", "save source", "--", "source.txt"]);
        let third = next(&mut diffs, second);
        assert_eq!(added(&diffs), Some(3));
        next(&mut diffs, third);
        assert_eq!(added(&diffs), Some(1));

        let reopened = Instant::now();
        diffs.refresh(&dirs, true);
        assert_eq!(added(&diffs), None);
        let first = next(&mut diffs, reopened);
        assert_eq!(added(&diffs), None);
        next(&mut diffs, first);
        assert_eq!(added(&diffs), Some(1));
    }

    #[test]
    fn bounds_output_and_cancels_slow_commands() {
        for length in [MAX_OUTPUT, MAX_OUTPUT + 1] {
            let mut command = Command::new("powershell.exe");
            command
                .args(["-NoProfile", "-NonInteractive", "-Command"])
                .arg(format!("[Console]::Write('x' * {length})"));
            let bytes = output(
                &mut command,
                &AtomicBool::new(false),
                Instant::now() + TIMEOUT,
            )
            .map(|(_, bytes)| bytes.len());
            assert_eq!(bytes, (length == MAX_OUTPUT).then_some(MAX_OUTPUT));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            let mut command = Command::new("powershell.exe");
            command.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 10",
            ]);
            output(&mut command, &cancel, Instant::now() + TIMEOUT)
        });
        thread::sleep(Duration::from_millis(100));
        stop.store(true, Ordering::Relaxed);
        let started = Instant::now();
        assert!(worker.join().unwrap().is_none());
        assert!(started.elapsed() < TIMEOUT);

        let mut command = Command::new("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Sleep -Seconds 10",
        ]);
        let started = Instant::now();
        assert!(output(&mut command, &AtomicBool::new(false), started + TIMEOUT).is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
