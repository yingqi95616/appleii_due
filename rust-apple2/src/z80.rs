//! Microsoft Z80 SoftCard CPU wrapper.
//!
//! The Z80 instruction core is the Lin Ke-Fong `z80emu` implementation in
//! `../z80`, compiled through `build.rs` and `csrc/z80_glue.c`.  This module
//! connects its memory bus to the Apple II bus using the SoftCard address
//! translation and tracks the card's bus-ownership flip-flop.

#![allow(dead_code)]

use std::ffi::c_void;
use std::ptr;

use crate::machine::Machine;

extern "C" {
    fn z80_create() -> *mut c_void;
    fn z80_destroy(handle: *mut c_void);
    fn z80_reset(handle: *mut c_void);
    fn z80_emulate(handle: *mut c_void, number_cycles: i32, context: *mut c_void) -> i32;
    #[allow(dead_code)]
    fn z80_interrupt(handle: *mut c_void, data_on_bus: i32, context: *mut c_void) -> i32;
    #[allow(dead_code)]
    fn z80_non_maskable_interrupt(handle: *mut c_void, context: *mut c_void) -> i32;
    fn z80_status(handle: *mut c_void) -> i32;
    fn z80_get_pc(handle: *mut c_void) -> i32;
    fn z80_set_pc(handle: *mut c_void, pc: i32);
    fn z80_get_reg_byte(handle: *mut c_void, index: i32) -> i32;
    fn z80_set_reg_byte(handle: *mut c_void, index: i32, value: i32);
    fn z80_get_reg_word(handle: *mut c_void, index: i32) -> i32;
    fn z80_set_reg_word(handle: *mut c_void, index: i32, value: i32);
}

/// Z80 register byte indexes, matching `z80emu.h` on a little-endian host.
pub const REG_B: i32 = 1;
pub const REG_C: i32 = 0;
pub const REG_D: i32 = 3;
pub const REG_E: i32 = 2;
pub const REG_H: i32 = 5;
pub const REG_L: i32 = 4;
pub const REG_A: i32 = 7;
pub const REG_F: i32 = 6;

/// Z80 register word indexes, matching `z80emu.h`.
pub const REG_BC: i32 = 0;
pub const REG_DE: i32 = 1;
pub const REG_HL: i32 = 2;
pub const REG_AF: i32 = 3;
pub const REG_SP: i32 = 6;

pub const STATUS_HALT: i32 = 1;

pub struct Z80 {
    state: *mut c_void,
}

impl Z80 {
    pub fn new() -> Self {
        let state = unsafe { z80_create() };
        assert!(!state.is_null(), "failed to allocate Z80 state");
        Self { state }
    }

    pub fn reset(&mut self) {
        unsafe { z80_reset(self.state) };
    }

    /// Map a Z80 address to the shared Apple II address bus.
    ///
    /// This is the SoftCard's fixed four-window translation:
    ///   $0000-$AFFF -> $1000-$BFFF (+$1000)
    ///   $B000-$DFFF -> $D000-$FFFF (+$2000)
    ///   $E000-$EFFF -> $C000-$CFFF (-$2000)
    ///   $F000-$FFFF -> $0000-$0FFF (-$F000)
    #[inline]
    pub fn translate(addr: u16) -> u16 {
        if addr <= 0xAFFF {
            addr.wrapping_add(0x1000)
        } else if addr <= 0xDFFF {
            addr.wrapping_add(0x2000)
        } else if addr <= 0xEFFF {
            addr.wrapping_sub(0x2000)
        } else {
            addr.wrapping_sub(0xF000)
        }
    }

    /// Execute up to `cycles` Z80 cycles against `machine`.
    pub fn exec(&mut self, machine: &mut Machine, cycles: i32) -> i64 {
        let context = machine as *mut Machine as *mut c_void;
        unsafe { z80_emulate(self.state, cycles, context) as i64 }
    }

    /// Trigger a maskable interrupt. Returns the cycles consumed (0 if disabled).
    #[allow(dead_code)]
    pub fn interrupt(&mut self, machine: &mut Machine, data_on_bus: u8) -> i64 {
        let context = machine as *mut Machine as *mut c_void;
        unsafe { z80_interrupt(self.state, data_on_bus as i32, context) as i64 }
    }

    /// Trigger a non-maskable interrupt. Returns the cycles consumed.
    #[allow(dead_code)]
    pub fn non_maskable_interrupt(&mut self, machine: &mut Machine) -> i64 {
        let context = machine as *mut Machine as *mut c_void;
        unsafe { z80_non_maskable_interrupt(self.state, context) as i64 }
    }

    pub fn status(&self) -> i32 {
        unsafe { z80_status(self.state) }
    }

    pub fn pc(&self) -> u16 {
        (unsafe { z80_get_pc(self.state) } & 0xFFFF) as u16
    }

    pub fn set_pc(&mut self, pc: u16) {
        unsafe { z80_set_pc(self.state, pc as i32) };
    }

    pub fn reg_byte(&self, index: i32) -> u8 {
        unsafe { z80_get_reg_byte(self.state, index) as u8 }
    }

    pub fn set_reg_byte(&mut self, index: i32, value: u8) {
        unsafe { z80_set_reg_byte(self.state, index, value as i32) };
    }

    pub fn reg_word(&self, index: i32) -> u16 {
        unsafe { z80_get_reg_word(self.state, index) as u16 }
    }

