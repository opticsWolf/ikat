//! Windows console output: UTF-8 text on a code-page terminal.
//!
//! A Rust `stdout` writes UTF-8 *bytes*, and a console decodes them with
//! its own code page — cp1252 for a stock terminal, where every
//! non-ASCII character in an error echo or a TikZ label comes out as
//! mojibake. The Python CLI dodged this by reconfiguring `sys.stdout`
//! to UTF-8; the native binary asks the console directly instead
//! (`WriteConsoleW`), which needs no code-page change and leaves the
//! user's shell as it found it. When stdout is a file or a pipe the
//! bytes are already UTF-8 and `WriteFile` takes them unchanged.
//!
//! Only the win32 API is called here: two handle getters and two
//! writers, declared by hand so the binary needs no extra crate.

#![allow(unsafe_code)]

use std::io::Write;

const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const STD_ERROR_HANDLE: u32 = -12i32 as u32;

#[link(name = "kernel32")]
extern "system" {
    fn GetStdHandle(which: u32) -> *mut core::ffi::c_void;
    fn GetConsoleMode(handle: *mut core::ffi::c_void, mode: *mut u32) -> i32;
    fn WriteConsoleW(
        handle: *mut core::ffi::c_void,
        buffer: *const u16,
        to_write: u32,
        written: *mut u32,
        reserved: *mut core::ffi::c_void,
    ) -> i32;
    fn WriteFile(
        handle: *mut core::ffi::c_void,
        buffer: *const u8,
        to_write: u32,
        written: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
}

/// One standard stream, decoded as UTF-16 by a console and as UTF-8
/// bytes by everything else.
pub struct Console {
    handle: *mut core::ffi::c_void,
    is_console: bool,
}

impl Console {
    /// stdout (`STD_OUTPUT_HANDLE`).
    pub fn stdout() -> Self {
        Self::new(STD_OUTPUT_HANDLE)
    }

    /// stderr (`STD_ERROR_HANDLE`).
    pub fn stderr() -> Self {
        Self::new(STD_ERROR_HANDLE)
    }

    fn new(which: u32) -> Self {
        let handle = unsafe { GetStdHandle(which) };
        let mut mode = 0u32;
        let is_console = !handle.is_null() && unsafe { GetConsoleMode(handle, &mut mode) } != 0;
        Self { handle, is_console }
    }
}

impl Write for Console {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if !self.is_console {
            let mut written = 0u32;
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    buf.as_ptr(),
                    buf.len() as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            return if ok == 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(buf.len())
            };
        }
        // A console wants UTF-16: encode the chunk whole so a
        // multi-byte character never splits across a write.
        let text = String::from_utf8_lossy(buf);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut rest = &wide[..];
        while !rest.is_empty() {
            let mut written = 0u32;
            let ok = unsafe {
                WriteConsoleW(
                    self.handle,
                    rest.as_ptr(),
                    rest.len() as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(std::io::Error::last_os_error());
            }
            if written == 0 {
                break;
            }
            rest = &rest[written as usize..];
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
