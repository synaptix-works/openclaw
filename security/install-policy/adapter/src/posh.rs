// Minimal POSIX dirfd machinery for no-follow traversal, identity pinning and copying.
#![allow(non_snake_case)]
use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub struct Fd(pub libc::c_int);
impl Drop for Fd {
    fn drop(&mut self) {
        unsafe { libc::close(self.0) };
    }
}
impl Fd {
    pub fn raw(&self) -> libc::c_int {
        self.0
    }
}

pub fn cname(name: &str) -> Result<CString, String> {
    CString::new(name.as_bytes()).map_err(|_| "invalid path component".to_string())
}

pub fn openat_dir(dirfd: libc::c_int, name: &str) -> Result<Fd, String> {
    let c = cname(name)?;
    let fd = unsafe { libc::openat(dirfd, c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW) };
    if fd < 0 {
        return Err(format!("openat dir failed: {}", std::io::Error::last_os_error()));
    }
    Ok(Fd(fd))
}

pub fn openat_file(dirfd: libc::c_int, name: &str) -> Result<Fd, String> {
    let c = cname(name)?;
    let fd = unsafe { libc::openat(dirfd, c.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK) };
    if fd < 0 {
        return Err(format!("openat file failed: {}", std::io::Error::last_os_error()));
    }
    Ok(Fd(fd))
}

pub fn open_root() -> Result<Fd, String> {
    let fd = unsafe { libc::open(c"/".as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY) };
    if fd < 0 {
        return Err("open root failed".to_string());
    }
    Ok(Fd(fd))
}

pub fn fstat(fd: &Fd) -> Result<libc::stat, String> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd.0, &mut st) } != 0 {
        return Err("fstat failed".to_string());
    }
    Ok(st)
}

pub fn fstatat_nofollow(dirfd: libc::c_int, name: &str) -> Result<libc::stat, String> {
    let c = cname(name)?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatat(dirfd, c.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(format!("fstatat failed for entry: {}", std::io::Error::last_os_error()));
    }
    Ok(st)
}

pub fn readlinkat(dirfd: libc::c_int, name: &str) -> Result<String, String> {
    let c = cname(name)?;
    let mut buf = vec![0u8; 4096];
    let n = unsafe { libc::readlinkat(dirfd, c.as_ptr(), buf.as_mut_ptr() as *mut libc::c_char, buf.len() - 1) };
    if n < 0 {
        return Err("readlinkat failed".to_string());
    }
    Ok(String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

pub fn listdir(fd: &Fd) -> Result<Vec<String>, String> {
    let dup = unsafe { libc::dup(fd.0) };
    if dup < 0 {
        return Err("dup failed".to_string());
    }
    let dir = unsafe { libc::fdopendir(dup) };
    if dir.is_null() {
        unsafe { libc::close(dup) };
        return Err("fdopendir failed".to_string());
    }
    let mut names = Vec::new();
    loop {
        let ent = unsafe { libc::readdir(dir) };
        if ent.is_null() {
            break;
        }
        let name = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if name != "." && name != ".." {
            names.push(name);
        }
    }
    unsafe { libc::closedir(dir) };
    names.sort();
    Ok(names)
}

pub fn read_fd_bounded(fd: &Fd, limit: u64, chunk: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; chunk.max(1)];
    loop {
        let n = unsafe { libc::read(fd.0, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("read failed: {}", e));
        }
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n as usize]);
        if out.len() as u64 > limit {
            return Err("file exceeds read bound".to_string());
        }
    }
    Ok(out)
}

pub fn ident(st: &libc::stat) -> (u64, u64, u32, u32, u64, i64, i64, u64) {
    (
        st.st_dev as u64,
        st.st_ino as u64,
        st.st_mode as u32,
        st.st_uid,
        st.st_size as u64,
        st.st_mtime as i64 * 1_000_000_000 + st.st_mtime_nsec as i64,
        st.st_ctime as i64 * 1_000_000_000 + st.st_ctime_nsec as i64,
        st.st_nlink as u64,
    )
}

pub fn canonical(p: &str) -> Result<std::path::PathBuf, String> {
    let path = Path::new(p);
    if !path.is_absolute() {
        return Err("noncanonical source".to_string());
    }
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("noncanonical source".to_string());
    }
    let real = realpath_loose(path);
    let real_bytes = real.as_os_str().as_bytes();
    if real_bytes != path.as_os_str().as_bytes() {
        return Err("noncanonical source".to_string());
    }
    Ok(real)
}

pub fn has_mode_bits(st: &libc::stat, bits: u32) -> bool {
    (st.st_mode as u32) & bits != 0
}

pub fn read_file_bounded_path(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let c = CString::new(path.as_os_str().as_bytes()).map_err(|_| "invalid path".to_string())?;
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW) };
    if fd < 0 {
        return Err("open for read failed".to_string());
    }
    let f = Fd(fd);
    read_fd_bounded(&f, limit, 1024 * 1024)
}

// Python os.path.realpath semantics: resolve symlinks as far as possible,
// textually normalizing . and .. in unresolved remainders. Never fails for
// nonexistent paths; this is what the reference spec's canonical() relied on.
pub fn realpath_loose(start: &Path) -> PathBuf {
    use std::path::Component;
    let mut result = PathBuf::from("/");
    // components of the path still to process, rightmost last (pop from end)
    let initial: Vec<String> = start
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            Component::ParentDir => Some("..".to_string()),
            Component::CurDir => None,
            _ => None,
        })
        .collect();
    let mut pending: Vec<String> = initial.into_iter().rev().collect();
    let mut hops = 0;
    while let Some(comp) = pending.pop() {
        hops += 1;
        if hops > 255 {
            break;
        }
        if comp == "." {
            continue;
        }
        if comp == ".." {
            result.pop();
            continue;
        }
        let candidate = result.join(&comp);
        let islink = std::fs::symlink_metadata(&candidate)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if islink {
            if let Ok(target) = std::fs::read_link(&candidate) {
                let tcomps: Vec<String> = target
                    .components()
                    .filter_map(|c| match c {
                        Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
                        Component::ParentDir => Some("..".to_string()),
                        Component::CurDir => Some(".".to_string()),
                        _ => None,
                    })
                    .collect();
                if target.is_absolute() {
                    result = PathBuf::from("/");
                }
                for tc in tcomps.into_iter().rev() {
                    pending.push(tc);
                }
                continue;
            }
        }
        result = candidate;
    }
    result
}
