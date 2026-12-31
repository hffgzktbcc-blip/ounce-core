//! Stream sockets between guest programs: `AF_INET` on loopback and `AF_UNIX` with names, all in memory. No host
//! socket is ever opened, so nothing here reaches a network.
//!
//! A socket starts as [`InodeKind::Unconnected`]. `connect` turns it into one end of the same pair that `socketpair`
//! makes, and queues the other end on the listener for `accept`.

use super::*;

pub(super) const AF_UNIX: u16 = 1;
pub(super) const AF_INET: u16 = 2;
const SOCK_STREAM: u32 = 1;
const EPHEMERAL: std::ops::RangeInclusive<u16> = 32768..=60999;
/// The most connections a listener holds for `accept`, as `somaxconn`.
const MAX_BACKLOG: usize = 4096;
/// `sizeof(struct sockaddr_un)`
const SOCKADDR_UN: u64 = 110;
const EACCES_PORT: u16 = 1024;

const EADDRINUSE: i64 = 98;
const EADDRNOTAVAIL: i64 = 99;
const ENETUNREACH: i64 = 101;
const EINPROGRESS: i64 = 115;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Addr {
    #[default]
    Unnamed,
    Inet([u8; 4], u16),
    /// `sun_path` as given: a path up to its NUL, or an abstract name with its leading NUL.
    Unix(Vec<u8>),
}

/// What a socket made by `socket` knows about itself. The ends of a `socketpair` have none.
#[derive(Debug, Clone, Default)]
pub(super) struct SockMeta {
    pub(super) domain: u16,
    local: Addr,
    peer: Addr,
    /// `(level, name)` set with `setsockopt`, for `getsockopt`
    opts: BTreeMap<(i32, i32), i32>,
    /// A TCP send after the peer closed succeeds once, as Linux takes it before the reset comes back.
    pub(super) sent_to_closed: bool,
    /// The error that reset left: `POLLERR` until a send or `SO_ERROR` takes it.
    pub(super) broken: bool,
    /// A `connect` answered `EINPROGRESS`: the next one reports success, not `EISCONN`.
    connecting: bool,
}

