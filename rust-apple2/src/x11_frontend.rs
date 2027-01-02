//! Pixel-accurate X11 window frontend for the 560x192 Apple II framebuffer.
//!
//! Pure-Rust X11 protocol via x11rb (no SDL/OpenGL dependency).

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask, Gcontext, ImageFormat,
    KeyButMask, PropMode, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::cpu6502::Cpu6502;
use crate::disk_menu::{MenuInput, MenuKey};
use crate::machine::Machine;
use crate::video::{Rgb, FB_H, FB_W};

pub struct X11Frontend {
    conn: RustConnection,
    win: Window,
    gc: Gcontext,
    wm_delete: u32,
    width: u16,
    height: u16,
    depth: u8,
    bpp: u8,
    lsb_first: bool,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
    keymap: Vec<[u32; 2]>,
    force_present: bool,
    last_key_release: Option<(u8, u32)>,
}

impl X11Frontend {
    pub fn new(title: &str, scale: u32) -> Result<Self, String> {
        let scale = scale.max(1) as u16;
        let width = (FB_W as u16) * scale;
        let height = (FB_H as u16) * 2 * scale; // vertical 2x for 4:3-ish aspect

        let (conn, screen_num) = x11rb::connect(None).map_err(|e| format!("X11 connect: {e}"))?;
        let setup = conn.setup();
        let screen = &setup.roots[screen_num];
        let root = screen.root;
        let depth = screen.root_depth;

        let visual = screen
            .allowed_depths
            .iter()
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.visual_id == screen.root_visual)
            .ok_or_else(|| "X11: root visual not found".to_string())?;
        let red_mask = visual.red_mask;
        let green_mask = visual.green_mask;
        let blue_mask = visual.blue_mask;

