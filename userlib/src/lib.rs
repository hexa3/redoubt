//! runtime for user programs

#![no_std]

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

extern "Rust" {
    fn main() -> !;
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    unsafe { main() }
}
