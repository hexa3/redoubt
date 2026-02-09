#![no_std]
#![no_main]

mod console;
mod fbcon;
mod font;
mod frame;
mod paging;
mod serial;

use core::panic::PanicInfo;

use bootloader_api::config::{BootloaderConfig, Mapping};
use bootloader_api::{entry_point, BootInfo};

pub static BOOTLOADER_CONFIG: BootloaderConfig = {
    let mut config = BootloaderConfig::new_default();
    config.kernel_stack_size = 256 * 1024;
    config.mappings.physical_memory = Some(Mapping::Dynamic);
    config.mappings.framebuffer = Mapping::Dynamic;
    config
};

entry_point!(kernel_main, config = &BOOTLOADER_CONFIG);

fn kernel_main(boot_info: &'static mut BootInfo) -> ! {
    serial::init();
    kprintln!("[redoubt] kernel v0.1 booting");

    // save the physical memory offset before anything touches memory
    let phys_off = boot_info.physical_memory_offset.into_option().unwrap();
    paging::set_phys_offset(phys_off);
    let l4 = paging::current_pml4();
    for (i, e) in l4.iter().enumerate() {
        if !e.is_unused() {
            kprintln!("l4 entry {}: {:?}", i, e);
        }
    }

    // framebuffer text console, everything after this shows on screen + serial
    let fb = core::mem::replace(
        &mut boot_info.framebuffer,
        bootloader_api::info::Optional::None,
    )
    .into_option();
    if let Some(fb) = fb {
        fbcon::init(fb);
        kprintln!("[redoubt] framebuffer console up");
    } else {
        // serial only boot (no screen), the console macros still work
        serial_write_line("[redoubt] no framebuffer; serial only");
    }

    frame::init(&boot_info.memory_regions);
    kprintln!("[redoubt] frame allocator ready");

    loop {}
}

fn serial_write_line(s: &str) {
    use core::fmt::Write;
    let _ = write!(crate::serial::SERIAL.lock(), "{s}\n");
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprint!("[redoubt][PANIC] {info}\n");
    loop {
        unsafe { core::arch::asm!("hlt") }
    }
}
