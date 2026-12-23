//! The other side of the terminal: a pseudo-terminal with a program on it.

use std::ffi::{CStr, CString, OsString};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Rows, columns and the size of a cell in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    pub cell: (u32, u32),
}

impl Size {
    fn raw(self) -> libc::winsize {
        let px = |n: u16, cell: u32| u16::try_from(u32::from(n) * cell).unwrap_or(u16::MAX);
        libc::winsize { ws_row: self.rows, ws_col: self.cols, ws_xpixel: px(self.cols, self.cell.0), ws_ypixel: px(self.rows, self.cell.1) }
    }
}

#[derive(Debug)]
pub struct Pty {
    fd: OwnedFd,
    /// the program we started; it leads its own session
    pub pid: i32,
}

/// The shell of the user, from `$SHELL` or the account.
pub fn shell() -> String {
    let account = || unsafe {
        let pw = libc::getpwuid(libc::getuid());
        (!pw.is_null()).then(|| CStr::from_ptr((*pw).pw_shell).to_string_lossy().into_owned())
    };
    let runs = |s: &String| CString::new(s.as_str()).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0);
    std::env::var("SHELL").ok().filter(runs).or_else(|| account().filter(runs)).unwrap_or_else(|| "/bin/sh".into())
}

fn check(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

impl Pty {
    /// Starts `argv` in `cwd` (or the home folder when that is gone).
    pub fn spawn(argv: &[OsString], cwd: Option<PathBuf>, size: Size) -> io::Result<Pty> {
        let (program, args) = argv.split_first().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let (mut master, mut slave) = (0, 0);
        let winsize = size.raw();
        check(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &winsize) })?;
        let (fd, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        unsafe {
            for f in [&fd, &slave] {
                check(libc::fcntl(f.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC))?;
            }
            check(libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK))?;
            // erasing takes a whole character, not a byte of it
            let mut t: libc::termios = std::mem::zeroed();
            check(libc::tcgetattr(slave.as_raw_fd(), &mut t))?;
            t.c_iflag |= libc::IUTF8;
            check(libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &t))?;
        }
        let mut c = Command::new(program);
        c.args(args).stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave));
        let home = std::env::home_dir();
        if let Some(dir) = cwd.filter(|d| d.is_dir()).or(home) {
            c.env("PWD", &dir).current_dir(dir);
        }
        // Ours is libghostty's, and every machine knows this name. A sudo or
        // ssh to a computer without "xterm-ghostty" would be a mess.
        c.env("TERM", "xterm-256color").env("COLORTERM", "truecolor");
        c.env("TERM_PROGRAM", "splash-terminal").env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        // what other terminals or our launcher left
        for gone in ["VTE_VERSION", "WINDOWID", "COLUMNS", "LINES", "DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN", "GIO_LAUNCHED_DESKTOP_FILE", "GIO_LAUNCHED_DESKTOP_FILE_PID", "SHLVL"] {
            c.env_remove(gone);
        }
        unsafe {
            c.pre_exec(|| {
                check(libc::setsid())?;
                check(libc::ioctl(0, libc::TIOCSCTTY, 0))?;
                Ok(())
            });
        }
        // not waited for here: the GUI's main loop does that
        let child = c.spawn()?;
        Ok(Pty { fd, pid: child.id().cast_signed() })
    }

    pub fn raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    pub fn resize(&self, size: Size) {
        unsafe { libc::ioctl(self.raw_fd(), libc::TIOCSWINSZ, &size.raw()) };
    }

    /// `Ok(0)`: nothing more to read now. An error: the other side is gone.
    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        match unsafe { libc::read(self.raw_fd(), buf.as_mut_ptr().cast(), buf.len()) } {
            0 => Err(io::ErrorKind::UnexpectedEof.into()),
            n if n > 0 => Ok(n.cast_unsigned()),
            _ => later(),
        }
    }

    /// Whether there is something to read within so many milliseconds.
    pub fn wait(&self, ms: i32) -> bool {
        let mut fd = libc::pollfd { fd: self.raw_fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut fd, 1, ms) > 0 }
    }

    /// How much of `data` was taken; 0 when it is full.
    pub fn write(&self, data: &[u8]) -> io::Result<usize> {
        match unsafe { libc::write(self.raw_fd(), data.as_ptr().cast(), data.len()) } {
            n if n >= 0 => Ok(n.cast_unsigned()),
            _ => later(),
        }
    }

    /// The process group that has the terminal: the shell, or what it runs.
    fn foreground(&self) -> Option<i32> {
        let pid = unsafe { libc::tcgetpgrp(self.raw_fd()) };
        (pid > 0).then_some(pid)
    }

    /// The command that runs in the shell, or none when it is at its prompt.
    pub fn running(&self) -> Option<Running> {
        let pid = self.foreground().filter(|p| *p != self.pid)?;
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let argv: Vec<String> = line.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
        (!argv.is_empty()).then(|| Running { pid, root: is_root(pid), argv })
    }

    /// Whether the program we started is root's: `sudo -i` as custom command.
    pub fn root(&self) -> bool {
        self.foreground().is_some_and(is_root)
    }

    /// Where the running program is, for a new tab.
    pub fn cwd(&self) -> Option<PathBuf> {
        [self.foreground(), Some(self.pid)].into_iter().flatten().find_map(|p| std::fs::read_link(format!("/proc/{p}/cwd")).ok()).filter(|d| d.is_dir())
    }

    /// The window is gone: everything in the session hears about it.
    pub fn hang_up(&self) {
        for pid in [self.foreground(), Some(self.pid)].into_iter().flatten() {
            unsafe { libc::killpg(pid, libc::SIGHUP) };
        }
    }
}

