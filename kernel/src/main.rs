#![no_std]
#![no_main]

mod font;

use bootloader_api::config::{BootloaderConfig, Mapping};
use bootloader_api::info::FrameBufferInfo;
use bootloader_api::{entry_point, BootInfo};
use core::arch::asm;
use core::fmt;
use core::panic::PanicInfo;

pub static BOOTLOADER_CONFIG: BootloaderConfig = {
    let mut config = BootloaderConfig::new_default();
    config.mappings.framebuffer = Mapping::Dynamic;
    config
};

entry_point!(kernel_main, config = &BOOTLOADER_CONFIG);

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

fn draw_char(buf: &mut [u8], info: &FrameBufferInfo, x: usize, y: usize, ch: u8) {
    let g = ch as usize;
    for gy in 0..8 {
        let bits = font::FONT8X8[g * 8 + gy];
        for gx in 0..8 {
            let idx = ((y + gy) * info.width + (x + gx)) * info.bytes_per_pixel;
            let c = if bits & (0x80 >> gx) != 0 { 0xc8 } else { 0x00 };
            buf[idx] = c;
            buf[idx + 1] = c;
            buf[idx + 2] = c;
        }
    }
}

fn kernel_main(boot_info: &'static mut BootInfo) -> ! {
    kprintln!("hello from my os!!");
    for r in boot_info.memory_regions.iter() {
        kprintln!("region {:#x} - {:#x} {:?}", r.start, r.end, r.kind);
    }
    if let Some(fb) = boot_info.framebuffer.as_mut() {
        let info = fb.info();
        kprintln!("framebuffer {}x{}", info.width, info.height);
        // dark blue background
        let buf = fb.buffer_mut();
        let mut i = 0;
        while i < buf.len() {
            buf[i] = 0x00;
            buf[i + 1] = 0x00;
            buf[i + 2] = 0x80;
            i += info.bytes_per_pixel;
        }
        let msg = "HELLO FROM REDOUBT";
        for (i, c) in msg.bytes().enumerate() {
            draw_char(buf, &info, 10 + i * 8, 10, c);
        }
    }
    loop {}
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("PANIC: {}", info);
    loop {}
}
