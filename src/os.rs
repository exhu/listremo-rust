use std::ffi::{CStr, CString};

pub fn is_pid_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let res = unsafe { libc::kill(pid, 0) };
    if res == 0 {
        return true;
    }
    let err = std::io::Error::last_os_error().raw_os_error();
    err != Some(libc::ESRCH)
}

pub fn get_device_free_space(path: &str) -> Option<u64> {
    let c_path = CString::new(path).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let res = unsafe { libc::statvfs(c_path.as_ptr(), &mut st) };
    if res != 0 {
        return None;
    }
    let block_size = if st.f_frsize != 0 {
        st.f_frsize as u64
    } else {
        st.f_bsize as u64
    };
    Some((st.f_bavail as u64).saturating_mul(block_size))
}

pub fn is_tty(fd: i32) -> bool {
    if fd < 0 {
        return false;
    }
    unsafe { libc::isatty(fd) != 0 }
}

pub fn is_stdout_tty() -> bool {
    is_tty(libc::STDOUT_FILENO)
}

pub fn get_terminal_width(fd: i32) -> u32 {
    if fd < 0 {
        return 80;
    }
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let res = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) };
    if res == 0 && ws.ws_col > 0 {
        ws.ws_col as u32
    } else {
        80
    }
}

pub fn get_local_host_name() -> String {
    let mut buf = [0u8; 256];
    let res = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if res == 0 {
        buf[buf.len() - 1] = 0;
        let cstr = unsafe { CStr::from_ptr(buf.as_ptr() as *const libc::c_char) };
        if let Ok(s) = cstr.to_str() {
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("HOST"))
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "localhost".to_string())
}

pub fn current_unix_time() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn format_local_timestamp(unix_ts: i64, sep: char) -> String {
    let t = unix_ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ptr = unsafe { libc::localtime_r(&t, &mut tm) };
    if ptr.is_null() {
        return String::new();
    }
    format!(
        "{:04}-{:02}-{:02}{}{:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        sep,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

pub fn path_is_executable_on_path(name: &str) -> bool {
    let Some(path_env) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_env) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(name);
        if candidate.is_file() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_helpers_work() {
        assert!(is_pid_alive(std::process::id() as i32));
        assert!(!is_pid_alive(-1));
        assert!(!is_pid_alive(0));
        assert!(!is_pid_alive(99_999_999));

        let free = get_device_free_space("/tmp");
        assert!(free.unwrap_or(0) > 0);
        assert!(get_device_free_space("/nonexistent_path_987654").is_none());

        assert!(!is_tty(-1));
        assert_eq!(get_terminal_width(-1), 80);
        assert!(!get_local_host_name().is_empty());
        assert_eq!(format_local_timestamp(1_700_000_000, 'T').len(), 19);
    }
}
