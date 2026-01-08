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

struct FbWriter;

impl fmt::Write for FbWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        fb_print(s);
        Ok(())
    }
}

pub fn _print(args: fmt::Arguments) {
    use core::fmt::Write;
    let _ = SerialWriter.write_fmt(args);
    let _ = FbWriter.write_fmt(args);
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

static mut FB_BUF: Option<&'static mut [u8]> = None;
static mut FB_INFO: Option<FrameBufferInfo> = None;
static mut COL: usize = 0;
static mut ROW: usize = 0;

fn fb_print(s: &str) {
    unsafe {
        let info = match FB_INFO {
            Some(i) => i,
            None => return,
        };
        let buf = match FB_BUF.as_mut() {
            Some(b) => b,
            None => return,
        };
        for c in s.bytes() {
            if c == b'\n' {
                COL = 0;
                ROW += 1;
                continue;
            }
            draw_char(buf, &info, COL * 8, ROW * 8, c);
            COL += 1;
            if COL >= info.width / 8 {
                COL = 0;
                ROW += 1;
            }
            if ROW > info.height / 8 {
                fb_scroll(buf, &info);
                ROW = info.height / 8;
            }
        }
    }
}

fn fb_scroll(buf: &mut [u8], info: &FrameBufferInfo) {
    let line = info.width * info.bytes_per_pixel * 8;
    // way faster than the loop
    buf.copy_within(line.., 0);
    // clear the last line
    let rows = info.height / 8;
    for y in (rows - 1) * 8..rows * 8 {
        for x in 0..info.width {
            let idx = (y * info.width + x) * info.bytes_per_pixel;
            buf[idx] = 0x00;
            buf[idx + 1] = 0x00;
            buf[idx + 2] = 0x80;
        }
    }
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
    // found this way to get a 'static buffer out of boot info
    let fb = core::mem::replace(
        &mut boot_info.framebuffer,
        bootloader_api::info::Optional::None,
    )
    .into_option();
    if let Some(fb) = fb {
        let info = fb.info();
        kprintln!("framebuffer {}x{}", info.width, info.height);
        kprintln!(
            "DEBUG pixel format {:?} bpp {} stride {}",
            info.pixel_format,
            info.bytes_per_pixel,
            info.stride
        );
        let buf = fb.into_buffer();
        // dark blue background
        let mut i = 0;
        while i < buf.len() {
            buf[i] = 0x00;
            buf[i + 1] = 0x00;
            buf[i + 2] = 0x80;
            i += info.bytes_per_pixel;
        }
        unsafe {
            FB_INFO = Some(info);
            FB_BUF = Some(buf);
        }
        kprintln!("HELLO FROM REDOUBT");
    }
    loop {}
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("PANIC: {}", info);
    loop {}
}
