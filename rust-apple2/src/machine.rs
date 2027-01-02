//! Apple II/II+ memory map, soft switches, and peripheral glue.
//!
//! Ported from `test_ram.ino`, `cpu6502.ino` (`read6502`/`write6502`),
//! `disk.ino`, `joystick.ino`, and `sound.ino`.

use crate::disk::DiskII;
use crate::generated::{DISKII_ROM, ROM};
use crate::sound::Sound;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Bank {
    Rom,
    Bank1,
    Bank2,
}

pub struct Machine {
    pub ram: Vec<u8>, // 64 KiB: 0x0000-0xBFFF main RAM, 0xC000-0xCFFF = LC bank 2, 0xD000-0xFFFF = LC bank 1
    pub dfswitch: Bank,
    pub dfswitchwr: Bank,

    pub disk: DiskII,

    // Keyboard latch ($C000/$C010).
    pub curkey: u8,

    // Display soft-switch latches.
    pub text_mode: bool,
    pub mixed_mode: bool,
    pub page2: bool,
    pub hires: bool,
    pub monitor_mode: MonitorMode,

    // Game I/O.
    pub button1: bool,
    pub button2: bool,
    pub button3: bool,
    pub paddle_counters: [u16; 4],
    pub paddle_timeouts: [u16; 4],

    // Speaker state (the Arduino toggles pin 8).
    pub speaker_state: bool,
    pub speaker_toggles: u64,
    pub sound: Sound,

    // Monotonic CPU cycle clock, used to timestamp speaker transitions.
    pub cycles: u64,

    // Microsoft SoftCard Z80 in slot 3.  The card is selected/deselected by
    // any access to its slot ROM page ($C300-$C3FF), from either CPU.
    pub z80_active: bool,
    pub z80_cycle_residual: u64,
}

impl Machine {
    pub fn new() -> Self {
        Self {
            ram: vec![0u8; 65536],
            // Matches setup(): read ROM, write bank 2.
            dfswitch: Bank::Rom,
            dfswitchwr: Bank::Bank2,
            disk: DiskII::new(),
            curkey: 0,
            // Matches reset_graphics(): text mode, mixed on, page 1, lo-res.
            text_mode: true,
            mixed_mode: true,
            page2: false,
            hires: false,
            monitor_mode: MonitorMode::Color,
            button1: false,
            button2: false,
            button3: false,
            paddle_counters: [0; 4],
            paddle_timeouts: [128; 4],
            speaker_state: true,
            speaker_toggles: 0,
            sound: Sound::new(),
            cycles: 0,
            z80_active: false,
            z80_cycle_residual: 0,
        }
    }

    /// Enable host audio output (called by interactive frontends).
    pub fn enable_sound(&mut self) {
        self.sound.enable(self.cycles, self.speaker_state);
    }

    /// Synthesize and queue audio for all cycles executed so far.
    pub fn render_sound(&mut self) {
        self.sound.render(self.cycles);
    }

    #[allow(dead_code)]
    pub fn clear_ram(&mut self) {
        self.ram.fill(0);
    }

    pub fn set_key(&mut self, mut code: u8) {
        // Apple II+ has no lowercase keyboard mode: fold ASCII letters up
        // before latching the key with bit 7 set.
        if code.is_ascii_lowercase() {
            code -= 0x20;
        }
        self.curkey = code | 0x80;
    }

    pub fn toggle_monitor(&mut self) {
        self.monitor_mode = match self.monitor_mode {
            MonitorMode::Color => MonitorMode::Green,
            MonitorMode::Green => MonitorMode::Color,
        };
    }

    pub fn display_mode(&self) -> DisplayMode {
        if self.text_mode {
            DisplayMode::Text
        } else if self.hires {
            if self.mixed_mode { DisplayMode::MixedHiRes } else { DisplayMode::HiRes }
        } else if self.mixed_mode {
            DisplayMode::MixedLoRes
        } else {
            DisplayMode::LoRes
        }
    }

