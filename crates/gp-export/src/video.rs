//! MP4 export by piping raw frames into ffmpeg (H.264, yuv420p for broad compatibility).
//! GreatPixel does not bundle an H.264 encoder; ffmpeg must be installed.

use crate::{ExportError, PlaybackFrame};
use gp_core::Rgba;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Highest frame rate we emit; frame durations are rounded to it.
const MAX_FPS: u32 = 60;

/// ffmpeg on PATH or in common install locations.
pub fn find_ffmpeg() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let from_path = std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>());
    let common = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from);
    from_path.chain(common).map(|d| d.join(exe)).find(|p| p.is_file())
}

/// Frame rate and how many video frames each sprite frame lasts, so variable durations survive
/// a constant-rate video.
pub fn timing(durations: &[u32]) -> (u32, Vec<u32>) {
    let gcd = durations.iter().copied().filter(|&d| d > 0).fold(0, gcd);
    let fps = 1000u32.checked_div(gcd).map_or(10, |f| f.clamp(1, MAX_FPS));
    let repeats = durations.iter().map(|&d| ((d as f64 * fps as f64 / 1000.0).round() as u32).max(1)).collect();
    (fps, repeats)
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

pub fn encode_mp4(ffmpeg: &Path, frames: &[PlaybackFrame], background: [u8; 3], loops: u32, out: &Path) -> Result<(), ExportError> {
    let first = frames.first().ok_or_else(|| ExportError::Invalid("nothing to export".into()))?;
    // yuv420p needs even dimensions.
    let (w, h) = (first.image.width() + first.image.width() % 2, first.image.height() + first.image.height() % 2);
    let (fps, repeats) = timing(&frames.iter().map(|f| f.duration_ms).collect::<Vec<_>>());
    let mut child = Command::new(ffmpeg)
        .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{w}x{h}"), "-r", &fps.to_string(), "-i", "-"])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "slow", "-crf", "12", "-movflags", "+faststart"])
        .arg(out)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ExportError::Ffmpeg(e.to_string()))?;
    {
        let stdin = child.stdin.as_mut().expect("piped stdin");
        let bg = Rgba::rgb(background[0], background[1], background[2]);
        let rgb: Vec<Vec<u8>> = frames.iter().map(|f| flatten(&f.image, bg, w, h)).collect();
        'outer: for _ in 0..loops.max(1) {
            for (img, &n) in rgb.iter().zip(&repeats) {
                for _ in 0..n {
                    if stdin.write_all(img).is_err() {
                        break 'outer; // ffmpeg exited; its stderr explains why
                    }
                }
            }
        }
    }
    let output = child.wait_with_output().map_err(|e| ExportError::Ffmpeg(e.to_string()))?;
    if !output.status.success() {
        return Err(ExportError::Ffmpeg(String::from_utf8_lossy(&output.stderr).trim().to_owned()));
    }
    Ok(())
}

/// RGB bytes of `img` composited over `bg`, padded to `w`×`h`.
fn flatten(img: &gp_core::PixelBuffer, bg: Rgba, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let c = img.get(x, y).map_or(bg, |p| p.over(bg, 1.0));
            out.extend([c.r, c.g, c.b]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_preserves_variable_durations() {
        assert_eq!(timing(&[100, 100, 200]), (10, vec![1, 1, 2]));
        assert_eq!(timing(&[50, 150]), (20, vec![1, 3]));
        // 7 ms would need 142 fps: capped at 60, durations rounded.
        let (fps, reps) = timing(&[7, 1000]);
        assert_eq!(fps, 60);
        assert_eq!(reps, vec![1, 60]);
    }

    #[test]
    fn flatten_pads_to_even_size_with_background() {
        let img = gp_core::PixelBuffer::new(1, 1);
        assert_eq!(flatten(&img, Rgba::rgb(1, 2, 3), 2, 2), [1, 2, 3].repeat(4));
    }
}
