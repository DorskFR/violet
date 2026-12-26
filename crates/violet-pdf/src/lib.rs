//! PDF operations on in-memory bytes. Pages are 1-based everywhere. Rendering uses hayro,
//! editing uses lopdf; every edit returns a new, valid PDF and leaves the input untouched.

mod blank;
mod edit;
mod quality;
mod scan;
mod text;
mod tiff;
mod tiles;
mod wrap;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("pdf: {0}")]
	Pdf(String),
	#[error("image: {0}")]
	Image(String),
	#[error("page {0} out of range (1..={1})")]
	PageOutOfRange(u32, u32),
	#[error("invalid: {0}")]
	Invalid(String),
	#[error("the PDF is protected by a password, so its pages cannot be edited")]
	Encrypted,
}

pub use quality::{LayerScore, trusted_layers};
pub use scan::{Pixels, Raster, ScannedPage, scans_to_pdf, thumbnail};
pub use wrap::images_to_pdf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What an input file is, from its magic bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
	Pdf,
	Png,
	Jpeg,
	Gif,
	Tiff,
	Other,
}

impl Kind {
	/// An image that [`image_to_pdf`] wraps into a PDF.
	pub fn is_image(self) -> bool {
		matches!(self, Self::Png | Self::Jpeg | Self::Gif | Self::Tiff)
	}
}

/// Largest `max_side` accepted by [`render_png`].
pub const MAX_RENDER_SIDE: u32 = 8192;

const PDF_HEADER_WINDOW: usize = 1024;

pub fn detect(bytes: &[u8]) -> Kind {
	if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
		Kind::Png
	} else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
		Kind::Jpeg
	} else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
		Kind::Gif
	} else if [b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"]
		.iter()
		.any(|magic| bytes.starts_with(*magic))
	{
		Kind::Tiff
	} else if bytes[..bytes.len().min(PDF_HEADER_WINDOW)]
		.windows(5)
		.any(|w| w == b"%PDF-")
	{
		Kind::Pdf
	} else {
		Kind::Other
	}
}

fn require_pdf(bytes: &[u8]) -> Result<()> {
	match detect(bytes) {
		Kind::Pdf => Ok(()),
		_ => Err(Error::Pdf("not a PDF".into())),
	}
}

fn open(pdf: &[u8]) -> Result<Pdf> {
	require_pdf(pdf)?;
	let doc = Pdf::new(pdf.to_vec()).map_err(|e| Error::Pdf(format!("{e:?}")))?;
	if doc.pages().is_empty() {
		return Err(Error::Pdf("no pages".into()));
	}
	Ok(doc)
}

pub fn page_count(pdf: &[u8]) -> Result<u32> {
	match edit::Source::load(pdf) {
		Ok(source) => Ok(source.page_count()),
		Err(err) => open(pdf)
			.map(|doc| doc.pages().len() as u32)
			.map_err(|_| err),
	}
}

fn check_side(max_side: u32) -> Result<()> {
	if max_side == 0 || max_side > MAX_RENDER_SIDE {
		return Err(Error::Invalid(format!(
			"max_side {max_side} not in 1..={MAX_RENDER_SIDE}"
		)));
	}
	Ok(())
}

fn page_of<'a>(doc: &'a Pdf, page: u32) -> Result<&'a Page<'a>> {
	let pages = doc.pages();
	(page as usize)
		.checked_sub(1)
		.and_then(|index| pages.get(index))
		.ok_or(Error::PageOutOfRange(page, pages.len() as u32))
}

fn render(target: &Page<'_>, max_side: u32) -> Result<Vec<u8>> {
	let (width, height) = target.render_dimensions();
	let scale = max_side as f32 / width.max(height);
	let pixels = |side: f32| (side * scale).round().clamp(1.0, max_side as f32);
	let settings = PixmapSettings {
		x_scale: (pixels(width) + 0.25) / width,
		y_scale: (pixels(height) + 0.25) / height,
		bg_color: WHITE,
	};
	hayro::render(
		target,
		&RenderCache::new(),
		&Default::default(),
		&RenderSettings::default(),
		&settings,
	)
	.into_png()
	.map_err(|e| Error::Image(e.to_string()))
}

/// Renders a page to PNG so that its longest side is `max_side` pixels.
pub fn render_png(pdf: &[u8], page: u32, max_side: u32) -> Result<Vec<u8>> {
	check_side(max_side)?;
	render(page_of(&open(pdf)?, page)?, max_side)
}

/// Renders a page for a vision model that reads small print best in pieces: PNGs from top to
/// bottom that together cover the page once, each about as tall as wide and of about
/// `tile_pixels` pixels. A page wider than tall is one piece. The page is cut between lines
/// of text where there is room near an even split.
pub fn render_tiles(pdf: &[u8], page: u32, tile_pixels: u32) -> Result<Vec<Vec<u8>>> {
	if tile_pixels == 0 {
		return Err(Error::Invalid("tile_pixels must not be 0".into()));
	}
	let doc = open(pdf)?;
	let target = page_of(&doc, page)?;
	let (width, height) = target.render_dimensions();
	let count = tiles::count(width, height);
	let side = tiles::render_side(width, height, count, tile_pixels, MAX_RENDER_SIDE);
	let png = render(target, side)?;
	if count == 1 {
		return Ok(vec![png]);
	}
	let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
		.map_err(|e| Error::Image(e.to_string()))?;
	tiles::split(&image, count)
}

/// Whether a page shows nothing but paper: no text, drawing or photo, apart from specks and
/// the shadow a scanner leaves along the edges.
pub fn is_blank(pdf: &[u8], page: u32) -> Result<bool> {
	let png = render_png(pdf, page, blank::SIDE)?;
	let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
		.map_err(|e| Error::Image(e.to_string()))?;
	Ok(blank::is_blank(&image.to_rgb8()))
}

/// The text layer, one string per page. A page whose text is empty or mostly not printable
/// (an image-only scan, or a font without a usable ToUnicode map) yields `None`, meaning it
/// needs OCR.
pub fn text_layer(pdf: &[u8]) -> Result<Vec<Option<String>>> {
	Ok(text::extract(&open(pdf)?))
}

/// One PDF per group; each group lists 1-based pages in output order.
pub fn split(pdf: &[u8], groups: &[Vec<u32>]) -> Result<Vec<Vec<u8>>> {
	edit::split(pdf, groups)
}

/// Concatenates in order.
pub fn merge(pdfs: &[&[u8]]) -> Result<Vec<u8>> {
	edit::merge(pdfs)
}

/// Adds `degrees` (a multiple of 90, may be negative) to each listed page's rotation.
pub fn rotate(pdf: &[u8], pages: &[u32], degrees: i32) -> Result<Vec<u8>> {
	edit::rotate(pdf, pages, degrees)
}

/// Removes the listed pages; removing every page is an error.
pub fn delete_pages(pdf: &[u8], pages: &[u32]) -> Result<Vec<u8>> {
	edit::delete_pages(pdf, pages)
}

/// Wraps a PNG, JPEG, GIF or TIFF into a PDF with one page per image, sized to it at 300 dpi.
/// JPEG is embedded as-is (DCTDecode) and shown according to its EXIF orientation; PNG, GIF
/// (its first frame) and TIFF are decoded, flattened onto white if they have transparency,
/// and stored Flate-compressed. Each page of a TIFF becomes a page, its thumbnails do not.
pub fn image_to_pdf(image: &[u8]) -> Result<Vec<u8>> {
	wrap::image_to_pdf(image)
}
