//! A plain, printable A4 report.
//!
//! It uses Helvetica, which every PDF reader provides, so no font is embedded. That limits text to
//! Western European characters. Anything else becomes a question mark, and the report says so.

use jiff::civil::Date;
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use slothbar_core::units::UnitFormat;

use super::{Report, percent, utc_text};
use crate::usage::Usage;

const WIDTH: f32 = 595.0;
const HEIGHT: f32 = 842.0;
const MARGIN: f32 = 48.0;
const ROW: f32 = 16.0;
const BOTTOM: f32 = MARGIN + 24.0;

const REGULAR: Name<'static> = Name(b"F1");
const BOLD: Name<'static> = Name(b"F2");

type Color = [f32; 3];
const INK: Color = [0.106, 0.141, 0.129];
const MUTED: Color = [0.298, 0.341, 0.322];
const LINE: Color = [0.835, 0.820, 0.769];
const DOWN: Color = [0.082, 0.310, 0.686];
const UP: Color = [0.847, 0.376, 0.290];

/// Column edges. The first column is aligned to the left and the others end at their edge.
const COLUMNS: [f32; 6] = [MARGIN, 238.0, 308.0, 378.0, 474.0, WIDTH - MARGIN];
/// Where the bars start, and the length of the longest.
const BAR: (f32, f32) = (124.0, 64.0);

struct Canvas {
    pages: Vec<Content>,
    y: f32,
    replaced: bool,
}

impl Canvas {
    fn new() -> Self {
        Self {
            pages: vec![Content::new()],
            y: HEIGHT - MARGIN,
            replaced: false,
        }
    }

    fn page(&mut self) -> &mut Content {
        if self.pages.is_empty() {
            self.pages.push(Content::new());
        }
        let last = self.pages.len() - 1;
        &mut self.pages[last]
    }

    fn text(&mut self, x: f32, font: Name<'_>, size: f32, color: Color, text: &str) {
        let y = self.y;
        self.text_at(x, y, font, size, color, text);
    }

    fn text_at(&mut self, x: f32, y: f32, font: Name<'_>, size: f32, color: Color, text: &str) {
        let (bytes, replaced) = encode(text);
        self.replaced |= replaced;
        self.page()
            .set_fill_rgb(color[0], color[1], color[2])
            .begin_text()
            .set_font(font, size)
            .next_line(x, y)
            .show(Str(&bytes))
            .end_text();
    }

    fn text_ending_at(&mut self, x: f32, font: Name<'_>, size: f32, color: Color, text: &str) {
        // Bold letters are wider by about this much.
        let wider = if font == BOLD { 1.06 } else { 1.0 };
        self.text(x - width(text, size) * wider, font, size, color, text);
    }

    fn rule(&mut self, offset: f32) {
        let y = self.y + offset;
        self.page()
            .set_stroke_rgb(LINE[0], LINE[1], LINE[2])
            .set_line_width(0.5)
            .move_to(MARGIN, y)
            .line_to(WIDTH - MARGIN, y)
            .stroke();
    }

    fn bar(&mut self, x: f32, length: f32, color: Color) {
        if length > 0.0 {
            let y = self.y;
            self.page()
                .set_fill_rgb(color[0], color[1], color[2])
                .rect(x, y, length, 6.0)
                .fill_nonzero();
        }
    }

    /// Moves down, and starts a page if `needed` points do not fit. Returns whether it did.
    fn advance(&mut self, by: f32, needed: f32) -> bool {
        self.y -= by;
        if self.y - needed >= BOTTOM {
            return false;
        }
        self.pages.push(Content::new());
        self.y = HEIGHT - MARGIN;
        true
    }
}

