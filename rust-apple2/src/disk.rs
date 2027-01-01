//! Disk II controller emulation.
//!
//! Ported from the Arduino sketch's `disk.ino` / Disk II I/O handlers.
//! Images are converted from 143360-byte DOS/ProDOS `.dsk` files into the
//! 6-and-2 nibble buffer used by the original emulator. Raw 35-track `.nib`
//! images (35 * 0x1A00 bytes) are also accepted.

use std::fs;
use std::path::Path;

use crate::generated::{DISKWIT, DOSPOS, PRODOSPOS};
#[cfg(test)]
use crate::generated::LUET;

const TRACKS: usize = 35;
const SECTORS: usize = 16;
const RAW_DSK_SIZE: usize = TRACKS * SECTORS * 256; // 143360
const RAW_NIB_SIZE: usize = TRACKS * 0x1A00; // 233472
const TRACK_SIZE: usize = 0x1A00; // 6656 bytes
const EFFECTIVE_TRACK_SIZE: u16 = 0x186A; // 6250 bytes

pub struct Drive {
    #[allow(dead_code)]
    pub drive: u8,
    pub typ: u8, // 0 none, 1 DOS, 2 ProDOS, 3 nibble
    pub volume: u8,
    pub phase: u8,
    pub track: u8,
    pub tracksize: u16,
    pub bytepointer: u32,
    pub access: bool, // true = read, false = write
    pub changed: bool,
    pub writeprotected: bool,
    pub data: Vec<u8>,
    pub filename: String,
}

impl Drive {
    fn new(drive: u8) -> Self {
        Self {
            drive,
            typ: 0,
            volume: 254,
            phase: 35 * 2 - 1,
            track: 34,
            tracksize: EFFECTIVE_TRACK_SIZE,
            bytepointer: 0,
            access: true,
            changed: false,
            writeprotected: false,
            data: Vec::new(),
            filename: String::new(),
        }
    }

    #[allow(dead_code)]
    fn reinit(&mut self) {
        self.volume = 254;
        self.track = 34;
        self.phase = 35 * 2 - 1;
        self.bytepointer = 0;
        self.writeprotected = false;
        self.access = true;
        self.changed = false;
    }

    fn offset(&self) -> Option<usize> {
        if self.data.is_empty() {
            return None;
        }
        let off = self.track as usize * TRACK_SIZE + self.bytepointer as usize;
        if off < self.data.len() {
            Some(off)
        } else {
            None
        }
    }
}

pub struct DiskII {
    pub drives: [Drive; 2],
    pub selected: bool, // true = drive 1, false = drive 2
    pub latch: u8,
    pub latch0ee: u8,
    pub motor1: bool,
    pub motor2: bool,
    pub bytebuffer: u8,
}

impl DiskII {
    pub fn new() -> Self {
        Self {
            drives: [Drive::new(1), Drive::new(2)],
            selected: true,
            latch: 0xAA,
            latch0ee: 0,
            motor1: false,
            motor2: false,
            bytebuffer: 0,
        }
    }

    pub fn selected_index(&self) -> usize {
        if self.selected { 0 } else { 1 }
    }

    #[allow(dead_code)]
    pub fn reinit_drive(&mut self, index: usize) {
        self.drives[index].reinit();
        self.latch = 0xAA;
        self.latch0ee = 0;
    }

    pub fn load(&mut self, index: usize, path: &Path) -> Result<(), String> {
        let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        let upper = path.to_string_lossy().to_uppercase();
        let mut drive = Drive::new(if index == 0 { 1 } else { 2 });
        drive.filename = path.to_string_lossy().to_string();

        if bytes.len() == RAW_DSK_SIZE {
            drive.typ = if upper.ends_with(".PO") { 2 } else { 1 };
            drive.tracksize = EFFECTIVE_TRACK_SIZE;
            drive.data = convert_dsk_to_nib(&bytes, drive.typ == 2, drive.volume);
        } else if bytes.len() == RAW_NIB_SIZE {
            drive.typ = 3;
            drive.tracksize = TRACK_SIZE as u16;
            drive.data = bytes;
        } else {
            return Err(format!(
                "{}: unsupported disk image size {} bytes (need 143360-byte .dsk/.po or 233472-byte .nib)",
                path.display(),
                bytes.len()
            ));
        }

        drive.changed = false;
        self.drives[index] = drive;
        Ok(())
    }

