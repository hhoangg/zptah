//! Who owns the loopback listener a tunnel claims to have opened.
//!
//! The tunnel client (ssh, or gh which spawns ssh) is told to forward a local
//! port that we reserved a moment earlier. Between reserving and the client
//! binding it, any other local process can start listening on that port. A
//! plain "does the port accept a connection" probe then succeeds against the
//! foreign listener, and we would send requests (with the Host bearer token)
//! to it. Readiness therefore also requires that the listening socket belongs
//! to the tunnel child or one of its descendants.
//!
//! Where ownership cannot be determined (unsupported OS, or the descriptors of
//! the tunnel client are not readable) the answer is `Unknown`. The caller
//! accepts `Unknown` only while the client is still running, and a client that
//! has exited never produces it.

/// Whose socket listens on `127.0.0.1:port`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ownership {
    /// Every loopback listener on the port belongs to the process tree.
    Owned,
    /// There is no listener, or one belongs to a process outside the tree.
    Foreign,
    /// The platform could not tell. Never reported for a root that has exited.
    Unknown,
}

/// Whether the `127.0.0.1:port` listener belongs to `root_pid` or a descendant.
pub(super) fn loopback_listener_ownership(port: u16, root_pid: u32) -> Ownership {
    imp::ownership(port, root_pid)
}

