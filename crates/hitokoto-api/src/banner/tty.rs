//! Bounded Unix TTY exchange using a private nonblocking file description.
use std::io::{self, IsTerminal as _};
use std::time::{Duration, Instant};

use rustix::event::{self, PollFd, PollFlags};
use rustix::fd::OwnedFd;
use rustix::fs::{self, Mode, OFlags};
use rustix::io as sys;
use rustix::process;
use rustix::termios::{self, LocalModes, OptionalActions, SpecialCodeIndex, Termios};

struct Restore {
    tty: OwnedFd,
    saved: Termios,
}

impl Drop for Restore {
    fn drop(&mut self) {
        while let Err(sys::Errno::INTR) =
            termios::tcsetattr(&self.tty, OptionalActions::Now, &self.saved)
        {}
    }
}

pub(super) fn exchange(request: &[u8]) -> Option<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_millis(30);
    let stdin = io::stdin();
    let stderr = io::stderr();
    if !stdin.is_terminal() || !stderr.is_terminal() {
        return None;
    }
    let path = termios::ttyname(&stderr, Vec::new()).ok()?;
    if path != termios::ttyname(&stdin, Vec::new()).ok()? {
        return None;
    }
    // Only this startup path ever reads the service's stdin. Reopen the
    // same device so O_NONBLOCK never changes the parent's descriptors.
    let tty = fs::open(
        path.as_c_str(),
        OFlags::RDWR | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
        Mode::empty(),
    )
    .ok()?;
    if fs::fstat(&tty).ok()?.st_rdev != fs::fstat(&stderr).ok()?.st_rdev
        || termios::tcgetpgrp(&tty).ok()? != process::getpgrp()
        || sys::ioctl_fionread(&tty).ok()? != 0
    {
        return None;
    }
    let saved = termios::tcgetattr(&tty).ok()?;
    if !saved
        .local_modes
        .contains(LocalModes::ICANON | LocalModes::ISIG)
    {
        return None;
    }
    let mut mode = saved.clone();
    mode.local_modes
        .remove(LocalModes::ICANON | LocalModes::ECHO | LocalModes::ECHONL);
    mode.special_codes[SpecialCodeIndex::VMIN] = 0;
    mode.special_codes[SpecialCodeIndex::VTIME] = 0;
    let guard = Restore { tty, saved };
    let tty = &guard.tty;
    termios::tcsetattr(tty, OptionalActions::Now, &mode).ok()?;
    // Canonical input may have hidden an unfinished line. Never flush it.
    if sys::ioctl_fionread(tty).ok()? != 0
        || Instant::now() >= deadline
        || sys::write(tty, request).ok()? != request.len()
    {
        return None;
    }
    let mut bytes = vec![0; super::probe::LIMIT];
    let mut end = 0;
    while end < bytes.len() {
        let left = deadline
            .checked_duration_since(Instant::now())?
            .try_into()
            .ok()?;
        let mut fds = [PollFd::new(tty, PollFlags::IN)];
        if event::poll(&mut fds, Some(&left)).ok()? == 0 {
            return None;
        }
        let n = sys::read(tty, &mut bytes[end..]).ok()?;
        if n == 0 || Instant::now() > deadline {
            return None;
        }
        end += n;
        if bytes[end - 1] == b'c' && bytes[..end].windows(3).any(|s| s == b"\x1b[?") {
            bytes.truncate(end);
            return Some(bytes);
        }
    }
    None
}