impl SockMeta {
    fn option(&self, level: i32, name: i32) -> i32 {
        self.opts.get(&(level, name)).copied().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Unconnected {
    pub(super) meta: SockMeta,
    /// `Some` once `listen` has run: the server ends of the connections waiting for `accept`
    pub(super) pending: Option<VecDeque<u64>>,
    backlog: usize,
    /// The `SO_ERROR` a refused non-blocking connect left
    pub(super) error: i32,
    /// A non-blocking connect was refused: the socket is hung up in both directions
    pub(super) refused: bool,
}

/// What the socket behind a descriptor is.
enum State {
    Unconnected,
    Connected,
}

/// `INADDR_ANY` or a 127.0.0.0/8 address: the only ones a guest has.
fn is_local(ip: [u8; 4]) -> bool {
    ip == [0; 4] || ip[0] == 127
}

fn overlap(a: [u8; 4], b: [u8; 4]) -> bool {
    a == b || a == [0; 4] || b == [0; 4]
}

/// Reads a `struct sockaddr` of `len` bytes for a socket of `domain`.
fn read_addr(domain: u16, ptr: u64, len: u64, mmu: &Memory) -> Result<Addr, i64> {
    let len = len as u32 as u64;
    if len < 2 || len > SOCKADDR_UN.max(128) {
        return Err(-EINVAL);
    }
    let mut raw = vec![0u8; len as usize];
    mmu.read_bytes(ptr, &mut raw).map_err(|_| -EFAULT)?;
    let family = u16::from_le_bytes([raw[0], raw[1]]);
    if domain == AF_INET {
        if len < 16 {
            return Err(-EINVAL);
        }
        if family != AF_INET {
            return Err(-EAFNOSUPPORT);
        }
        let port = u16::from_be_bytes([raw[2], raw[3]]);
        return Ok(Addr::Inet([raw[4], raw[5], raw[6], raw[7]], port));
    }
    if family != AF_UNIX || len > SOCKADDR_UN || len == 2 {
        return Err(-EINVAL);
    }
    let mut path = raw.split_off(2);
    if path[0] != 0
        && let Some(end) = path.iter().position(|&b| b == 0)
    {
        path.truncate(end);
    }
    Ok(Addr::Unix(path))
}

/// Writes an address as `accept`, `getsockname` and `getpeername` do: as much as `*len_ptr` holds, then its length.
fn write_addr(domain: u16, addr: &Addr, ptr: u64, len_ptr: u64, mmu: &mut Memory) -> i64 {
    let Ok(room) = mmu.read_u32(len_ptr) else {
        return -EFAULT;
    };
    if (room as i32) < 0 {
        return -EINVAL;
    }
    let mut out = domain.to_le_bytes().to_vec();
    match addr {
        Addr::Inet(ip, port) => {
            out.extend(port.to_be_bytes());
            out.extend(ip);
            out.extend([0; 8]);
        }
        Addr::Unix(path) => {
            out.extend(path);
            if path.first().is_some_and(|&b| b != 0) {
                out.push(0);
            }
        }
        Addr::Unnamed if domain == AF_INET => out.extend([0; 14]),
        Addr::Unnamed => {}
    }
    let n = out.len().min(room as usize);
    if (n > 0 && mmu.write_bytes(ptr, &out[..n]).is_err()) || mmu.write_u32(len_ptr, out.len() as u32).is_err() {
        return -EFAULT;
    }
    0
}

impl Process {
    /// The inode of the socket behind `fd`, and what it is.
    fn any_socket(&self, fd: u64) -> Result<(u64, State), i64> {
        let file = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd));
        let ino = match file.ok_or(-EBADF)?.kind {
            FileKind::Inode(ino) => ino,
            _ => return Err(-ENOTSOCK),
        };
        match self.inodes().get(&ino).map(|i| &i.kind) {
            Some(InodeKind::Unconnected(_)) => Ok((ino, State::Unconnected)),
            Some(InodeKind::Socket { .. }) => Ok((ino, State::Connected)),
            _ => Err(-ENOTSOCK),
        }
    }

    /// What `socket` knows about the socket `ino`: `None` for the end of a `socketpair`.
    fn meta_of(&self, ino: u64) -> Option<SockMeta> {
        match self.inodes().get(&ino).map(|i| &i.kind) {
            Some(InodeKind::Unconnected(u)) => Some(u.meta.clone()),
            Some(InodeKind::Socket { meta, .. }) => meta.as_deref().cloned(),
            _ => None,
        }
    }

    /// The domain of the connection behind `fd`; `None` for a `socketpair` end or any other descriptor.
    pub(super) fn connected_domain(&self, fd: u64) -> Option<u16> {
        let (ino, State::Connected) = self.any_socket(fd).ok()? else {
            return None;
        };
        self.meta_of(ino).map(|m| m.domain)
    }

    fn with_unconnected<T>(&self, ino: u64, f: impl FnOnce(&mut Unconnected) -> T) -> Option<T> {
        match self.inodes_mut().get_mut(&ino).map(|i| &mut i.kind) {
            Some(InodeKind::Unconnected(u)) => Some(f(u)),
            _ => None,
        }
    }

    /// `SO_ERROR` of a connection: `EPIPE` once after a reset came back for a send to a closed peer.
    fn take_broken(&self, ino: u64) -> i32 {
        match self.inodes_mut().get_mut(&ino).map(|i| &mut i.kind) {
            Some(InodeKind::Socket { meta: Some(m), .. }) => i32::from(std::mem::take(&mut m.broken)) * EPIPE as i32,
            _ => 0,
        }
    }

    fn new_socket_inode(&mut self, kind: InodeKind, mode: u32) -> u64 {
        let ino = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(ino + 1);
        self.inodes_mut().insert(
            ino,
            Inode {
                kind,
                ino,
                mode,
                nlink: 0,
                times: FileTimes::now(),
            },
        );
        ino
    }

