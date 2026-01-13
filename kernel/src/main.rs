#![no_std]
#![no_main]

mod fbcon;
mod font;
mod serial;

use bootloader_api::config::{BootloaderConfig, Mapping};
use bootloader_api::{entry_point, BootInfo};
use core::fmt;
use core::panic::PanicInfo;

pub static BOOTLOADER_CONFIG: BootloaderConfig = {
    let mut config = BootloaderConfig::new_default();
    config.mappings.framebuffer = Mapping::Dynamic;
    config
};

entry_point!(kernel_main, config = &BOOTLOADER_CONFIG);

pub fn _print(args: fmt::Arguments) {
    use core::fmt::Write;
    let _ = serial::SERIAL.lock().write_fmt(args);
    if let Some(mut fb) = fbcon::writer() {
        let _ = fb.write_fmt(args);
    }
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
    serial::init();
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
        fbcon::init(fb);
        kprintln!("HELLO FROM REDOUBT");
    }
    loop {}
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("PANIC: {}", info);
    loop {}
}