        let pixfmt = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == depth)
            .ok_or_else(|| "X11: pixmap format for root depth not found".to_string())?;
        let bpp = pixfmt.bits_per_pixel;
        let lsb_first = matches!(setup.image_byte_order, x11rb::protocol::xproto::ImageOrder::LSB_FIRST);

        let win = conn.generate_id().map_err(|e| e.to_string())?;
        let gc = conn.generate_id().map_err(|e| e.to_string())?;

        let event_mask = EventMask::EXPOSURE
            | EventMask::KEY_PRESS
            | EventMask::KEY_RELEASE
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::FOCUS_CHANGE;
        conn.create_window(
            depth,
            win,
            root,
            0,
            0,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .background_pixel(screen.black_pixel)
                .event_mask(event_mask),
        )
        .map_err(|e| format!("X11 create window: {e}"))?;

        conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        )
        .map_err(|e| e.to_string())?;

        let wm_delete_reply = conn
            .intern_atom(false, b"WM_DELETE_WINDOW")
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        let wm_protocols_reply = conn
            .intern_atom(false, b"WM_PROTOCOLS")
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        let wm_delete = wm_delete_reply.atom;
        conn.change_property32(
            PropMode::REPLACE,
            win,
            wm_protocols_reply.atom,
            AtomEnum::ATOM,
            &[wm_delete],
        )
        .map_err(|e| e.to_string())?;

        conn.create_gc(gc, win, &CreateGCAux::new().graphics_exposures(0))
            .map_err(|e| format!("X11 create gc: {e}"))?;

        // Build a keycode -> (unshifted keysym, shifted keysym) map.
        let min_keycode = setup.min_keycode;
        let max_keycode = setup.max_keycode;
        let count = max_keycode - min_keycode + 1;
        let reply = conn
            .get_keyboard_mapping(min_keycode, count)
            .map_err(|e| format!("X11 keyboard mapping: {e}"))?
            .reply()
            .map_err(|e| format!("X11 keyboard mapping reply: {e}"))?;
        let per = reply.keysyms_per_keycode as usize;
        let mut keymap = vec![[0u32; 2]; 256];
        for kc in min_keycode..=max_keycode {
            let idx = (kc - min_keycode) as usize * per;
            let mut pair = [0u32; 2];
            if idx < reply.keysyms.len() {
                pair[0] = reply.keysyms[idx];
            }
            if per > 1 && idx + 1 < reply.keysyms.len() {
                pair[1] = reply.keysyms[idx + 1];
            }
            if (kc as usize) < keymap.len() {
                keymap[kc as usize] = pair;
            }
        }

        conn.map_window(win).map_err(|e| e.to_string())?;
        conn.flush().map_err(|e| e.to_string())?;

        Ok(Self {
            conn,
            win,
            gc,
            wm_delete,
            width,
            height,
            depth,
            bpp,
            lsb_first,
            red_mask,
            green_mask,
            blue_mask,
            keymap,
            force_present: true,
            last_key_release: None,
        })
    }

    fn keysym(&self, keycode: u8, shift: bool) -> u32 {
        let pair = self.keymap.get(keycode as usize).copied().unwrap_or([0, 0]);
        if shift && pair[1] != 0 {
            pair[1]
        } else {
            pair[0]
        }
    }

    fn encode_channel(&self, value: u8, mask: u32) -> u32 {
        if mask == 0 {
            return 0;
        }
        let width = mask.count_ones();
        let shift = mask.trailing_zeros();
        let max = if width >= 32 { u32::MAX } else { (1u32 << width) - 1 };
        let v = ((value as u32 * max + 127) / 255) & max;
        (v << shift) & mask
    }

    fn encode_rgb(&self, rgb: Rgb) -> u32 {
        self.encode_channel(rgb[0], self.red_mask)
            | self.encode_channel(rgb[1], self.green_mask)
            | self.encode_channel(rgb[2], self.blue_mask)
    }

    /// Upload the 560x192 framebuffer to the window, scaling it for display.
    pub fn present(&mut self, fb: &[Rgb]) -> Result<(), String> {
        if fb.len() != FB_W * FB_H {
            return Err("X11 present: wrong framebuffer size".into());
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let bytes_per_pixel = (self.bpp as usize + 7) / 8;
        let row_bytes = w * bytes_per_pixel;
        let mut data = vec![0u8; row_bytes * h];
        let scale_x = (w / FB_W).max(1);
        let scale_y = (h / (FB_H * 2)).max(1) * 2;

        for wy in 0..h {
            let sy = (wy / scale_y).min(FB_H - 1);
            let src_row = &fb[sy * FB_W..(sy + 1) * FB_W];
            let row_start = wy * row_bytes;
            for wx in 0..w {
                let sx = (wx / scale_x).min(FB_W - 1);
                let pixel = self.encode_rgb(src_row[sx]);
                let off = row_start + wx * bytes_per_pixel;
                match bytes_per_pixel {
                    4 => {
                        let bytes = if self.lsb_first {
                            pixel.to_le_bytes()
                        } else {
                            pixel.to_be_bytes()
                        };
                        data[off..off + 4].copy_from_slice(&bytes);
                    }
                    3 => {
                        let bytes = if self.lsb_first {
                            pixel.to_le_bytes()
                        } else {
                            pixel.to_be_bytes()
                        };
                        data[off..off + 3].copy_from_slice(&bytes[..3]);
                    }
                    _ => return Err(format!("X11: unsupported {} bits per pixel", self.bpp)),
                }
            }
        }

        self.conn
            .put_image(
                ImageFormat::Z_PIXMAP,
                self.win,
                self.gc,
                self.width,
                self.height,
                0,
                0,
                0,
                self.depth,
                &data,
            )
            .map_err(|e| format!("X11 put_image: {e}"))?;
        self.conn.flush().map_err(|e| format!("X11 flush: {e}"))?;
        self.force_present = false;
        Ok(())
    }

    /// Poll all pending X11 events. Returns true if the user requested quit.
    pub fn poll_events(
        &mut self,
        machine: &mut Machine,
        cpu: &mut Cpu6502,
        disk_request: &mut Option<usize>,
    ) -> Result<bool, String> {
        let mut quit = false;
        while let Some(event) = self.conn.poll_for_event().map_err(|e| e.to_string())? {
            match event {
                Event::ClientMessage(ev) => {
                    let data = ev.data.as_data32();
                    if ev.format == 32 && ev.window == self.win && data[0] == self.wm_delete {
                        quit = true;
                    }
                }
                Event::DestroyNotify(_) => quit = true,
                Event::Expose(_) => self.force_present = true,
                Event::KeyRelease(ev) => {
                    self.last_key_release = Some((ev.detail, ev.time));
                }
                Event::KeyPress(ev) => {
                    if let Some((code, time)) = self.last_key_release.take() {
                        // X11 auto-repeat is delivered as KeyRelease+KeyPress
                        // with the same keycode and timestamp. The Apple II+
                        // keyboard does not auto-repeat, so ignore them.
                        if code == ev.detail && time == ev.time {
                            continue;
                        }
                    }
                    let shift = ev.state.contains(KeyButMask::SHIFT);
                    let ctrl = ev.state.contains(KeyButMask::CONTROL);
                    let sym = self.keysym(ev.detail, shift);
                    if sym == 0xFFBF {
                        // F2: toggle green monochrome monitor.
                        machine.toggle_monitor();
                        continue;
                    }
                    if sym == 0xFFC7 {
                        // F10: choose disk image for Drive 1.
                        *disk_request = Some(0);
                        continue;
                    }
                    if sym == 0xFFC8 {
                        // F11: choose disk image for Drive 2.
                        *disk_request = Some(1);
                        continue;
                    }
                    if sym == 0xFFC9 {
                        // F12: Apple II soft reset (matches the Arduino sketch).
                        cpu.soft_reset(machine);
                        continue;
                    }
                    if ctrl && sym == b']' as u32 {
                        quit = true;
                        continue;
                    }
                    if let Some(mut code) = keysym_to_apple(sym) {
                        if ctrl {
                            if (b'a'..=b'z').contains(&code) {
                                code &= 0x1F;
                            } else if (b'A'..=b'Z').contains(&code) {
                                code &= 0x1F;
                            }
                        } else if (b'a'..=b'z').contains(&code) {
                            code -= 0x20;
                        }
                        machine.set_key(code);
                    }
                }
                Event::MappingNotify(_) => {
                    // Keymap changed; a restart refreshes it, ignore for now.
                }
                _ => {}
            }
        }
        Ok(quit)
    }

    pub fn force_present(&self) -> bool {
        self.force_present
    }

    /// Poll one menu key while the disk-selection screen is active.
    pub fn poll_menu_input(&mut self) -> Result<Option<MenuInput>, String> {
        while let Some(event) = self.conn.poll_for_event().map_err(|e| e.to_string())? {
            match event {
                Event::ClientMessage(ev) => {
                    let data = ev.data.as_data32();
                    if ev.format == 32 && ev.window == self.win && data[0] == self.wm_delete {
                        return Ok(Some(MenuInput::Quit));
                    }
                }
                Event::DestroyNotify(_) => return Ok(Some(MenuInput::Quit)),
                Event::Expose(_) => self.force_present = true,
                Event::KeyPress(ev) => {
                    let shift = ev.state.contains(KeyButMask::SHIFT);
                    let ctrl = ev.state.contains(KeyButMask::CONTROL);
                    let sym = self.keysym(ev.detail, shift);
                    if ctrl && sym == b']' as u32 {
                        return Ok(Some(MenuInput::Quit));
                    }
                    let key = match sym {
                        0xFF51 => Some(MenuKey::Left),
                        0xFF52 => Some(MenuKey::Up),
                        0xFF53 => Some(MenuKey::Right),
                        0xFF54 => Some(MenuKey::Down),
                        0xFF0D | 0xFF8D => Some(MenuKey::Enter),
                        0xFF1B => Some(MenuKey::Escape),
                        0x31..=0x39 => Some(MenuKey::Digit((sym - 0x30) as u8)),
                        0xFFB1..=0xFFB9 => Some(MenuKey::Digit((sym - 0xFFB0) as u8)),
                        _ => None,
                    };
                    if let Some(key) = key {
                        return Ok(Some(MenuInput::Key(key)));
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }
}

fn keysym_to_apple(sym: u32) -> Option<u8> {
    match sym {
        0xFF0D | 0xFF8D => Some(0x0D), // Return / KP_Enter
        0xFF08 => Some(0x08),          // Backspace -> Apple left arrow
        0xFF1B => Some(0x1B),          // Escape
        0xFF51 => Some(0x08),          // Left arrow -> Apple left arrow
        0xFF53 => Some(0x15),          // Right arrow -> Apple right arrow
        0x20..=0x7E => Some(sym as u8),
        _ => None,
    }
}