    pub fn read(&mut self, addr: u16) -> u8 {
        let page = addr >> 12;
        if page > 0x0C {
            // $D000-$FFFF: language card / ROM bank selection.
            match self.dfswitch {
                Bank::Rom => ROM[(addr - 0xD000) as usize],
                Bank::Bank1 => self.ram[addr as usize],
                Bank::Bank2 => {
                    if (addr >> 12) > 0x0D {
                        self.ram[addr as usize]
                    } else {
                        // BANK2RAM aliases the first 4K of the C000-CFFF region.
                        self.ram[0xC000 + (addr - 0xD000) as usize]
                    }
                }
            }
        } else if page < 0x0C {
            // $0000-$BFFF: main 48K RAM.
            self.ram[addr as usize]
        } else {
            // $C000-$CFFF: memory-mapped I/O.
            self.read_io(addr)
        }
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        let page = addr >> 12;
        if page < 0x0C {
            self.ram[addr as usize] = value;
            return;
        }
        if page > 0x0C {
            match self.dfswitchwr {
                Bank::Rom => {}
                Bank::Bank1 => self.ram[addr as usize] = value,
                Bank::Bank2 => {
                    if page > 0x0D {
                        self.ram[addr as usize] = value;
                    } else {
                        self.ram[0xC000 + (addr - 0xD000) as usize] = value;
                    }
                }
            }
            return;
        }
        self.write_io(addr, value);
    }

    pub fn disk_card_present(&self) -> bool {
        self.disk.drives.iter().any(|d| d.typ != 0)
    }

    fn slot_rom_read(&self, addr: u16) -> u8 {
        let slot = ((addr >> 8) & 0x0F) as u8;
        match slot {
            6 => {
                // Disk II slot ROM at $C600-$C6FF. Like the sketch's
                // `icardok` check, report no card when no disk subsystem is
                // available; on the Linux port, "available" means at least
                // one image was loaded, so a diskless boot falls through to
                // the ROM's Applesoft prompt instead of spinning on an empty
                // drive.
                if self.disk_card_present() {
                    DISKII_ROM[(addr & 0xFF) as usize]
                } else {
                    0
                }
            }
            3 => 0, // Z80 SoftCard slot page ($C300-$C3FF): no onboard ROM.
            _ => 0,
        }
    }

    fn read_io(&mut self, addr: u16) -> u8 {
        match ((addr >> 4) & 0xFF) as u8 {
            0x00 => self.curkey,
            0x01 => match addr & 0x0F {
                0x0 => {
                    // $C010: clear keyboard strobe and return key.
                    self.curkey &= 0x7F;
                    self.curkey
                }
                0x1 => {
                    // $C011: read bank 2 / bank 1 status.
                    if self.dfswitch == Bank::Bank1 { 0 } else { 128 }
                }
                0x2 => {
                    // $C012: read RAM / ROM status.
                    if self.dfswitch == Bank::Rom { 0 } else { 128 }
                }
                _ => {
                    self.curkey &= 0x7F;
                    self.curkey
                }
            },
            0x03 => match addr & 0x0F {
                0x0 => {
                    // $C030: speaker click.
                    self.speaker_toggle();
                    0
                }
                _ => 0,
            },
            0x05 => {
                let bit = (addr & 0x0F) as u8;
                if bit <= 7 {
                    self.display_switch(bit);
                }
                0
            }
            0x06 => match addr & 0x0F {
                0x1 => if self.button1 { 128 } else { 0 },
                0x2 => if self.button2 { 128 } else { 0 },
                0x3 => if self.button3 { 128 } else { 0 },
                0x4..=0x7 => self.paddle_read((addr & 0x0F) as usize - 4),
                _ => 0,
            },
            0x07 => {
                if (addr & 0x0F) == 0 {
                    // $C070: trigger paddles.
                    self.paddle_counters = [0; 4];
                    // No analog joystick on the Linux frontend: use centered
                    // default timeout values.
                    self.paddle_timeouts = [128; 4];
                }
                0
            }
            0x08 => {
                self.language_card_switch(addr);
                self.curkey & 0x7F
            }
            0x0B => 0, // Slot 3 I/O space ($C0B0-$C0BF): no card registers.

            0x0E => {
                // $C0E0-$C0EF Disk II
                if self.disk_card_present() { self.disk.read(addr) } else { 0 }
            }
            _ => self.slot_rom_read(addr),
        }
    }

