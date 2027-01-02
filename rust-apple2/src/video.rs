//! Apple II text, lo-res, and hi-res video rendering.
//!
//! The framebuffer is the Apple II's 560 x 192 half-dot display format:
//! 40 bytes per scanline, each byte expanded to 14 sub-pixels via the
//! MAME-style 7-bit bit-doubler and artifact-color lookup.  The 560-wide
//! output preserves the half-pixel shift caused by bit 7 of each hi-res byte.
//! Lo-res and text are drawn into the same 560 x 192 pixel buffer.
//!
//! Terminal rendering is a convenience fallback; the X11 frontend presents
//! the full-resolution framebuffer.

use std::fmt::Write;

use crate::generated::{APPLE_FONT, ARTIFACT_LUT};
use crate::machine::{DisplayMode, Machine, MonitorMode};

pub const COLS: usize = 40;
pub const ROWS: usize = 24;
pub const FB_W: usize = 560;
pub const FB_H: usize = 192;

pub type Rgb = [u8; 3];

#[derive(Clone, Copy)]
pub struct Cell {
    pub ch: char,
    pub fg: [u8; 3],
    pub bg: [u8; 3],
}

impl Default for Cell {
    fn default() -> Self {
        Self { ch: ' ', fg: [255, 255, 255], bg: [0, 0, 0] }
    }
}

// Standard Apple II color palette from video.ino (MAME's newer palette is
// similar; these values match the Arduino source's gr_color_rgb table).
pub const APPLE_COLORS: [Rgb; 16] = [
    [0, 0, 0],       // 0 black
    [227, 30, 96],   // 1 red
    [96, 78, 189],   // 2 dark blue
    [255, 68, 253],  // 3 purple
    [0, 163, 96],    // 4 dark green
    [156, 156, 156], // 5 gray
    [20, 207, 253],  // 6 medium blue
    [208, 195, 255], // 7 light blue
    [96, 114, 3],    // 8 brown
    [255, 106, 60],  // 9 orange
    [156, 156, 156], // 10 grey
    [255, 160, 208], // 11 pink
    [20, 245, 60],   // 12 light green
    [208, 221, 141], // 13 yellow
    [114, 255, 208], // 14 aqua
    [255, 255, 255], // 15 white
];

const WHITE: Rgb = [255, 255, 255];
const BLACK_RGB: Rgb = [0, 0, 0];

fn luma(rgb: Rgb) -> u8 {
    ((rgb[0] as u32 * 30 + rgb[1] as u32 * 59 + rgb[2] as u32 * 11) / 100) as u8
}

fn green_phosphor(rgb: Rgb) -> Rgb {
    let l = luma(rgb);
    [
        (l as u32 * 72 / 255) as u8,
        l,
        (l as u32 * 96 / 255) as u8,
    ]
}

fn display_color(m: &Machine, rgb: Rgb) -> Rgb {
    match m.monitor_mode {
        MonitorMode::Color => rgb,
        MonitorMode::Green => green_phosphor(rgb),
    }
}

pub fn text_addr(page2: bool, row: usize, col: usize) -> usize {
    let base = if page2 { 0x800 } else { 0x400 };
    base + (row % 8) * 0x80 + (row / 8) * 0x28 + col
}

#[allow(dead_code)]
pub fn hires_addr(page2: bool, x: usize, y: usize) -> usize {
    let base = if page2 { 0x4000 } else { 0x2000 };
    base + (y & 7) * 0x400 + ((y >> 3) & 7) * 0x80 + (y >> 6) * 0x28 + x
}

// MAME's artifact-color table: 7-bit pixel window -> 4-bit Apple II color,
// duplicated in both nibbles so a 4-bit rotate handles chroma phase.
static DOUBLE_7_BITS: [u16; 128] = {
    let mut a = [0u16; 128];
    let mut i = 1usize;
    while i < 128 {
        a[i] = a[i >> 1] * 4 + ((i as u16) & 1) * 3;
        i += 1;
    }
    a
};

fn rotl4b(n: u8, count: u32) -> u8 {
    let shift = (4 - (count & 3)) & 3;
    (n >> shift) & 0x0F
}

