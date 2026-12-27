//! Shows the pages of PDF files. They come from strangers and can hold nearly anything, so each page is drawn by
//! another run of this program that gets nothing but the file, and that ends by force if it takes too long.
use anyhow::{Context, Result, bail};
use std::{io::{Read, Write}, process::Stdio, time::Duration};

pub struct Page { pub pages: u32, pub width: u32, pub height: u32, pub pixels: Vec<u8> }

const ARGUMENT: &str = "--draw-pdf-page";
const LONGEST: Duration = Duration::from_secs(20);
/// No page is drawn larger than this.
const SIDE: f32 = 2000.0;

/// Draws a page if that is what this run of the program is for. True once that is done.
pub fn child(arguments: &[String]) -> bool {
    let [first, number] = arguments else { return false };
    if first != ARGUMENT { return false; }
    #[cfg(unix)]
    for (what, most) in [(libc::RLIMIT_AS, 3 << 30), (libc::RLIMIT_CPU, LONGEST.as_secs())] {
        let limit = libc::rlimit { rlim_cur: most as libc::rlim_t, rlim_max: most as libc::rlim_t };
        // Only takes a pointer to the numbers above.
        unsafe { libc::setrlimit(what, &limit); }
    }
    let mut file = Vec::new();
    let done = std::io::stdin().read_to_end(&mut file).ok().and_then(|_| draw(file, number.parse().ok()?));
    let Some(page) = done else { std::process::exit(1) };
    let mut out = std::io::stdout().lock();
    let head = [page.pages, page.width, page.height].map(u32::to_le_bytes).concat();
    if out.write_all(&head).and_then(|()| out.write_all(&page.pixels)).and_then(|()| out.flush()).is_err() { std::process::exit(1); }
    true
}

fn draw(file: Vec<u8>, number: usize) -> Option<Page> {
    use hayro::{PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings, hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE};
    let pdf = Pdf::new(file).ok()?;
    let page = pdf.pages().get(number)?;
    let (width, height) = page.render_dimensions();
    if !(width >= 1.0 && height >= 1.0) { return None; }
    let scale = (SIDE / width.max(height)).min(4.0);
    let drawn = hayro::render(page, &RenderCache::new(), &InterpreterSettings::default(), &RenderSettings::default(), &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE });
    Some(Page { pages: pdf.pages().len().try_into().ok()?, width: drawn.width().into(), height: drawn.height().into(), pixels: drawn.data_as_u8_slice().to_vec() })
}

pub async fn page(file: Vec<u8>, number: u32) -> Result<Page> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    // Tests are a program of their own.
    let this = std::env::var_os("TESSERA_PROGRAM").map_or_else(std::env::current_exe, |p| Ok(p.into()))?;
    let mut command = tokio::process::Command::from(crate::media::caged(&this));
    let mut child = command.args([ARGUMENT, &number.to_string()]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn().context("couldn't open the file")?;
    let (mut to, mut from) = (child.stdin.take().context("no input")?, child.stdout.take().context("no output")?);
    let mut answer = Vec::new();
    let most = (SIDE as u64 + 1).pow(2) * 4 + 12;
    let work = async {
        let mut limited = (&mut from).take(most);
        let (sent, read) = tokio::join!(async { let done = to.write_all(&file).await; drop(to); done }, limited.read_to_end(&mut answer));
        // It may have seen enough before the end of the file.
        drop(sent);
        read.map(drop)
    };
    tokio::time::timeout(LONGEST, work).await.context("the file took too long to open")??;
    let number = |at: usize| Some(u32::from_le_bytes(answer.get(at..at + 4)?.try_into().ok()?));
    let (Some(pages), Some(width), Some(height)) = (number(0), number(4), number(8)) else { bail!("this file can't be shown") };
    let pixels = answer.split_off(12);
    if width == 0 || height == 0 || pixels.len() as u64 != u64::from(width) * u64::from(height) * 4 { bail!("this file can't be shown"); }
    Ok(Page { pages, width, height, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pages, each with a black square, written by hand.
    fn sample() -> Vec<u8> { include_bytes!("../tests/data/two-pages.pdf").to_vec() }

    #[test]
    fn pages_are_drawn() {
        let page = draw(sample(), 0).unwrap();
        assert_eq!((page.pages, page.width, page.height), (2, 800, 800));
        let at = |x: usize, y: usize| page.pixels[(y * 800 + x) * 4];
        // The square is at the bottom left.
        assert_eq!((at(100, 700), at(700, 700), at(100, 100)), (0, 255, 255));
        assert_eq!(draw(sample(), 1).map(|p| (p.width, p.height)), Some((1200, 400)));
        assert!(draw(sample(), 2).is_none() && draw(b"%PDF nonsense".to_vec(), 0).is_none() && draw(Vec::new(), 0).is_none());
    }
}
