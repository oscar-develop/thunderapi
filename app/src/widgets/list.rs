//! What the lists painted by hand share.

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{Color32, FontId, TextFormat};

/// One line of text cut to `width`, with no line breaks or control characters: titles of any
/// size cost the same to lay out.
pub fn line_job(text: &str, font: FontId, color: Color32, width: f32) -> LayoutJob {
    let max_chars = (width / 3.0).max(1.0) as usize + 1;
    let mut shown = String::with_capacity(max_chars.min(text.len()));
    for c in text.chars().take(max_chars) {
        shown.push(match c {
            '\n' => '↵',
            '\t' => ' ',
            c if c.is_control() => '·',
            c => c,
        });
    }
    let mut job = LayoutJob::single_section(shown, TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    job.break_on_newline = false;
    job
}
