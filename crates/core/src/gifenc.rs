//! Animated GIF assembly for the Wrapped video fallback.
//!
//! WebViews that cannot record a `<canvas>` with `MediaRecorder` render each frame to PNG
//! instead; this module decodes those PNGs and writes one looping GIF.

use std::io::Cursor;

use anyhow::{bail, Context, Result};
use base64::Engine;

/// Largest accepted frame side and frame count (keeps memory bounded).
const MAX_SIDE: u32 = 2048;
const MAX_FRAMES: usize = 1200;

/// Decode one PNG into RGBA8.
fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut dec = png::Decoder::new(Cursor::new(bytes));
    dec.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = dec.read_info().context("not a PNG")?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).context("bad PNG data")?;
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        bail!("frame size {w}×{h} out of range");
    }
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::GrayscaleAlpha => buf
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        other => bail!("unexpected PNG colour type {other:?}"),
    };
    Ok((w, h, rgba))
}

/// Assemble PNG frames into a looping GIF. `delays_cs` holds each frame's display time in
/// hundredths of a second; identical consecutive frames are merged into one longer frame.
pub fn encode(frames: &[Vec<u8>], delays_cs: &[u16]) -> Result<Vec<u8>> {
    if frames.is_empty() {
        bail!("no frames");
    }
    if frames.len() > MAX_FRAMES {
        bail!("too many frames ({})", frames.len());
    }
    if delays_cs.len() != frames.len() {
        bail!("one delay per frame expected");
    }
    let (w, h, first) = decode_png(&frames[0])?;
    let write =
        |enc: &mut gif::Encoder<&mut Vec<u8>>, mut rgba: Vec<u8>, delay: u32| -> Result<()> {
            let mut f = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut rgba, 10);
            f.delay = delay.min(u16::MAX as u32) as u16;
            enc.write_frame(&f)?;
            Ok(())
        };
    let mut out = Vec::new();
    {
        let mut enc = gif::Encoder::new(&mut out, w as u16, h as u16, &[])?;
        enc.set_repeat(gif::Repeat::Infinite)?;
        let (mut cur, mut cur_delay) = (first, delays_cs[0] as u32);
        for (png, &delay) in frames.iter().zip(delays_cs).skip(1) {
            let (fw, fh, rgba) = decode_png(png)?;
            if (fw, fh) != (w, h) {
                bail!("all frames must have the same size");
            }
            if rgba == cur {
                cur_delay += delay as u32;
            } else {
                write(&mut enc, std::mem::replace(&mut cur, rgba), cur_delay)?;
                cur_delay = delay as u32;
            }
        }
        write(&mut enc, cur, cur_delay)?;
    }
    Ok(out)
}

/// [`encode`] for base64 PNG frames (optionally `data:` URLs); returns base64 GIF.
pub fn encode_base64(frames: &[String], delays_cs: &[u16]) -> Result<String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let raw = frames
        .iter()
        .map(|f| {
            let data = f.split_once("base64,").map_or(f.as_str(), |x| x.1);
            b64.decode(data.trim()).context("bad base64 frame")
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(b64.encode(encode(&raw, delays_cs)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, w, h);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            let mut wr = e.write_header().unwrap();
            let px: Vec<u8> = (0..w * h)
                .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
                .collect();
            wr.write_image_data(&px).unwrap();
        }
        out
    }

    fn decode(gif_bytes: &[u8]) -> Vec<(u16, u16, u16, [u8; 3])> {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut d = opts.read_info(gif_bytes).unwrap();
        let mut frames = Vec::new();
        while let Some(f) = d.read_next_frame().unwrap() {
            frames.push((
                f.width,
                f.height,
                f.delay,
                [f.buffer[0], f.buffer[1], f.buffer[2]],
            ));
        }
        frames
    }

    #[test]
    fn frames_are_encoded_and_repeats_merged() {
        let red = png(8, 6, [255, 0, 0]);
        let blue = png(8, 6, [0, 0, 255]);
        let gif = encode(&[red.clone(), red, blue], &[10, 15, 20]).unwrap();
        assert_eq!(&gif[..6], b"GIF89a");
        let frames = decode(&gif);
        assert_eq!(frames.len(), 2);
        assert_eq!((frames[0].0, frames[0].1, frames[0].2), (8, 6, 25));
        assert_eq!(frames[1].2, 20);
        assert!(frames[0].3[0] > 200 && frames[0].3[2] < 50);
        assert!(frames[1].3[2] > 200 && frames[1].3[0] < 50);
    }

    #[test]
    fn base64_and_data_urls_are_accepted() {
        let b64 = base64::engine::general_purpose::STANDARD;
        let a = format!(
            "data:image/png;base64,{}",
            b64.encode(png(4, 4, [0, 255, 0]))
        );
        let out = encode_base64(&[a], &[100]).unwrap();
        let bytes = b64.decode(out).unwrap();
        assert_eq!(decode(&bytes).len(), 1);
    }

    #[test]
    fn bad_input_is_rejected() {
        assert!(encode(&[], &[]).is_err());
        assert!(encode(&[png(4, 4, [0, 0, 0])], &[]).is_err());
        assert!(encode(&[png(4, 4, [0, 0, 0]), png(5, 4, [0, 0, 0])], &[1, 1]).is_err());
        assert!(encode(&[b"nope".to_vec()], &[1]).is_err());
    }
}