    fn write_io(&mut self, addr: u16, value: u8) {
        // Z80 SoftCard in slot 3: any write to the card's slot ROM page
        // ($C300-$C3FF from the 6502, or $E300-$E3FF from the Z80 through its
        // I/O window) flips which CPU owns the bus.
        if (0xC300..=0xC3FF).contains(&addr) {
            self.z80_active = !self.z80_active;
            return;
        }
        match ((addr >> 4) & 0xFF) as u8 {
            0x01 => {
                // Any write to $C01x clears the keyboard strobe.
                if addr & 0x0F == 0x0 {
                    self.curkey &= 0x7F;
                } else {
                    self.curkey &= 0x7F;
                }
            }
            0x03 => {
                if (addr & 0x0F) == 0 {
                    self.speaker_toggle();
                }
            }
            0x05 => {
                let bit = (addr & 0x0F) as u8;
                if bit <= 7 {
                    self.display_switch(bit);
                }
            }
            0x07 => {
                // $C070 write: original only prints a debug message.
            }
            0x08 => self.language_card_switch(addr),
            0x0E => {
                if self.disk_card_present() {
                    self.disk.write(addr, value);
                }
            }
            _ => {}
        }
    }

    fn display_switch(&mut self, bit: u8) {
        match bit {
            0 => self.text_mode = false,  // $C050 graphics
            1 => self.text_mode = true,   // $C051 text
            2 => self.mixed_mode = false, // $C052 full screen
            3 => self.mixed_mode = true,  // $C053 mixed
            4 => self.page2 = false,      // $C054 page 1
            5 => self.page2 = true,       // $C055 page 2
            6 => self.hires = false,      // $C056 lo-res
            7 => self.hires = true,       // $C057 hi-res
            _ => {}
        }
    }

    fn language_card_switch(&mut self, addr: u16) {
        match addr & 0x0F {
            0x0 | 0x4 => {
                self.dfswitch = Bank::Bank2;
                self.dfswitchwr = Bank::Rom;
            }
            0x1 | 0x5 => {
                self.dfswitch = Bank::Rom;
                self.dfswitchwr = Bank::Bank2;
            }
            0x2 | 0x6 => {
                self.dfswitch = Bank::Rom;
                self.dfswitchwr = Bank::Rom;
            }
            0x3 | 0x7 => {
                self.dfswitch = Bank::Bank2;
                self.dfswitchwr = Bank::Bank2;
            }
            0x8 | 0xC => {
                self.dfswitch = Bank::Bank1;
                self.dfswitchwr = Bank::Rom;
            }
            0x9 | 0xD => {
                self.dfswitch = Bank::Rom;
                self.dfswitchwr = Bank::Bank1;
            }
            0xA | 0xE => {
                self.dfswitch = Bank::Rom;
                self.dfswitchwr = Bank::Rom;
            }
            0xB | 0xF => {
                self.dfswitch = Bank::Bank1;
                self.dfswitchwr = Bank::Bank1;
            }
            _ => {}
        }
    }

    fn paddle_read(&mut self, idx: usize) -> u8 {
        self.paddle_counters[idx] = self.paddle_counters[idx].wrapping_add(1);
        if self.paddle_counters[idx] >= self.paddle_timeouts[idx] {
            0
        } else {
            128
        }
    }

    pub fn speaker_toggle(&mut self) {
        self.speaker_state = !self.speaker_state;
        self.speaker_toggles = self.speaker_toggles.wrapping_add(1);
        self.sound.toggle(self.cycles, self.speaker_state);
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum MonitorMode {
    Color,
    Green,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum DisplayMode {
    Text,
    LoRes,
    MixedLoRes,
    HiRes,
    MixedHiRes,
}
