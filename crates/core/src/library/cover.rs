//! Prepares cover art for the stage: a small picture and a set of colors.

use image::imageops::FilterType;
use image::{DynamicImage, ImageEncoder, codecs::jpeg::JpegEncoder};
use serde::{Deserialize, Serialize};

const SIZE: u32 = 640;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Palette {
    /// Up to five sRGB colors, the most characteristic first.
    pub colors: Vec<[u8; 3]>,
    /// A light tint for the lyrics.
    pub text: [u8; 3],
}

pub struct Cover {
    pub jpeg: Vec<u8>,
    pub palette: Palette,
}

pub fn prepare(data: &[u8]) -> Option<Cover> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let side = picture.width().min(picture.height());
    let square = picture.crop_imm(
        (picture.width() - side) / 2,
        (picture.height() - side) / 2,
        side,
        side,
    );
    let size = side.min(SIZE);
    let small = square
        .resize_exact(size, size, FilterType::Triangle)
        .to_rgb8();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 86)
        .write_image(&small, size, size, image::ExtendedColorType::Rgb8)
        .ok()?;
    let palette = palette(&DynamicImage::ImageRgb8(small));
    Some(Cover { jpeg, palette })
}

/// Colors for tracks without a cover. The same track always gets the same set.
pub fn fallback(seed: &str) -> Palette {
    let hash = seed.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    });
    let part = |shift: u32| ((hash >> shift) & 0xff) as f32 / 255.0;
    let hue = part(0) * 360.0;
    // Neighbouring hues with one counterpoint, like the light on a cover photo.
    let lean = 24.0 + part(8) * 26.0;
    let counter = hue + 150.0 + part(16) * 60.0;
    let colors = [
        (0.52, 0.130, hue),
        (0.34, 0.095, hue + lean),
        (0.62, 0.110, hue - lean * 0.7),
        (0.46, 0.085, counter),
        (0.18, 0.040, hue + lean * 1.6),
    ]
    .map(|(l, c, h)| to_srgb(polar(l, c, h)))
    .to_vec();
    Palette {
        colors,
        text: to_srgb(polar(0.95, 0.028, hue)),
    }
}

/// Groups the picture's pixels by color (k-means in a perceptual space).
fn palette(picture: &DynamicImage) -> Palette {
    let tiny = picture.resize_exact(48, 48, FilterType::Triangle).to_rgb8();
    let pixels: Vec<[f32; 3]> = tiny.pixels().map(|p| to_lab(p.0)).collect();
    // Start with pixels that are far apart, so small accents get a group.
    let mut centers = vec![pixels[pixels.len() / 2]];
    while centers.len() < 6 {
        let farthest = pixels
            .iter()
            .max_by(|a, b| nearest(a, &centers).1.total_cmp(&nearest(b, &centers).1))
            .copied()
            .unwrap_or_default();
        centers.push(farthest);
    }
    let mut counts = vec![0usize; centers.len()];
    for _ in 0..12 {
        let mut sums = vec![[0.0f32; 3]; centers.len()];
        counts = vec![0; centers.len()];
        for pixel in &pixels {
            let (group, _) = nearest(pixel, &centers);
            counts[group] += 1;
            for i in 0..3 {
                sums[group][i] += pixel[i];
            }
        }
        for (center, (sum, count)) in centers.iter_mut().zip(sums.iter().zip(&counts)) {
            if *count > 0 {
                *center = sum.map(|v| v / *count as f32);
            }
        }
    }
    let chroma = |c: &[f32; 3]| c[1].hypot(c[2]);
    let mut groups: Vec<([f32; 3], f32)> = centers
        .into_iter()
        .zip(counts)
        .filter(|(_, count)| *count > pixels.len() / 100)
        .map(|(center, count)| {
            let area = (count as f32 / pixels.len() as f32).sqrt();
            (center, area * (0.12 + chroma(&center) * 6.0))
        })
        .collect();
    groups.sort_by(|a, b| b.1.total_cmp(&a.1));
    let tint = groups
        .iter()
        .find(|(center, _)| chroma(center) > 0.04)
        .map(|(center, _)| *center);
    let text = tint.map_or([250, 250, 250], |center| {
        let hue = center[2].atan2(center[1]).to_degrees();
        to_srgb(polar(0.95, chroma(&center).min(0.035), hue))
    });
    Palette {
        colors: groups
            .into_iter()
            .take(5)
            .map(|(center, _)| to_srgb(center))
            .collect(),
        text,
    }
}

fn nearest(pixel: &[f32; 3], centers: &[[f32; 3]]) -> (usize, f32) {
    centers
        .iter()
        .map(|c| (0..3).map(|i| (pixel[i] - c[i]).powi(2)).sum::<f32>())
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, 0.0))
}

fn polar(lightness: f32, chroma: f32, hue: f32) -> [f32; 3] {
    let angle = hue.to_radians();
    [lightness, chroma * angle.cos(), chroma * angle.sin()]
}

/// sRGB to Oklab.
fn to_lab(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Oklab to sRGB.
fn to_srgb(lab: [f32; 3]) -> [u8; 3] {
    let [lightness, a, b] = lab;
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
    .map(|v| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(paint: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let picture = image::RgbImage::from_fn(200, 120, |x, y| image::Rgb(paint(x, y)));
        let mut out = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(picture)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn color_space_survives_the_round_trip() {
        for color in [[0, 0, 0], [255, 255, 255], [200, 40, 90], [12, 130, 220]] {
            let back = to_srgb(to_lab(color));
            assert!(
                color.iter().zip(back).all(|(a, b)| a.abs_diff(b) <= 1),
                "{color:?} {back:?}"
            );
        }
    }

    #[test]
    fn finds_the_accent_on_a_dark_cover() {
        let data = png(|x, y| {
            if (90..115).contains(&x) && (45..70).contains(&y) {
                [230, 60, 20]
            } else {
                [12, 12, 14]
            }
        });
        let cover = prepare(&data).unwrap();
        let [r, g, _] = cover.palette.colors[0];
        assert!(r > 150 && g < 100, "{:?}", cover.palette);
    }

    #[test]
    fn copes_with_a_single_color_and_with_garbage() {
        assert!(prepare(&png(|_, _| [128, 128, 128])).is_some());
        assert!(prepare(b"not a picture").is_none());
    }

    #[test]
    fn fallback_is_stable_and_readable() {
        assert_eq!(fallback("a"), fallback("a"));
        assert_ne!(fallback("a"), fallback("b"));
        assert!(fallback("a").text.iter().all(|v| *v > 200));
    }
}