/// Decode an Apple II text-memory byte into (character code, inverse flag).
fn text_code_and_inverse(byte: u8, flash_on: bool) -> (u8, bool) {
    if byte >= 0xA0 {
        (byte & 0x7F, false)
    } else if byte < 0x40 {
        let mut code = byte;
        if code < 0x20 {
            code = code.wrapping_add(0x40);
        }
        (code, true)
    } else if byte < 0x80 {
        let mut code = byte;
        if code > 0x5F {
            code = code.wrapping_sub(0x40);
        }
        (code, flash_on)
    } else {
        // 0x80-0x9F: control-code cells displayed as normal characters.
        let mut code = byte & 0x7F;
        if code < 0x20 {
            code = code.wrapping_add(0x40);
        }
        (code, false)
    }
}

fn glyph_byte(ascii: u8, row: usize) -> u8 {
    let ascii = if ascii.is_ascii_lowercase() {
        ascii - 0x20
    } else {
        ascii
    };
    if !(0x20..=0x7E).contains(&ascii) {
        return 0;
    }
    // AppleFont.c has the glyphs for ] ^ _ shifted one slot later than
    // standard ASCII (0x5D contains '_', 0x5E contains ']', 0x5F contains
    // '^', 0x60 contains '_'). Remap them so the Apple II ] prompt and BASIC
    // punctuation render correctly.
    let font_ascii = match ascii {
        b']' => 0x5E,
        b'^' => 0x5F,
        b'_' => 0x60,
        b'`' => 0x5D,
        _ => ascii,
    };
    let index = 4 + (font_ascii as usize - 0x20) * 8 + row;
    APPLE_FONT.get(index).copied().unwrap_or(0)
}

fn draw_text(m: &Machine, fb: &mut [Rgb], row_start: usize, row_end: usize, flash_on: bool) {
    for row in row_start..row_end {
        for col in 0..COLS {
            let byte = m.ram[text_addr(m.page2, row, col)];
            let (code, inverse) = text_code_and_inverse(byte, flash_on);
            let ascii = if (0x20..=0x7E).contains(&code) {
                code
            } else if code < 0x20 {
                code.wrapping_add(0x40)
            } else {
                b'?'
            };
            for gy in 0..8 {
                let bits = glyph_byte(ascii, gy);
                let y = row * 8 + gy;
                let base = y * FB_W + col * 14;
                for gx in 0..7 {
                    // Font bits 7..1 are the 7 visible columns.
                    let on = (bits & (0x80 >> gx)) != 0;
                    let lit = on ^ inverse;
                    let color = if lit { WHITE } else { BLACK_RGB };
                    let x = base + gx * 2;
                    fb[x] = color;
                    fb[x + 1] = color;
                }
            }
        }
    }
}

fn draw_menu_line(fb: &mut [Rgb], row: usize, text: &str, inverse: bool) {
    let fg = if inverse { BLACK_RGB } else { WHITE };
    let bg = if inverse { WHITE } else { BLACK_RGB };
    let chars: Vec<char> = text.chars().collect();
    for col in 0..COLS {
        let ch = chars.get(col).copied().unwrap_or(' ');
        let ascii = if (' '..='~').contains(&ch) {
            ch as u8
        } else {
            b'?'
        };
        for gy in 0..8 {
            let bits = glyph_byte(ascii, gy);
            let y = row * 8 + gy;
            let base = y * FB_W + col * 14;
            for gx in 0..7 {
                let on = (bits & (0x80 >> gx)) != 0;
                let color = if on { fg } else { bg };
                let x = base + gx * 2;
                fb[x] = color;
                fb[x + 1] = color;
            }
        }
    }
}

/// Render the disk-selection menu into the 560 x 192 framebuffer.
pub fn render_disk_menu(title: &str, rows: &[String], selected: usize) -> Vec<Rgb> {
    let mut fb = vec![BLACK_RGB; FB_W * FB_H];
    draw_menu_line(&mut fb, 0, title, false);
    for (i, row) in rows.iter().take(20).enumerate() {
        draw_menu_line(&mut fb, 2 + i, row, i == selected);
    }
    fb
}

fn draw_lores(m: &Machine, fb: &mut [Rgb], row_start: usize, row_end: usize) {
    for row in row_start..row_end {
        for col in 0..COLS {
            let byte = m.ram[text_addr(m.page2, row, col)];
            let top = (byte & 0x0F) as usize;
            let bottom = (byte >> 4) as usize;
            let y0 = row * 8;
            for gy in 0..8 {
                let color = APPLE_COLORS[if gy < 4 { top } else { bottom }];
                let base = (y0 + gy) * FB_W + col * 14;
                for x in 0..14 {
                    fb[base + x] = color;
                }
            }
        }
    }
}

