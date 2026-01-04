#![no_std]
#![no_main]

use bootloader_api::{entry_point, BootInfo};
use core::arch::asm;
use core::fmt;
use core::panic::PanicInfo;

entry_point!(kernel_main);

fn outb(port: u16, val: u8) {
    unsafe { asm!("out dx, al", in("dx") port, in("al") val) }
}

fn inb(port: u16) -> u8 {
    let v: u8;
    unsafe { asm!("in al, dx", out("al") v, in("dx") port) };
    v
}

fn serial_putc(c: u8) {
    // wait for the transmit thing to be empty
    while (inb(0x3f8 + 5) & 0x20) == 0 {}
    outb(0x3f8, c);
}

fn serial_print(s: &str) {
    for c in s.bytes() {
        serial_putc(c);
    }
}

struct SerialWriter;

impl fmt::Write for SerialWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        serial_print(s);
        Ok(())
    }
}

pub fn _print(args: fmt::Arguments) {
    use core::fmt::Write;
    let _ = SerialWriter.write_fmt(args);
}

#[macro_export]
macro_rules! kprint {
    ($($arg:tt)*) => {{
        $crate::_print(format_args!($($arg)*));
    }};
}

#[macro_export]
macro_rules! kprintln {
    ($($arg:tt)*) => {{ $crate::kprint!("{}\n", format_args!($($arg)*)); }};
}

fn kernel_main(boot_info: &'static mut BootInfo) -> ! {
    kprintln!("hello from my os!!");
    for r in boot_info.memory_regions.iter() {
        kprintln!("region {:#x} - {:#x} {:?}", r.start, r.end, r.kind);
    }
    loop {}
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("PANIC: {}", info);
    loop {}
}
