use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, GrayImage, RgbImage, imageops};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};

use crate::edit::save;
use crate::{Error, Result};

const JPEG_QUALITY: u8 = 85;
const THUMBNAIL_QUALITY: u8 = 75;
const MAX_SIDE: u32 = 65_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pixels {
	/// Rows without padding, 0 is black.
	Gray(Vec<u8>),
	Rgb(Vec<u8>),
	/// One bit per pixel, 1 is black, each row starting on a new byte.
	Bilevel(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
	pub width: u32,
	pub height: u32,
	pub pixels: Pixels,
}

impl Raster {
	fn check(&self) -> Result<()> {
		if self.width == 0 || self.height == 0 {
			return Err(Error::Image("empty image".into()));
		}
		if self.width > MAX_SIDE || self.height > MAX_SIDE {
			return Err(Error::Image(format!(
				"{}x{} pixels is too large for a page",
				self.width, self.height
			)));
		}
		let (width, height) = (self.width as usize, self.height as usize);
		let (expected, got) = match &self.pixels {
			Pixels::Gray(samples) => (width * height, samples.len()),
			Pixels::Rgb(samples) => (width * height * 3, samples.len()),
			Pixels::Bilevel(bits) => (width.div_ceil(8) * height, bits.len()),
		};
		if expected != got {
			return Err(Error::Image(format!(
				"{got} bytes for a {}x{} image that needs {expected}",
				self.width, self.height
			)));
		}
		Ok(())
	}

	fn gray(&self) -> GrayImage {
		let (width, height) = (self.width, self.height);
		let samples = match &self.pixels {
			Pixels::Gray(samples) => samples.clone(),
			Pixels::Rgb(samples) => {
				return imageops::grayscale(
					&RgbImage::from_raw(width, height, samples.clone()).unwrap_or_default(),
				);
			}
			Pixels::Bilevel(bits) => {
				let stride = width.div_ceil(8) as usize;
				(0..height as usize)
					.flat_map(|row| (0..width as usize).map(move |column| (row, column)))
					.map(|(row, column)| {
						let byte = bits[row * stride + column / 8];
						if byte & (0x80 >> (column % 8)) == 0 {
							255
						} else {
							0
						}
					})
					.collect()
			}
		};
		GrayImage::from_raw(width, height, samples).unwrap_or_default()
	}
}

#[derive(Debug, Clone)]
pub struct ScannedPage {
	width: u32,
	height: u32,
	dpi: f32,
	kind: Encoded,
	data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoded {
	GrayJpeg,
	RgbJpeg,
	Bilevel,
}

fn jpeg(
	samples: &[u8],
	width: u32,
	height: u32,
	color: ExtendedColorType,
	quality: u8,
) -> Result<Vec<u8>> {
	let mut out = Cursor::new(Vec::new());
	JpegEncoder::new_with_quality(&mut out, quality)
		.encode(samples, width, height, color)
		.map_err(|e| Error::Image(e.to_string()))?;
	Ok(out.into_inner())
}

impl ScannedPage {
	/// Encodes a page scanned at `dpi`, which gives the page its physical size.
	pub fn encode(raster: &Raster, dpi: f32) -> Result<Self> {
		raster.check()?;
		if !(dpi.is_finite() && (1.0..=100_000.0).contains(&dpi)) {
			return Err(Error::Invalid(format!("{dpi} dpi is not a resolution")));
		}
		let (width, height) = (raster.width, raster.height);
		let (kind, data) = match &raster.pixels {
			Pixels::Gray(samples) => (
				Encoded::GrayJpeg,
				jpeg(samples, width, height, ExtendedColorType::L8, JPEG_QUALITY)?,
			),
			Pixels::Rgb(samples) => (
				Encoded::RgbJpeg,
				jpeg(
					samples,
					width,
					height,
					ExtendedColorType::Rgb8,
					JPEG_QUALITY,
				)?,
			),
			Pixels::Bilevel(bits) => {
				let mut stream = Stream::new(Dictionary::new(), bits.clone());
				stream.compress().map_err(|e| Error::Pdf(e.to_string()))?;
				(Encoded::Bilevel, stream.content)
			}
		};
		Ok(Self {
			width,
			height,
			dpi,
			kind,
			data,
		})
	}

	pub fn size(&self) -> usize {
		self.data.len()
	}

	pub fn width(&self) -> u32 {
		self.width
	}

	pub fn height(&self) -> u32 {
		self.height
	}

	fn stream(&self) -> Stream {
		let (color_space, bits, filter) = match self.kind {
			Encoded::GrayJpeg => ("DeviceGray", 8, "DCTDecode"),
			Encoded::RgbJpeg => ("DeviceRGB", 8, "DCTDecode"),
			Encoded::Bilevel => ("DeviceGray", 1, "FlateDecode"),
		};
		let mut dict = dictionary! {
			"Type" => "XObject",
			"Subtype" => "Image",
			"Width" => i64::from(self.width),
			"Height" => i64::from(self.height),
			"ColorSpace" => color_space,
			"BitsPerComponent" => bits,
			"Filter" => filter,
		};
		if self.kind == Encoded::Bilevel {
			dict.set("Decode", vec![Object::Integer(1), Object::Integer(0)]);
		}
		Stream::new(dict, self.data.clone()).with_compression(false)
	}
}

/// A small JPEG of a page, its longest side `max_side` pixels at most.
pub fn thumbnail(raster: &Raster, max_side: u32) -> Result<Vec<u8>> {
	raster.check()?;
	let scale = (max_side.max(1) as f32 / raster.width.max(raster.height) as f32).min(1.0);
	let side = |pixels: u32| ((pixels as f32 * scale).round() as u32).max(1);
	let (width, height) = (side(raster.width), side(raster.height));
	match &raster.pixels {
		Pixels::Rgb(samples) => {
			let image = RgbImage::from_raw(raster.width, raster.height, samples.clone())
				.ok_or_else(|| Error::Image("not an RGB image".into()))?;
			let small = imageops::thumbnail(&image, width, height);
			jpeg(
				small.as_raw(),
				width,
				height,
				ExtendedColorType::Rgb8,
				THUMBNAIL_QUALITY,
			)
		}
		_ => {
			let small = imageops::thumbnail(&raster.gray(), width, height);
			jpeg(
				small.as_raw(),
				width,
				height,
				ExtendedColorType::L8,
				THUMBNAIL_QUALITY,
			)
		}
	}
}

/// One PDF with a page per scanned page, each of the size it was scanned at.
pub fn scans_to_pdf(pages: &[ScannedPage]) -> Result<Vec<u8>> {
	if pages.is_empty() {
		return Err(Error::Invalid("no pages".into()));
	}
	let mut doc = Document::with_version("1.5");
	let parent = doc.new_object_id();
	let mut kids = Vec::with_capacity(pages.len());
	for scanned in pages {
		let points = |pixels: u32| pixels as f32 * 72.0 / scanned.dpi;
		let (w, h) = (points(scanned.width), points(scanned.height));
		let image = doc.add_object(scanned.stream());
		let content = format!("q {w:.4} 0 0 {h:.4} 0 0 cm /Im0 Do Q");
		let content = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
		let page = doc.add_object(dictionary! {
			"Type" => "Page",
			"Parent" => parent,
			"MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
			"Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
			"Contents" => content,
		});
		kids.push(page.into());
	}
	let count = kids.len() as i64;
	doc.objects.insert(
		parent,
		dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
	);
	let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => parent });
	doc.trailer.set("Root", catalog);
	save(&mut doc)
}
