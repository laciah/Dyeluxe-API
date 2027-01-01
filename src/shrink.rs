use std::io::Cursor;

use image::{
    DynamicImage, ExtendedColorType, ImageEncoder, ImageError, ImageResult, Limits, Rgba,
    Rgba32FImage, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngDecoder, PngEncoder},
    imageops,
};

use crate::{
    pictures::{BIG, Drawing, Picture, SMALL},
    uploads::Refusal,
};

pub const LONGEST_SIDE: u32 = 2048;

const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";
const MOST_MEMORY: u64 = 64 * 1024 * 1024;
const WIDEST_SHAPE: u32 = 2;
const PREVIEW_SCALE: u32 = 6;
const BRIGHTEST: f32 = 255.0;

struct Area {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

pub struct Shrunk {
    pub picture: Picture,
    pub preview: Vec<u8>,
}

pub fn shrink(upload: &[u8]) -> Result<Shrunk, Refusal> {
    if !upload.starts_with(PNG_START) {
        return Err(Refusal::NotPng);
    }
    let full = decode(upload).map_err(explain_broken)?;
    let area = find_visible(&full).ok_or(Refusal::Empty)?;
    let source = cut(&full, &area);
    let small = fit(&source, SMALL, imageops::FilterType::CatmullRom);
    if small.pixels().all(is_see_through) {
        return Err(Refusal::Empty);
    }
    let small = fill_see_through(small);
    let big = is_enough_for(BIG, &area)
        .then(|| fill_see_through(fit(&source, BIG, imageops::FilterType::Lanczos3)))
        .map(|big| draw(&big))
        .transpose()?;
    let preview = match &big {
        Some(big) => big.png.to_vec(),
        None => encode(&enlarge(&small)).map_err(explain_broken)?,
    };
    let picture = Picture {
        small: draw(&small)?,
        big,
    };
    Ok(Shrunk { picture, preview })
}

fn draw(picture: &RgbaImage) -> Result<Drawing, Refusal> {
    let png = encode(picture).map_err(explain_broken)?;
    Ok(Drawing::new(png, picture.width(), picture.height()))
}

fn explain_broken(error: ImageError) -> Refusal {
    match error {
        ImageError::Limits(_) => Refusal::TooLarge,
        _ => Refusal::Broken,
    }
}

fn decode(upload: &[u8]) -> ImageResult<RgbaImage> {
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(LONGEST_SIDE);
    limits.max_image_height = Some(LONGEST_SIDE);
    limits.max_alloc = Some(MOST_MEMORY);
    let decoder = PngDecoder::with_limits(Cursor::new(upload), limits)?;
    Ok(DynamicImage::from_decoder(decoder)?.into_rgba8())
}

fn find_visible(picture: &RgbaImage) -> Option<Area> {
    let mut corners: Option<(u32, u32, u32, u32)> = None;
    for (x, y, pixel) in picture.enumerate_pixels() {
        if is_see_through(pixel) {
            continue;
        }
        let (left, top, right, bottom) = corners.unwrap_or((x, y, x, y));
        corners = Some((left.min(x), top.min(y), right.max(x), bottom.max(y)));
    }
    corners.map(|(left, top, right, bottom)| Area {
        left,
        top,
        width: right - left + 1,
        height: bottom - top + 1,
    })
}

fn is_see_through(pixel: &Rgba<u8>) -> bool {
    pixel.0[3] == 0
}

fn cut(full: &RgbaImage, area: &Area) -> Rgba32FImage {
    Rgba32FImage::from_fn(area.width, area.height, |x, y| {
        weigh_by_alpha(full.get_pixel(area.left + x, area.top + y))
    })
}

fn fit(source: &Rgba32FImage, tall: u32, filter: imageops::FilterType) -> RgbaImage {
    let (width, height) = find_size(source.width(), source.height(), tall);
    let shrunk = imageops::resize(source, width, height, filter);
    let mut fitted = RgbaImage::new(width, tall);
    let top = (tall - height) / 2;
    for (x, y, pixel) in shrunk.enumerate_pixels() {
        fitted.put_pixel(x, top + y, undo_weighing(pixel));
    }
    fitted
}

fn is_enough_for(tall: u32, area: &Area) -> bool {
    let (width, height) = find_size(area.width, area.height, tall);
    width <= area.width && height <= area.height
}

fn find_size(width: u32, height: u32, tall: u32) -> (u32, u32) {
    let widest = tall * WIDEST_SHAPE;
    let fitted = divide(width * tall, height);
    if fitted <= widest {
        return (fitted, tall);
    }
    (widest, divide(height * widest, width))
}

fn divide(amount: u32, parts: u32) -> u32 {
    ((amount + parts / 2) / parts).max(1)
}

fn weigh_by_alpha(pixel: &Rgba<u8>) -> Rgba<f32> {
    let [red, green, blue, alpha] = pixel.0.map(|value| f32::from(value) / BRIGHTEST);
    Rgba([red * alpha, green * alpha, blue * alpha, alpha])
}

fn undo_weighing(pixel: &Rgba<f32>) -> Rgba<u8> {
    let [red, green, blue, alpha] = pixel.0;
    if to_byte(alpha) == 0 {
        return Rgba([0; 4]);
    }
    Rgba([red / alpha, green / alpha, blue / alpha, alpha].map(to_byte))
}

fn to_byte(value: f32) -> u8 {
    (value * BRIGHTEST).round().clamp(0.0, BRIGHTEST) as u8
}

fn fill_see_through(mut small: RgbaImage) -> RgbaImage {
    let mut known: Vec<bool> = small
        .pixels()
        .map(|pixel| !is_see_through(pixel))
        .collect();
    loop {
        let found: Vec<_> = (0..known.len())
            .filter(|&place| !known[place])
            .filter_map(|place| Some((place, mix_neighbours(&small, &known, place)?)))
            .collect();
        if found.is_empty() {
            return small;
        }
        for (place, colour) in found {
            let (x, y) = find_spot(&small, place);
            small.put_pixel(x, y, colour);
            known[place] = true;
        }
    }
}

fn find_spot(small: &RgbaImage, place: usize) -> (u32, u32) {
    let place = place as u32;
    (place % small.width(), place / small.width())
}

fn mix_neighbours(small: &RgbaImage, known: &[bool], place: usize) -> Option<Rgba<u8>> {
    let (x, y) = find_spot(small, place);
    let mut sum = [0; 3];
    let mut amount = 0;
    for near_y in y.saturating_sub(1)..=(y + 1).min(small.height() - 1) {
        for near_x in x.saturating_sub(1)..=(x + 1).min(small.width() - 1) {
            if !known[(near_y * small.width() + near_x) as usize] {
                continue;
            }
            let colour = small.get_pixel(near_x, near_y).0;
            for (sum, value) in sum.iter_mut().zip(colour) {
                *sum += u32::from(value);
            }
            amount += 1;
        }
    }
    if amount == 0 {
        return None;
    }
    let [red, green, blue] = sum.map(|sum| (sum / amount) as u8);
    Some(Rgba([red, green, blue, 0]))
}

fn enlarge(small: &RgbaImage) -> RgbaImage {
    imageops::resize(
        small,
        small.width() * PREVIEW_SCALE,
        small.height() * PREVIEW_SCALE,
        imageops::FilterType::Nearest,
    )
}

fn encode(small: &RgbaImage) -> ImageResult<Vec<u8>> {
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Best, FilterType::Adaptive).write_image(
        small,
        small.width(),
        small.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(png)
}
