//! every kernel line goes to serial and the screen
//!
//! formats twice (once for each output) instead of allocating a buffer.

use core::fmt;

use crate::{fbcon, serial};

/// format once per output. no allocation.
pub fn write_args(args: fmt::Arguments) {
    use fmt::Write;
    let _ = write!(serial::SERIAL.lock(), "{}", args);
    if let Some(mut fb) = fbcon::writer() {
        let _ = write!(fb, "{}", args);
    }
}

/// plain string version for the syscalls
pub fn write_str(s: &str) {
    write_args(format_args!("{s}"));
}

#[macro_export]
macro_rules! kprint {
    ($($arg:tt)*) => {{
        $crate::console::write_args(format_args!($($arg)*));
    }};
}

#[macro_export]
macro_rules! kprintln {
    ($($arg:tt)*) => {{ $crate::kprint!("{}\n", format_args!($($arg)*)); }};
}
