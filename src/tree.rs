//! What is on a drive: folders and big files in one flat list, small files counted per folder.
use crate::os::{is_trash, name_bytes, name_from};
use std::ffi::OsStr;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

/// Files under this are only counted, which keeps a drive with millions of files light.
pub const SMALL: u64 = 1_000_000;
pub const NONE: u32 = u32::MAX;

/// Small on purpose: a full drive has hundreds of thousands of these.
pub struct Node {
    pub size: u64,
    pub newest: i64,
    pub small: u64,
    pub parent: u32,
    pub small_n: u32,
    pub git: u32,
    /// What is in it: a chain from `first` over `next` to `last`.
    first: u32,
    last: u32,
    next: u32,
    name_at: u32,
    name_len: u16,
    pub is_dir: bool,
    /// In the trash. Kept so it can shrink away on screen and so undo is instant.
    pub gone: bool,
    /// The trash folder itself and the like, never shown.
    hidden: bool,
}

pub struct Tree {
    pub nodes: Vec<Node>,
    /// All names behind each other.
    names: Vec<u8>,
    pub files: u64,
}

impl Tree {
    pub fn new(root: &Path) -> Self {
        let mut t = Tree { nodes: Vec::new(), names: Vec::new(), files: 0 };
        t.add(NONE, root.as_os_str(), true, 0, 0);
        t
    }

    pub fn add(&mut self, parent: u32, name: &OsStr, is_dir: bool, size: u64, newest: i64) -> u32 {
        let id = self.nodes.len() as u32;
        let bytes = name.as_encoded_bytes();
        let name_at = self.names.len() as u32;
        self.names.extend_from_slice(bytes);
        self.nodes.push(Node {
            size,
            newest,
            small: 0,
            parent,
            small_n: 0,
            git: 0,
            first: NONE,
            last: NONE,
            next: NONE,
            name_at,
            name_len: bytes.len() as u16,
            is_dir,
            gone: false,
            hidden: parent != NONE && is_trash(name),
        });
        if parent != NONE {
            let p = &mut self.nodes[parent as usize];
            let before = std::mem::replace(&mut p.last, id);
            if before == NONE { p.first = id } else { self.nodes[before as usize].next = id }
        }
        id
    }

    pub fn name(&self, id: u32) -> &OsStr {
        let n = self.get(id);
        let bytes = &self.names[n.name_at as usize..][..n.name_len as usize];
        // SAFETY: exactly the bytes `add` took from a whole OsStr, in this same run of the program.
        unsafe { OsStr::from_encoded_bytes_unchecked(bytes) }
    }

    pub fn kids(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let mut at = self.get(id).first;
        std::iter::from_fn(move || {
            let now = at;
            (now != NONE).then(|| {
                at = self.get(now).next;
                now
            })
        })
    }

    pub fn get(&self, id: u32) -> &Node {
        &self.nodes[id as usize]
    }

    /// Add to this folder and everything above it.
    pub fn grow(&mut self, mut id: u32, size: u64, newest: i64, git: u32) {
        while id != NONE {
            let n = &mut self.nodes[id as usize];
            n.size += size;
            n.newest = n.newest.max(newest);
            n.git += git;
            id = n.parent;
        }
    }

    pub fn path(&self, id: u32) -> PathBuf {
        let mut parts = Vec::new();
        let mut at = id;
        while at != NONE {
            parts.push(self.name(at));
            at = self.get(at).parent;
        }
        parts.iter().rev().collect()
    }

    /// The number of what is at this place.
    pub fn at(&self, path: &Path) -> Option<u32> {
        let rest = path.strip_prefix(Path::new(self.name(0))).ok()?;
        rest.iter().try_fold(0, |at, name| self.kids(at).find(|&k| self.name(k) == name))
    }