fn later() -> io::Result<usize> {
    let e = io::Error::last_os_error();
    if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) { Ok(0) } else { Err(e) }
}

fn is_root(pid: i32) -> bool {
    std::os::unix::fs::MetadataExt::uid(&match std::fs::metadata(format!("/proc/{pid}")) {
        Ok(m) => m,
        Err(_) => return false,
    }) == 0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub pid: i32,
    pub root: bool,
    pub argv: Vec<String>,
}

impl Running {
    /// The program's name, without its folder.
    pub fn name(&self) -> &str {
        self.argv[0].rsplit('/').next().unwrap_or_default()
    }

    /// On another computer.
    pub fn remote(&self) -> bool {
        matches!(self.name(), "ssh" | "mosh" | "mosh-client" | "telnet" | "slogin")
    }

    pub fn line(&self) -> String {
        self.argv.join(" ")
    }
}

/// `ls -l "my file"` as arguments.
pub fn split(command: &str) -> Option<Vec<OsString>> {
    glib::shell_parse_argv(command).ok().filter(|a| !a.is_empty())
}

/// A name for use in a shell, as when files are dropped on the window.
pub fn quote(path: &std::path::Path) -> String {
    glib::shell_quote(path).into_string().unwrap_or_else(|raw| String::from_utf8_lossy(&raw.into_vec()).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const SIZE: Size = Size { cols: 91, rows: 17, cell: (9, 18) };

    fn sh(script: &str, cwd: Option<PathBuf>) -> Pty {
        Pty::spawn(&["/bin/sh".into(), "-c".into(), script.into()], cwd, SIZE).unwrap()
    }

    fn until(pty: &Pty, wanted: &str) -> String {
        let (mut all, end) = (Vec::new(), Instant::now() + Duration::from_secs(10));
        let mut buf = [0; 4096];
        while Instant::now() < end {
            match pty.read(&mut buf) {
                Ok(0) => std::thread::sleep(Duration::from_millis(2)),
                Ok(n) => all.extend_from_slice(&buf[..n]),
                Err(_) => break,
            }
            if !wanted.is_empty() && String::from_utf8_lossy(&all).contains(wanted) {
                break;
            }
        }
        unsafe { libc::waitpid(pty.pid, std::ptr::null_mut(), libc::WNOHANG) };
        String::from_utf8_lossy(&all).into_owned()
    }

    #[test]
    fn a_program_sees_the_terminal() {
        let pty = sh("stty size; pwd; echo $TERM $COLORTERM ${VTE_VERSION-none}; tty >/dev/null && echo tty", Some("/usr".into()));
        assert_eq!(until(&pty, ""), "17 91\r\n/usr\r\nxterm-256color truecolor none\r\ntty\r\n");
        // a folder that is gone
        let pty = sh("echo in $PWD", Some("/no/such".into()));
        assert_eq!(until(&pty, ""), format!("in {}\r\n", std::env::home_dir().unwrap().display()));
        assert!(Pty::spawn(&[], None, SIZE).is_err());
        assert_eq!(Pty::spawn(&["/no/such".into()], None, SIZE).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn what_runs_and_the_new_size() {
        let pty = sh("set -m; cd /usr/lib; echo ready; sleep 30; stty size; read x; echo got $x", None);
        until(&pty, "ready");
        let end = Instant::now() + Duration::from_secs(5);
        while pty.running().is_none_or(|r| r.name() != "sleep") {
            assert!(Instant::now() < end, "{:?}", pty.running());
            std::thread::sleep(Duration::from_millis(5));
        }
        let r = pty.running().unwrap();
        assert_eq!((r.line().as_str(), r.remote()), ("sleep 30", false));
        assert_eq!(r.root, unsafe { libc::getuid() } == 0);
        assert_eq!(pty.cwd().unwrap(), std::fs::canonicalize("/usr/lib").unwrap());
        pty.resize(Size { cols: 50, rows: 10, ..SIZE });
        unsafe { libc::killpg(r.pid, libc::SIGTERM) };
        until(&pty, "10 50");
        assert_eq!(pty.running(), None);
        pty.write(b"h\xc3\xa9\n").unwrap();
        assert!(until(&pty, "got").contains("hé"));
    }

    #[test]
    fn hanging_up_ends_it() {
        let pty = sh("echo ready; sleep 30", None);
        until(&pty, "ready");
        pty.hang_up();
        let mut status = 0;
        assert_eq!(unsafe { libc::waitpid(pty.pid, &mut status, 0) }, pty.pid);
        assert_eq!(libc::WTERMSIG(status), libc::SIGHUP);
    }

    #[test]
    fn words() {
        assert_eq!(split("ls -l 'my file'").unwrap(), ["ls", "-l", "my file"]);
        assert!(split("'").is_none() && split("  ").is_none());
        assert_eq!(quote("/a/it's".as_ref()), r"'/a/it'\''s'");
        assert!(shell().starts_with('/'));
        let ssh = Running { pid: 1, root: false, argv: vec!["/usr/bin/ssh".into(), "host".into()] };
        assert!(ssh.remote());
    }
}
