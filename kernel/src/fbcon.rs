use core::fmt;

use bootloader_api::info::FrameBufferInfo;

use crate::font;

pub fn fb_scroll(buf: &mut [u8], info: &FrameBufferInfo) {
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

pub fn draw_char(buf: &mut [u8], info: &FrameBufferInfo, x: usize, y: usize, ch: u8) {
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

pub static mut FB_BUF: Option<&'static mut [u8]> = None;
pub static mut FB_INFO: Option<FrameBufferInfo> = None;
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

pub struct FbWriter;

impl fmt::Write for FbWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        fb_print(s);
        Ok(())
    }
}