    /// Copies something back from an older scan, for what came out of the trash after this one.
    pub fn graft(&mut self, old: &Tree, id: u32) {
        let path = old.path(id);
        if let Some(here) = self.at(&path) {
            return self.set_gone(here, false);
        }
        let Some(parent) = path.parent().and_then(|p| self.at(p)) else { return };
        let mut stack = vec![(id, parent)];
        while let Some((from, to)) = stack.pop() {
            let n = old.get(from);
            let new = self.add(to, old.name(from), n.is_dir, n.size, n.newest);
            let m = &mut self.nodes[new as usize];
            (m.small, m.small_n, m.git) = (n.small, n.small_n, n.git);
            stack.extend(old.kids(from).filter(|&k| !old.get(k).gone).map(|k| (k, new)));
        }
        let n = old.get(id);
        self.grow(parent, n.size, n.newest, n.git);
        self.sort();
    }

    /// Biggest first in every folder, and gives back what room is left over.
    pub fn sort(&mut self) {
        let mut kids: Vec<u32> = vec![];
        for i in 0..self.nodes.len() {
            kids.clear();
            kids.extend(self.kids(i as u32));
            kids.sort_unstable_by_key(|&k| std::cmp::Reverse(self.nodes[k as usize].size));
            for w in kids.windows(2) {
                self.nodes[w[0] as usize].next = w[1];
            }
            if let (Some(&first), Some(&last)) = (kids.first(), kids.last()) {
                self.nodes[last as usize].next = NONE;
                (self.nodes[i].first, self.nodes[i].last) = (first, last);
            }
        }
        self.nodes.shrink_to_fit();
        self.names.shrink_to_fit();
    }

    pub fn is_inside(&self, id: u32, folder: u32) -> bool {
        let mut at = self.get(id).parent;
        while at != NONE {
            if at == folder {
                return true;
            }
            at = self.get(at).parent;
        }
        false
    }

    /// Gone itself, or inside something that is.
    pub fn is_gone(&self, mut id: u32) -> bool {
        while id != NONE {
            if self.get(id).gone {
                return true;
            }
            id = self.get(id).parent;
        }
        false
    }

    pub fn set_gone(&mut self, id: u32, gone: bool) {
        if self.get(id).gone == gone {
            return;
        }
        let (size, git, mut at) = (self.get(id).size, self.get(id).git, self.get(id).parent);
        self.nodes[id as usize].gone = gone;
        while at != NONE {
            let n = &mut self.nodes[at as usize];
            if gone {
                n.size = n.size.saturating_sub(size);
                n.git = n.git.saturating_sub(git);
            } else {
                n.size += size;
                n.git += git;
            }
            at = n.parent;
        }
    }

    /// Everything still there, skipping the trash folder.
    pub fn visit(&self, from: u32, f: &mut dyn FnMut(u32, &Node) -> bool) {
        let mut stack = vec![from];
        while let Some(id) = stack.pop() {
            let n = self.get(id);
            if !n.gone && !n.hidden && f(id, n) {
                stack.extend(self.kids(id));
            }
        }
    }

    pub fn top(&self, mut ids: Vec<u32>, max: usize) -> Vec<u32> {
        let by = |&i: &u32| (std::cmp::Reverse(self.get(i).size), i);
        if ids.len() > max && max > 0 {
            ids.select_nth_unstable_by_key(max - 1, by);
        }
        ids.truncate(max);
        ids.sort_unstable_by_key(by);
        ids
    }

    pub fn folder(&self, id: u32) -> Vec<u32> {
        let kids = self
            .kids(id)
            .filter(|&k| {
                let n = self.get(k);
                !n.gone && !n.hidden && n.size > 0
            })
            .collect();
        self.top(kids, 5000)
    }

    pub fn biggest(&self) -> Vec<u32> {
        let mut out = Vec::new();
        self.visit(0, &mut |id, n| {
            if !n.is_dir {
                out.push(id);
            }
            true
        });
        self.top(out, 300)
    }

