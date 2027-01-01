//! Minimal raw-terminal frontend helpers (Linux/POSIX).

use std::io::{self, Write};

pub struct RawTerminal {
    orig: libc::termios,
}

impl RawTerminal {
    pub fn new() -> io::Result<Self> {
        if unsafe { libc::isatty(libc::STDIN_FILENO) } == 0 {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "stdin is not a TTY; use --headless for non-interactive runs",
            ));
        }
        let mut orig: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut orig) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut raw = orig;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        raw.c_iflag &= !(libc::IXON | libc::ICRNL | libc::BRKINT | libc::INPCK | libc::ISTRIP | libc::INLCR | libc::IGNCR);
        raw.c_oflag &= !(libc::OPOST);
        raw.c_cc[libc::VMIN as usize] = 0;
        raw.c_cc[libc::VTIME as usize] = 0;
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        print!("\x1b[?1049h\x1b[?25l\x1b[2J");
        let _ = io::stdout().flush();
        Ok(Self { orig })
    }

    pub fn read_input(&self, buf: &mut [u8]) -> usize {
        let n = unsafe {
            libc::read(
                libc::STDIN_FILENO,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        };
        if n > 0 { n as usize } else { 0 }
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        print!("\x1b[0m\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.orig);
        }
    }
}
