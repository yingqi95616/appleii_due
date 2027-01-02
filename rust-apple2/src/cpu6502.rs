//! Cycle-budgeted 6502 / 65C02 interpreter ported from the Arduino sketch.
//!
//! In addition to the NMOS 6502 instruction set, this implements the CMOS
//! 65C02 additions used by the enhanced Apple IIe: new instructions, `(zp)`
//! and `JMP (abs,X)` addressing, Rockwell bit operations, corrected decimal
//! mode flags, and the 65C02 NOP opcodes.

use crate::generated::TICKTABLE;
use crate::machine::Machine;

pub const FLAG_CARRY: u8 = 0x01;
pub const FLAG_ZERO: u8 = 0x02;
pub const FLAG_INTERRUPT: u8 = 0x04;
pub const FLAG_DECIMAL: u8 = 0x08;
pub const FLAG_BREAK: u8 = 0x10;
pub const FLAG_CONSTANT: u8 = 0x20;
pub const FLAG_OVERFLOW: u8 = 0x40;
pub const FLAG_SIGN: u8 = 0x80;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Op {
    Adc, And, Asl, Bcc, Bcs, Beq, Bit, Bmi, Bne, Bpl, Bra, Brk, Bvc, Bvs,
    Clc, Cld, Cli, Clv, Cmp, Cpx, Cpy, Dec, Dex, Dey, Eor, Inc, Inx, Iny,
    Jmp, Jsr, Lda, Ldx, Ldy, Lsr, Nop, Ora, Pha, Php, Phx, Phy, Pla, Plp,
    Plx, Ply, Rol, Ror, Rti, Rts, Sbc, Sec, Sed, Sei, Sta, Stx, Sty, Stz,
    Tax, Tay, Trb, Tsb, Tsx, Txa, Txs, Tya,
    Rmb, Smb, Bbr, Bbs,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Mode {
    Imp, Acc, Imm, Zp, Zpx, Zpy, Abs, Absx, Absy, Ind, Indzp, Indx, Indy,
    AbsIndX, Rel, ZpRel,
}

fn decode(op: u8) -> (Op, Mode) {
    use Mode::*;
    use Op::*;
    match op {
        0x00 => (Brk, Imp),
        0x01 => (Ora, Indx),
        0x02 => (Nop, Imm),
        0x04 => (Tsb, Zp),
        0x05 => (Ora, Zp),
        0x06 => (Asl, Zp),
        0x08 => (Php, Imp),
        0x09 => (Ora, Imm),
        0x0A => (Asl, Acc),
        0x0C => (Tsb, Abs),
        0x0D => (Ora, Abs),
        0x0E => (Asl, Abs),
        0x10 => (Bpl, Rel),
        0x11 => (Ora, Indy),
        0x12 => (Ora, Indzp),
        0x14 => (Trb, Zp),
        0x15 => (Ora, Zpx),
        0x16 => (Asl, Zpx),
        0x18 => (Clc, Imp),
        0x19 => (Ora, Absy),
        0x1A => (Inc, Acc),
        0x1C => (Trb, Abs),
        0x1D => (Ora, Absx),
        0x1E => (Asl, Absx),

        0x20 => (Jsr, Abs),
        0x21 => (And, Indx),
        0x22 => (Nop, Imm),
        0x24 => (Bit, Zp),
        0x25 => (And, Zp),
        0x26 => (Rol, Zp),
        0x28 => (Plp, Imp),
        0x29 => (And, Imm),
        0x2A => (Rol, Acc),
        0x2C => (Bit, Abs),
        0x2D => (And, Abs),
        0x2E => (Rol, Abs),
        0x30 => (Bmi, Rel),
        0x31 => (And, Indy),
        0x32 => (And, Indzp),
        0x34 => (Bit, Zpx),
        0x35 => (And, Zpx),
        0x36 => (Rol, Zpx),
        0x38 => (Sec, Imp),
        0x39 => (And, Absy),
        0x3A => (Dec, Acc),
        0x3C => (Bit, Absx),
        0x3D => (And, Absx),
        0x3E => (Rol, Absx),

        0x40 => (Rti, Imp),
        0x41 => (Eor, Indx),
        0x42 => (Nop, Imm),
        0x44 => (Nop, Zp),
        0x45 => (Eor, Zp),
        0x46 => (Lsr, Zp),
        0x48 => (Pha, Imp),
        0x49 => (Eor, Imm),
        0x4A => (Lsr, Acc),
        0x4C => (Jmp, Abs),
        0x4D => (Eor, Abs),
        0x4E => (Lsr, Abs),
        0x50 => (Bvc, Rel),
        0x51 => (Eor, Indy),
        0x52 => (Eor, Indzp),
        0x54 => (Nop, Zpx),
        0x55 => (Eor, Zpx),
        0x56 => (Lsr, Zpx),
        0x58 => (Cli, Imp),
        0x59 => (Eor, Absy),
        0x5A => (Phy, Imp),
        0x5C => (Nop, Abs),
        0x5D => (Eor, Absx),
        0x5E => (Lsr, Absx),

        0x60 => (Rts, Imp),
        0x61 => (Adc, Indx),
        0x62 => (Nop, Imm),
        0x64 => (Stz, Zp),
        0x65 => (Adc, Zp),
        0x66 => (Ror, Zp),
        0x68 => (Pla, Imp),
        0x69 => (Adc, Imm),
        0x6A => (Ror, Acc),
        0x6C => (Jmp, Ind),
        0x6D => (Adc, Abs),
        0x6E => (Ror, Abs),
        0x70 => (Bvs, Rel),
        0x71 => (Adc, Indy),
        0x72 => (Adc, Indzp),
        0x74 => (Stz, Zpx),
        0x75 => (Adc, Zpx),
        0x76 => (Ror, Zpx),
        0x78 => (Sei, Imp),
        0x79 => (Adc, Absy),
        0x7A => (Ply, Imp),
        0x7C => (Jmp, AbsIndX),
        0x7D => (Adc, Absx),
        0x7E => (Ror, Absx),

        0x80 => (Bra, Rel),
        0x81 => (Sta, Indx),
        0x82 => (Nop, Imm),
        0x84 => (Sty, Zp),
        0x85 => (Sta, Zp),
        0x86 => (Stx, Zp),
        0x88 => (Dey, Imp),
        0x89 => (Bit, Imm),
        0x8A => (Txa, Imp),
        0x8C => (Sty, Abs),
        0x8D => (Sta, Abs),
        0x8E => (Stx, Abs),
        0x90 => (Bcc, Rel),
        0x91 => (Sta, Indy),
        0x92 => (Sta, Indzp),
        0x94 => (Sty, Zpx),
        0x95 => (Sta, Zpx),
        0x96 => (Stx, Zpy),
        0x98 => (Tya, Imp),
        0x99 => (Sta, Absy),
        0x9A => (Txs, Imp),
        0x9C => (Stz, Abs),
        0x9D => (Sta, Absx),
        0x9E => (Stz, Absx),

        0xA0 => (Ldy, Imm),
        0xA1 => (Lda, Indx),
        0xA2 => (Ldx, Imm),
        0xA4 => (Ldy, Zp),
        0xA5 => (Lda, Zp),
        0xA6 => (Ldx, Zp),
        0xA8 => (Tay, Imp),
        0xA9 => (Lda, Imm),
        0xAA => (Tax, Imp),
        0xAC => (Ldy, Abs),
        0xAD => (Lda, Abs),
        0xAE => (Ldx, Abs),
        0xB0 => (Bcs, Rel),
        0xB1 => (Lda, Indy),
        0xB2 => (Lda, Indzp),
        0xB4 => (Ldy, Zpx),
        0xB5 => (Lda, Zpx),
        0xB6 => (Ldx, Zpy),
        0xB8 => (Clv, Imp),
        0xB9 => (Lda, Absy),
        0xBA => (Tsx, Imp),
        0xBC => (Ldy, Absx),
        0xBD => (Lda, Absx),
        0xBE => (Ldx, Absy),

        0xC0 => (Cpy, Imm),
        0xC1 => (Cmp, Indx),
        0xC2 => (Nop, Imm),
        0xC4 => (Cpy, Zp),
        0xC5 => (Cmp, Zp),
        0xC6 => (Dec, Zp),
        0xC8 => (Iny, Imp),
        0xC9 => (Cmp, Imm),
        0xCA => (Dex, Imp),
        0xCC => (Cpy, Abs),
        0xCD => (Cmp, Abs),
        0xCE => (Dec, Abs),
        0xD0 => (Bne, Rel),
        0xD1 => (Cmp, Indy),
        0xD2 => (Cmp, Indzp),
        0xD4 => (Nop, Zpx),
        0xD5 => (Cmp, Zpx),
        0xD6 => (Dec, Zpx),
        0xD8 => (Cld, Imp),
        0xD9 => (Cmp, Absy),
        0xDA => (Phx, Imp),
        0xDC => (Nop, Absx),
        0xDD => (Cmp, Absx),
        0xDE => (Dec, Absx),

        0xE0 => (Cpx, Imm),
        0xE1 => (Sbc, Indx),
        0xE2 => (Nop, Imm),
        0xE4 => (Cpx, Zp),
        0xE5 => (Sbc, Zp),
        0xE6 => (Inc, Zp),
        0xE8 => (Inx, Imp),
        0xE9 => (Sbc, Imm),
        0xEA => (Nop, Imp),
        0xEC => (Cpx, Abs),
        0xED => (Sbc, Abs),
        0xEE => (Inc, Abs),
        0xF0 => (Beq, Rel),
        0xF1 => (Sbc, Indy),
        0xF2 => (Sbc, Indzp),
        0xF4 => (Nop, Zpx),
        0xF5 => (Sbc, Zpx),
        0xF6 => (Inc, Zpx),
        0xF8 => (Sed, Imp),
        0xF9 => (Sbc, Absy),
        0xFA => (Plx, Imp),
        0xFC => (Nop, Absx),
        0xFD => (Sbc, Absx),
        0xFE => (Inc, Absx),

        // Rockwell/WDC bit manipulation opcodes.
        0x07 | 0x17 | 0x27 | 0x37 | 0x47 | 0x57 | 0x67 | 0x77 => (Rmb, Zp),
        0x87 | 0x97 | 0xA7 | 0xB7 | 0xC7 | 0xD7 | 0xE7 | 0xF7 => (Smb, Zp),
        0x0F | 0x1F | 0x2F | 0x3F | 0x4F | 0x5F | 0x6F | 0x7F => (Bbr, ZpRel),
        0x8F | 0x9F | 0xAF | 0xBF | 0xCF | 0xDF | 0xEF | 0xFF => (Bbs, ZpRel),
        _ => (Nop, Imp),
    }
}

pub struct Cpu6502 {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub p: u8,
    clockgoal: i64,
}

impl Cpu6502 {
    pub fn new() -> Self {
        Self { a: 0, x: 0, y: 0, sp: 0xFD, pc: 0, p: 0, clockgoal: 0 }
    }

    pub fn reset(&mut self, m: &mut Machine) {
        self.pc = m.read(0xFFFC) as u16 | ((m.read(0xFFFD) as u16) << 8);
        self.a = 0;
        self.x = 0;
        self.y = 0;
        self.sp = 0xFD;
        self.p = (self.p & !FLAG_DECIMAL) | FLAG_CONSTANT;
    }

    pub fn soft_reset(&mut self, m: &mut Machine) {
        self.pc = m.read(0x03F2) as u16 | ((m.read(0x03F3) as u16) << 8);
    }

    pub fn exec(&mut self, m: &mut Machine, tickcount: i32) -> i64 {
        self.clockgoal += tickcount as i64;
        let mut total = 0i64;
        while self.clockgoal > 0 {
            let op = self.fetch(m);
            let c = self.ticks(op) as i64;
            m.cycles = m.cycles.wrapping_add(c as u64);
            self.p |= FLAG_CONSTANT;
            self.step(op, m);
            self.clockgoal -= c;
            total += c;
            if m.z80_active {
                // A write to the SoftCard slot page handed the bus to the
                // Z80. Stop after completing this instruction; the caller
                // dispatches the remaining frame budget to the Z80.
                self.clockgoal = 0;
                break;
            }
        }
        total
    }

    fn ticks(&self, op: u8) -> u8 {
        let base = match op {
            // 65C02 new instructions and addressing modes.
            0x04 | 0x14 | 0x12 | 0x32 | 0x52 | 0x72 | 0x92 | 0xB2 | 0xD2 | 0xF2 => 5,
            0x0C | 0x1C | 0x7C => 6,
            0x34 | 0x3C | 0x7A | 0xFA => 4,
            0x89 | 0x1A | 0x3A => 2,
            0x5A | 0xDA => 3,
            0x64 => 3,
            0x74 | 0x9C => 4,
            0x9E => 5,
            0x80 => 3,
            0x0F | 0x1F | 0x2F | 0x3F | 0x4F | 0x5F | 0x6F | 0x7F => 5,
            0x8F | 0x9F | 0xAF | 0xBF | 0xCF | 0xDF | 0xEF | 0xFF => 5,
            0x07 | 0x17 | 0x27 | 0x37 | 0x47 | 0x57 | 0x67 | 0x77 => 5,
            0x87 | 0x97 | 0xA7 | 0xB7 | 0xC7 | 0xD7 | 0xE7 | 0xF7 => 5,
            // 65C02 NOPs that replace NMOS undocumented opcodes.
            0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xC2 | 0xE2 => 2,
            0x44 => 3,
            0x54 | 0xD4 | 0xF4 => 4,
            0x5C => 8,
            0xDC | 0xFC => 4,
            0xCB | 0xDB => 3, // WAI / STP treated as 3-cycle NOPs
            0x03 | 0x0B | 0x13 | 0x1B | 0x23 | 0x2B | 0x33 | 0x3B
            | 0x43 | 0x4B | 0x53 | 0x5B | 0x63 | 0x6B | 0x73 | 0x7B
            | 0x83 | 0x8B | 0x93 | 0x9B | 0xA3 | 0xAB | 0xB3 | 0xBB
            | 0xC3 | 0xD3 | 0xE3 | 0xEB | 0xF3 | 0xFB => 1,
            _ => TICKTABLE[op as usize],
        };
        let decimal_alu = matches!(
            op,
            0x61 | 0x65 | 0x69 | 0x6D | 0x71 | 0x72 | 0x75 | 0x79 | 0x7D
                | 0xE1 | 0xE5 | 0xE9 | 0xED | 0xF1 | 0xF2 | 0xF5 | 0xF9 | 0xFD
        );
        if decimal_alu && (self.p & FLAG_DECIMAL) != 0 {
            base + 1
        } else {
            base
        }
    }

    fn fetch(&mut self, m: &mut Machine) -> u8 {
        let v = m.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16(&mut self, m: &mut Machine) -> u16 {
        let lo = self.fetch(m) as u16;
        let hi = self.fetch(m) as u16;
        lo | (hi << 8)
    }

    fn flag(&self, f: u8) -> bool {
        (self.p & f) != 0
    }

    fn set_flag(&mut self, f: u8, on: bool) {
        if on {
            self.p |= f;
        } else {
            self.p &= !f;
        }
    }

    fn nz(&mut self, v: u8) {
        self.set_flag(FLAG_ZERO, v == 0);
        self.set_flag(FLAG_SIGN, (v & 0x80) != 0);
    }

    fn push8(&mut self, m: &mut Machine, v: u8) {
        m.write(0x0100 | self.sp as u16, v);
        self.sp = self.sp.wrapping_sub(1);
    }

    fn pull8(&mut self, m: &mut Machine) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        m.read(0x0100 | self.sp as u16)
    }

    fn push16(&mut self, m: &mut Machine, v: u16) {
        m.write(0x0100 | self.sp as u16, (v >> 8) as u8);
        let sp = self.sp.wrapping_sub(1);
        m.write(0x0100 | sp as u16, v as u8);
        self.sp = self.sp.wrapping_sub(2);
    }

    fn pull16(&mut self, m: &mut Machine) -> u16 {
        let lo = m.read(0x0100 | self.sp.wrapping_add(1) as u16) as u16;
        let hi = m.read(0x0100 | self.sp.wrapping_add(2) as u16) as u16;
        self.sp = self.sp.wrapping_add(2);
        lo | (hi << 8)
    }

    fn effective_addr(&mut self, mode: Mode, m: &mut Machine) -> Option<u16> {
        use Mode::*;
        match mode {
            Imp | Acc | Rel | ZpRel => None,
            Imm => {
                let a = self.pc;
                self.pc = self.pc.wrapping_add(1);
                Some(a)
            }
            Zp => Some(self.fetch(m) as u16),
            Zpx => Some(self.fetch(m).wrapping_add(self.x) as u16),
            Zpy => Some(self.fetch(m).wrapping_add(self.y) as u16),
            Abs => Some(self.fetch16(m)),
            Absx => Some(self.fetch16(m).wrapping_add(self.x as u16)),
            Absy => Some(self.fetch16(m).wrapping_add(self.y as u16)),
            Indx => {
                let zp = self.fetch(m).wrapping_add(self.x);
                let lo = m.read(zp as u16) as u16;
                let hi = m.read(zp.wrapping_add(1) as u16) as u16;
                Some(lo | (hi << 8))
            }
            Indzp => {
                let zp = self.fetch(m);
                let lo = m.read(zp as u16) as u16;
                let hi = m.read(zp.wrapping_add(1) as u16) as u16;
                Some(lo | (hi << 8))
            }
            Indy => {
                let zp = self.fetch(m);
                let lo = m.read(zp as u16) as u16;
                let hi = m.read(zp.wrapping_add(1) as u16) as u16;
                Some((lo | (hi << 8)).wrapping_add(self.y as u16))
            }
            Ind | AbsIndX => None, // handled directly by JMP
        }
    }

    fn read_operand(&mut self, mode: Mode, m: &mut Machine) -> u8 {
        if mode == Mode::Acc {
            return self.a;
        }
        let addr = self.effective_addr(mode, m).expect("operand mode has address");
        m.read(addr)
    }

    fn adc(&mut self, val: u8) {
        let a = self.a;
        let carry = if self.flag(FLAG_CARRY) { 1 } else { 0 };
        if !self.flag(FLAG_DECIMAL) {
            let sum = a as u16 + val as u16 + carry as u16;
            let r = sum as u8;
            self.set_flag(FLAG_CARRY, sum > 0xFF);
            self.nz(r);
            self.set_flag(
                FLAG_OVERFLOW,
                ((!(a ^ val)) & (a ^ r) & 0x80) != 0,
            );
            self.a = r;
            return;
        }

        // 65C02 BCD addition with valid N/V/Z flags from the BCD result.
        let mut lo = (a & 0x0F) as u16 + (val & 0x0F) as u16 + carry as u16;
        let mut hi = (a >> 4) as u16 + (val >> 4) as u16;
        if lo > 9 {
            lo += 6;
        }
        hi += lo >> 4;
        lo &= 0x0F;
        if hi > 9 {
            hi += 6;
        }
        let carry_out = hi > 0x0F;
        hi &= 0x0F;
        let r = ((hi as u8) << 4) | lo as u8;
        self.a = r;
        self.set_flag(FLAG_CARRY, carry_out);
        self.nz(r);
        self.set_flag(
            FLAG_OVERFLOW,
            ((!(a ^ val)) & (a ^ r) & 0x80) != 0,
        );
    }

    fn sbc(&mut self, val: u8) {
        let a = self.a;
        let borrow = if self.flag(FLAG_CARRY) { 0 } else { 1 };
        if !self.flag(FLAG_DECIMAL) {
            let v = (val as u16) ^ 0x00FF;
            let carry = if self.flag(FLAG_CARRY) { 1 } else { 0 };
            let sum = a as u16 + v + carry;
            let r = sum as u8;
            self.set_flag(FLAG_CARRY, sum > 0xFF);
            self.nz(r);
            self.set_flag(
                FLAG_OVERFLOW,
                ((a ^ val) & (a ^ r) & 0x80) != 0,
            );
            self.a = r;
            return;
        }

        // 65C02 BCD subtraction.
        let mut lo = (a & 0x0F) as i16 - (val & 0x0F) as i16 - borrow as i16;
        let mut hi = (a >> 4) as i16 - (val >> 4) as i16;
        if lo < 0 {
            lo += 10;
            hi -= 1;
        }
        let borrow_out = hi < 0;
        if borrow_out {
            hi += 10;
        }
        let r = ((hi as u8) << 4) | (lo as u8 & 0x0F);
        self.a = r;
        self.set_flag(FLAG_CARRY, !borrow_out);
        self.nz(r);
        self.set_flag(
            FLAG_OVERFLOW,
            ((a ^ val) & (a ^ r) & 0x80) != 0,
        );
    }

    fn cmp(&mut self, reg: u8, val: u8) {
        let r = reg.wrapping_sub(val);
        self.set_flag(FLAG_CARRY, reg >= val);
        self.nz(r);
    }

    fn asl_value(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_CARRY, (v & 0x80) != 0);
        let r = v << 1;
        self.nz(r);
        r
    }

    fn lsr_value(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_CARRY, (v & 0x01) != 0);
        let r = v >> 1;
        self.nz(r);
        r
    }

    fn rol_value(&mut self, v: u8) -> u8 {
        let c = if self.flag(FLAG_CARRY) { 1 } else { 0 };
        self.set_flag(FLAG_CARRY, (v & 0x80) != 0);
        let r = (v << 1) | c;
        self.nz(r);
        r
    }

    fn ror_value(&mut self, v: u8) -> u8 {
        let c = if self.flag(FLAG_CARRY) { 0x80 } else { 0 };
        self.set_flag(FLAG_CARRY, (v & 0x01) != 0);
        let r = (v >> 1) | c;
        self.nz(r);
        r
    }

    fn step(&mut self, opcode: u8, m: &mut Machine) {
        use Mode::*;
        use Op::*;
        let (op, mode) = decode(opcode);

        match op {
            // Control flow.
            Bpl | Bmi | Bvc | Bvs | Bcc | Bcs | Bne | Beq | Bra => {
                let off = self.fetch(m) as i8 as u16;
                let take = match op {
                    Bpl => !self.flag(FLAG_SIGN),
                    Bmi => self.flag(FLAG_SIGN),
                    Bvc => !self.flag(FLAG_OVERFLOW),
                    Bvs => self.flag(FLAG_OVERFLOW),
                    Bcc => !self.flag(FLAG_CARRY),
                    Bcs => self.flag(FLAG_CARRY),
                    Bne => !self.flag(FLAG_ZERO),
                    Beq => self.flag(FLAG_ZERO),
                    Bra => true,
                    _ => false,
                };
                if take {
                    self.pc = self.pc.wrapping_add(off);
                }
            }
            Bbr | Bbs => {
                let zp = self.fetch(m) as u16;
                let off = self.fetch(m) as i8 as u16;
                let v = m.read(zp);
                let bit = (opcode >> 4) & 7;
                let set = (v & (1 << bit)) != 0;
                let take = if op == Bbs { set } else { !set };
                if take {
                    self.pc = self.pc.wrapping_add(off);
                }
            }
            Brk => {
                self.pc = self.pc.wrapping_add(1);
                self.push16(m, self.pc);
                self.push8(m, self.p | FLAG_BREAK);
                self.p = (self.p | FLAG_INTERRUPT) & !FLAG_DECIMAL;
                self.pc = m.read(0xFFFE) as u16 | ((m.read(0xFFFF) as u16) << 8);
            }
            Jsr => {
                let target = self.fetch16(m);
                self.push16(m, self.pc.wrapping_sub(1));
                self.pc = target;
            }
            Rts => {
                let target = self.pull16(m);
                self.pc = target.wrapping_add(1);
            }
            Rti => {
                self.p = self.pull8(m) | FLAG_CONSTANT;
                self.pc = self.pull16(m);
            }
            Jmp => {
                match mode {
                    Abs => self.pc = self.fetch16(m),
                    Ind => {
                        let ptr = self.fetch16(m);
                        let lo = m.read(ptr) as u16;
                        let hi = m.read(ptr.wrapping_add(1)) as u16;
                        self.pc = lo | (hi << 8);
                    }
                    AbsIndX => {
                        let base = self.fetch16(m).wrapping_add(self.x as u16);
                        let lo = m.read(base) as u16;
                        let hi = m.read(base.wrapping_add(1)) as u16;
                        self.pc = lo | (hi << 8);
                    }
                    _ => {}
                }
            }

            // Stack and implied instructions.
            Pha => self.push8(m, self.a),
            Php => self.push8(m, self.p | FLAG_BREAK),
            Phx => self.push8(m, self.x),
            Phy => self.push8(m, self.y),
            Pla => {
                self.a = self.pull8(m);
                self.nz(self.a);
            }
            Plp => {
                self.p = self.pull8(m) | FLAG_CONSTANT;
            }
            Plx => {
                self.x = self.pull8(m);
                self.nz(self.x);
            }
            Ply => {
                self.y = self.pull8(m);
                self.nz(self.y);
            }
            Clc => self.set_flag(FLAG_CARRY, false),
            Sec => self.set_flag(FLAG_CARRY, true),
            Cld => self.set_flag(FLAG_DECIMAL, false),
            Sed => self.set_flag(FLAG_DECIMAL, true),
            Cli => self.set_flag(FLAG_INTERRUPT, false),
            Sei => self.set_flag(FLAG_INTERRUPT, true),
            Clv => self.set_flag(FLAG_OVERFLOW, false),
            Nop => {
                // 65C02 multi-byte NOPs still consume their operand bytes.
                if !matches!(mode, Imp | Acc) {
                    let _ = self.effective_addr(mode, m);
                }
            }
            Dex => {
                self.x = self.x.wrapping_sub(1);
                self.nz(self.x);
            }
            Dey => {
                self.y = self.y.wrapping_sub(1);
                self.nz(self.y);
            }
            Inx => {
                self.x = self.x.wrapping_add(1);
                self.nz(self.x);
            }
            Iny => {
                self.y = self.y.wrapping_add(1);
                self.nz(self.y);
            }
            Tax => {
                self.x = self.a;
                self.nz(self.x);
            }
            Tay => {
                self.y = self.a;
                self.nz(self.y);
            }
            Txa => {
                self.a = self.x;
                self.nz(self.a);
            }
            Tya => {
                self.a = self.y;
                self.nz(self.a);
            }
            Tsx => {
                self.x = self.sp;
                self.nz(self.x);
            }
            Txs => {
                self.sp = self.x;
            }

            // Loads.
            Lda => {
                self.a = self.read_operand(mode, m);
                self.nz(self.a);
            }
            Ldx => {
                self.x = self.read_operand(mode, m);
                self.nz(self.x);
            }
            Ldy => {
                self.y = self.read_operand(mode, m);
                self.nz(self.y);
            }

            // Stores.
            Sta => {
                let addr = self.effective_addr(mode, m).unwrap();
                m.write(addr, self.a);
            }
            Stx => {
                let addr = self.effective_addr(mode, m).unwrap();
                m.write(addr, self.x);
            }
            Sty => {
                let addr = self.effective_addr(mode, m).unwrap();
                m.write(addr, self.y);
            }
            Stz => {
                let addr = self.effective_addr(mode, m).unwrap();
                m.write(addr, 0);
            }
            Tsb | Trb => {
                let addr = self.effective_addr(mode, m).unwrap();
                let v = m.read(addr);
                self.set_flag(FLAG_ZERO, (self.a & v) == 0);
                let r = if op == Tsb { v | self.a } else { v & !self.a };
                m.write(addr, r);
            }

            // ALU read operations.
            Ora => {
                self.a |= self.read_operand(mode, m);
                self.nz(self.a);
            }
            And => {
                self.a &= self.read_operand(mode, m);
                self.nz(self.a);
            }
            Eor => {
                self.a ^= self.read_operand(mode, m);
                self.nz(self.a);
            }
            Adc => {
                let v = self.read_operand(mode, m);
                self.adc(v);
            }
            Sbc => {
                let v = self.read_operand(mode, m);
                self.sbc(v);
            }
            Cmp => {
                let v = self.read_operand(mode, m);
                self.cmp(self.a, v);
            }
            Cpx => {
                let v = self.read_operand(mode, m);
                self.cmp(self.x, v);
            }
            Cpy => {
                let v = self.read_operand(mode, m);
                self.cmp(self.y, v);
            }
            Bit => {
                let v = self.read_operand(mode, m);
                self.set_flag(FLAG_ZERO, (self.a & v) == 0);
                if mode != Imm {
                    self.p = (self.p & !0xC0) | (v & 0xC0);
                }
            }

            // Shifts, rotates, inc/dec.
            Asl | Lsr | Rol | Ror => {
                if mode == Acc {
                    let v = self.a;
                    self.a = match op {
                        Asl => self.asl_value(v),
                        Lsr => self.lsr_value(v),
                        Rol => self.rol_value(v),
                        Ror => self.ror_value(v),
                        _ => unreachable!(),
                    };
                } else {
                    let addr = self.effective_addr(mode, m).unwrap();
                    let v = m.read(addr);
                    let r = match op {
                        Asl => self.asl_value(v),
                        Lsr => self.lsr_value(v),
                        Rol => self.rol_value(v),
                        Ror => self.ror_value(v),
                        _ => unreachable!(),
                    };
                    m.write(addr, r);
                }
            }
            Inc => {
                if mode == Acc {
                    self.a = self.a.wrapping_add(1);
                    self.nz(self.a);
                } else {
                    let addr = self.effective_addr(mode, m).unwrap();
                    let r = m.read(addr).wrapping_add(1);
                    self.nz(r);
                    m.write(addr, r);
                }
            }
            Dec => {
                if mode == Acc {
                    self.a = self.a.wrapping_sub(1);
                    self.nz(self.a);
                } else {
                    let addr = self.effective_addr(mode, m).unwrap();
                    let r = m.read(addr).wrapping_sub(1);
                    self.nz(r);
                    m.write(addr, r);
                }
            }
            Rmb | Smb => {
                let addr = self.effective_addr(mode, m).unwrap();
                let bit = (opcode >> 4) & 7;
                let v = m.read(addr);
                let r = if op == Rmb {
                    v & !(1 << bit)
                } else {
                    v | (1 << bit)
                };
                m.write(addr, r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu_at(program: &[u8], base: u16) -> (Cpu6502, Machine) {
        let mut m = Machine::new();
        for (i, &b) in program.iter().enumerate() {
            m.ram[base as usize + i] = b;
        }
        let mut cpu = Cpu6502::new();
        cpu.pc = base.wrapping_add(1);
        (cpu, m)
    }

    fn step_one(cpu: &mut Cpu6502, m: &mut Machine, opcode: u8) {
        cpu.step(opcode, m);
    }

    #[test]
    fn cmos_zp_indirect_and_indexed_jmp() {
        let (mut cpu, mut m) = cpu_at(&[0xB2, 0x10], 0x0200);
        m.ram[0x10] = 0x00;
        m.ram[0x11] = 0x30;
        m.ram[0x3000] = 0x5A;
        step_one(&mut cpu, &mut m, 0xB2);
        assert_eq!(cpu.a, 0x5A);
        assert_eq!(cpu.pc, 0x0202);

        let (mut cpu, mut m) = cpu_at(&[0x7C, 0x00, 0x02], 0x0300);
        cpu.x = 1;
        m.ram[0x0201] = 0x34;
        m.ram[0x0202] = 0x12;
        step_one(&mut cpu, &mut m, 0x7C);
        assert_eq!(cpu.pc, 0x1234);
    }

    #[test]
    fn cmos_jmp_indirect_crosses_page_without_nmos_bug() {
        let (mut cpu, mut m) = cpu_at(&[0x6C, 0xFF, 0x04], 0x0200);
        m.ram[0x04FF] = 0x34;
        m.ram[0x0500] = 0x12;
        m.ram[0x0400] = 0xFF;
        step_one(&mut cpu, &mut m, 0x6C);
        assert_eq!(cpu.pc, 0x1234);
    }

    #[test]
    fn cmos_new_instructions() {
        // BRA
        let (mut cpu, mut m) = cpu_at(&[0x80, 0x05], 0x0200);
        step_one(&mut cpu, &mut m, 0x80);
        assert_eq!(cpu.pc, 0x0207);

        // PHX / PLX
        let (mut cpu, mut m) = cpu_at(&[0xDA, 0xFA], 0x0200);
        cpu.x = 0x42;
        step_one(&mut cpu, &mut m, 0xDA);
        cpu.x = 0;
        step_one(&mut cpu, &mut m, 0xFA);
        assert_eq!(cpu.x, 0x42);
        assert!(!cpu.flag(FLAG_ZERO));

        // INC A / DEC A
        let (mut cpu, mut m) = cpu_at(&[0x1A, 0x3A], 0x0200);
        cpu.a = 0x7F;
        step_one(&mut cpu, &mut m, 0x1A);
        assert_eq!(cpu.a, 0x80);
        assert!(cpu.flag(FLAG_SIGN));
        step_one(&mut cpu, &mut m, 0x3A);
        assert_eq!(cpu.a, 0x7F);

        // STZ abs
        let (mut cpu, mut m) = cpu_at(&[0x9C, 0x00, 0x03], 0x0200);
        m.ram[0x0300] = 0xFF;
        step_one(&mut cpu, &mut m, 0x9C);
        assert_eq!(m.ram[0x0300], 0);
    }

    #[test]
    fn cmos_tsb_trb_and_bit_immediate() {
        let (mut cpu, mut m) = cpu_at(&[0x04, 0x20], 0x0200);
        cpu.a = 0xF0;
        m.ram[0x20] = 0x0F;
        step_one(&mut cpu, &mut m, 0x04);
        assert_eq!(m.ram[0x20], 0xFF);
        assert!(cpu.flag(FLAG_ZERO));

        let (mut cpu, mut m) = cpu_at(&[0x14, 0x20], 0x0200);
        cpu.a = 0xF0;
        m.ram[0x20] = 0xFF;
        step_one(&mut cpu, &mut m, 0x14);
        assert_eq!(m.ram[0x20], 0x0F);
        assert!(!cpu.flag(FLAG_ZERO));

        let (mut cpu, mut m) = cpu_at(&[0x89, 0x02], 0x0200);
        cpu.a = 0x01;
        cpu.p = FLAG_CONSTANT | FLAG_SIGN | FLAG_OVERFLOW;
        step_one(&mut cpu, &mut m, 0x89);
        assert!(cpu.flag(FLAG_ZERO));
        assert!(cpu.flag(FLAG_SIGN));
        assert!(cpu.flag(FLAG_OVERFLOW));
    }

    #[test]
    fn cmos_rockwell_bit_operations() {
        let (mut cpu, mut m) = cpu_at(&[0x37, 0x20], 0x0200);
        m.ram[0x20] = 0xFF;
        step_one(&mut cpu, &mut m, 0x37); // RMB3
        assert_eq!(m.ram[0x20], 0xF7);

        let (mut cpu, mut m) = cpu_at(&[0x87, 0x20], 0x0200);
        m.ram[0x20] = 0;
        step_one(&mut cpu, &mut m, 0x87); // SMB0
        assert_eq!(m.ram[0x20], 0x01);

        let (mut cpu, mut m) = cpu_at(&[0x2F, 0x20, 0x04], 0x0200);
        m.ram[0x20] = 0;
        step_one(&mut cpu, &mut m, 0x2F); // BBR2, bit clear -> branch
        assert_eq!(cpu.pc, 0x0207);

        let (mut cpu, mut m) = cpu_at(&[0xAF, 0x20, 0x04], 0x0200);
        m.ram[0x20] = 0x04;
        step_one(&mut cpu, &mut m, 0xAF); // BBS2, bit set -> branch
        assert_eq!(cpu.pc, 0x0207);
    }

    #[test]
    fn cmos_decimal_mode_results_and_extra_cycle() {
        let (mut cpu, mut m) = cpu_at(&[0x69, 0x09], 0x0200);
        cpu.a = 0x09;
        cpu.p = FLAG_DECIMAL;
        step_one(&mut cpu, &mut m, 0x69);
        assert_eq!(cpu.a, 0x18);
        assert!(!cpu.flag(FLAG_CARRY));
        assert!(!cpu.flag(FLAG_ZERO));
        assert_eq!(cpu.ticks(0x69), 3);
        cpu.p = 0;
        assert_eq!(cpu.ticks(0x69), 2);

        let (mut cpu, mut m) = cpu_at(&[0x69, 0x01], 0x0200);
        cpu.a = 0x99;
        cpu.p = FLAG_DECIMAL;
        step_one(&mut cpu, &mut m, 0x69);
        assert_eq!(cpu.a, 0x00);
        assert!(cpu.flag(FLAG_CARRY));
        assert!(cpu.flag(FLAG_ZERO));

        let (mut cpu, mut m) = cpu_at(&[0xE9, 0x01], 0x0200);
        cpu.a = 0x00;
        cpu.p = FLAG_DECIMAL | FLAG_CARRY;
        step_one(&mut cpu, &mut m, 0xE9);
        assert_eq!(cpu.a, 0x99);
        assert!(!cpu.flag(FLAG_CARRY));
        assert!(cpu.flag(FLAG_SIGN));
    }

    #[test]
    fn cmos_nop_lengths_and_cycles() {
        // 2-byte NOP #imm skips its operand.
        let (mut cpu, mut m) = cpu_at(&[0x02, 0xEA], 0x0200);
        step_one(&mut cpu, &mut m, 0x02);
        assert_eq!(cpu.pc, 0x0202);

        // 3-byte NOP abs consumes two operand bytes.
        let (mut cpu, mut m) = cpu_at(&[0x5C, 0x34, 0x12], 0x0200);
        step_one(&mut cpu, &mut m, 0x5C);
        assert_eq!(cpu.pc, 0x0203);

        assert_eq!(cpu.ticks(0x03), 1);
        assert_eq!(cpu.ticks(0x5C), 8);
    }
}
