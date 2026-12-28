//! Reads a drive with several threads. Folders are taken in the order they lie on the disk, and the
//! files in a folder are looked up in that order too: on a spinning disk that saves most of the seeking.
use crate::os;
use crate::tree::{SMALL, Tree};
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

#[derive(Default)]
pub struct Progress {
    pub stop: AtomicBool,
    pub files: AtomicU64,
    pub unreadable: AtomicU64,
}

struct Todo {
    id: u32,
    path: PathBuf,
}

struct Queue {
    waiting: BTreeMap<(u64, u32), Todo>,
    cursor: u64,
    done: bool,
}

/// What one folder holds.
pub struct Found {
    pub id: u32,
    pub path: PathBuf,
    pub own: u64,
    pub small: u64,
    pub small_n: u32,
    pub newest: i64,
    pub git: bool,
    pub big: Vec<(OsString, u64, i64)>,
    /// With their place on the disk, to read them in that order.
    pub dirs: Vec<(OsString, u64)>,
}

impl Found {
    /// Big files get their own place in the tree, small ones are only counted.
    pub fn file(&mut self, name: OsString, size: u64, mtime: i64, plain: bool) {
        self.newest = self.newest.max(mtime);
        if size >= SMALL && plain {
            self.big.push((name, size, mtime));
        } else {
            self.small += size;
            self.small_n += 1;
        }
    }
}

fn read_folder(todo: Todo, drive: u64, links: &Mutex<HashSet<(u64, u64, i64)>>, progress: &Progress) -> Found {
    let Todo { id, path } = todo;
    let mut f = Found { id, path, own: 0, small: 0, small_n: 0, newest: 0, git: false, big: Vec::new(), dirs: Vec::new() };
    if !os::read_folder(&mut f, drive, links) {
        progress.unreadable.fetch_add(1, Ordering::Relaxed);
    }
    f
}

/// Fills `tree` while it runs, so it can be shown growing. False when it was stopped.
/// `quiet` stays out of the way of everything else on the PC.
pub fn scan(root: &Path, tree: &Mutex<Tree>, progress: &Progress, quiet: bool) -> bool {
    let Some((drive, start)) = os::place(root) else { return false };
    let threads = if os::spinning(root) { 4 } else { std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8)) };
    let queue = Arc::new((
        Mutex::new(Queue { waiting: BTreeMap::from([((start, 0), Todo { id: 0, path: root.into() })]), cursor: 0, done: false }),
        Condvar::new(),
    ));
    let links = Mutex::new(HashSet::new());
    let (tx, rx) = mpsc::channel::<Found>();
    std::thread::scope(|s| {
        for _ in 0..threads {
            let (queue, tx, links) = (queue.clone(), tx.clone(), &links);
            s.spawn(move || {
                if quiet {
                    os::gentle();
                }
                loop {
                    let todo = {
                        let mut q = queue.0.lock().unwrap();
                        loop {
                            if q.done || progress.stop.load(Ordering::Relaxed) {
                                return;
                            }
                            // Onwards from the last place, then back to the start: like a lift.
                            let next = q.waiting.range((q.cursor, 0)..).next().or(q.waiting.iter().next()).map(|x| *x.0);
                            if let Some(key) = next {
                                q.cursor = key.0;
                                break q.waiting.remove(&key).unwrap();
                            }
                            q = queue.1.wait_timeout(q, Duration::from_millis(100)).unwrap().0;
                        }
                    };
                    if tx.send(read_folder(todo, drive, links, progress)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tx);
        let mut open_folders = 1usize;
        while open_folders > 0 && !progress.stop.load(Ordering::Relaxed) {
            let Ok(first) = rx.recv_timeout(Duration::from_millis(100)) else { continue };
            let mut batch = vec![first];
            batch.extend(rx.try_iter().take(255));
            let mut new = Vec::new();
            {
                let mut t = tree.lock().unwrap();
                for f in batch {
                    open_folders -= 1;
                    let mut size = f.own + f.small;
                    for (name, bytes, mtime) in &f.big {
                        t.add(f.id, name, false, *bytes, *mtime);
                        size += bytes;
                    }
                    let count = f.small_n as u64 + f.big.len() as u64;
                    t.files += count;
                    progress.files.fetch_add(count, Ordering::Relaxed);
                    let n = &mut t.nodes[f.id as usize];
                    n.small = f.own + f.small;
                    n.small_n = f.small_n;
                    t.grow(f.id, size, f.newest, f.git as u32);
                    for (name, ino) in f.dirs {
                        let id = t.add(f.id, &name, true, 0, 0);
                        new.push(((ino, id), Todo { id, path: f.path.join(&name) }));
                    }
                }
            }
            open_folders += new.len();
            queue.0.lock().unwrap().waiting.extend(new);
            queue.1.notify_all();
        }
        queue.0.lock().unwrap().done = true;
        queue.1.notify_all();
    });
    if progress.stop.load(Ordering::Relaxed) {
        return false;
    }
    tree.lock().unwrap().sort();
    true
}

pub fn cache_file(root: &Path) -> PathBuf {
    os::own_dir(os::cache_dir()).join(os::cache_name(root)).with_extension("scan")
}