    fn install_socket(&mut self, ino: u64, flags: u32) -> Result<u32, i64> {
        let file = OpenFile {
            kind: FileKind::Inode(ino),
            offset: 0,
            flags: O_RDWR | (flags & O_NONBLOCK),
            dir: None,
            listed: None,
        };
        self.alloc_fd(file, flags & O_CLOEXEC != 0, 0)
    }

    /// `socket(domain, type, protocol)`: a stream socket for `AF_INET` or `AF_UNIX`. Anything else fails as for an
    /// unsupported family (musl's user lookup then reads `/etc/passwd`, as without nscd).
    pub(super) fn sys_socket(&mut self, domain: u64, kind: u64, protocol: u64) -> i64 {
        let kind = kind as u32;
        let flags = kind & !0xf;
        if flags & !(O_CLOEXEC | O_NONBLOCK) != 0 {
            return -EINVAL;
        }
        let domain = domain as u32;
        if !(domain == u32::from(AF_UNIX) || domain == u32::from(AF_INET)) || kind & 0xf != SOCK_STREAM {
            return -EAFNOSUPPORT;
        }
        let domain = domain as u16;
        if !matches!((domain, protocol as u32), (AF_INET, 0 | 6) | (AF_UNIX, 0 | 1)) {
            return -EPROTONOSUPPORT;
        }
        if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
            return -ENOSPC;
        }
        let socket = Unconnected {
            meta: SockMeta {
                domain,
                ..SockMeta::default()
            },
            ..Unconnected::default()
        };
        let ino = self.new_socket_inode(InodeKind::Unconnected(Box::new(socket)), 0o140777);
        match self.install_socket(ino, flags) {
            Ok(fd) => i64::from(fd),
            Err(e) => {
                self.inodes_mut().remove(&ino);
                e
            }
        }
    }

    /// Whether a socket other than `own` holds `ip:port` against it.
    fn port_taken(&self, own: u64, ip: [u8; 4], port: u16, reuse: bool) -> bool {
        self.inodes().iter().any(|(&ino, i)| {
            let (meta, listening) = match &i.kind {
                InodeKind::Unconnected(u) => (Some(&u.meta), u.pending.is_some()),
                InodeKind::Socket { meta, .. } => (meta.as_deref(), false),
                _ => (None, false),
            };
            ino != own
                && meta.is_some_and(|m| {
                    matches!(m.local, Addr::Inet(other, p) if p == port && overlap(ip, other))
                        && (listening || !reuse || m.option(1, 2) == 0)
                })
        })
    }

    fn ephemeral_port(&self, own: u64) -> Result<u16, i64> {
        for _ in EPHEMERAL {
            let port = self.shared_files.next_port.get().max(*EPHEMERAL.start());
            self.shared_files.next_port.set(if port >= *EPHEMERAL.end() {
                *EPHEMERAL.start()
            } else {
                port + 1
            });
            if !self.port_taken(own, [0; 4], port, false) {
                return Ok(port);
            }
        }
        Err(-EADDRINUSE)
    }

    /// The listener bound to the `AF_UNIX` name or the TCP address `addr`, or why there is none.
    fn find_listener(&self, domain: u16, addr: &Addr) -> Result<u64, i64> {
        let ino = match addr {
            Addr::Unix(path) if path.first().is_some_and(|&b| b != 0) => self.socket_file(path)?,
            _ => self
                .inodes()
                .iter()
                .filter(|(_, i)| {
                    let InodeKind::Unconnected(u) = &i.kind else {
                        return false;
                    };
                    u.meta.domain == domain
                        && match (&u.meta.local, addr) {
                            (Addr::Inet(have, p), Addr::Inet(want, q)) => p == q && overlap(*have, *want),
                            (have, want) => have == want,
                        }
                })
                // a listener before a socket that only holds the name
                .max_by_key(|(_, i)| matches!(&i.kind, InodeKind::Unconnected(u) if u.pending.is_some()))
                .map(|(&ino, _)| ino)
                .ok_or(-ECONNREFUSED)?,
        };
        match self.inodes().get(&ino).map(|i| &i.kind) {
            Some(InodeKind::Unconnected(u)) if u.pending.is_some() && u.meta.domain == domain => Ok(ino),
            _ => Err(-ECONNREFUSED),
        }
    }

    /// The socket behind the socket file at `path`.
    fn socket_file(&self, path: &[u8]) -> Result<u64, i64> {
        let path = std::str::from_utf8(path).map_err(|_| -ENOENT)?;
        let norm = self.resolve(AT_FDCWD, path)?;
        let norm = self.resolve_scratch_links(&norm, true)?;
        let entry = self.dentries().get(&norm).copied();
        if let Some(ino) = entry {
            return match self.inodes().get(&ino).map(|i| &i.kind) {
                Some(InodeKind::SocketFile(owner)) => Ok(*owner),
                _ => Err(-ECONNREFUSED),
            };
        }
        // something else is there
        if self.is_fixed_node(&norm)
            || matches!(norm.as_str(), "/tmp" | "/var/tmp")
            || (!self.is_allowed_path(&norm) && self.host_lookup(&norm, true).is_ok())
        {
            return Err(-ECONNREFUSED);
        }
        Err(-ENOENT)
    }

    /// Makes the socket file that `bind` puts at `path` for socket `owner`.
    fn make_socket_file(&mut self, path: &[u8], owner: u64) -> Result<(), i64> {
        let path = std::str::from_utf8(path).map_err(|_| -EINVAL)?;
        let norm = self.resolve(AT_FDCWD, path)?;
        let norm = self.resolve_scratch_links(&norm, false)?;
        if !self.is_allowed_path(&norm) {
            return Err(match self.host_root {
                Some(_) if self.host_lookup(&norm, false).is_ok() => -EADDRINUSE,
                Some(_) => -EROFS,
                None => -ENOENT,
            });
        }
        if self.is_fixed_node(&norm) || matches!(norm.as_str(), "/tmp" | "/var/tmp") {
            return Err(-EADDRINUSE);
        }
        if self.dentries().contains_key(&norm) {
            return Err(-EADDRINUSE);
        }
        self.check_scratch_parent(&norm)?;
        if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
            return Err(-ENOSPC);
        }
        let mode = 0o140000 | (0o777 & !self.umask);
        let ino = self.new_socket_inode(InodeKind::SocketFile(owner), mode);
        if let Some(inode) = self.inodes_mut().get_mut(&ino) {
            inode.nlink = 1;
        }
        self.entry_changed(&norm);
        self.dentries_mut().insert(norm, ino);
        Ok(())
    }

    /// `bind(fd, addr, len)`: a loopback or wildcard TCP address, or an `AF_UNIX` path or abstract name.
    pub(super) fn sys_bind(&mut self, fd: u64, addr: u64, len: u64, mmu: &Memory) -> i64 {
        let ino = match self.any_socket(fd) {
            Ok((ino, State::Unconnected)) => ino,
            Ok(_) => return -EINVAL,
            Err(e) => return e,
        };
        let Some(meta) = self.meta_of(ino) else {
            return -EINVAL;
        };
        let addr = match read_addr(meta.domain, addr, len, mmu) {
            Ok(a) => a,
            Err(e) => return e,
        };
        if meta.local != Addr::Unnamed {
            return -EINVAL;
        }
        let local =
            match addr {
                Addr::Inet(ip, port) => {
                    if !is_local(ip) {
                        return -EADDRNOTAVAIL;
                    }
                    // the guest is not root
                    if port != 0 && port < EACCES_PORT {
                        return -EACCES;
                    }
                    let port = if port == 0 {
                        match self.ephemeral_port(ino) {
                            Ok(p) => p,
                            Err(e) => return e,
                        }
                    } else if self.port_taken(ino, ip, port, meta.option(1, 2) != 0) {
                        return -EADDRINUSE;
                    } else {
                        port
                    };
                    Addr::Inet(ip, port)
                }
                Addr::Unix(path) => {
                    if path.first().is_some_and(|&b| b != 0) {
                        if let Err(e) = self.make_socket_file(&path, ino) {
                            return e;
                        }
                    } else if self.inodes().values().any(
                        |i| matches!(&i.kind, InodeKind::Unconnected(u) if u.meta.local == Addr::Unix(path.clone())),
                    ) {
                        return -EADDRINUSE;
                    }
                    Addr::Unix(path)
                }
                Addr::Unnamed => return -EINVAL,
            };
        self.with_unconnected(ino, |u| u.meta.local = local);
        0
    }

    /// `listen(fd, backlog)`. A TCP socket with no address gets one, as on Linux.
    pub(super) fn sys_listen(&mut self, fd: u64, backlog: u64) -> i64 {
        let ino = match self.any_socket(fd) {
            Ok((ino, State::Unconnected)) => ino,
            Ok(_) => return -EINVAL,
            Err(e) => return e,
        };
        let Some(meta) = self.meta_of(ino) else {
            return -EINVAL;
        };
        let local = match (&meta.local, meta.domain) {
            (Addr::Unnamed, AF_INET) => match self.ephemeral_port(ino) {
                Ok(port) => Addr::Inet([0; 4], port),
                Err(e) => return e,
            },
            (Addr::Unnamed, _) => return -EINVAL,
            (bound, _) => bound.clone(),
        };
        let backlog = usize::try_from(backlog as i32).unwrap_or(MAX_BACKLOG).min(MAX_BACKLOG);
        self.with_unconnected(ino, |u| {
            u.meta.local = local;
            u.backlog = backlog;
            u.pending.get_or_insert_default();
        });
        0
    }

    /// `connect(fd, addr, len)` to a listener in this run. `EAGAIN` from a blocking `AF_UNIX` socket whose listener
    /// has a full backlog asks the runner to wait.
    pub(super) fn sys_connect(&mut self, fd: u64, addr: u64, len: u64, mmu: &Memory) -> i64 {
        let ino = match self.any_socket(fd) {
            Ok((ino, State::Unconnected)) => ino,
            Ok((ino, State::Connected)) => return self.connect_again(ino),
            Err(e) => return e,
        };
        let Some(meta) = self.meta_of(ino) else {
            return -EINVAL;
        };
        let domain = meta.domain;
        if self.with_unconnected(ino, |u| u.pending.is_some()) == Some(true) {
            return if domain == AF_INET { -EISCONN } else { -EINVAL };
        }
        let mut dest = match read_addr(domain, addr, len, mmu) {
            Ok(a) => a,
            Err(e) => return e,
        };
        if let Addr::Inet(ip, port) = dest {
            if !is_local(ip) {
                return -ENETUNREACH;
            }
            // Linux takes 0.0.0.0 as this host
            dest = Addr::Inet(if ip == [0; 4] { [127, 0, 0, 1] } else { ip }, port);
        }
        let waits = !self.is_nonblocking(fd);
        // a TCP connect that must not wait is answered later, through poll and SO_ERROR
        let later = domain == AF_INET && !waits;
        let listener = match self.find_listener(domain, &dest) {
            Ok(l) => l,
            Err(e) if later && e == -ECONNREFUSED => {
                self.with_unconnected(ino, |u| {
                    u.error = ECONNREFUSED as i32;
                    u.refused = true;
                });
                self.shared_files.wakes.both(ino);
                return -EINPROGRESS;
            }
            Err(e) => {
                // the refusal reaches the socket as an error does
                if domain == AF_INET && e == -ECONNREFUSED {
                    self.shared_files.wakes.both(ino);
                }
                return e;
            }
        };
        let Some((name, opts, full)) = self.with_unconnected(listener, |l| {
            let waiting = l.pending.as_ref().map_or(0, VecDeque::len);
            (l.meta.local.clone(), l.meta.opts.clone(), waiting > l.backlog)
        }) else {
            return -ECONNREFUSED;
        };
        // TCP retries until the server makes room, so only AF_UNIX shows a full backlog
        if full && domain == AF_UNIX {
            return -EAGAIN;
        }
        if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
            return -ENOSPC;
        }
        let local = match (&meta.local, domain) {
            (Addr::Unnamed, AF_INET) => match self.ephemeral_port(ino) {
                Ok(port) => Addr::Inet([127, 0, 0, 1], port),
                Err(e) => return e,
            },
            (have, _) => have.clone(),
        };
        let server_name = if domain == AF_INET { dest } else { name };
        let server = SockMeta {
            domain,
            local: server_name.clone(),
            peer: local.clone(),
            opts,
            sent_to_closed: false,
            broken: false,
            connecting: false,
        };
        let client = SockMeta {
            local,
            peer: server_name,
            connecting: later,
            ..meta
        };
        let server_ino = self.new_socket_inode(connected(ino, server), 0o140777);
        if let Some(inode) = self.inodes_mut().get_mut(&ino) {
            inode.kind = connected(server_ino, client);
        }
        self.with_unconnected(listener, |l| {
            if let Some(pending) = &mut l.pending {
                pending.push_back(server_ino);
            }
        });
        if domain == AF_INET {
            self.shared_files.wakes.both(ino);
        }
        self.shared_files.wakes.readers(listener);
        if later { -EINPROGRESS } else { 0 }
    }

    /// `connect` on a socket that is already connected.
    fn connect_again(&mut self, ino: u64) -> i64 {
        match self.inodes_mut().get_mut(&ino).map(|i| &mut i.kind) {
            Some(InodeKind::Socket { meta: Some(m), .. }) => {
                if std::mem::take(&mut m.connecting) {
                    0
                } else {
                    -EISCONN
                }
            }
            _ => -EISCONN,
        }
    }

    fn is_nonblocking(&self, fd: u64) -> bool {
        u32::try_from(fd)
            .ok()
            .and_then(|fd| self.file_of(fd))
            .is_some_and(|f| f.flags & O_NONBLOCK != 0)
    }

    /// `accept4(fd, addr, addrlen, flags)`; `accept` is it with no flags. `EAGAIN` with nothing waiting.
    pub(super) fn sys_accept(&mut self, fd: u64, addr: u64, addr_len: u64, flags: u64, mmu: &mut Memory) -> i64 {
        let flags = flags as u32;
        if flags & !(O_CLOEXEC | O_NONBLOCK) != 0 {
            return -EINVAL;
        }
        let ino = match self.any_socket(fd) {
            Ok((ino, State::Unconnected)) => ino,
            Ok(_) => return -EINVAL,
            Err(e) => return e,
        };
        let Some(next) = self.with_unconnected(ino, |u| u.pending.as_ref().map(|p| p.front().copied())) else {
            return -EINVAL;
        };
        let server = match next {
            None => return -EINVAL,
            Some(None) => return -EAGAIN,
            Some(Some(server)) => server,
        };
        let new = match self.install_socket(server, flags) {
            Ok(new) => new,
            Err(e) => return e,
        };
        self.with_unconnected(ino, |u| u.pending.as_mut().map(VecDeque::pop_front));
        if addr != 0 {
            let meta = self.meta_of(server).unwrap_or_default();
            let wrote = write_addr(meta.domain, &meta.peer, addr, addr_len, mmu);
            if wrote != 0 {
                self.close_fd(new);
                return wrote;
            }
        }
        i64::from(new)
    }

    /// `getsockname`, or `getpeername` with `peer`. The ends of a `socketpair` have no name.
    pub(super) fn sys_sockname(&self, fd: u64, addr: u64, addr_len: u64, peer: bool, mmu: &mut Memory) -> i64 {
        let (ino, state) = match self.any_socket(fd) {
            Ok(s) => s,
            Err(e) => return e,
        };
        if peer && matches!(state, State::Unconnected) {
            return -ENOTCONN;
        }
        match self.meta_of(ino) {
            Some(meta) => {
                let name = if peer { &meta.peer } else { &meta.local };
                write_addr(meta.domain, name, addr, addr_len, mmu)
            }
            None => write_addr(AF_UNIX, &Addr::Unnamed, addr, addr_len, mmu),
        }
    }

    /// `setsockopt` on a socket made by `socket`; `None` for a `socketpair` end. Options are remembered, not acted on.
    pub(super) fn setsockopt_named(
        &mut self,
        fd: u64,
        level: u64,
        optname: u64,
        optval: u64,
        optlen: u64,
        mmu: &Memory,
    ) -> Option<i64> {
        let (ino, _) = self.any_socket(fd).ok()?;
        let domain = self.meta_of(ino)?.domain;
        let (level, name) = (level as i32, optname as i32);
        let min_len = match (domain, level, name) {
            // SO_RCVTIMEO and SO_SNDTIMEO, old and new
            (_, 1, 20 | 21 | 66 | 67) => 16,
            // SO_LINGER
            (_, 1, 13) => 8,
            // SO_REUSEADDR, DONTROUTE, BROADCAST, SNDBUF, RCVBUF, KEEPALIVE, OOBINLINE, PASSCRED, RCVLOWAT, the FORCE pair
            (_, 1, 2 | 5 | 6 | 7 | 8 | 9 | 10 | 16 | 18 | 32 | 33) => 4,
            // SO_REUSEPORT, IP_TOS, and TCP_NODELAY, CORK, KEEPIDLE, KEEPINTVL, KEEPCNT, QUICKACK, USER_TIMEOUT
            (AF_INET, 1, 15) | (AF_INET, 0, 1) | (AF_INET, 6, 1 | 3 | 4 | 5 | 6 | 12 | 18) => 4,
            (AF_UNIX, 1, 15) => return Some(-EOPNOTSUPP),
            (AF_UNIX, level, _) if level != 1 => return Some(-EOPNOTSUPP),
            _ => return Some(-ENOPROTOOPT),
        };
        let len = optlen as i32;
        if len < min_len {
            return Some(-EINVAL);
        }
        let mut raw = vec![0u8; min_len as usize];
        if mmu.read_bytes(optval, &mut raw).is_err() {
            return Some(-EFAULT);
        }
        let value = i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        // a receive or send timeout would be ignored, and the call could wait for ever
        if level == 1 && matches!(name, 20 | 21 | 66 | 67) && raw.iter().any(|&b| b != 0) {
            return Some(-ENOPROTOOPT);
        }
        match self.inodes_mut().get_mut(&ino).map(|i| &mut i.kind) {
            Some(InodeKind::Unconnected(u)) => u.meta.opts.insert((level, name), value),
            Some(InodeKind::Socket { meta: Some(m), .. }) => m.opts.insert((level, name), value),
            _ => None,
        };
        Some(0)
    }

    /// `getsockopt` on a socket made by `socket`; `None` for a `socketpair` end.
    pub(super) fn getsockopt_named(
        &mut self,
        fd: u64,
        level: u64,
        optname: u64,
        optval: u64,
        optlen: u64,
        mmu: &mut Memory,
    ) -> Option<i64> {
        let (ino, _) = self.any_socket(fd).ok()?;
        let meta = self.meta_of(ino)?;
        let Ok(len) = mmu.read_u32(optlen) else {
            return Some(-EFAULT);
        };
        if (len as i32) < 0 {
            return Some(-EINVAL);
        }
        let value = match (level as i32, optname as i32) {
            // SO_TYPE, SO_DOMAIN, SO_PROTOCOL
            (1, 3) => SOCK_STREAM as i32,
            (1, 39) => i32::from(meta.domain),
            (1, 38) => i32::from(meta.domain == AF_INET) * 6,
            // SO_ACCEPTCONN
            (1, 30) => i32::from(self.with_unconnected(ino, |u| u.pending.is_some()) == Some(true)),
            // SO_ERROR is reported once
            (1, 4) => self
                .with_unconnected(ino, |u| std::mem::take(&mut u.error))
                .unwrap_or_else(|| self.take_broken(ino)),
            (1, name @ (2 | 9 | 15)) => meta.option(1, name),
            // SO_SNDBUF and SO_RCVBUF: what a connection holds
            (1, 7 | 8) => MAX_PIPE_BYTES as i32,
            (6, name @ (1 | 3 | 4 | 5 | 6 | 12 | 18)) | (0, name @ 1) if meta.domain == AF_INET => {
                meta.option(level as i32, name)
            }
            (level, _) if level != 1 && meta.domain == AF_UNIX => return Some(-EOPNOTSUPP),
            _ => return Some(-ENOPROTOOPT),
        };
        let bytes = value.to_le_bytes();
        let n = bytes.len().min(len as usize);
        if (n > 0 && mmu.write_bytes(optval, &bytes[..n]).is_err()) || mmu.write_u32(optlen, n as u32).is_err() {
            return Some(-EFAULT);
        }
        Some(0)
    }

    /// What a send (`sending`) or receive gets on a socket that has no peer; `None` for any other descriptor.
    pub(super) fn unconnected_error(&self, fd: u64, sending: bool) -> Option<i64> {
        let (ino, State::Unconnected) = self.any_socket(fd).ok()? else {
            return None;
        };
        Some(no_peer_error(self.meta_of(ino)?.domain, sending))
    }

    /// `shutdown` on a socket with no peer: it ends a listener. `None` for any other descriptor.
    pub(super) fn shutdown_unconnected(&mut self, fd: u64, how: u64) -> Option<i64> {
        let (ino, State::Unconnected) = self.any_socket(fd).ok()? else {
            return None;
        };
        let how = how as i32;
        if !(0..=2).contains(&how) {
            return Some(-EINVAL);
        }
        let domain = self.meta_of(ino)?.domain;
        let listening = self.with_unconnected(ino, |u| u.pending.is_some())?;
        if listening && how != 1 {
            let pending = self.with_unconnected(ino, |u| u.pending.take())?;
            for desc in self.reset_pending(pending.unwrap_or_default()) {
                self.drop_desc(desc);
            }
        }
        Some(if domain == AF_INET && !listening { -ENOTCONN } else { 0 })
    }

    /// Drops the connections nobody accepted when their listener closes: each client gets one `ECONNRESET`. Returns
    /// the descriptions that were on their way to them.
    pub(super) fn reset_pending(&mut self, pending: VecDeque<u64>) -> Vec<u64> {
        let mut sent = Vec::new();
        for server in pending {
            let Some(inode) = self.inodes_mut().remove(&server) else {
                continue;
            };
            if let InodeKind::Socket { peer, cmsg_fds, .. } = inode.kind {
                sent.extend(cmsg_fds.into_iter().flat_map(|c| c.fds));
                if let Some(InodeKind::Socket { reset, meta, .. }) =
                    self.inodes_mut().get_mut(&peer).map(|i| &mut i.kind)
                {
                    reset_connection(reset, meta);
                    self.shared_files.wakes.both(peer);
                }
            }
        }
        sent
    }
}

/// What a send (`sending`) or receive on a socket of `domain` with no peer gets.
pub(super) fn no_peer_error(domain: u16, sending: bool) -> i64 {
    match (domain == AF_INET, sending) {
        (true, true) => -EPIPE,
        (false, false) => -EINVAL,
        _ => -ENOTCONN,
    }
}

/// The peer closed with data still unread: one call gets `ECONNRESET`, and nothing more can be sent.
pub(super) fn reset_connection(reset: &mut bool, meta: &mut Option<Box<SockMeta>>) {
    *reset = true;
    if let Some(m) = meta {
        m.sent_to_closed = true;
    }
}

/// One end of a connection made by `connect`.
fn connected(peer: u64, meta: SockMeta) -> InodeKind {
    InodeKind::Socket {
        rx: VecDeque::new(),
        rx_head: 0,
        peer,
        reset: false,
        shut_rd: false,
        shut_wr: false,
        dgram: None,
        cmsg_fds: VecDeque::new(),
        meta: Some(Box::new(meta)),
    }
}