    pub fn set_reg_word(&mut self, index: i32, value: u16) {
        unsafe { z80_set_reg_word(self.state, index, value as i32) };
    }

    pub fn a(&self) -> u8 {
        self.reg_byte(REG_A)
    }

    pub fn f(&self) -> u8 {
        self.reg_byte(REG_F)
    }
}

impl Drop for Z80 {
    fn drop(&mut self) {
        if !self.state.is_null() {
            unsafe { z80_destroy(self.state) };
            self.state = ptr::null_mut();
        }
    }
}

#[no_mangle]
pub extern "C" fn apple2_z80_read(context: *mut c_void, address: u16) -> u8 {
    let machine = unsafe { &mut *(context as *mut Machine) };
    let apple_addr = Z80::translate(address);
    machine.read(apple_addr)
}

#[no_mangle]
pub extern "C" fn apple2_z80_write(context: *mut c_void, address: u16, value: u8) -> i32 {
    let machine = unsafe { &mut *(context as *mut Machine) };
    let was_active = machine.z80_active;
    let apple_addr = Z80::translate(address);
    machine.write(apple_addr, value);
    // The macro stops the current Z80 instruction if the write flipped the
    // card back to the 6502.
    if was_active && !machine.z80_active {
        1
    } else {
        0
    }
}

#[no_mangle]
pub extern "C" fn apple2_z80_in(_context: *mut c_void, _port: u16) -> u8 {
    // The original SoftCard has no Z80 I/O ports; memory-mapped Apple I/O is
    // reached through the $E000-$EFFF window. Floating bus value.
    0xFF
}

#[no_mangle]
pub extern "C" fn apple2_z80_out(_context: *mut c_void, _port: u16, _value: u8) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Machine;

    #[test]
    fn translate_matches_softcard_windows() {
        assert_eq!(Z80::translate(0x0000), 0x1000);
        assert_eq!(Z80::translate(0xAFFF), 0xBFFF);
        assert_eq!(Z80::translate(0xB000), 0xD000);
        assert_eq!(Z80::translate(0xDFFF), 0xFFFF);
        assert_eq!(Z80::translate(0xE000), 0xC000);
        assert_eq!(Z80::translate(0xEFFF), 0xCFFF);
        assert_eq!(Z80::translate(0xF000), 0x0000);
        assert_eq!(Z80::translate(0xFFFF), 0x0FFF);
    }

    #[test]
    fn executes_program_and_uses_apple_bus_windows() {
        let mut m = Machine::new();
        let mut z = Z80::new();
        // Z80 $0000 is Apple $1000. Program:
        //   LD A,$5A (3E 5A)
        //   LD ($F000),A (32 00 F0) -> Apple $0000
        //   LD A,($E000) (3A 00 E0) -> Apple $C000 keyboard latch
        //   HALT (76)
        m.write(0x1000, 0x3E);
        m.write(0x1001, 0x5A);
        m.write(0x1002, 0x32);
        m.write(0x1003, 0x00);
        m.write(0x1004, 0xF0);
        m.write(0x1005, 0x3A);
        m.write(0x1006, 0x00);
        m.write(0x1007, 0xE0);
        m.write(0x1008, 0x76);
        m.set_key(0x41); // 'A' with high bit set at $C000

        z.exec(&mut m, 40);
        assert_eq!(m.ram[0x0000], 0x5A);
        assert_eq!(z.a(), 0xC1);
    }

    #[test]
    fn slot3_write_switches_between_cpus_and_preserves_z80() {
        let mut m = Machine::new();
        let mut z = Z80::new();
        // Z80 $0000 (Apple $1000):
        //   LD A,$11      (3E 11)
        //   LD ($E300),A  (32 00 E3) -> Apple $C300: hand back to 6502
        //   LD A,$22      (3E 22)
        //   LD ($F000),A  (32 00 F0) -> Apple $0000
        //   LD ($E300),A  (32 00 E3) -> Apple $C300: hand back to 6502
        m.write(0x1000, 0x3E);
        m.write(0x1001, 0x11);
        m.write(0x1002, 0x32);
        m.write(0x1003, 0x00);
        m.write(0x1004, 0xE3);
        m.write(0x1005, 0x3E);
        m.write(0x1006, 0x22);
        m.write(0x1007, 0x32);
        m.write(0x1008, 0x00);
        m.write(0x1009, 0xF0);
        m.write(0x100A, 0x32);
        m.write(0x100B, 0x00);
        m.write(0x100C, 0xE3);

        // 6502 write to slot-3 ROM page selects Z80.
        assert!(!m.z80_active);
        m.write(0xC300, 0);
        assert!(m.z80_active);
        z.exec(&mut m, 100);
        assert!(!m.z80_active);
        assert_eq!(z.a(), 0x11);
        assert_eq!(z.pc(), 0x0005);

        // 6502 write to slot 4 must not affect the slot-3 card.
        m.write(0xC400, 0);
        assert!(!m.z80_active);

        // Resume exactly where the Z80 left off.
        m.write(0xC3FF, 0);
        assert!(m.z80_active);
        z.exec(&mut m, 100);
        assert!(!m.z80_active);
        assert_eq!(m.ram[0x0000], 0x22);
        assert_eq!(z.pc(), 0x000D);
    }
}