/// Render one 560-pixel hi-res scanline using the original Apple II artifact
/// color rules, including bit-7 half-pixel shifts across byte boundaries.
fn draw_hires_line(m: &Machine, fb: &mut [Rgb], y: usize) {
    let base_addr = if m.page2 { 0x4000 } else { 0x2000 };
    let line_addr = base_addr
        + (y & 7) * 0x400
        + ((y >> 3) & 7) * 0x80
        + (y >> 6) * 0x28;
    let mut words = [0u16; 40];
    let mut last_output_bit = 0u16;
    for col in 0..COLS {
        let byte = m.ram[line_addr + col];
        let mut word = DOUBLE_7_BITS[(byte & 0x7F) as usize];
        if (byte & 0x80) != 0 {
            word = ((word << 1) + last_output_bit) & 0x3FFF;
        }
        words[col] = word;
        last_output_bit = word >> 13;
    }

    // Context window of 3 bits on each side, matching MAME's
    // render_line_artifact_color().
    let mut w: u32 = (words[0] as u32) << 3;
    let row_base = y * FB_W;
    for col in 0..COLS {
        if col + 1 < COLS {
            w = w.wrapping_add((words[col + 1] as u32) << 17);
        }
        for b in 0..14 {
            let lut = ARTIFACT_LUT[0][(w & 0x7F) as usize];
            let color = rotl4b(lut, (col * 14 + b) as u32) as usize;
            fb[row_base + col * 14 + b] = APPLE_COLORS[color];
            w >>= 1;
        }
    }
}

fn draw_hires(m: &Machine, fb: &mut [Rgb], row_start: usize, row_end: usize) {
    for y in row_start * 8..row_end * 8 {
        draw_hires_line(m, fb, y);
    }
}

fn render_framebuffer_color(m: &Machine, flash_on: bool) -> Vec<Rgb> {
    let mut fb = vec![BLACK_RGB; FB_W * FB_H];
    match m.display_mode() {
        DisplayMode::Text => draw_text(m, &mut fb, 0, ROWS, flash_on),
        DisplayMode::LoRes => draw_lores(m, &mut fb, 0, ROWS),
        DisplayMode::MixedLoRes => {
            draw_lores(m, &mut fb, 0, 20);
            draw_text(m, &mut fb, 20, ROWS, flash_on);
        }
        DisplayMode::HiRes => draw_hires(m, &mut fb, 0, ROWS),
        DisplayMode::MixedHiRes => {
            draw_hires(m, &mut fb, 0, 20);
            draw_text(m, &mut fb, 20, ROWS, flash_on);
        }
    }
    fb
}

/// Render the complete Apple II display into a 560 x 192 RGB framebuffer.
pub fn render_framebuffer(m: &Machine, flash_on: bool) -> Vec<Rgb> {
    let mut fb = render_framebuffer_color(m, flash_on);
    if m.monitor_mode == MonitorMode::Green {
        for pixel in &mut fb {
            *pixel = green_phosphor(*pixel);
        }
    }
    fb
}

fn nearest_palette_index(rgb: Rgb) -> usize {
    for (i, &c) in APPLE_COLORS.iter().enumerate() {
        if c == rgb {
            return i;
        }
    }
    0
}

fn text_cell(byte: u8, flash_on: bool) -> Cell {
    let (code, inverse) = text_code_and_inverse(byte, flash_on);
    let mut c = Cell::default();
    c.ch = if (0x20..=0x7E).contains(&code) {
        code.to_ascii_uppercase() as char
    } else if code < 0x20 {
        code.wrapping_add(0x40) as char
    } else {
        '?'
    };
    if inverse {
        c.fg = BLACK_RGB;
        c.bg = WHITE;
    } else {
        c.fg = WHITE;
        c.bg = BLACK_RGB;
    }
    c
}

fn fill_text(m: &Machine, cells: &mut [Cell], row_start: usize, row_end: usize, flash_on: bool) {
    for row in row_start..row_end {
        for col in 0..COLS {
            let byte = m.ram[text_addr(m.page2, row, col)];
            let mut cell = text_cell(byte, flash_on);
            cell.fg = display_color(m, cell.fg);
            cell.bg = display_color(m, cell.bg);
            cells[row * COLS + col] = cell;
        }
    }
}

