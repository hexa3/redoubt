// disk driver will go here at some point

use x86_64::instructions::interrupts;
use x86_64::instructions::port::Port;

/// reboot with the 8042 keyboard controller reset line. qemu does it
pub fn machine_reboot() -> ! {
    loop {
        interrupts::disable();
        // wait for the input buffer to be empty, then pulse the reset line
        let mut spins = 100_000;
        while spins > 0 && unsafe { Port::<u8>::new(0x64).read() } & 0x02 != 0 {
            spins -= 1;
        }
        unsafe { Port::<u8>::new(0x64).write(0xFE) };
        core::hint::spin_loop();
    }
}
