//! Open file descriptors of every process, read from /proc/<pid>/fd.

use crate::collect::inventory;
use crate::util::*;
use std::collections::HashMap;
use std::os::unix::fs::{FileTypeExt, MetadataExt};

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
pub enum FdKind {
    File,
    Dir,
    Device,
    Pipe,
    Socket,
    Anon,
    Other,
}

impl FdKind {
    pub const ALL: [FdKind; 7] = [FdKind::File, FdKind::Dir, FdKind::Device, FdKind::Pipe, FdKind::Socket, FdKind::Anon, FdKind::Other];

    pub fn label(self) -> &'static str {
        match self {
            FdKind::File => "File",
            FdKind::Dir => "Directory",
            FdKind::Device => "Device",
            FdKind::Pipe => "Pipe",
            FdKind::Socket => "Socket",
            FdKind::Anon => "Anon inode",
            FdKind::Other => "Other",
        }
    }

    /// Short plural name for the type filter bar.
    pub fn plural(self) -> &'static str {
        match self {
            FdKind::File => "Files",
            FdKind::Dir => "Directories",
            FdKind::Device => "Devices",
            FdKind::Pipe => "Pipes",
            FdKind::Socket => "Sockets",
            FdKind::Anon => "Anon inodes",
            FdKind::Other => "Other",
        }
    }

    /// Key that selects this type on the Open files page.
    pub fn key(self) -> char {
        match self {
            FdKind::File => 'f',
            FdKind::Dir => 'd',
            FdKind::Device => 'v',
            FdKind::Pipe => 'p',
            FdKind::Socket => 's',
            FdKind::Anon => 'i',
            FdKind::Other => 'o',
        }
    }

    pub fn from_name(n: &str) -> Option<FdKind> {
        let n = n.to_lowercase();
        let n = n.trim_end_matches('s');
        Some(match n {
            "file" | "regular" => FdKind::File,
            "dir" | "directorie" | "directory" => FdKind::Dir,
            "device" | "dev" | "chr" | "blk" => FdKind::Device,
            "pipe" | "fifo" => FdKind::Pipe,
            "socket" | "sock" => FdKind::Socket,
            "anon" | "anon_inode" | "anoninode" | "anon inode" => FdKind::Anon,
            "other" => FdKind::Other,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct OpenFd {
    pub pid: i32,
    pub name: String,
    pub fd: u32,
    pub kind: FdKind,
    /// what /proc/<pid>/fd/<n> points to
    pub target: String,
    /// size of a file, socket endpoints, anon inode kind, device numbers...
    pub detail: String,
}

#[derive(Default, serde::Serialize)]
pub struct FdResult {
    pub fds: Vec<OpenFd>,
    /// processes whose descriptors were read
    pub procs: usize,
    /// processes whose descriptors could not be read (other users' without root)
    pub denied: usize,
}

/// Type and detail of one descriptor from its link target and the object it refers to.
fn classify(link: &str, meta: Option<&std::fs::Metadata>) -> (FdKind, String) {
    if link.starts_with("socket:[") {
        return (FdKind::Socket, String::new());
    }
    if link.starts_with("pipe:[") {
        return (FdKind::Pipe, "anonymous".into());
    }
    if let Some(k) = link.strip_prefix("anon_inode:") {
        return (FdKind::Anon, k.trim_start_matches('[').trim_end_matches(']').to_string());
    }
    // shared GPU / media buffers: an anonymous object, though its name looks like a path
    if let Some(name) = link.strip_prefix("/dmabuf:") {
        let name = name.trim();
        return (FdKind::Anon, if name.is_empty() { "dmabuf".into() } else { format!("dmabuf {name}") });
    }
    if !link.starts_with('/') {
        return (FdKind::Other, String::new());
    }
    let deleted = if link.ends_with(" (deleted)") { " (deleted)" } else { "" };
    let Some(m) = meta else {
        let k = if link.starts_with("/dev/") { FdKind::Device } else { FdKind::File };
        return (k, deleted.trim().to_string());
    };
    let ft = m.file_type();
    if ft.is_dir() {
        (FdKind::Dir, deleted.trim().to_string())
    } else if ft.is_char_device() || ft.is_block_device() {
        let r = m.rdev();
        let (maj, min) = (libc::major(r), libc::minor(r));
        (FdKind::Device, format!("{} {maj}:{min}", if ft.is_char_device() { "char" } else { "block" }))
    } else if ft.is_fifo() {
        (FdKind::Pipe, "named".into())
    } else if ft.is_socket() {
        (FdKind::Socket, String::new())
    } else if ft.is_file() {
        let memfd = if link.starts_with("/memfd:") { "memfd, " } else { "" };
        (FdKind::File, format!("{memfd}{}{deleted}", bytes(m.len() as f64)))
    } else {
        (FdKind::Other, String::new())
    }
}

fn socket_inode(link: &str) -> Option<u64> {
    link.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
}

pub fn collect() -> FdResult {
    let mut r = FdResult::default();
    let mut owners: HashMap<u64, Vec<(i32, String)>> = HashMap::new();
    let Ok(rd) = std::fs::read_dir("/proc") else { return r };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            // gone meanwhile, or another user's process
            if std::path::Path::new(&format!("/proc/{pid}")).exists() {
                r.denied += 1;
            }
            continue;
        };
        r.procs += 1;
        let name = read(&format!("/proc/{pid}/comm")).map(|s| s.trim().to_string()).unwrap_or_default();
        for fd in fds.flatten() {
            let Some(n) = fd.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
            let path = fd.path();
            let Ok(t) = std::fs::read_link(&path) else { continue };
            let target = t.to_string_lossy().into_owned();
            // stat follows the link to the object itself (works for deleted files too)
            let meta = if target.starts_with('/') { std::fs::metadata(&path).ok() } else { None };
            let (kind, detail) = classify(&target, meta.as_ref());
            if let Some(i) = socket_inode(&target) {
                let v = owners.entry(i).or_default();
                if !v.iter().any(|(p, _)| *p == pid) {
                    v.push((pid, name.clone()));
                }
            }
            r.fds.push(OpenFd { pid, name: name.clone(), fd: n, kind, target, detail });
        }
    }
    // describe sockets with the Connections tables
    let conns = inventory::connections_with(&owners);
    let by_inode: HashMap<u64, String> = conns
        .conns
        .iter()
        .map(|c| {
            // listeners and UNIX sockets have no remote end to show
            let d = if c.listening || c.exposure == "Local IPC" {
                format!("{} {} {}", c.proto, c.local, c.state)
            } else {
                format!("{} {} → {} {}", c.proto, c.local, c.remote, c.state)
            };
            (c.inode, d)
        })
        .collect();
    for f in r.fds.iter_mut().filter(|f| f.kind == FdKind::Socket) {
        if let Some(d) = socket_inode(&f.target).and_then(|i| by_inode.get(&i)) {
            f.detail = d.clone();
        }
    }
    r.fds.sort_by(|a, b| a.pid.cmp(&b.pid).then(a.fd.cmp(&b.fd)));
    r
}

/// Position, open mode and flags of one descriptor, from /proc/<pid>/fdinfo/<fd>.
pub fn fdinfo(pid: i32, fd: u32) -> Vec<String> {
    let Some(t) = read(&format!("/proc/{pid}/fdinfo/{fd}")) else { return vec!["Details unavailable (process exited or descriptor closed)".into()] };
    let mut out = Vec::new();
    for l in t.lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v = v.trim();
        match k {
            "pos" => out.push(format!("Position: {v}")),
            "flags" => {
                let f = u32::from_str_radix(v, 8).unwrap_or(0);
                let mode = match f & libc::O_ACCMODE as u32 {
                    0 => "read only",
                    1 => "write only",
                    _ => "read/write",
                };
                let mut extra = Vec::new();
                for (bit, name) in [(libc::O_APPEND, "append"), (libc::O_NONBLOCK, "non-blocking"), (libc::O_CLOEXEC, "close-on-exec"), (libc::O_SYNC, "sync"), (libc::O_DIRECT, "direct"), (libc::O_PATH, "path only")] {
                    if f & bit as u32 == bit as u32 {
                        extra.push(name);
                    }
                }
                out.push(format!("Mode: {mode}{}{}", if extra.is_empty() { "" } else { ", " }, extra.join(", ")));
            }
            "mnt_id" | "ino" => {}
            _ => out.push(format!("{k}: {v}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_link_targets_without_metadata() {
        assert_eq!(classify("socket:[123]", None).0, FdKind::Socket);
        assert_eq!(classify("pipe:[9]", None).0, FdKind::Pipe);
        let (k, d) = classify("anon_inode:[eventfd]", None);
        assert_eq!((k, d.as_str()), (FdKind::Anon, "eventfd"));
        assert_eq!(classify("anon_inode:inotify", None).1, "inotify");
        assert_eq!(classify("/dev/null", None).0, FdKind::Device);
        assert_eq!(classify("/home/x/a.txt (deleted)", None), (FdKind::File, "(deleted)".into()));
        assert_eq!(classify("net:[4026531840]", None).0, FdKind::Other);
        assert_eq!(classify("/dmabuf:", None), (FdKind::Anon, "dmabuf".into()));
        assert_eq!(socket_inode("socket:[42]"), Some(42));
    }

    #[test]
    fn kind_names_round_trip() {
        for k in FdKind::ALL {
            assert_eq!(FdKind::from_name(k.label()), Some(k), "{}", k.label());
            assert_eq!(FdKind::from_name(k.plural()), Some(k), "{}", k.plural());
        }
    }

    #[test]
    fn sees_own_descriptors() {
        let f = std::fs::File::open("/proc/self/status").unwrap();
        let r = collect();
        let me = std::process::id() as i32;
        assert!(r.fds.iter().any(|x| x.pid == me && x.target == "/proc/self/status".replace("self", &me.to_string()) && x.kind == FdKind::File));
        drop(f);
    }
}
