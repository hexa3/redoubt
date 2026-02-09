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
    let cr3 = x86_64::registers::control::Cr3::read().0.start_address();
    let test = x86_64::VirtAddr::new(kernel_main as usize as u64);
    kprintln!("kernel_main {:?} -> {:?}", test, paging::translate(cr3, test));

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

    // test mapping
    let f = frame::alloc_frames(1).unwrap();
    let va = x86_64::VirtAddr::new(0x5000_0000_0000);
    paging::map_page(
        va,
        f,
        x86_64::structures::paging::PageTableFlags::PRESENT
            | x86_64::structures::paging::PageTableFlags::WRITABLE,
    );
    unsafe { *(va.as_mut_ptr::<u64>()) = 0xdead_beef };
    kprintln!("mapped and wrote {:#x}", unsafe { *(va.as_ptr::<u64>()) });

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
