//! What the app shows and does outside its own window. Each system does it its own way.
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use crate::model::Ask;

#[cfg(not(windows))] #[path = "linux.rs"] mod system;
#[cfg(windows)] #[path = "windows.rs"] mod system;
pub use system::*;

pub type Asked = Arc<dyn Fn(Ask) + Send + Sync>;

/// Whether closing the window can leave the app running.
static SHOWN: AtomicBool = AtomicBool::new(false);
pub fn tray_shown() -> bool { SHOWN.load(Ordering::Relaxed) }

/// Settings of the memory allocator, to be made before there are other threads. By default glibc gives each thread
/// a pool of its own, up to eight per processor, and what is free in them is of no use to anybody else.
pub fn thrift() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
        // Large blocks, such as pictures, go back to the system as soon as they aren't needed.
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 << 10);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 1 << 20);
    }
}

/// Returns free memory to the system. Takes a few milliseconds, during which others may have to wait for memory.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe { libc::malloc_trim(0); }
    // Windows keeps it for the program as well.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::{Memory::{GetProcessHeap, HeapCompact, HeapOptimizeResources, HeapSetInformation}, SystemServices::{HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION}};
        let all = HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, Flags: 0 };
        HeapSetInformation(std::ptr::null_mut(), HeapOptimizeResources, (&raw const all).cast(), size_of_val(&all));
        HeapCompact(GetProcessHeap(), 0);
    }
}

/// One running app per data folder: what its place to be reached at is called.
fn place() -> String {
    use sha2::{Digest, Sha256};
    let dir = crate::backend::session::data_dir().unwrap_or_default();
    Sha256::digest(dir.as_os_str().as_encoded_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// A number on a red disc as RGBA pixels, for the taskbar. Above 99 there is no room for one.
pub fn number(size: usize, count: u64) -> Vec<u8> {
    /// Each digit is five rows of three pixels.
    const DIGITS: [u16; 10] = [0b111_101_101_101_111, 0b010_110_010_010_111, 0b111_001_111_100_111, 0b111_001_111_001_111, 0b101_101_111_001_001, 0b111_100_111_001_111, 0b111_100_111_101_111, 0b111_001_010_010_010, 0b111_101_111_101_111, 0b111_101_111_001_111];
    let digits: Vec<u16> = if count > 99 { Vec::new() } else { count.to_string().bytes().map(|d| DIGITS[usize::from(d - b'0')]).collect() };
    let s = size as f32;
    let dot = (size / if digits.len() > 1 { 10 } else { 8 }).max(1);
    let (wide, high) = ((digits.len() * 4).saturating_sub(1) * dot, 5 * dot);
    let (left, top) = ((size - wide.min(size)) / 2, (size - high) / 2);
    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size { for x in 0..size {
        let far = (x as f32 + 0.5 - s / 2.0).hypot(y as f32 + 0.5 - s / 2.0);
        let inside = x >= left && x < left + wide && y >= top && y < top + high;
        let lit = inside && { let (column, row) = ((x - left) / dot, (y - top) / dot); column % 4 < 3 && digits[column / 4] >> (14 - (row * 3 + column % 4)) & 1 == 1 };
        out.extend(if lit { [255, 255, 255] } else { [213, 25, 40] });
        out.push(((s / 2.0 - far + 0.5).clamp(0.0, 1.0) * 255.0) as u8);
    } }
    out
}

/// The Tessera mark as RGBA pixels.
pub fn mark(size: usize, unread: bool, mention: bool) -> Vec<u8> {
    use crate::ui::theme::{MARK, MARK_TILE, TILES_OF_MARK};
    let mut out = vec![0; size * size * 4];
    let s = size as f32;
    // How much of a pixel lies in a square with round corners.
    let inside = |x: f32, y: f32, left: f32, top: f32, side: f32, r: f32| {
        let half = side / 2.0;
        let (dx, dy) = ((x - left - half).abs() - half + r, (y - top - half).abs() - half + r);
        (0.5 - (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r)).clamp(0.0, 1.0)
    };
    for y in 0..size { for x in 0..size {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let mut color = [MARK[0].r(), MARK[0].g(), MARK[0].b()].map(f32::from);
        let mut seen = inside(px, py, 0.0, 0.0, s, s * 0.23);
        let mut lay = |over: [f32; 3], part: f32| for (c, o) in color.iter_mut().zip(over) { *c += (o - *c) * part; };
        for (left, top, light) in TILES_OF_MARK {
            let tile = MARK[if light { 2 } else { 1 }];
            lay([tile.r(), tile.g(), tile.b()].map(f32::from), inside(px, py, left * s, top * s, MARK_TILE * s, s * 0.045));
        }
        if unread {
            // The dot stands free of the mark, so it is seen at any size.
            let far = (px - s * 0.78).hypot(py - s * 0.22);
            let dot = (s * 0.21 - far + 0.5).clamp(0.0, 1.0);
            lay(if mention { [213.0, 25.0, 40.0] } else { [255.0, 255.0, 255.0] }, (s * 0.25 - far + 0.5).clamp(0.0, 1.0));
            seen = (seen * (1.0 - (s * 0.27 - far + 0.5).clamp(0.0, 1.0))).max(dot);
        }
        for (i, c) in color.into_iter().enumerate() { out[(y * size + x) * 4 + i] = c.round() as u8; }
        out[(y * size + x) * 4 + 3] = (seen * 255.0).round() as u8;
    } }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_can_be_read() {
        let row = |count: u64, y: usize| -> String { super::number(32, count)[y * 128..][..128].chunks(4).map(|p| if p[1] == 255 { '#' } else { '.' }).collect() };
        // The middle of a one is a single stroke, and of an eight two.
        assert_eq!((row(1, 24).matches('#').count(), row(8, 12).matches('#').count()), (12, 8));
        assert!(row(42, 16).contains('#') && !(0..32).any(|y| row(100, y).contains('#')));
        assert_eq!(super::number(16, 7).len(), 16 * 16 * 4);
    }
}