/// The descendants of `root` (including it) given a `(pid, parent)` list.
#[cfg(any(target_os = "linux", windows))]
fn tree_from_parents(root: u32, parents: &[(u32, u32)]) -> std::collections::HashSet<u32> {
    let mut tree = std::collections::HashSet::from([root]);
    loop {
        let before = tree.len();
        for &(pid, parent) in parents {
            if tree.contains(&parent) {
                tree.insert(pid);
            }
        }
        if tree.len() == before {
            return tree;
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{tree_from_parents, Ownership};
    use std::collections::HashSet;

    pub(super) fn ownership(port: u16, root_pid: u32) -> Ownership {
        let Ok(table) = std::fs::read_to_string("/proc/net/tcp") else {
            return Ownership::Unknown;
        };
        let inodes = loopback_listen_inodes(&table, port);
        if inodes.is_empty() {
            return Ownership::Foreign;
        }
        let mut parents = Vec::new();
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|n| n.parse::<u32>().ok())
                else {
                    continue;
                };
                if let Some(parent) = std::fs::read_to_string(entry.path().join("stat"))
                    .ok()
                    .and_then(|stat| parent_of(&stat))
                {
                    parents.push((pid, parent));
                }
            }
        }
        let tree = tree_from_parents(root_pid, &parents);
        let mut owned = HashSet::new();
        let mut unreadable = false;
        for pid in &tree {
            match socket_inodes_of(*pid) {
                Ok(found) => owned.extend(found),
                // Not ours to read (for example a non-dumpable client): this
                // says nothing about who owns the listener.
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => unreadable = true,
                // Exited meanwhile.
                Err(_) => {}
            }
        }
        if inodes.iter().all(|inode| owned.contains(inode)) {
            return Ownership::Owned;
        }
        if !unreadable {
            return Ownership::Foreign;
        }
        // Part of the tree is unreadable, so the listener may be its own. It is
        // foreign only on positive evidence: a readable process outside the
        // tree holds the socket.
        for (pid, _) in &parents {
            if tree.contains(pid) {
                continue;
            }
            if let Ok(found) = socket_inodes_of(*pid) {
                if inodes.iter().any(|inode| found.contains(inode)) {
                    return Ownership::Foreign;
                }
            }
        }
        Ownership::Unknown
    }

    /// The socket inodes among the open descriptors of `pid`.
    fn socket_inodes_of(pid: u32) -> std::io::Result<HashSet<u64>> {
        let mut found = HashSet::new();
        for fd in std::fs::read_dir(format!("/proc/{pid}/fd"))?.flatten() {
            if let Some(inode) = std::fs::read_link(fd.path())
                .ok()
                .and_then(|link| socket_inode(&link.to_string_lossy()))
            {
                found.insert(inode);
            }
        }
        Ok(found)
    }

    /// Inodes of the LISTEN sockets bound to 127.0.0.1:`port` in a
    /// `/proc/net/tcp` table (addresses are little-endian hex).
    pub(super) fn loopback_listen_inodes(table: &str, port: u16) -> Vec<u64> {
        let wanted = format!("0100007F:{port:04X}");
        table
            .lines()
            .skip(1)
            .filter_map(|line| {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if fields.get(1)? == &wanted && fields.get(3)? == &"0A" {
                    fields.get(9)?.parse().ok()
                } else {
                    None
                }
            })
            .collect()
    }

    /// The parent pid in a `/proc/<pid>/stat` line (the name may contain spaces
    /// and parentheses, so look after the last `)`).
    pub(super) fn parent_of(stat: &str) -> Option<u32> {
        let rest = &stat[stat.rfind(')')? + 1..];
        rest.split_whitespace().nth(1)?.parse().ok()
    }

    /// `socket:[1234]` -> 1234.
    pub(super) fn socket_inode(link: &str) -> Option<u64> {
        link.strip_prefix("socket:[")?
            .strip_suffix(']')?
            .parse()
            .ok()
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Ownership;
    use std::os::raw::{c_int, c_void};

    // libc exposes proc_pidinfo and friends but not the socket structs, so the
    // few fields we need are read from the raw `struct socket_fdinfo` by offset
    // (xnu `bsd/sys/proc_info.h`): 24 bytes of `proc_fileinfo`, then
    // `socket_info` whose `soi_kind` is at 232 and whose protocol union starts
    // at 240; `in_sockinfo` has the local port at 4, the vflag at 24 and the
    // IPv4 local address at 60; `tcp_sockinfo` adds the TCP state at 80.
    const PROC_PIDFDSOCKETINFO: c_int = 3;
    const SOCKINFO_TCP: i32 = 2;
    const INI_IPV4: u8 = 1;
    const TSI_S_LISTEN: i32 = 1;
    const KIND: usize = 24 + 232;
    const PROTO: usize = 24 + 240;
    const LOCAL_PORT: usize = PROTO + 4;
    const VFLAG: usize = PROTO + 24;
    const LOCAL_V4: usize = PROTO + 60;
    const TCP_STATE: usize = PROTO + 80;
    const BUFFER_WORDS: usize = 512;

    pub(super) fn ownership(port: u16, root_pid: u32) -> Ownership {
        let mut pending = vec![root_pid as i32];
        let mut seen = Vec::new();
        let mut found = 0;
        while let Some(pid) = pending.pop() {
            if seen.contains(&pid) || seen.len() > 512 {
                continue;
            }
            seen.push(pid);
            pending.extend(children(pid));
            match listening_here(pid, port) {
                Ok(count) => found += count,
                // The client is gone (exited or a zombie): it serves nothing,
                // and a listener on the port is somebody else's.
                Err(Unreadable::Gone) if pid as u32 == root_pid => return Ownership::Foreign,
                // Alive but not readable by us: cannot tell.
                Err(Unreadable::Denied) if pid as u32 == root_pid => return Ownership::Unknown,
                Err(_) => {}
            }
        }
        // A foreign listener cannot share the port with the client's own one
        // (it would have failed to bind), so one listener in the tree is enough.
        if found > 0 {
            Ownership::Owned
        } else {
            Ownership::Foreign
        }
    }

    fn children(pid: i32) -> Vec<i32> {
        let mut buffer = vec![0i32; 1024];
        // SAFETY: the buffer is writable for the byte size passed with it.
        let count = unsafe {
            libc::proc_listchildpids(
                pid,
                buffer.as_mut_ptr().cast::<c_void>(),
                (buffer.len() * std::mem::size_of::<i32>()) as c_int,
            )
        };
        if count <= 0 {
            return Vec::new();
        }
        buffer.truncate((count as usize).min(buffer.len()));
        buffer.retain(|pid| *pid > 0);
        buffer
    }

    /// Why the descriptors of a process could not be read.
    enum Unreadable {
        /// The process does not exist (any more) or has no descriptors left.
        Gone,
        /// It exists but we may not look.
        Denied,
    }

    fn unreadable() -> Unreadable {
        match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EPERM) | Some(libc::EACCES) => Unreadable::Denied,
            _ => Unreadable::Gone,
        }
    }

    /// How many of `pid`'s sockets listen on 127.0.0.1:`port`.
    fn listening_here(pid: i32, port: u16) -> Result<usize, Unreadable> {
        // SAFETY: a null buffer with size 0 only asks for the needed size.
        let size =
            unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
        if size <= 0 {
            return Err(unreadable());
        }
        let entry = std::mem::size_of::<libc::proc_fdinfo>();
        let mut fds: Vec<libc::proc_fdinfo> = Vec::new();
        // SAFETY: proc_fdinfo is plain old data, all-zero is a valid value.
        fds.resize_with(size as usize / entry + 16, || unsafe { std::mem::zeroed() });
        // SAFETY: the buffer is `fds.len() * entry` bytes of writable memory.
        let bytes = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDLISTFDS,
                0,
                fds.as_mut_ptr().cast::<c_void>(),
                (fds.len() * entry) as c_int,
            )
        };
        if bytes <= 0 {
            return Err(unreadable());
        }
        fds.truncate((bytes as usize / entry).min(fds.len()));
        let mut count = 0;
        for fd in fds {
            if fd.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32
                && listens_on(pid, fd.proc_fd, port)
            {
                count += 1;
            }
        }
        Ok(count)
    }

    fn listens_on(pid: i32, fd: i32, port: u16) -> bool {
        let mut buffer = [0u64; BUFFER_WORDS];
        let capacity = std::mem::size_of_val(&buffer);
        // SAFETY: the buffer is `capacity` bytes of writable, aligned memory.
        let got = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd,
                PROC_PIDFDSOCKETINFO,
                buffer.as_mut_ptr().cast::<c_void>(),
                capacity as c_int,
            )
        };
        if (got as usize) < TCP_STATE + 4 {
            return false;
        }
        // SAFETY: `buffer` is `capacity` initialised bytes (u64 words) and
        // outlives the slice.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), capacity) };
        let int = |at: usize| i32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        // The local port is kept in network byte order in the low 16 bits.
        int(KIND) == SOCKINFO_TCP
            && int(TCP_STATE) == TSI_S_LISTEN
            && bytes[VFLAG] & INI_IPV4 != 0
            && (int(LOCAL_PORT) as u16).swap_bytes() == port
            && bytes[LOCAL_V4..LOCAL_V4 + 4] == [127, 0, 0, 1]
    }
}