fn fill_lores(m: &Machine, cells: &mut [Cell], row_start: usize, row_end: usize) {
    for row in row_start..row_end {
        for col in 0..COLS {
            let byte = m.ram[text_addr(m.page2, row, col)];
            let top = (byte & 0x0F) as usize;
            let bottom = (byte >> 4) as usize;
            cells[row * COLS + col] = Cell {
                ch: '▀',
                fg: display_color(m, APPLE_COLORS[top]),
                bg: display_color(m, APPLE_COLORS[bottom]),
            };
        }
    }
}

/// Terminal fallback for hi-res: reduce each 14x8 half-dot cell to its most
/// common non-black Apple II color.  X11 uses the full framebuffer instead.
fn fill_hires_cells(m: &Machine, cells: &mut [Cell], row_start: usize, row_end: usize, flash_on: bool) {
    let fb = render_framebuffer_color(m, flash_on);
    for row in row_start..row_end {
        for col in 0..COLS {
            let mut counts = [0u32; 16];
            for y in row * 8..(row + 1) * 8 {
                for x in col * 14..(col + 1) * 14 {
                    let idx = nearest_palette_index(fb[y * FB_W + x]);
                    if idx != 0 {
                        counts[idx] += 1;
                    }
                }
            }
            let mut best = 0usize;
            let mut best_count = 0u32;
            for (i, &n) in counts.iter().enumerate().skip(1) {
                if n > best_count {
                    best = i;
                    best_count = n;
                }
            }
            cells[row * COLS + col] = Cell {
                ch: ' ',
                fg: display_color(m, WHITE),
                bg: display_color(m, APPLE_COLORS[best]),
            };
        }
    }
}

pub fn render_cells(m: &Machine, flash_on: bool) -> Vec<Cell> {
    let mut cells = vec![Cell::default(); COLS * ROWS];
    match m.display_mode() {
        DisplayMode::Text => fill_text(m, &mut cells, 0, ROWS, flash_on),
        DisplayMode::LoRes => fill_lores(m, &mut cells, 0, ROWS),
        DisplayMode::MixedLoRes => {
            fill_lores(m, &mut cells, 0, 20);
            fill_text(m, &mut cells, 20, ROWS, flash_on);
        }
        DisplayMode::HiRes => fill_hires_cells(m, &mut cells, 0, ROWS, flash_on),
        DisplayMode::MixedHiRes => {
            fill_hires_cells(m, &mut cells, 0, 20, flash_on);
            fill_text(m, &mut cells, 20, ROWS, flash_on);
        }
    }
    cells
}

/// Plain-text snapshot useful for headless runs and automated tests.
pub fn screen_text(m: &Machine, flash_on: bool) -> String {
    let cells = render_cells(m, flash_on);
    let mut out = String::new();
    for row in 0..ROWS {
        for col in 0..COLS {
            let c = cells[row * COLS + col];
            if c.ch == ' ' && (c.bg != BLACK_RGB || c.fg != WHITE) {
                out.push('#');
            } else {
                out.push(c.ch);
            }
        }
        out.push('\n');
    }
    out
}