    pub fn read(&mut self, addr: u16) -> u8 {
        let low = (addr & 0x0F) as u8;
        match low {
            0x0 | 0x2 | 0x4 | 0x6 => 0x0D,
            0x1 | 0x3 | 0x5 | 0x7 => {
                let phase_addr = low >> 1;
                let di = self.selected_index();
                let d = &mut self.drives[di];
                let i = (d.phase.wrapping_add(1)) & 3;
                if i == phase_addr {
                    if d.phase < (35 * 2 - 1) {
                        d.phase = d.phase.wrapping_add(1);
                        d.track = d.phase >> 1;
                    }
                } else if ((i + 2) & 3) == phase_addr {
                    if d.phase > 0 {
                        d.phase = d.phase.wrapping_sub(1);
                        d.track = d.phase >> 1;
                    }
                }
                0x0D
            }
            0x8 => {
                self.motor1 = false;
                self.motor2 = false;
                0xA0
            }
            0x9 => {
                if self.selected {
                    self.motor1 = true;
                    self.motor2 = false;
                } else {
                    self.motor1 = false;
                    self.motor2 = true;
                }
                0xA0
            }
            0xA => {
                self.selected = true;
                0xA0
            }
            0xB => {
                self.selected = false;
                0xA0
            }
            0xC => self.read_byte_register(),
            0xD => 0xA0,
            0xE => {
                let latch0ee = self.latch0ee;
                let di = self.selected_index();
                let d = &mut self.drives[di];
                d.access = true;
                (if d.writeprotected { 0x80 } else { 0x00 }) | latch0ee
            }
            0xF => {
                let di = self.selected_index();
                let d = &mut self.drives[di];
                d.access = false;
                if di == 0 { 0 } else { 1 }
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        let low = (addr & 0x0F) as u8;
        match low {
            0x0..=0x7 => {}
            0x8 => {
                self.motor1 = false;
                self.motor2 = false;
            }
            0x9 => {
                if self.selected {
                    self.motor1 = true;
                    self.motor2 = false;
                } else {
                    self.motor1 = false;
                    self.motor2 = true;
                }
            }
            0xA => self.selected = true,
            0xB => self.selected = false,
            0xC => {}
            0xD => self.latch = value,
            0xE => {
                let di = self.selected_index();
                self.drives[di].access = true;
            }
            0xF => {
                self.latch0ee = value & 0x1F;
                let di = self.selected_index();
                self.drives[di].access = false;
            }
            _ => {}
        }
    }
}

// Re-implement DiskII::read's $C0EC path cleanly with direct data access.
impl DiskII {
    pub fn read_byte_register(&mut self) -> u8 {
        let di = self.selected_index();
        let d = &mut self.drives[di];
        if d.access {
            self.bytebuffer = d.offset().map(|o| d.data[o]).unwrap_or(0xAA);
        } else {
            let v = self.latch;
            if d.typ != 0 && !d.writeprotected {
                if let Some(o) = d.offset() {
                    d.data[o] = v;
                    d.changed = true;
                }
            }
            self.bytebuffer = v;
        }
        d.bytepointer = d.bytepointer.wrapping_add(1);
        if d.bytepointer >= d.tracksize as u32 {
            d.bytepointer = 0;
        }
        self.bytebuffer
    }
}

fn write_nib(out: &mut [u8], ptr: &mut usize, value: u8) {
    if *ptr < out.len() {
        out[*ptr] = value;
    }
    *ptr += 1;
}

fn convert_dsk_to_nib(raw: &[u8], prodos: bool, volume: u8) -> Vec<u8> {
    let mut out = vec![0xAAu8; RAW_NIB_SIZE];
    let mut secpointer = 0usize;

    let mut nibpointer = 0usize;
    for track in 0..TRACKS {
        for sector in 0..SECTORS {
            let sectorsit = if prodos { PRODOSPOS[sector] } else { DOSPOS[sector] };
            nibpointer = track * TRACK_SIZE + sectorsit as usize * 390;

            write_nib(&mut out, &mut nibpointer, 0x00);
            write_nib(&mut out, &mut nibpointer, 0xD5);
            write_nib(&mut out, &mut nibpointer, 0xAA);
            write_nib(&mut out, &mut nibpointer, 0x96);
            write_nib(&mut out, &mut nibpointer, ((volume >> 1) & 0x55) | 0xAA);
            write_nib(&mut out, &mut nibpointer, (volume & 0x55) | 0xAA);
            write_nib(&mut out, &mut nibpointer, (((track as u8) >> 1) & 0x55) | 0xAA);
            write_nib(&mut out, &mut nibpointer, ((track as u8) & 0x55) | 0xAA);
            write_nib(&mut out, &mut nibpointer, ((sectorsit >> 1) & 0x55) | 0xAA);
            write_nib(&mut out, &mut nibpointer, (sectorsit & 0x55) | 0xAA);
            let chk = volume ^ (track as u8) ^ sectorsit;
            write_nib(&mut out, &mut nibpointer, ((chk >> 1) & 0x55) | 0xAA);
            write_nib(&mut out, &mut nibpointer, (chk & 0x55) | 0xAA);
            write_nib(&mut out, &mut nibpointer, 0xDE);
            write_nib(&mut out, &mut nibpointer, 0xAA);
            write_nib(&mut out, &mut nibpointer, 0xEB);
            write_nib(&mut out, &mut nibpointer, 0x00);
            write_nib(&mut out, &mut nibpointer, 0x01);
            write_nib(&mut out, &mut nibpointer, 0x00);
            write_nib(&mut out, &mut nibpointer, 0x01);
            write_nib(&mut out, &mut nibpointer, 0x00);
            write_nib(&mut out, &mut nibpointer, 0xD5);
            write_nib(&mut out, &mut nibpointer, 0xAA);
            write_nib(&mut out, &mut nibpointer, 0xAD);

            let mut diskzap = [0u8; 256];
            let mut diskhap = [0u8; 256];
            let mut happointer: usize = 2;
            loop {
                for z in 0..0x56usize {
                    happointer = (happointer.wrapping_sub(1)) & 0xFF;
                    let diskbyte = raw[secpointer + happointer];
                    diskzap[z] = (diskzap[z] << 2)
                        | ((diskbyte & 0x01) << 1)
                        | ((diskbyte & 0x02) >> 1);
                    diskhap[happointer] = diskbyte >> 2;
                }
                if happointer == 0 {
                    break;
                }
            }

            for z in (1..=0x56usize).rev() {
                let b = DISKWIT[(diskzap[z] ^ diskzap[z - 1]) as usize];
                write_nib(&mut out, &mut nibpointer, b);
            }
            let b = DISKWIT[(diskzap[0] ^ diskhap[0]) as usize];
            write_nib(&mut out, &mut nibpointer, b);
            for h in 1..256usize {
                let b = DISKWIT[(diskhap[h] ^ diskhap[h - 1]) as usize];
                write_nib(&mut out, &mut nibpointer, b);
            }
            let b = DISKWIT[diskhap[255] as usize];
            write_nib(&mut out, &mut nibpointer, b);
            write_nib(&mut out, &mut nibpointer, 0xDE);
            write_nib(&mut out, &mut nibpointer, 0xAA);
            write_nib(&mut out, &mut nibpointer, 0xEB);

            // Since tracksize is 0x186a (not 0x1a00), use the short gap path.
            write_nib(&mut out, &mut nibpointer, 0x00);
            for _ in 0..5 {
                write_nib(&mut out, &mut nibpointer, 0x01);
                write_nib(&mut out, &mut nibpointer, 0x00);
                write_nib(&mut out, &mut nibpointer, 0x01);
                write_nib(&mut out, &mut nibpointer, 0x00);
            }

            secpointer += 256;
        }

        if (EFFECTIVE_TRACK_SIZE as usize) != TRACK_SIZE {
            for _ in 0..5 {
                write_nib(&mut out, &mut nibpointer, 0x01);
                write_nib(&mut out, &mut nibpointer, 0x00);
            }
            let track_end = (track + 1) * TRACK_SIZE;
            while nibpointer < track_end {
                write_nib(&mut out, &mut nibpointer, 0xAA);
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_sector(nib: &[u8], track: usize, sectorsit: usize) -> [u8; 256] {
        let mut pos = track * TRACK_SIZE + sectorsit * 390 + 23;
        let mut diskbyte = 0u8;
        let mut diskzap = [0u8; 0x56];
        let mut diskhap = [0u8; 256];
        for z in (0..=0x55usize).rev() {
            diskbyte ^= LUET[nib[pos] as usize];
            diskzap[z] = diskbyte;
            pos += 1;
        }
        for h in 0..256 {
            diskbyte ^= LUET[nib[pos] as usize];
            diskhap[h] = diskbyte;
            pos += 1;
        }
        diskbyte ^= LUET[nib[pos] as usize];
        assert_eq!(diskbyte, 0, "6-and-2 checksum mismatch");
        let mut out = [0u8; 256];
        let mut zappointer = 0x56i32;
        for h in 0..256 {
            zappointer -= 1;
            if zappointer < 0 {
                zappointer = 0x55;
            }
            let z = zappointer as usize;
            out[h] = (diskhap[h] << 2) | ((diskzap[z] & 1) << 1) | ((diskzap[z] & 2) >> 1);
            diskzap[z] >>= 2;
        }
        out
    }

    #[test]
    fn converts_dos_sector_round_trip() {
        let mut raw = vec![0u8; RAW_DSK_SIZE];
        for i in 0..256 {
            raw[i] = (i as u8).wrapping_mul(37).wrapping_add(11);
        }
        let nib = convert_dsk_to_nib(&raw, false, 254);
        assert_eq!(nib.len(), RAW_NIB_SIZE);
        let decoded = decode_sector(&nib, 0, DOSPOS[0] as usize);
        assert_eq!(&decoded[..], &raw[..256]);
    }

    #[test]
    fn converts_prodos_sector_round_trip() {
        let mut raw = vec![0u8; RAW_DSK_SIZE];
        for i in 0..256 {
            raw[i] = (i as u8).wrapping_mul(73).wrapping_add(5);
        }
        let nib = convert_dsk_to_nib(&raw, true, 254);
        let decoded = decode_sector(&nib, 0, PRODOSPOS[0] as usize);
        assert_eq!(&decoded[..], &raw[..256]);
    }
}