pub(super) fn render(report: &Report, units: UnitFormat) -> Vec<u8> {
    let mut canvas = Canvas::new();
    heading(&mut canvas, report, units);

    canvas.advance(34.0, ROW * 3.0);
    canvas.text(MARGIN, BOLD, 12.0, INK, "By adapter");
    canvas.advance(ROW + 2.0, ROW * 2.0);
    let headers = |first| [first, "Download", "Upload", "Total", "Total in bytes", ""];
    table_head(&mut canvas, headers("Adapter"));
    for source in report.sources() {
        if canvas.advance(ROW, 0.0) {
            table_head(&mut canvas, headers("Adapter"));
            canvas.advance(ROW, 0.0);
        }
        let name = shortened(&source.name, COLUMNS[1] - MARGIN - 60.0);
        canvas.text(MARGIN, REGULAR, 9.0, INK, &name);
        amounts(&mut canvas, &source.usage, units);
    }

    canvas.advance(34.0, ROW * 3.0);
    canvas.text(MARGIN, BOLD, 12.0, INK, "By day");
    canvas.advance(ROW + 2.0, ROW * 2.0);
    let headers = [
        "Day",
        "Download",
        "Upload",
        "Total",
        "Total in bytes",
        "Known",
    ];
    table_head(&mut canvas, headers);
    let largest = report.parts.iter().map(|part| part.total().total()).max();
    let largest = largest.unwrap_or(0).max(1) as f32;
    for part in &report.parts {
        if canvas.advance(ROW, 0.0) {
            table_head(&mut canvas, headers);
            canvas.advance(ROW, 0.0);
        }
        let day = part.period.first_day.strftime("%a %-d %b %Y").to_string();
        canvas.text(MARGIN, REGULAR, 9.0, INK, &day);
        let known = part
            .coverage
            .known_share()
            .map_or_else(|| "-".to_owned(), |share| format!("{}%", percent(share)));
        canvas.text_ending_at(COLUMNS[5], REGULAR, 9.0, MUTED, &known);
        if part.sources.is_empty() {
            canvas.text_ending_at(COLUMNS[4], REGULAR, 9.0, MUTED, "Not measured");
            continue;
        }
        let total = part.total();
        let length = |bytes: u64| bytes as f32 / largest * BAR.1;
        canvas.bar(BAR.0, length(total.received), DOWN);
        canvas.bar(
            BAR.0 + length(total.received),
            length(total.transmitted),
            UP,
        );
        amounts(&mut canvas, &total, units);
    }
    notes(&mut canvas, report, units);
    finish(canvas, report)
}

fn heading(canvas: &mut Canvas, report: &Report, units: UnitFormat) {
    canvas.y -= 18.0;
    let title = shortened(&report.title, 380.0);
    canvas.text(MARGIN, BOLD, 20.0, INK, &format!("Data usage: {title}"));
    canvas.advance(20.0, 0.0);
    let long = |day: Date| day.strftime("%-d %B %Y").to_string();
    let period = format!(
        "{} to {}, {}",
        long(report.period.first_day),
        long(report.period.last_day()),
        report.calendar.zone_name()
    );
    canvas.text(MARGIN, REGULAR, 11.0, MUTED, &period);

    canvas.advance(38.0, 0.0);
    let total = report.total();
    let columns = [
        ("Download", total.received, DOWN),
        ("Upload", total.transmitted, UP),
        ("Total", total.total(), INK),
    ];
    for (index, (label, bytes, color)) in columns.into_iter().enumerate() {
        let x = MARGIN + index as f32 * 166.0;
        let y = canvas.y;
        canvas.text(x, BOLD, 18.0, color, &units.bytes(bytes));
        canvas.text_at(x, y + 20.0, REGULAR, 9.0, MUTED, label);
        let exact = format!("{} bytes", grouped(bytes));
        canvas.text_at(x, y - 13.0, REGULAR, 8.0, MUTED, &exact);
    }
    canvas.advance(13.0, 0.0);
}

fn table_head(canvas: &mut Canvas, headers: [&str; 6]) {
    canvas.text(MARGIN, BOLD, 8.5, MUTED, headers[0]);
    for (x, header) in COLUMNS.into_iter().zip(headers).skip(1) {
        canvas.text_ending_at(x, BOLD, 8.5, MUTED, header);
    }
    canvas.rule(-5.0);
}

fn amounts(canvas: &mut Canvas, usage: &Usage, units: UnitFormat) {
    let total = usage.total();
    for (x, text) in [
        (COLUMNS[1], units.bytes(usage.received)),
        (COLUMNS[2], units.bytes(usage.transmitted)),
        (COLUMNS[3], units.bytes(total)),
        (COLUMNS[4], grouped(total)),
    ] {
        canvas.text_ending_at(x, REGULAR, 9.0, INK, &text);
    }
}

fn notes(canvas: &mut Canvas, report: &Report, units: UnitFormat) {
    let coverage = &report.coverage;
    let hours = |duration: std::time::Duration| duration.as_secs_f64() / 3600.0;
    let mut lines = vec![format!(
        "Measured for {:.1} hours. The computer was asleep or off for {:.1} hours, and {:.1} hours \
         are missing.",
        hours(coverage.measured),
        hours(coverage.off),
        hours(coverage.missing()),
    )];
    lines.push(
        "Known is the share of the time that was measured, or in which the computer was off. \
         Traffic in the missing time is not included."
            .to_owned(),
    );
    let uncertain = report.total().uncertain;
    if uncertain > 0 {
        lines.push(format!(
            "Old history is stored per hour or day, so up to {} may belong to the day before or \
             after.",
            units.bytes(uncertain)
        ));
    }
    if canvas.replaced {
        lines.push(
            "Some characters in names cannot be shown here. The CSV and JSON exports contain them."
                .to_owned(),
        );
    }
    canvas.advance(28.0, lines.len() as f32 * 12.0);
    for line in lines {
        canvas.text(MARGIN, REGULAR, 8.0, MUTED, &line);
        canvas.advance(12.0, 0.0);
    }
}