#[cfg(windows)]
mod imp {
    use super::{tree_from_parents, Ownership};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32First, Process32Next, PROCESSENTRY32, TH32CS_SNAPPROCESS,
    };

    pub(super) fn ownership(port: u16, root_pid: u32) -> Ownership {
        let Some(owners) = listener_pids(port) else {
            return Ownership::Unknown;
        };
        if owners.is_empty() {
            return Ownership::Foreign;
        }
        let Some(parents) = process_parents() else {
            return Ownership::Unknown;
        };
        let tree = tree_from_parents(root_pid, &parents);
        if owners.iter().all(|pid| tree.contains(pid)) {
            Ownership::Owned
        } else {
            Ownership::Foreign
        }
    }

    /// Owning pids of the IPv4 listeners on 127.0.0.1:`port`.
    fn listener_pids(port: u16) -> Option<Vec<u32>> {
        let mut size = 0u32;
        let mut buffer: Vec<u64> = Vec::new();
        for _ in 0..4 {
            // SAFETY: a null buffer asks for the size; otherwise `buffer` is
            // `size` bytes of writable, 8-aligned memory.
            let status = unsafe {
                GetExtendedTcpTable(
                    if size == 0 {
                        std::ptr::null_mut()
                    } else {
                        buffer.as_mut_ptr().cast()
                    },
                    &mut size,
                    0,
                    AF_INET as u32,
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            if status == NO_ERROR {
                let table = buffer.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
                // SAFETY: the call succeeded, so `buffer` holds a valid table
                // of `dwNumEntries` rows that outlives `rows`.
                let count = unsafe { (*table).dwNumEntries } as usize;
                // SAFETY: as above.
                let rows = unsafe {
                    std::slice::from_raw_parts(
                        std::ptr::addr_of!((*table).table).cast::<MIB_TCPROW_OWNER_PID>(),
                        count,
                    )
                };
                let loopback = u32::from_ne_bytes([127, 0, 0, 1]);
                return Some(
                    rows.iter()
                        .filter(|row| {
                            row.dwLocalAddr == loopback
                                && (row.dwLocalPort as u16).swap_bytes() == port
                        })
                        .map(|row| row.dwOwningPid)
                        .collect(),
                );
            }
            // ERROR_INSUFFICIENT_BUFFER: `size` now holds the needed bytes.
            if size == 0 {
                return None;
            }
            buffer = vec![0u64; size as usize / 8 + 8];
            size = (buffer.len() * 8) as u32;
        }
        None
    }

    /// `(pid, parent pid)` of every process.
    fn process_parents() -> Option<Vec<(u32, u32)>> {
        // SAFETY: plain Win32 calls; the handle is checked and closed below,
        // and `entry` is zeroed with its `dwSize` set as the API requires.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        // SAFETY: PROCESSENTRY32 is plain old data, all-zero is valid.
        let mut entry: PROCESSENTRY32 = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32>() as u32;
        let mut parents = Vec::new();
        // SAFETY: `snapshot` is a valid handle and `entry.dwSize` is set.
        let mut more = unsafe { Process32First(snapshot, &mut entry) } != 0;
        while more {
            parents.push((entry.th32ProcessID, entry.th32ParentProcessID));
            // SAFETY: as for Process32First.
            more = unsafe { Process32Next(snapshot, &mut entry) } != 0;
        }
        // SAFETY: `snapshot` is valid and closed exactly once.
        unsafe { CloseHandle(snapshot) };
        Some(parents)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    use super::Ownership;
    pub(super) fn ownership(_port: u16, _root_pid: u32) -> Ownership {
        Ownership::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_listener_of_this_process_is_owned_by_this_process() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let verdict = loopback_listener_ownership(port, std::process::id());
        assert_eq!(verdict, Ownership::Owned);
    }

    #[test]
    fn no_listener_is_not_owned() {
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        assert_ne!(
            loopback_listener_ownership(port, std::process::id()),
            Ownership::Owned
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_listener_outside_the_process_tree_is_foreign() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut other = std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .unwrap();
        let verdict = loopback_listener_ownership(port, other.id());
        let _ = other.kill();
        let _ = other.wait();
        assert_eq!(verdict, Ownership::Foreign);
    }

    #[cfg(unix)]
    #[test]
    fn an_exited_root_never_vouches_for_a_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        assert_eq!(loopback_listener_ownership(port, pid), Ownership::Foreign);
    }

    /// The state ssh is in right after a bind failure: exited, not yet reaped.
    #[cfg(unix)]
    #[test]
    fn a_zombie_root_never_vouches_for_a_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut zombie = std::process::Command::new("true").spawn().unwrap();
        // SAFETY: waitid only writes the zeroed siginfo; WNOWAIT leaves the
        // child unreaped so it stays a zombie.
        let waited = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                zombie.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        assert_eq!(waited, 0);
        let verdict = loopback_listener_ownership(port, zombie.id());
        zombie.wait().unwrap();
        assert_eq!(verdict, Ownership::Foreign);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proc_tables_are_parsed() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0000 100 0 0 10 0\n   1: 0100007F:1F90 0100007F:D0A0 01 00000000:00000000 00:00000000 00000000  1000        0 99 1 0000 100 0 0 10 0\n   2: 0100007F:1F91 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 7 1 0000 100 0 0 10 0\n";
        assert_eq!(imp::loopback_listen_inodes(table, 8080), vec![4242]);
        assert!(imp::loopback_listen_inodes(table, 1).is_empty());
        assert_eq!(imp::parent_of("12 (a (b) c) S 345 1 1 0"), Some(345));
        assert_eq!(imp::socket_inode("socket:[4242]"), Some(4242));
        assert_eq!(imp::socket_inode("pipe:[4242]"), None);
    }
}