    pub fn find(&self, text: &str) -> Vec<u32> {
        let want = text.to_lowercase();
        let plain = want.is_ascii();
        let has = |id: u32| {
            let name = self.name(id);
            if plain && name.as_encoded_bytes().is_ascii() {
                return name.as_encoded_bytes().windows(want.len().max(1)).any(|w| w.eq_ignore_ascii_case(want.as_bytes()));
            }
            name.to_string_lossy().to_lowercase().contains(&want)
        };
        let mut out = Vec::new();
        self.visit(0, &mut |id, n| {
            if id != 0 && n.size > 0 && has(id) {
                out.push(id);
            }
            true
        });
        self.top(out, 300)
    }

    /// Leave out what sits inside another picked folder.
    pub fn outermost<'a>(&self, ids: impl IntoIterator<Item = &'a u32> + Clone) -> Vec<u32> {
        let set: std::collections::HashSet<u32> = ids.clone().into_iter().copied().collect();
        ids.into_iter()
            .copied()
            .filter(|&id| {
                let mut at = self.get(id).parent;
                while at != NONE {
                    if set.contains(&at) {
                        return false;
                    }
                    at = self.get(at).parent;
                }
                true
            })
            .collect()
    }

    pub fn save(&self, file: &Path, when: i64) -> io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Two at once would write through each other.
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock();
        let new = file.with_extension("new");
        let mut b = io::BufWriter::new(std::fs::File::create(&new)?);
        b.write_all(b"DCLEAN2\0")?;
        b.write_all(&when.to_le_bytes())?;
        b.write_all(&self.files.to_le_bytes())?;
        // Parents always come before what is in them, so numbers can be handed out on the way.
        let mut number = vec![NONE; self.nodes.len()];
        let mut next = 0u32;
        for (i, n) in self.nodes.iter().enumerate() {
            let parent = if n.parent == NONE { NONE } else { number[n.parent as usize] };
            if n.gone || (i > 0 && parent == NONE) {
                continue;
            }
            number[i] = next;
            next += 1;
            b.write_all(&parent.to_le_bytes())?;
            b.write_all(&[n.is_dir as u8])?;
            b.write_all(&n.size.to_le_bytes())?;
            b.write_all(&n.newest.to_le_bytes())?;
            b.write_all(&n.small.to_le_bytes())?;
            b.write_all(&n.small_n.to_le_bytes())?;
            b.write_all(&n.git.to_le_bytes())?;
            let name = name_bytes(self.name(i as u32));
            b.write_all(&(name.len() as u32).to_le_bytes())?;
            b.write_all(&name)?;
        }
        b.into_inner()?;
        std::fs::rename(new, file)
    }

    pub fn load(file: &Path) -> Option<(Tree, i64)> {
        let f = std::fs::File::open(file).ok()?;
        let bytes = f.metadata().ok()?.len() as usize;
        let mut r = Reader(io::BufReader::with_capacity(1 << 16, f));
        if &r.take::<8>()? != b"DCLEAN2\0" {
            return None;
        }
        let when = r.u64()? as i64;
        let mut t = Tree { nodes: Vec::with_capacity(bytes / 66), names: Vec::with_capacity(bytes / 4), files: r.u64()? };
        let mut name = vec![];
        while !r.0.fill_buf().ok()?.is_empty() {
            let parent = r.u32()?;
            let is_dir = r.take::<1>()?[0] != 0;
            let (size, newest, small) = (r.u64()?, r.u64()? as i64, r.u64()?);
            let (small_n, git, len) = (r.u32()?, r.u32()?, r.u32()?);
            let here = t.nodes.len() as u32;
            if len > u16::MAX as u32 || (parent == NONE) != (here == 0) || (parent != NONE && parent >= here) {
                return None;
            }
            name.resize(len as usize, 0);
            r.0.read_exact(&mut name).ok()?;
            let id = t.add(parent, &name_from(&name), is_dir, size, newest);
            let n = &mut t.nodes[id as usize];
            (n.small, n.small_n, n.git) = (small, small_n, git);
        }
        if t.nodes.is_empty() {
            return None;
        }
        t.sort();
        Some((t, when))
    }
}

struct Reader(io::BufReader<std::fs::File>);
impl Reader {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut b = [0; N];
        self.0.read_exact(&mut b).ok()?;
        Some(b)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }
}