fn finish(mut canvas: Canvas, report: &Report) -> Vec<u8> {
    let (catalog, tree, info) = (Ref::new(1), Ref::new(2), Ref::new(3));
    let (regular, bold) = (Ref::new(4), Ref::new(5));
    let count = canvas.pages.len();
    let made = format!("Made by SlothBar on {}", utc_text(report.generated_at));
    let mut pdf = Pdf::new();
    let mut next = 6;
    let mut kids = Vec::with_capacity(count);
    for (index, mut content) in std::mem::take(&mut canvas.pages).into_iter().enumerate() {
        let (page_id, content_id) = (Ref::new(next), Ref::new(next + 1));
        next += 2;
        kids.push(page_id);
        let number = format!("Page {} of {count}", index + 1);
        content.set_fill_rgb(MUTED[0], MUTED[1], MUTED[2]);
        for (x, text) in [
            (MARGIN, &made),
            (WIDTH - MARGIN - width(&number, 8.0), &number),
        ] {
            content
                .begin_text()
                .set_font(REGULAR, 8.0)
                .next_line(x, MARGIN - 12.0)
                .show(Str(&encode(text).0))
                .end_text();
        }
        let mut page = pdf.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, WIDTH, HEIGHT))
            .parent(tree)
            .contents(content_id);
        page.resources()
            .fonts()
            .pair(REGULAR, regular)
            .pair(BOLD, bold);
        page.finish();
        pdf.stream(content_id, &content.finish());
    }
    let count = i32::try_from(count).unwrap_or(i32::MAX);
    pdf.pages(tree).kids(kids).count(count);
    pdf.catalog(catalog).pages(tree).lang(TextStr("en"));
    pdf.document_info(info)
        .title(TextStr("Data usage"))
        .producer(TextStr("SlothBar"));
    for (id, name) in [(regular, &b"Helvetica"[..]), (bold, &b"Helvetica-Bold"[..])] {
        pdf.type1_font(id)
            .base_font(Name(name))
            .encoding_predefined(Name(b"WinAnsiEncoding"));
    }
    pdf.finish()
}

/// Converts to the font's encoding. The second value says whether a character was replaced.
fn encode(text: &str) -> (Vec<u8>, bool) {
    let mut replaced = false;
    let bytes = text
        .chars()
        .map(|character| match u8::try_from(character) {
            Ok(byte @ (0x20..=0x7e | 0xa0..)) => byte,
            _ => {
                replaced = true;
                b'?'
            }
        })
        .collect();
    (bytes, replaced)
}

fn shortened(text: &str, room: f32) -> String {
    let mut text = text.to_owned();
    if width(&text, 9.0) <= room {
        return text;
    }
    while !text.is_empty() && width(&text, 9.0) > room - 8.0 {
        text.pop();
    }
    text + "..."
}

/// 1234567 as "1,234,567".
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() * 4 / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Widths of Helvetica from space to tilde, in thousandths of the font size.
#[rustfmt::skip]
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// The width of regular text in points.
fn width(text: &str, size: f32) -> f32 {
    let thousandths: u32 = encode(text)
        .0
        .iter()
        .map(|byte| {
            let index = usize::from(byte.saturating_sub(0x20));
            u32::from(HELVETICA.get(index).copied().unwrap_or(556))
        })
        .sum();
    thousandths as f32 * size / 1000.0
}

#[cfg(test)]
mod tests {
    use super::super::tests::report;
    use super::*;

    #[test]
    fn numbers_are_grouped() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn the_exact_total_is_in_the_file_and_long_reports_use_more_pages() {
        let text = |days, names: &[&str]| {
            let report = report(days, names);
            let bytes = render(&report, UnitFormat::default());
            (
                String::from_utf8_lossy(&bytes).into_owned(),
                grouped(report.total().total()),
            )
        };
        let (short, total) = text(28, &["Wi-Fi"]);
        assert!(short.starts_with("%PDF-"));
        assert!(short.contains(&total), "{total}");
        assert!(short.contains("Page 1 of 1") && short.contains("Not measured"));
        assert!(!short.contains("Some characters"));
        let (long, total) = text(365, &["Wi-Fi", "\u{4ee5}\u{592a}\u{7f51}"]);
        assert!(long.contains(&total) && long.contains("Page 8 of "));
        assert!(long.contains("Some characters"));
    }
}
