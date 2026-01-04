#![no_std]
#![no_main]

use bootloader_api::{entry_point, BootInfo};
use core::arch::asm;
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

fn kernel_main(_boot_info: &'static mut BootInfo) -> ! {
    serial_print("hello from my os!!\n");
    serial_print("it works\n");
    loop {}
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}
