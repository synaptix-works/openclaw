// Qualification-only scanner child supervision. No verdict interpretation here.
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const OUT_LIMIT: usize = 1024 * 1024;
const ERR_LIMIT: usize = 8 * 1024 * 1024;

fn nonblock(fd: libc::c_int) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn read_once(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<Option<usize>> {
    match reader.read(buf) {
        Ok(n) => Ok(Some(n)),
        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
        Err(e) => Err(e),
    }
}

// Observe without reaping: retain the child's PID until group cleanup, avoiding
// signaling a potentially reused process-group ID after Child::try_wait().
fn exited(pid: libc::pid_t) -> io::Result<bool> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::waitid(libc::P_PID, pid as libc::id_t, &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT)
    };
    if rc != 0 {
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::Interrupted { return Ok(false); }
        return Err(e);
    }
    Ok(unsafe { info.si_pid() } == pid)
}

fn set_limit(resource: libc::c_int, ceiling: libc::rlim_t) -> io::Result<()> {
    let mut old: libc::rlimit = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrlimit(resource, &mut old) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let limit = libc::rlimit {
        rlim_cur: old.rlim_cur.min(ceiling),
        rlim_max: old.rlim_max.min(ceiling),
    };
    if unsafe { libc::setrlimit(resource, &limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn run(cmd: &mut Command, deadline: Duration) -> Result<Vec<u8>, String> {
    // Caller supplies a read-only, bounded regular file for stdin. No writer
    // thread, blocked stdin pipe, or unbounded join can outlive the deadline.
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 { return Err(io::Error::last_os_error()); }
            set_limit(libc::RLIMIT_CPU, 600)?;
            set_limit(libc::RLIMIT_FSIZE, 1 << 30)?;
            set_limit(libc::RLIMIT_NOFILE, 4096)?;
            Ok(())
        });
    }
    let start = Instant::now();
    let mut child = cmd.spawn().map_err(|e| format!("scanner spawn failed: {e}"))?;
    let pid = child.id() as libc::pid_t;
    let result = (|| -> Result<Vec<u8>, String> {
        let mut stdout = child.stdout.take().ok_or("scanner stdout missing")?;
        let mut stderr = child.stderr.take().ok_or("scanner stderr missing")?;
        nonblock(stdout.as_raw_fd()).map_err(|_| "scanner stdout setup failed")?;
        nonblock(stderr.as_raw_fd()).map_err(|_| "scanner stderr setup failed")?;
        let mut out = Vec::new();
        let mut err_count = 0usize;
        let (mut out_eof, mut err_eof) = (false, false);
        let mut buf = [0u8; 65536];
        loop {
            if start.elapsed() >= deadline { return Err("scanner deadline exceeded".into()); }
            let mut progress = false;
            if !out_eof {
                if let Some(n) = read_once(&mut stdout, &mut buf).map_err(|_| "scanner stdout read failed")? {
                    if n == 0 { out_eof = true; }
                    else {
                        if n > OUT_LIMIT - out.len() { return Err("scanner output exceeds bound".into()); }
                        out.extend_from_slice(&buf[..n]);
                        progress = true;
                    }
                }
            }
            if !err_eof {
                if let Some(n) = read_once(&mut stderr, &mut buf).map_err(|_| "scanner stderr read failed")? {
                    if n == 0 { err_eof = true; }
                    else {
                        if n > ERR_LIMIT - err_count { return Err("scanner stderr exceeds bound".into()); }
                        err_count += n;
                        progress = true;
                    }
                }
            }
            if out_eof && err_eof && exited(pid).map_err(|_| "scanner wait observation failed")? {
                return Ok(out);
            }
            if !progress { std::thread::sleep(Duration::from_millis(5)); }
        }
    })();
    // Darwin killpg returns EPERM for a group containing only its zombie
    // leader. Inspect the group while the leader's PID is still reserved.
    // A surviving member invalidates an otherwise successful scan.
    let result = result.and_then(|out| {
        let mut members = [0 as libc::pid_t; 4096];
        let size = std::mem::size_of_val(&members);
        let n = unsafe {
            *libc::__error() = 0;
            // PROC_PGRP_ONLY = 2, Apple sys/proc_info.h.
            libc::proc_listpids(2, pid as u32, members.as_mut_ptr().cast(), size as i32)
        };
        let errno = io::Error::last_os_error().raw_os_error();
        if n < 0 || (n == 0 && errno != Some(0)) || n as usize >= size
            || n as usize % std::mem::size_of::<libc::pid_t>() != 0 {
            return Err("scanner process-group inventory failed".into());
        }
        let count = n as usize / std::mem::size_of::<libc::pid_t>();
        if members[..count].iter().any(|&p| p > 0 && p != pid) {
            return Err("scanner left surviving process-group members".into());
        }
        Ok(out)
    });
    if result.is_err() {
        // Retain leader PID until cleanup; never signal a reaped PID.
        let killed = unsafe { libc::kill(-pid, libc::SIGKILL) };
        if killed != 0 && io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH) {
            let _ = child.kill();
        }
    }
    let status = child.wait().map_err(|_| "scanner reap failed")?;
    let out = result?;
    if !status.success() { return Err("scanner failed".into()); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn probe(script: &str, ms: u64) -> Result<Vec<u8>, String> {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(script).stdin(Stdio::null());
        run(&mut cmd, Duration::from_millis(ms))
    }
    #[test]
    fn exact_bytes() { assert_eq!(probe("printf 'fixture\\n'", 2000).unwrap(), b"fixture\n"); }
    #[test]
    fn nonzero_fails() { assert!(probe("printf fixture; exit 1", 2000).is_err()); }
    #[test]
    fn output_bound() {
        assert!(probe("/usr/bin/head -c 1100000 /dev/zero", 2000).unwrap_err().contains("output exceeds"));
    }
    #[test]
    fn stderr_bound() {
        assert!(probe("/usr/bin/head -c 8500000 /dev/zero >&2", 3000).unwrap_err().contains("stderr exceeds"));
    }
    #[test]
    fn descendant_held_pipe_deadline() {
        let start = Instant::now();
        assert!(probe("/bin/sleep 10 & exit 0", 400).unwrap_err().contains("deadline"));
        assert!(start.elapsed() < Duration::from_secs(3));
    }
    #[test]
    fn silent_descendant_rejected() {
        let err = probe("/bin/sleep 10 >/dev/null 2>&1 & exit 0", 2000).unwrap_err();
        assert!(err.contains("surviving process-group"), "{err}");
    }
    #[test]
    fn live_leader_deadline() {
        let start = Instant::now();
        assert!(probe("/bin/sleep 10", 400).unwrap_err().contains("deadline"));
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}
