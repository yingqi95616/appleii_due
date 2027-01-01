//! Cycle-budgeted NMOS 6502 interpreter ported from the Arduino sketch.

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
    Adc, And, Asl, Bcc, Bcs, Beq, Bit, Bmi, Bne, Bpl, Brk, Bvc, Bvs,
    Clc, Cld, Cli, Clv, Cmp, Cpx, Cpy, Dec, Dex, Dey, Eor, Inc, Inx, Iny,
    Jmp, Jsr, Lda, Ldx, Ldy, Lsr, Nop, Ora, Pha, Php, Pla, Plp, Rol, Ror,
    Rti, Rts, Sbc, Sec, Sed, Sei, Sta, Stx, Sty, Tax, Tay, Tsx, Txa, Txs,
    Tya,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Mode {
    Imp, Acc, Imm, Zp, Zpx, Zpy, Abs, Absx, Absy, Ind, Indx, Indy, Rel,
}

fn decode(op: u8) -> (Op, Mode) {
    use Mode::*;
    use Op::*;
    match op {
        0x00 => (Brk, Imp),
        0x01 => (Ora, Indx),
        0x05 => (Ora, Zp),
        0x06 => (Asl, Zp),
        0x08 => (Php, Imp),
        0x09 => (Ora, Imm),
        0x0A => (Asl, Acc),
        0x0D => (Ora, Abs),
        0x0E => (Asl, Abs),
        0x10 => (Bpl, Rel),
        0x11 => (Ora, Indy),
        0x15 => (Ora, Zpx),
        0x16 => (Asl, Zpx),
        0x18 => (Clc, Imp),
        0x19 => (Ora, Absy),
        0x1D => (Ora, Absx),
        0x1E => (Asl, Absx),

        0x20 => (Jsr, Abs),
        0x21 => (And, Indx),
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
        0x35 => (And, Zpx),
        0x36 => (Rol, Zpx),
        0x38 => (Sec, Imp),
        0x39 => (And, Absy),
        0x3D => (And, Absx),
        0x3E => (Rol, Absx),

        0x40 => (Rti, Imp),
        0x41 => (Eor, Indx),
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
        0x55 => (Eor, Zpx),
        0x56 => (Lsr, Zpx),
        0x58 => (Cli, Imp),
        0x59 => (Eor, Absy),
        0x5D => (Eor, Absx),
        0x5E => (Lsr, Absx),

        0x60 => (Rts, Imp),
        0x61 => (Adc, Indx),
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
        0x75 => (Adc, Zpx),
        0x76 => (Ror, Zpx),
        0x78 => (Sei, Imp),
        0x79 => (Adc, Absy),
        0x7D => (Adc, Absx),
        0x7E => (Ror, Absx),

        0x81 => (Sta, Indx),
        0x84 => (Sty, Zp),
        0x85 => (Sta, Zp),
        0x86 => (Stx, Zp),
        0x88 => (Dey, Imp),
        0x8A => (Txa, Imp),
        0x8C => (Sty, Abs),
        0x8D => (Sta, Abs),
        0x8E => (Stx, Abs),
        0x90 => (Bcc, Rel),
        0x91 => (Sta, Indy),
        0x94 => (Sty, Zpx),
        0x95 => (Sta, Zpx),
        0x96 => (Stx, Zpy),
        0x98 => (Tya, Imp),
        0x99 => (Sta, Absy),
        0x9A => (Txs, Imp),
        0x9D => (Sta, Absx),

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
        0xD5 => (Cmp, Zpx),
        0xD6 => (Dec, Zpx),
        0xD8 => (Cld, Imp),
        0xD9 => (Cmp, Absy),
        0xDD => (Cmp, Absx),
        0xDE => (Dec, Absx),

        0xE0 => (Cpx, Imm),
        0xE1 => (Sbc, Indx),
        0xE4 => (Cpx, Zp),
        0xE5 => (Sbc, Zp),
        0xE6 => (Inc, Zp),
        0xE8 => (Inx, Imp),
        0xE9 => (Sbc, Imm),
        0xEA => (Nop, Imp),
        0xEB => (Sbc, Imm),
        0xEC => (Cpx, Abs),
        0xED => (Sbc, Abs),
        0xEE => (Inc, Abs),
        0xF0 => (Beq, Rel),
        0xF1 => (Sbc, Indy),
        0xF5 => (Sbc, Zpx),
        0xF6 => (Inc, Zpx),
        0xF8 => (Sed, Imp),
        0xF9 => (Sbc, Absy),
        0xFD => (Sbc, Absx),
        0xFE => (Inc, Absx),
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
        self.p |= FLAG_CONSTANT;
    }

    pub fn soft_reset(&mut self, m: &mut Machine) {
        self.pc = m.read(0x03F2) as u16 | ((m.read(0x03F3) as u16) << 8);
    }

    pub fn exec(&mut self, m: &mut Machine, tickcount: i32) -> i64 {
        self.clockgoal += tickcount as i64;
        let mut total = 0i64;
        while self.clockgoal > 0 {
            let op = self.fetch(m);
            let c = TICKTABLE[op as usize] as i64;
            m.cycles = m.cycles.wrapping_add(c as u64);
            self.p |= FLAG_CONSTANT;
            self.step(op, m);
            self.clockgoal -= c;
            total += c;
        }
        total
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
            Imp | Acc | Rel => None,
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
            Indy => {
                let zp = self.fetch(m);
                let lo = m.read(zp as u16) as u16;
                let hi = m.read(zp.wrapping_add(1) as u16) as u16;
                Some((lo | (hi << 8)).wrapping_add(self.y as u16))
            }
            Ind => None, // handled directly by JMP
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
        let a = self.a as u16;
        let v = val as u16;
        let carry = (self.p & FLAG_CARRY) as u16;
        let mut result = a + v + carry;
        self.set_flag(FLAG_CARRY, (result & 0xFF00) != 0);
        self.set_flag(FLAG_ZERO, (result & 0x00FF) == 0);
        self.set_flag(FLAG_SIGN, (result & 0x0080) != 0);
        self.set_flag(FLAG_OVERFLOW, ((result ^ a) & (result ^ v) & 0x0080) != 0);
        if self.flag(FLAG_DECIMAL) {
            self.set_flag(FLAG_CARRY, false);
            if (result & 0x000F) > 0x0009 {
                result = result.wrapping_add(0x0006);
            }
            if (result & 0x00F0) > 0x0090 {
                result = result.wrapping_add(0x0060);
                self.set_flag(FLAG_CARRY, true);
            }
        }
        self.a = result as u8;
    }

    fn sbc(&mut self, val: u8) {
        let a = self.a as u16;
        let v = (val as u16) ^ 0x00FF;
        let carry = (self.p & FLAG_CARRY) as u16;
        let mut result = a + v + carry;
        self.set_flag(FLAG_CARRY, (result & 0xFF00) != 0);
        self.set_flag(FLAG_ZERO, (result & 0x00FF) == 0);
        self.set_flag(FLAG_SIGN, (result & 0x0080) != 0);
        self.set_flag(FLAG_OVERFLOW, ((result ^ a) & (result ^ v) & 0x0080) != 0);
        if self.flag(FLAG_DECIMAL) {
            self.set_flag(FLAG_CARRY, false);
            result = result.wrapping_sub(0x0066);
            if (result & 0x000F) > 0x0009 {
                result = result.wrapping_add(0x0006);
            }
            if (result & 0x00F0) > 0x0090 {
                result = result.wrapping_add(0x0060);
                self.set_flag(FLAG_CARRY, true);
            }
        }
        self.a = result as u8;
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
            Bpl | Bmi | Bvc | Bvs | Bcc | Bcs | Bne | Beq => {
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
                    _ => false,
                };
                if take {
                    self.pc = self.pc.wrapping_add(off);
                }
            }
            Brk => {
                self.pc = self.pc.wrapping_add(1);
                self.push16(m, self.pc);
                self.push8(m, self.p | FLAG_BREAK);
                self.p |= FLAG_INTERRUPT;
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
                        let hi_addr = (ptr & 0xFF00) | ((ptr.wrapping_add(1)) & 0x00FF);
                        let hi = m.read(hi_addr) as u16;
                        self.pc = lo | (hi << 8);
                    }
                    _ => {}
                }
            }

            // Stack and implied instructions.
            Pha => self.push8(m, self.a),
            Php => self.push8(m, self.p | FLAG_BREAK),
            Pla => {
                self.a = self.pull8(m);
                self.nz(self.a);
            }
            Plp => {
                self.p = self.pull8(m) | FLAG_CONSTANT;
            }
            Clc => self.set_flag(FLAG_CARRY, false),
            Sec => self.set_flag(FLAG_CARRY, true),
            Cld => self.set_flag(FLAG_DECIMAL, false),
            Sed => self.set_flag(FLAG_DECIMAL, true),
            Cli => self.set_flag(FLAG_INTERRUPT, false),
            Sei => self.set_flag(FLAG_INTERRUPT, true),
            Clv => self.set_flag(FLAG_OVERFLOW, false),
            Nop => {}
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
                self.p = (self.p & !0xC0) | (v & 0xC0);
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
                let addr = self.effective_addr(mode, m).unwrap();
                let r = m.read(addr).wrapping_add(1);
                self.nz(r);
                m.write(addr, r);
            }
            Dec => {
                let addr = self.effective_addr(mode, m).unwrap();
                let r = m.read(addr).wrapping_sub(1);
                self.nz(r);
                m.write(addr, r);
            }
        }
    }
}
