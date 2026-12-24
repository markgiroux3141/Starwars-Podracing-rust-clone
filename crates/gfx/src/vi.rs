//! The screen: which piece of RDRAM the video interface shows, and how.

use crate::ram::Ram;

pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// 3 bytes a pixel.
    pub rgb: Vec<u8>,
}

/// The picture the registers (`VI_CONTROL` first) say; None: black, nothing is shown.
pub fn picture(words: &[u32], vi: &[u32; 14]) -> Option<Picture> {
    let ram = Ram::new(words);
    let (control, mut origin, mut stride) = (vi[0], vi[1] & 0xFF_FFFF, vi[2] & 0xFFF);
    let span = |v: u32| (v & 0x3FF).saturating_sub(v >> 16 & 0x3FF);
    // Its 640 columns and 480 half lines take steps of 1024ths of a pixel.
    let (across, down) = (vi[12] & 0xFFF, vi[13] & 0xFFF);
    let (width, mut height) = ((span(vi[9]) * across >> 10) as usize, (span(vi[10]) / 2 * down >> 10) as usize);
    // (Bit 6: every other line of one picture, the rest in the next. Both are in RDRAM: all lines are given at once. The
    // half that starts a line lower on the screen also starts a line further on in RDRAM.)
    if control & 0x40 != 0 && stride as usize >= 2 * width {
        (stride, height) = (stride / 2, 2 * height);
        origin -= (((vi[10] >> 16 & 0x3FF).saturating_sub(0x23)) / 2 * stride) << (control & 3) >> 1;
    }
    if control & 3 < 2 || origin == 0 || width == 0 || height == 0 || width > 1024 || height > 1024 {
        return None;
    }
    // (Bit 3: colours are lifted, by their square roots.)
    let lift = |v: u32| if control & 8 != 0 { (((v * 255) as f32).sqrt() + 0.5) as u8 } else { v as u8 };
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height as u32 {
        for x in 0..width as u32 {
            let k = y * stride + x;
            let c = if control & 3 == 3 {
                let v = ram.u32(origin + 4 * k);
                [v >> 24, v >> 16 & 0xFF, v >> 8 & 0xFF]
            } else {
                let v = u32::from(ram.u16(origin + 2 * k));
                [11, 6, 1].map(|s| (v >> s & 31) << 3 | (v >> s & 31) >> 2)
            };
            rgb.extend(c.map(lift));
        }
    }
    Some(Picture { width, height, rgb })
}
