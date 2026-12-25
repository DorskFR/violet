use image::RgbImage;

/// The longest side of the rendering that is judged.
pub(crate) const SIDE: u32 = 1024;
/// The part of each side left out at either edge, where scanners leave shadows.
const EDGE: u32 = 30;
/// Darker than this, an even page is not taken for paper.
const PAPER: u8 = 128;
const CONTRAST: u8 = 32;
/// One pixel in this many may stand out from the paper. A blank page that is kept costs
/// little, a picture that is dropped is missed.
const SPECKS: usize = 2000;

pub(crate) fn is_blank(image: &RgbImage) -> bool {
	let (width, height) = image.dimensions();
	let (left, top) = (width / EDGE, height / EDGE);
	let inside: Vec<[u8; 3]> = image
		.enumerate_pixels()
		.filter(|(x, y, _)| (left..width - left).contains(x) && (top..height - top).contains(y))
		.map(|(_, _, pixel)| pixel.0)
		.collect();
	if inside.is_empty() {
		return true;
	}
	let paper = [0, 1, 2].map(|channel| median(&inside, channel));
	if paper.iter().any(|tone| *tone < PAPER) {
		return false;
	}
	let standing_out = inside
		.iter()
		.filter(|pixel| {
			pixel
				.iter()
				.zip(paper)
				.any(|(sample, tone)| sample.abs_diff(tone) > CONTRAST)
		})
		.count();
	standing_out * SPECKS <= inside.len()
}

fn median(pixels: &[[u8; 3]], channel: usize) -> u8 {
	let mut tones: Vec<u8> = pixels.iter().map(|pixel| pixel[channel]).collect();
	let middle = tones.len() / 2;
	*tones.select_nth_unstable(middle).1
}
