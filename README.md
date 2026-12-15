# redoubt - a small, paranoid operating system

[![CI](https://github.com/hexa3/redoubt/actions/workflows/ci.yml/badge.svg)](https://github.com/hexa3/redoubt/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
![Rust nightly](https://img.shields.io/badge/rust-nightly-orange.svg)
![x86_64](https://img.shields.io/badge/arch-x86__64-lightgrey.svg)

More of my projects at: [sheheryar.xyz/projects](https://sheheryar.xyz/projects)

<img src="pics/boot.png" width="640">

redoubt booting in QEMU

## What is redoubt?

redoubt is a small operating system I wrote from scratch in Rust. It boots on real x86_64 machines and in QEMU, runs programs in user mode and gives you a little shell. There's no Linux, no libc and no std under it. Everything after the bootloader is my own code.

It's a microkernel, so the kernel only does memory, tasks, interrupts and message passing. The console, the disk, the service manager and the shell are all normal programs that talk to each other through messages.

## Why redoubt?

I've always wanted to know what actually happens between turning a computer on and getting a prompt. I knew Rust and I'd done some low-level stuff before, but I had never written an OS, so on January 4, 2026 I started one.

I also wanted it to be a bit paranoid. Most hobby OSes trust whatever is on the disk. redoubt doesn't: every program is signed, the disk is encrypted, updates are signed and go into a second slot so a bad one can't brick it, and there's an audit log you can't quietly edit. That's where the name comes from, a redoubt is a small fort.

<img src="pics/help.png" width="640">

The shell after it boots

## Features

- Boots with the `bootloader` crate (BIOS or UEFI), everything after that is mine
- Kernel:
  - 4-level paging with one page table per program
  - A frame allocator that actually frees things
  - Local APIC timer at 100 Hz (falls back to the old PIC and PIT)
  - Round robin scheduler
  - Syscalls through `int 0x80`, every user pointer gets checked
  - Synchronous IPC, 40 bytes per message
  - Capabilities: a program only gets what its parent hands down
- Drivers for the PS/2 keyboard, ATA disks, PCI and NVMe
- SHA-256, SHA-512, HMAC, Ed25519 and ChaCha20, all written by hand (I know, never roll your own crypto. This is for learning!)
- Signed programs that get checked before anything runs
- An encrypted disk with two system slots (A and B) and a hash chained audit log
- Signed updates and signed apps
- A supervisor that restarts crashed services

Ed25519 took me the longest by far. The field math is done in 5 limbs of 51 bits, and for about a week some public keys came out wrong while others were fine, because one carry pass wasn't always enough.

## Programs

If a program crashes, only that program dies. `exec fault-test` runs a broken instruction on purpose. The kernel kills it and everything else keeps going.

<img src="pics/programs.png" width="640">

fault-test crashing while heart keeps beating

## Services

supd reads a signed list of services from the disk, starts them and restarts them when they die. It waits a bit longer after every crash, and after 5 crashes in a row it gives up and marks the service FAILED instead of looping forever.

<img src="pics/services.png" width="640">

## The disk

storaged owns the disk. There's a superblock, two system slots, a config sector, the audit log, a staging area for updates and some app slots. The slots are encrypted with ChaCha20, and everything is checked with HMAC and Ed25519 before it gets used. If slot A is broken, it boots from B.

<img src="pics/storage.png" width="640">

## Updates

You make an update on your computer with the host tool, it gets signed and put in the staging area of the disk image. Then you type `update` in the shell. storaged starts a little helper (updated) that checks it and copies it into the other slot. The switch only happens after everything checks out, so if the power dies halfway you still have the old slot.

<img src="pics/update1.png" width="400"> <img src="pics/update2.png" width="400">

Before and after `reboot`: slot A generation 1, then slot B generation 2

And if someone messes with it:

<img src="pics/tamper.png" width="640">

`--corrupt` flips one bit in the package after it's signed. storaged says no and stays on slot A.

## Apps

Apps work the same way but they're separate from the system. Sign an ELF with `apppack`, then `app install` and `app run`. initfs checks the app's signature itself instead of just trusting storaged.

<img src="pics/apps.png" width="640">

## Usage

You need Rust nightly (`rust-toolchain.toml` picks it for you) and QEMU.

```sh
# make your own signing key (it never gets committed)
cargo run --release -p redoubt-tools -- keygen --out keys/dev/redoubt

# build the os, this makes redoubt-bios.img
cargo run --release -p redoubt-build

# make an encrypted disk for it
cargo run --release -p redoubt-tools -- mkvol --image store.img --key keys/dev/redoubt

# boot!
qemu-system-x86_64 -drive format=raw,file=redoubt-bios.img \
  -drive format=raw,file=store.img,if=none,id=d1 -device ide-hd,drive=d1,bus=ide.1 \
  -serial stdio
```

Click into the window and type `help`. Everything also goes to the terminal over serial.

To try an update or an app, stage it into `store.img` before booting. The update payload is a little text file describing the system:

```
# redoubt system definition v1
device-id=redoubt-dev-01
min-generation=2
service heart autostart restart
```

The app can be any program built for redoubt, like the hello one. Its exact folder under `target/` depends on your cargo version, so let `find` grab it:

```sh
HELLO=$(find target -path '*artifact/bin/redoubt_hello' -type f | head -n 1)
cargo run --release -p redoubt-tools -- updpack --image store.img --payload system.txt --gen 2 --key keys/dev/redoubt
cargo run --release -p redoubt-tools -- apppack --image store.img --elf "$HELLO" --name greet --version 1 --key keys/dev/redoubt
cargo run --release -p redoubt-tools -- inspect --image store.img
```

Add `--corrupt` to either one to watch it get rejected.

The build also makes `redoubt-uefi.img` for real hardware. Write it to a USB stick, turn off Secure Boot (the loader isn't signed) and boot from it. For the encrypted disk, make a GPT partition on the NVMe drive with redoubt's partition type and write `store.img` into it:

```sh
sgdisk --typecode=N:716A6070-5B34-4F11-AD6C-F8A6082BEED0 /dev/nvme0n1   # N = your partition number
```

redoubt only touches a partition with exactly that type, and refuses if there's more than one. With no partition it still boots, just without storage.

NOTE: `mkvol` won't format an image that's already formatted, so delete `store.img` first if you want a fresh disk. Your staged updates and apps go with it.

The build bakes the public key from `keys/dev/redoubt.pub` into the programs that check signatures, so run `keygen` before the first build. To use a key that lives somewhere else, set `REDOUBT_SIGNING_PREFIX=/path/to/key` (without the `.pub`) when you build.

## Tests

The crypto is checked against the official test vectors (FIPS 180-2 for SHA, RFC 4231 for HMAC, RFC 8032 for Ed25519, RFC 8439 for ChaCha20), plus tamper checks and regression tests for two of the bugs below:

```sh
cargo test -p redoubt-crypto
```

Every push also builds the tools, the BIOS and UEFI images, and a signed volume with an update and an app staged on it, so the steps above keep working.

## Repository layout

| Folder | What's in it |
| --- | --- |
| `kernel/` | the microkernel: paging, scheduler, syscalls, IPC, capabilities, drivers |
| `userlib/` | the tiny runtime every user program links against |
| `servers/` | the user mode programs: `initfs`, `console`, `shell`, `storaged`, `supd`, `updated`, `heart`, `hello`, `fault-test` |
| `crypto/` | SHA-256, SHA-512, HMAC, Ed25519, ChaCha20 and the disk layout, shared by the OS and the host tool |
| `tools/redoubt-tools/` | the host tool: `keygen`, `mkvol`, `updpack`, `apppack`, `inspect` |
| `src/`, `build.rs` | glues the kernel and servers into `redoubt-bios.img` and `redoubt-uefi.img` |
| `vendor/bootloader/` | a patched copy of the `bootloader` crate, see `VENDORED.txt` |
| `pics/` | the screenshots in this README |

## Favourite bugs

- ChaCha20 never moved its block counter, so the whole disk was "encrypted" with the same 64 bytes of keystream over and over. The output looked random enough that I didn't question it at first. Once I found it, every disk image I had was useless.
- My SHA-256 put the message length in bytes instead of bits. The output still looked like a perfectly good hash, so I didn't notice until I checked it against a known value a few days later.
- I wiped my own disk image more than once by running the format command on it again, and later overwrote my signing key the same way. Both tools refuse now.
- A service kept crashing the moment it started. Programs get sent over in small chunks, and one side thought the chunks were 40 bytes while the other sent 38, so the program arrived as garbage.

The first time I booted it on my laptop the text was slanted, because the rows on that screen have padding at the end and I was using the width to find the next row. So I switched to the stride. But the stride is in pixels, not bytes, and I used it as bytes, so after that every screen (QEMU too) looked like this:

<img src="pics/garbled.png" width="820">

Every row got drawn over the one before it. It took me a day of staring before I multiplied by the 3 bytes per pixel.

## Known limitations

redoubt is a learning project, so to be upfront about where it cuts corners:

- On the dev setup the disk key sits in the superblock in plain text. A real version would keep it in a TPM.
- The UEFI loader isn't signed, so Secure Boot has to be off.
- The crypto is hand written and hasn't been audited. It passes the RFC test vectors, but please don't protect anything real with it.

## What's next

- More than one CPU
- A real filesystem for apps instead of fixed slots

## Acknowledgments

The [OSDev wiki](https://wiki.osdev.org/), which I had open basically every day. Huge props to the rust-osdev people for the `bootloader`, `x86_64` and `pic8259` crates, and to the RFC authors for writing specs a beginner can actually follow.

## Contact

If there are any questions, mail me at hello _at_ sheheryar.xyz :)

redoubt is licensed under [Apache-2.0](LICENSE).