/// ANSI truecolor terminal frame using the alternate screen cursor home.
pub fn render_ansi(m: &Machine, flash_on: bool) -> String {
    let cells = render_cells(m, flash_on);
    let mut out = String::with_capacity(COLS * ROWS * 24);
    out.push_str("\x1b[H");
    let mut cur_fg: Option<[u8; 3]> = None;
    let mut cur_bg: Option<[u8; 3]> = None;
    for row in 0..ROWS {
        for col in 0..COLS {
            let c = cells[row * COLS + col];
            if cur_fg != Some(c.fg) || cur_bg != Some(c.bg) {
                let _ = write!(
                    out,
                    "\x1b[38;2;{};{};{};48;2;{};{};{}m",
                    c.fg[0], c.fg[1], c.fg[2], c.bg[0], c.bg[1], c.bg[2]
                );
                cur_fg = Some(c.fg);
                cur_bg = Some(c.bg);
            }
            out.push(c.ch);
        }
        out.push_str("\x1b[0m\r\n");
        cur_fg = None;
        cur_bg = None;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Machine;

    #[test]
    fn hires_white_run_and_black() {
        let mut m = Machine::new();
        m.text_mode = false;
        m.hires = true;
        m.mixed_mode = false;
        // All 0x7f (bits 0-6 on) should produce white, not black.
        for y in 0..192 {
            let addr = 0x2000 + (y & 7) * 0x400 + ((y >> 3) & 7) * 0x80 + (y >> 6) * 0x28;
            for col in 0..40 {
                m.ram[addr + col] = 0x7F;
            }
        }
        let fb = render_framebuffer(&m, false);
        assert_eq!(fb[0], [255, 255, 255]);
        assert_eq!(fb[10], [255, 255, 255]);
        assert_eq!(fb[FB_W + 20], [255, 255, 255]);
        assert!(fb.iter().all(|&p| p == [255, 255, 255]));
        // Empty page is black.
        let mut m2 = Machine::new();
        m2.text_mode = false;
        m2.hires = true;
        m2.mixed_mode = false;
        let fb2 = render_framebuffer(&m2, false);
        assert!(fb2.iter().all(|&p| p == [0, 0, 0]));
    }

    #[test]
    fn hires_bit7_phase_and_color() {
        let mut m = Machine::new();
        m.text_mode = false;
        m.hires = true;
        m.mixed_mode = false;
        // Single lit bit in the first byte, palette bit clear.
        m.ram[0x2000] = 0x01;
        let fb = render_framebuffer(&m, false);
        // Pixel 0 is black due to left-edge context, but a color must appear.
        let colored = fb[0..28].iter().any(|&p| p != [0, 0, 0]);
        assert!(colored);
    }

    #[test]
    fn lowercase_glyphs_render_as_uppercase() {
        assert_eq!(glyph_byte(b'a', 0), glyph_byte(b'A', 0));
        assert_eq!(glyph_byte(b'z', 7), glyph_byte(b'Z', 7));
    }

    #[test]
    fn bracket_glyph_is_mapped_to_right_bracket() {
        // Font slot 0x5E is the right-bracket glyph in AppleFont.c.
        assert_eq!(glyph_byte(b']', 0), 0x7C);
        assert_eq!(glyph_byte(b']', 6), 0x7C);
        assert_eq!(glyph_byte(b'^', 2), 0x10);
        assert_eq!(glyph_byte(b'_', 7), 0xFE);
    }

    #[test]
    fn green_monitor_maps_colors_to_green() {
        let mut m = Machine::new();
        for col in 0..COLS {
            m.ram[text_addr(false, 0, col)] = 0xC1; // 'A'
        }
        m.toggle_monitor();
        assert_eq!(m.monitor_mode, MonitorMode::Green);
        let fb = render_framebuffer(&m, false);
        let lit = fb[0..14].iter().copied().find(|&p| p != BLACK_RGB);
        let lit = lit.expect("text glyph should have lit pixels");
        assert!(lit[1] > lit[0] && lit[1] > lit[2]);
        assert!(fb.iter().all(|p| p[1] >= p[0] && p[1] >= p[2]));

        let cells = render_cells(&m, false);
        assert!(cells[0].fg[1] > cells[0].fg[0]);
        assert_eq!(cells[0].bg, BLACK_RGB);
    }

    #[test]
    fn disk_menu_selected_row_is_inverse() {
        let rows = vec![" 1. A.DSK".to_string(), " 2. B.DSK".to_string()];
        let fb = render_disk_menu("CHOOSE", &rows, 1);
        // Entries start at row 2; row 3 is the selected second entry.
        let unselected_bg = fb[2 * 8 * FB_W + 39 * 14];
        let selected_bg = fb[3 * 8 * FB_W + 39 * 14];
        assert_eq!(unselected_bg, BLACK_RGB);
        assert_eq!(selected_bg, WHITE);
        let selected_has_black_glyph = (3 * 8..4 * 8)
            .any(|y| fb[y * FB_W..(y + 1) * FB_W].iter().any(|&p| p == BLACK_RGB));
        assert!(selected_has_black_glyph);
    }

    #[test]
    fn mixed_hires_has_text_bottom() {
        let mut m = Machine::new();
        m.text_mode = false;
        m.hires = true;
        m.mixed_mode = true;
        for col in 0..40 {
            m.ram[text_addr(false, 20, col)] = 0xC1; // 'A'
        }
        let fb = render_framebuffer(&m, false);
        let top_black = fb[..160 * FB_W].iter().all(|&p| p == [0, 0, 0]);
        let bottom_has_white = fb[160 * FB_W..].iter().any(|&p| p == WHITE);
        assert!(top_black);
        assert!(bottom_has_white);
    }
}
