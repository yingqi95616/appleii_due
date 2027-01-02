# Apple II / II+ Emulator — Technical Documentation

This document describes both implementations in this repository:

1. **Arduino Due version** — original C++/Arduino sketch (`test_ram.ino`,
   `cpu6502.ino`, `video.ino`, `disk.ino`, etc.)
2. **Rust Linux port** — `rust-apple2/` (`src/*.rs`)

It covers architecture, memory mapping, CPU, video, storage, timing,
peripherals, frontends, memory budget, known issues, build procedures, and
extension points.

---

## 1. Architecture overview

### 1.1 Shared model

Both implementations emulate an Apple II/II+ with:

- 6502 CPU (official NMOS opcodes, decimal mode, fixed opcode cycle table)
- 64 KB address space with 48 KB main RAM and a Language Card-style upper
  16 KB (12 KB + 4 KB bank-switched)
- 12 KB Apple II+ ROM mapped at `$D000–$FFFF`
- 40×24 text, lo-res graphics, hi-res graphics, mixed modes, page 1/page 2
- Memory-mapped soft switches at `$C000–$C0FF`
- Disk II controller in slot 6 (`$C0E0–$C0EF` I/O, `$C600–$C6FF` slot ROM)
- Keyboard at `$C000`/`$C010`, speaker at `$C030`
- Two disk drives

The Rust port uses the same ROM bytes, Disk II ROM bytes, Disk II conversion
tables, AppleFont glyphs, and 6502 tick table extracted from the Arduino
sources into `rust-apple2/src/generated.rs`.

### 1.2 Arduino Due data flow

```text
                 +-------------------------------+
 USB keyboard -->| KeyboardController callback   |
                 | keyPressed(): curkey = key|80 |
                 +---------------+---------------+
                                 |
                                 v
 +----------------+       +------+-------+       +------------------+
 | SD card        |<----->| disk.ino     |<----->| cpu6502.ino      |
 |  .DSK/.PO/.NIB |       | 2 drives     |       | 6502 core + bus  |
 +----------------+       | nibble cache |       | read6502/write6502|
                          +--------------+       +--------+---------+
                                                          ^
                                                          |
 +----------------+       +----------------+       +-------+--------+
 | Joystick/button|<----->| Analog/GPIO    |<----->| $C000-$C0FF I/O |
 | Speaker pin 8  |       | DueTimer 75 us |       | video/disk/keys |
 +----------------+       +-------+--------+       +-------+--------+
                                  |                        |
                                  v                        v
                          +-------+--------+       +-------+--------+
                          | video.ino       |<----->| video RAM       |
                          | scanner (ISR)   |       | + dirty caches  |
                          +-------+--------+       +----------------+
                                  |
                                  v
                          +-------+--------+
                          | UTFT HX8347I   |
                          | TFT LCD        |
                          +----------------+
```

The main loop alternates:

```text
exec6502(10000);          // run 10,000 emulated cycles
usb.Task();               // service USB keyboard
update CPU frequency UI occasionally
```

Timer1 interrupts every 75 µs and runs `video_scanner()` in interrupt context,
which draws changed text/lo-res/hi-res bytes to the LCD.

### 1.3 Rust Linux data flow

```text
 +-----------------------+
 | main.rs               |
 | frame loop (~60 Hz)   |
 |   poll input          |
 |   cpu.exec(17030)     |
 |   render framebuffer  |
 +----+-------------+----+
      |             |
      |             v
      |      +------+------------------+
      |      | video.rs                |
      |      | 560x192 RGB framebuffer |
      |      | text / lores / hires    |
      |      +------+------------------+
      |             |
      v             v
 +----+----+   +----+----+      +--------------------+
 | X11     |   | ANSI    |      | headless snapshot  |
 | x11rb   |   | terminal|      | text output        |
 +---------+   +---------+      +--------------------+

 +-----------------------+
 | cpu6502.rs            |
 |  6502 interpreter     |<-----> machine.rs (Apple II bus / soft switches)
 +-----------------------+              |
                                         +--> disk.rs (Disk II controller,
                                              in-memory nibble buffers)
```

The Rust port has no timer ISR for video or disk. One main thread polls input,
executes one 60 Hz frame's worth of 6502 cycles (`17030` cycles), then renders
or presents the display. This removes the Arduino version's ISR/main-loop
concurrency hazards.

---

## 2. Apple II memory map and bus logic

### 2.1 Address space

| Address range | Read behavior | Write behavior |
|---|---|---|
| `$0000–$BFFF` | Main 48 KB RAM | Main 48 KB RAM |
| `$C000–$CFFF` | Memory-mapped I/O and slot ROM | Soft switches / Disk II / ignored |
| `$D000–$FFFF` | Chosen Language Card bank or ROM | Banked RAM or ignored, depending on write switch |

### 2.2 RAM array layout

Both implementations use a single 64 KB array:

- `$0000–$BFFF`: 48 KB main RAM
- `$C000–$CFFF`: physically reserved for **BANK2RAM** (a 4 KB alias used when
  Language Card bank 2 is selected for `$D000–$DFFF`)
- `$D000–$FFFF`: 12 KB `BANK1` RAM region

`BANK2RAM` points at `&RAM[0xC000]`. Thus when bank 2 is selected:

- `$D000–$DFFF` reads/writes `RAM[$C000–$CFFF]`
- `$E000–$FFFF` reads/writes the normal `RAM[$E000–$FFFF]` (shared with bank 1)

This mirrors the Arduino original and gives the physical 64 KB memory budget
needed for Language Card + 48 KB main RAM.

### 2.3 Language Card bank state

Two state variables are tracked:

- read-selection bank (`dfswitch`): `ROM`, `BANK1`, `BANK2`
- write-selection bank (`dfswitchwr`): `ROM` (writes ignored), `BANK1`, `BANK2`

Initial values (matching `setup()`):

- `dfswitch = BANK_ROM`
- `dfswitchwr = BANK2`

Language Card switches at `$C080–$C08F` (reads and writes in the original
emulator):

| Low nibble | Read bank | Write bank |
|---|---|---|
| `0x0`, `0x4` | BANK2 | ROM (no write) |
| `0x1`, `0x5` | ROM | BANK2 |
| `0x2`, `0x6` | ROM | ROM (no write) |
| `0x3`, `0x7` | BANK2 | BANK2 |
| `0x8`, `0xC` | BANK1 | ROM (no write) |
| `0x9`, `0xD` | ROM | BANK1 |
| `0xA`, `0xE` | ROM | ROM (no write) |
| `0xB`, `0xF` | BANK1 | BANK1 |

Note: real Apple II Language Card hardware uses a double-read pre-write latch;
both implementations model the resulting bank selections directly. This is
sufficient for DOS 3.3 and common Apple II+ software, but not cycle-exact.

---

## 3. CPU core (6502)

### 3.1 Implemented instructions

Both versions implement the documented NMOS 6502 instruction set. The Rust
port additionally implements the CMOS 65C02 extensions:

- Loads/stores: `LDA/LDX/LDY/STA/STX/STY`
- Transfers: `TAX/TAY/TXA/TYA/TSX/TXS`
- Stack: `PHA/PLA/PHP/PLP`
- Logic: `AND/ORA/EOR/BIT`
- Arithmetic: `ADC/SBC`, `CMP/CPX/CPY`, `INC/DEC/INX/DEX/INY/DEY`
- Shifts/rotates: `ASL/LSR/ROL/ROR` (accumulator and memory)
- Branches: `BCC/BCS/BEQ/BNE/BMI/BPL/BVC/BVS`
- Jumps/calls: `JMP` (absolute and indirect), `JSR`, `RTS`, `RTI`, `BRK`
- Flags/control: `CLC/SEC/CLI/SEI/CLD/SED/CLV/NOP`

- 65C02: `BRA`, `PHX/PHY/PLX/PLY`, `STZ`, `TSB/TRB`, `INC A/DEC A`, `BIT #imm`
- 65C02 addressing: `(zp)`, `JMP (abs,X)`, fixed `JMP (abs)` page boundary
- 65C02 Rockwell/WDC bit operations: `RMB0–7`, `SMB0–7`, `BBR0–7`, `BBS0–7`
- 65C02 NOP encodings (1/2/3-byte forms), interrupt decimal-flag clearing,
  valid N/V/Z flags in decimal mode, and +1 cycle for decimal ADC/SBC

The Due sketch's optional undocumented-opcode helpers (`lax`, `sax`, `dcp`,
`isb`, `slo`, `rla`, `sre`, `rra`) are compiled out (`UNDOCUMENTED` not
defined) and are not wired into `exec6502()`. The Rust port treats remaining
undefined opcodes as 65C02 NOPs.

### 3.2 Flags

```
C = 0x01   Z = 0x02   I = 0x04   D = 0x08
B = 0x10   U = 0x20   V = 0x40   N = 0x80
```

The unused/constant bit `U` (`FLAG_CONSTANT`) is kept set during execution.
`PLP`/`RTI` restore flags and force `U` set (due sketch also forces constant).

### 3.3 Decimal mode

The Arduino Due implementation uses the original sketch's decimal adjustment
algorithm. The Rust port implements 65C02 BCD addition/subtraction with valid
N/V/Z flags and the extra decimal-mode cycle:

Arduino sketch algorithm:

- **ADC**: compute binary sum/flags, then if decimal:
  - clear carry
  - if low nibble > 9: add `$06`
  - if high nibble > `$90`: add `$60`, set carry
- **SBC**: compute binary sum with `value ^ $FF`, then if decimal:
  - clear carry
  - subtract `$66`
  - low nibble > 9: add `$06`
  - high nibble > `$90`: add `$60`, set carry

This is simpler than full NMOS BCD flag edge-case modeling but matches the
original sketch and is adequate for ordinary Apple II software.

### 3.4 Reset and soft reset

- `reset`: reads PC from `$FFFC/$FFFD`; sets `A=X=Y=0`, `SP=$FD`,
  flags = constant set; interrupts not globally modeled.
- `softreset`: reads PC from `$03F2/$03F3`. This is the Apple II/DOS warm-start
  vector and is bound to **F12** in both implementations.
- NMI/IRQ vectors (`$FFFA/$FFFE`) exist in the ROM and `nmi6502`/`irq6502`
  helpers exist in the Due sketch, but no interrupt sources drive them.

### 3.5 Timing

Both versions use the same 256-byte `TICKTABLE`, indexed by opcode:

- `exec6502(tickcount)` / `Cpu6502::exec(..., tickcount)` adds `tickcount` to
  an accumulated cycle goal and executes instructions until the goal is met,
  subtracting `TICKTABLE[opcode]` per instruction.
- Page-crossing and taken-branch extra cycles are **not** applied (the
  original sketch has those checks commented out).
- The Rust CPU also overrides cycle counts for 65C02 opcodes/NOPs and adds the
  +1 decimal-mode cycle for ADC/SBC.
- In Rust, `exec()` returns total cycles actually charged; the frame loop calls
  it with `17030` cycles per nominal 60 Hz frame (1.023 MHz / 60 ≈ 17050).

---

## 4. Memory-mapped I/O and soft switches

I/O page `$C000–$C0FF` is decoded by middle address bits
`(address >> 4) & 0xFF` in both implementations.

| Address | Function | Behavior |
|---|---|---|
| `$C000` | Keyboard data | Returns `curkey` (bit 7 = key strobe/high bit) |
| `$C010` | Keyboard strobe | Clears bit 7 of `curkey`; returns it |
| `$C011` | Bank 2/1 status | bit 7 = 1 unless `dfswitch == BANK1` |
| `$C012` | RAM/ROM status | bit 7 = 1 unless `dfswitch == ROM` |
| `$C030` | Speaker | Any read/write toggles speaker; Due drives pin 8 |
| `$C050` | Graphics | Clears text mode |
| `$C051` | Text | Sets text mode |
| `$C052` | Full screen | Clears mixed mode |
| `$C053` | Mixed | Sets mixed mode |
| `$C054` | Page 1 | Clears page 2 |
| `$C055` | Page 2 | Sets page 2 |
| `$C056` | Lo-res | Clears hires |
| `$C057` | Hi-res | Sets hires |
| `$C061–$C063` | Buttons 1–3 | Return `$80` when pressed else `$00` |
| `$C064–$C067` | Paddles 0X/0Y/1X/1Y | Return `$80` until timeout else `$00` |
| `$C070` | Paddle trigger | Resets paddle counters (Due also samples analog inputs) |
| `$C080–$C08F` | Language Card | Bank/write controls |
| `$C0B0–$C0BF` | Slot 3 I/O space | Returns 0; the SoftCard has no I/O registers |
| `$C0E0–$C0EF` | Disk II controller (slot 6 I/O) | See section 6 |
| `$C300–$C3FF` | Z80 SoftCard slot page (slot 3) | Reads 0; any write from either CPU flips bus ownership |
| `$C400–$C4FF` | Slot 4 | Reads 0, writes ignored |
| `$C600–$C6FF` | Disk II slot ROM | 256-byte Disk II boot ROM |

### 4.1 Display switch model difference

**Due version:** `disp_mode` is a separate global from `screen_mode` and the
soft-switch handler calls `graphics_mode()`/`text_mode()` immediately on some
switches. `$C053` and `$C057` unconditionally call graphics-mode functions even
if `disp_mode` still says text, which can cause the scanner to draw graphics
while text mode was logically selected.

**Rust version:** the four independent latch bits (`text_mode`, `mixed_mode`,
`page2`, `hires`) are updated by the soft switches, and `display_mode()` derives
the active mode from them:

```
if text_mode       -> Text
else if hires      -> MixedHiRes if mixed_mode else HiRes
else               -> MixedLoRes if mixed_mode else LoRes
```

This matches the Apple II hardware latch model and avoids the Due bug.

### 4.2 Keyboard model

- `curkey` holds the last key with bit 7 set.
- Reading `$C000` returns `curkey` without clearing the strobe.
- Reading `$C010` (and other `$C01x` reads/writes in the Due code) clears bit 7
  and returns the key.
- There is no key-release or typematic model; the host frontend sets `curkey`
  for each key event.

---

## 5. Video subsystem

### 5.1 Text memory layout

Text/lores page addresses:

- Page 1: `$0400–$07FF`
- Page 2: `$0800–$0BFF`

The 24×40 screen is interleaved with 8-byte "screen holes":

```
offset(row, col) = base + (row % 8) * 0x80 + (row / 8) * 0x28 + col
```

Rows 0–7 start at `base + 0x000`, rows 8–15 at `base + 0x028`, rows 16–23 at
`base + 0x050`; each row advances `0x80` between blocks of 8 rows.

### 5.2 Text character encoding

Text bytes use the Apple II convention:

- `>= $A0`: normal character; display code `byte & $7F`
- `< $40`: inverse character; code = byte (if `< $20` add `$40`), black on white
- `$40–$7F`: flashing character; if `> $5F` subtract `$40`; inverse when
  flash phase is on
- `$80–$9F`: treated as normal control-code cells

The Apple 8×8 font is stored in `AppleFont.c` (764 bytes: 4-byte header + 95
glyphs × 8 bytes). Only bits 7..1 of each glyph row are displayed as 7
columns (the Arduino UTFT build plots the first 7 bits; the Rust framebuffer
maps bits 7..1 to 7 pixels).

**Font glyph mapping quirk:** in `AppleFont.c`, the glyph slots for `]`, `^`,
`_`, and backtick are shifted relative to standard ASCII (`$5D` contains `_`,
`$5E` contains `]`, `$5F` contains `^`, `$60` contains `_`). The Rust
`glyph_byte()` remaps those characters so the Apple II `]` prompt and BASIC
punctuation render correctly.

### 5.3 Lo-res graphics

Lo-res uses the same 40×24 text page layout. Each byte represents one 14×8
half-dot block (7×8 original pixels):

- low nibble (`byte & 0x0F`) = top 4 scanlines color index
- high nibble (`byte >> 4`) = bottom 4 scanlines color index

Palette (from `video.ino` / used in Rust):

| Index | Color | RGB |
|---:|---|---|
| 0 | black | 0,0,0 |
| 1 | red | 227,30,96 |
| 2 | dark blue | 96,78,189 |
| 3 | purple | 255,68,253 |
| 4 | dark green | 0,163,96 |
| 5 | gray | 156,156,156 |
| 6 | medium blue | 20,207,253 |
| 7 | light blue | 208,195,255 |
| 8 | brown | 96,114,3 |
| 9 | orange | 255,106,60 |
| 10 | grey | 156,156,156 |
| 11 | pink | 255,160,208 |
| 12 | light green | 20,245,60 |
| 13 | yellow | 208,221,141 |
| 14 | aqua | 114,255,208 |
| 15 | white | 255,255,255 |

### 5.4 Hi-res memory layout

Hi-res pages:

- Page 1: `$2000–$3FFF` (8 KB)
- Page 2: `$4000–$5FFF` (8 KB)

280×192 pixels; each byte holds 7 pixels (bits 0–6; bit 0 is leftmost) and bit
7 is the palette/half-pixel shift bit. 40 bytes per scanline; lines are
interleaved in 3-line groups across thirds of the screen with 8-byte screen
holes.

Address of byte column `col` (0..39) on scanline `y` (0..191):

```
addr = base + (y & 7) * 0x400
            + ((y >> 3) & 7) * 0x80
            + (y >> 6) * 0x28
            + col
```

Equivalent to `base + (y & 0x07)<<10 + (y & 0x38)<<4 + (y & 0xC0)>>2 + (y & 0xC0)>>4 + col`.

### 5.5 Hi-res rendering: Due version

`video.ino`'s `plot_hgr_byte()` draws 7 pixels with a simplified artifact model:

- `color_code[2][2] = {{PURPLE, GREEN}, {BLUE, ORANGE}}`
- bit 7 selects row 0 (purple/green) or row 1 (blue/orange)
- starting `sel` depends on `screen_x % 2` (each byte is 7 pixels, so parity
  alternates per byte)
- each pixel bit set picks `color_code[color_select][sel]`; `sel` toggles per
  pixel
- adjacent lit pixels are not modeled as white artifact cancellation; there
  is no cross-byte 3-bit context

The scanner redraws only bytes differing from a cached `video_ram_hires[]`
buffer. Display modes are scanned by Timer1 interrupt; each Timer tick
processes 1 byte in text/lo-res/mixed-lo-res modes and 8 bytes in hi-res modes
(so effective refresh rates differ significantly between modes).

### 5.6 Hi-res rendering: Rust version

The Rust port implements a **560×192 half-dot framebuffer** based on the
classic Apple II artifact-color approach (as used in MAME's Apple II video
implementation):

1. Each 7-bit byte is expanded to 14 sub-pixels via `DOUBLE_7_BITS`:
   each source bit becomes two identical sub-pixels (`00` or `11`).
2. If bit 7 of the byte is set, the 14-bit word is shifted left by one sub-pixel
   and the previous byte's top sub-pixel bit is inserted at bit 0:
   ```text
   word = ((word << 1) + last_output_bit) & 0x3fff;
   last_output_bit = word >> 13;
   ```
   This models the half-pixel color phase shift caused by bit 7.
3. Pixels are decoded per scanline with a 3-bit context window across byte
   boundaries (`w` accumulates `words[col] << 3` and `words[col+1] << 17`,
   shifting right one bit per sub-pixel) and a 7-bit window indexes
   `ARTIFACT_LUT[0][w & 0x7f]`.
4. The 4-bit nibble is rotated by `(col*14 + bit) & 3` (`rotl4b`) to apply
   alternating chroma phase; the resulting 0–15 index maps to the Apple II
   color palette above.

The LUT implements pixel-run artifact coloring rules: runs of 4+ off pixels
are black, 3-off/2-off runs produce dark colors, isolated pixels depend on
their 5-pixel neighborhood, adjacent lit pixels produce white, with a known
exception for the `0010000` edge case. MAME ships two tables; the Rust port
uses `ARTIFACT_LUT[0]` (standard B&W-bias pixel-run table).

Rendering modes:

- **Text**: glyph drawn from `APPLE_FONT` into 14×8 cells (7 glyph columns
  doubled, 8 scanlines).
- **Lo-res**: each byte fills a 14×8 cell with top/bottom palette halves.
- **Hi-res**: 40 bytes × 14 sub-pixels = 560 pixels per scanline.
- **Mixed lo-res/hi-res**: rows/scans 0–159 graphics, rows 160–191 text.
- **Inverse/flashing text**: inverse toggles foreground/background; flash phase
  toggles on a frame counter in the frontends.
- **Page 1 / page 2**: both text and graphics pages supported.

The Rust X11 frontend scales the 560×192 framebuffer to 560×384 logical pixels
(vertical 2× for a 4:3-like aspect), then applies integer `--scale` (default 2
→ 1120×768). The ANSI terminal fallback reduces framebuffer regions to 40×24
colored cells (`▀` half-blocks for lo-res; dominant palette color for hi-res).

### 5.7 Due display output

- TFT controller: HX8347I via UTFT constructor `UTFT myGLCD(HX8347I, 38, 39, 40, 41)`.
- Origin offset: `SCREEN_X_ORIG = 20`; 40 columns × 7 pixels = 280 px wide.
- Text uses `myGLCD.printChar()` with `AppleFont` and 8 px row height.
- Lo-res draws two 7×4 `fillRect()` color blocks per byte.
- Hi-res draws 7 pixels per byte using `setXY()`/`setPixel()`.
- `show_cpu_freq()` stops Timer1 temporarily, prints frequency at `(1, 200)`,
  then restarts Timer1.
- `flash_mode` toggles every `FLASH_COUNT_INIT = 5000` timer interrupts
  (initial count 10000 in `reset_graphics()`).

---

## 6. Disk II emulation

### 6.1 Controller registers (`$C0E0–$C0EF`)

Both implementations follow the original `cpu6502.ino` handlers:

| Low nibble | Read | Write |
|---|---|---|
| `0x0,0x2,0x4,0x6` | Phase off, returns `$0D` | Ignored |
| `0x1,0x3,0x5,0x7` | Phase on; stepper phase update on selected drive; returns `$0D` | Ignored |
| `0x8` | Motor off; LED off; returns `$A0` | Motor off; LED off |
| `0x9` | Motor on selected drive; returns `$A0` | Motor on selected drive; LED on |
| `0xA` | Select Drive 1; returns `$A0` | Select Drive 1 |
| `0xB` | Select Drive 2; returns `$A0` | Select Drive 2 |
| `0xC` | Read/write next byte at current track/byte pointer; returns byte buffer | Ignored |
| `0xD` | Returns `$A0` | Load data latch (`drivelatch = value`) |
| `0xE` | Set read mode; returns writeprotect bit + `latch0ee` | Set read mode |
| `0xF` | Set write mode; returns `0` for drive 1 / `1` for drive 2 | Set write mode, `latch0ee = value & 0x1F` |

### 6.2 Drive state machine

Each `Drive` tracks:

- `drive` (1 or 2)
- `typ` (0 none, 1 DOS, 2 ProDOS, 3 raw nibble)
- `volume` (default 254)
- `phase` (0..69; default 69 = track 34 × 2 - 1)
- `track` (0..34; derived as `phase >> 1`)
- `tracksize` (`$186A` = 6250 effective bytes for converted images; `$1A00` =
  6656 for raw `.nib`)
- `bytepointer` (0..tracksize)
- `access` (`true` = read, `false` = write)
- `writeprotected` / `changed`

Stepping behavior on odd phase reads:

```
i = (phase + 1) & 3
if i == phase_addr:
    if phase < 69: phase++; track = phase >> 1
else if ((i + 2) & 3) == phase_addr:
    if phase > 0: phase--; track = phase >> 1
```

Disk byte addressing uses a 0x1A00 (6656) byte stride per track in the nibble
buffer. Converted images place valid sector data in the first 6250 bytes of
each track; the remainder is gap fill (`$AA`).

### 6.3 Disk image formats

| Type | Accepted size | Conversion |
|---|---:|---|
| DOS-order `.dsk` | 143,360 | 6-and-2 nibble conversion with `dospos[]` sector map |
| ProDOS-order `.po` | 143,360 | 6-and-2 nibble conversion with `prodospos[]` sector map |
| Raw `.nib` | 233,472 (35 × 0x1A00) | Used directly as nibble stream (Rust port) |

The Due version's `driveload()` accepts `< 143360` as failure and converts
images `< 218750` bytes, detecting `.PO` by substring; `file_list()` only
lists `.DSK` files, so the `.PO` branch is effectively unreachable from the
Due UI. Images `>= 218750` fall through without setting proper type/size.

The Rust port validates exact sizes and accepts `.po` via filename suffix.

### 6.4 6-and-2 nibble conversion

Both versions implement the same conversion from `disk.ino`:

- Sector physical map tables:
  - `dospos`: `00,0D,0B,09,07,05,03,01,0E,0C,0A,08,06,04,02,0F`
  - `prodospos`: `00,02,04,06,08,0A,0C,0E,01,03,05,07,09,0B,0D,0F`
- Each track is laid out with 16 sectors spaced 390 bytes apart (for
  tracksize `$186A`), then 10 gap bytes and `0xAA` fill to `0x1A00`.
- Each sector contains:
  - 3-byte address prolog `D5 AA 96`
  - volume/track/sector/checksum encoded as 4-and-4 (`((value >> 1) & 0x55) | 0xAA`, `(value & 0x55) | 0xAA`)
  - epilog `DE AA EB`, gap, data prolog `D5 AA AD`
  - 86 `diskzap` nibbles + 256 `diskhap` nibbles encoded via XOR and `diskwit[]`
  - epilog `DE AA EB`, gap
- Conversion uses 256-byte raw image sectors sequentially (`secpointer += 256`
  per logical sector, `track*16 + sector` order in the source image).
- The 256-byte decode/inverse in `drivewritesector()` uses `luet[]`; Rust
  tests verify the DOS and ProDOS conversion round-trip for sector 0.

### 6.5 Disk write behavior and limitations

- **Due:** write mode writes bytes to the SD `tempFile` nibble buffer and sets
  `changed = true`. `drivesave()` has a missing-braces bug making it call
  `drivewritesector()` once with out-of-range track/sector and never save; it is
  also never called. Disk changes are therefore not persisted.
- **Rust:** writes modify the in-memory nibble `Vec<u8>`; they are not written
  back to the host `.dsk`/`.po`. No write protection toggling UI.
- **Performance:** Due performs an SD seek + read/write per `$C0EC` nibble
  access (very slow and high SD wear). Rust keeps the full converted nibble
  buffer in memory, so disk accesses are fast.
- **No cycle-accurate rotation:** the Disk II is a byte-stream controller tied
  to CPU accesses, not a rotational bit stream; copy-protected nibble disks and
  timing-sensitive loaders may not work.
- **Card presence:** in Rust, the Disk II slot ROM is hidden until at least one
  disk image is loaded, so a diskless boot reaches Applesoft instead of
  polling an empty drive. Due hides it only when SD initialization fails
  (`icardok == false`).

---

## 7. Peripherals and input

### 7.1 Arduino Due peripherals

- **TFT LCD:** UTFT HX8347I on pins 38–41; custom `AppleFont.c` 8×8 glyphs.
- **USB keyboard:** `USBHost usb; KeyboardController keyboard(usb);` with
  `keyPressed()` callback. ASCII lowercase a–z are converted to uppercase and
  bit 7 is set. Backspace `$7F` maps to Apple left-arrow `$88`. Special keys
  use `keyboard.getOemKey()`:
  - F9 toggles frequency display
  - F10 changes Drive 1 disk image
  - F11 changes Drive 2 disk image
  - F12 calls `softreset()`
- **SD card:** SdFat soft SPI (`SOFT_MISO=50`, `SOFT_MOSI=51`, `SOFT_SCK=52`,
  `SD_CS=53`). `driveinit()` calls `SD.begin(53)` and sets `icardok`.
- **File picker:** `getdskfile()` lists up to 20 `.DSK` 8.3 names uppercase,
  displays them on the TFT, and waits for USB arrows/Enter/Esc.
- **Speaker:** `sound.ino` toggles pin 8 directly via `PIO_SODR`/`PIO_CODR`
  on every `$C030` access (no waveform synthesis/filtering).
- **Joysticks:** `joystickinit()` samples 100 ADC readings per axis and stores
  center offsets; `$C070` read computes timeout values from `analogRead()` in
  the CPU I/O path; paddle reads increment counters and return `$80` until
  timeout then `$00`.
- **Buttons:** three `Button` objects on pins 9, 10, 11; only `button1.begin()`
  is called in `setup()` (buttons 2/3 initialization should be verified).
- **Drive LED:** pin 13 set high/low with motor on/off.

### 7.2 Rust Linux input/output

- **X11 (`x11_frontend.rs`):** pure-Rust client via `x11rb`. Builds a
  keycode→(unshifted, shifted) keysym map at startup:
  - printable ASCII sent with lowercase converted to uppercase
  - Return (`$0D`), Backspace (`$08` → left arrow `$88`), Escape (`$1B`)
  - arrow keys: Left → `$88`, Right → `$95`
  - Ctrl+letter → Apple control code (`ascii & 0x1F`)
  - F2 (`XK_F2 = 0xFFBF`) → toggle green monochrome monitor mode
  - F10 (`XK_F10 = 0xFFC7`) / F11 (`XK_F11 = 0xFFC8`) → disk-image menu for Drive 1 / Drive 2
  - F12 (`XK_F12 = 0xFFC9`) → `cpu.soft_reset(machine)`
  - Ctrl+] → quit
  - WM_DELETE_WINDOW / DestroyNotify → quit
  - Expose → force redraw
  Window: 560×384 logical scaled by `--scale` (default 2 → 1120×768).
  Presentation converts RGB to the server's visual masks and sends ZPixmap
  `put_image`; no external GUI library.
- **Terminal (`terminal.rs` + `main.rs`):**
  - Raw POSIX termios via `libc`: disables ICANON/ECHO/ISIG/IEXTEN/IXON,
    uses VMIN=0/VTIME=0 nonblocking reads, alternate screen + hidden cursor.
  - Parses ANSI CSI/SS3 sequences: Left/Right arrows, F2 green monitor toggle
    (`ESC [ 1 2 ~` / `ESC O Q`), F10/F11 disk menus (`ESC [ 2 1 ~` /
    `ESC [ 2 3 ~`), and F12 (`ESC [ 2 4 ~`); other sequences ignored;
    standalone ESC sent as Apple ESC (`$9B`).
  - Disk picker (`disk_menu.rs`) discovers `.dsk/.do/.po/.nib` images in
    `disks/`, shows a numbered menu at startup when `--disk1` is omitted, and
    supports Drive 1/Drive 2 changes via F10/F11.
  - Ctrl+] quits and restores termios.
  - Renders 40×24 ANSI truecolor frames; redraws only when changed, every
    4th frame (~15 FPS), CPU still runs 60 Hz.
- **Headless:** runs N cycles in chunks of up to 1,000,000, prints a plain-text
  screen snapshot and final CPU registers.
- **Sound (`sound.rs`, `pulse.rs`):** `$C030` accesses toggle `speaker_state`
  exactly like `sound.ino`, timestamped by a monotonic CPU cycle counter
  maintained in the 6502 `exec` loop. Interactive frontends enable an audio
  output thread and render the speaker timeline once per 60 Hz frame at
  44.1 kHz using box-filter averaging for anti-aliasing and a one-pole
  DC-blocking high-pass filter. Output tries ALSA first (dynamically loaded
  `libasound.so.2`) and falls back to a minimal PulseAudio native-protocol
  client over the Unix socket (`pulse.rs`), which works on WSLg and desktops
  without an ALSA card. The Pulse client keeps stream lifetime short (opened
  on demand, closed shortly after sound stops) to avoid WSLg's RDP sink
  latency buildup, and resynchronizes after underflows.
- **No host joystick/buttons yet.** Paddles default to centered timeouts
  `[128; 4]`; buttons remain false.

---

## 8. Timing, interrupts, and scheduling

### 8.1 Due timing

- `Timer1` attached to `video_scanner`, period `75` µs (~13.3 kHz).
- `loop()` calls `exec6502(10000)`, adds 10,000 to `clocktotal`, and every
  >1e6 cycles calls `show_cpu_freq()` with `clocktotal / (millis - tstart)`.
- USB polling only occurs once per `exec6502(10000)` loop iteration.
- Display refresh is inconsistent across modes because scanners process
  different numbers of bytes per timer tick (1 vs 8).
- Heavy LCD calls inside the timer ISR (fillRect/setPixel/printChar, pinCS
  toggling) can exceed the 75 µs period; mode switches and CPU code run from
  main context while Timer1 ISR accesses the same LCD and video caches with no
  locking. This is the main architectural weakness of the Due version.
- `show_cpu_freq()` stops/starts Timer1 around its serial LCD update.

### 8.2 Rust timing

- Frame loop target: 60 Hz (`16,666,667 ns`), 17,030 CPU cycles per frame
  (~1.02 MHz nominal).
- X11: renders every 2nd frame (~30 FPS) and only uploads if framebuffer differs
  from last presented frame or an Expose occurred.
- Terminal: renders every 4th frame (~15 FPS), only writes if ANSI string
  differs.
- Flash phase: `((frame / 32) & 1)` toggles roughly every 0.53 s.
- If the loop falls behind by more than two frames, the next deadline resets
  instead of accumulating backlog; it sleeps to the next 60 Hz deadline.
- `--frames N` exits after N loop iterations (frames); `--headless` exits after
  N cycles.

---

## 9. Software architecture and file reference

### 9.1 Arduino Due files

| File | Responsibility | Notes |
|---|---|---|
| `test_ram.ino` | setup/loop, pin definitions, RAM, bank state, USB keyboard, disk picker keys, frequency display, Timer1 | `#pragma GCC optimize("fast-math"/"lto")`, unmatched `push_options`; calls `reset_graphics()` twice |
| `cpu6502.ino` | CPU registers, reset, 4,300-line opcode switch, `read6502`/`write6502`, soft switches, Disk II I/O, `ticktable`, embedded 12 KB `ROMD2F` | Z80 slot stubs under `#ifdef Z80_EXIST`; debug Serial prints in some soft switches |
| `video.ino` | UTFT HX8347I, color palette, scanners for text/lores/hires/mixed, mode switching, `show_cpu_freq`, `getdskfile` | Timer ISR scanner; dirty caches `video_ram_hires[8192]`, `video_ram_lores[1024]`; `graphics_mode()` no-arg overload is unused |
| `disk.ino` | Disk II controller read/write, image list, `.dsk` 6-and-2 conversion, nibble read/write, `file_list` | `drivesave()` broken/never called; `file_list` has `char f[13]` and `f[13]='\0'` OOB write; `driveempty()` writes 233,472 bytes byte-by-byte, hangs with `while(1)` on open failure |
| `disk.h` | `drivedisk` struct and disk type constants | SdFat `SdFile` members |
| `joystick.ino` | ADC calibration offsets for two joysticks | Uses `V33_REF` A7 powered high |
| `sound.ino` | speaker pin init and direct GPIO toggle | `SPEAKER_PIN 8` |
| `AppleFont.c` | 764-byte 8×8 font (95 glyphs) | glyph order quirk for `]^_\`` |
| `macros.h`, `instructions.h`, `tables.h` | `z80emu` headers (Lin Ke-Fong) | unused leftovers; `z80emu.c/h/z80config.h/z80user.h` are not present in root |
| `test_ram.h` | stale `read6502` declaration (`unsigned int`) | unused |
| `*.ino~`, `AppleFont.c~` | backup copies | not compiled; `cpu6502.ino~` differs from current |

### 9.2 Rust modules

| File | Responsibility | Key items |
|---|---|---|
| `src/main.rs` | CLI parsing, disk loading, headless/terminal/X11 loops, input mapping | `Options`, `USAGE`, `run_headless`, `handle_input`, `run_interactive`, `run_x11` |
| `src/cpu6502.rs` | 6502 interpreter and flags | `Cpu6502`, `decode()` 151 official opcodes, `exec()`, `adc/sbc`, stack helpers |
| `src/machine.rs` | Apple II bus and peripherals | `Machine`, `Bank`, `read/write`, `read_io/write_io`, display latches, language card, disk, paddles, speaker, Z80 bus-ownership flag |
| `src/z80.rs` | Z80 SoftCard wrapper | `Z80`, `translate()`, FFI bus callbacks, CPU-handoff tests |
| `csrc/z80_glue.c`, `build.rs` | C Z80 core integration | Compiles `csrc/z80/z80emu.c` with Apple II bus macros |
| `src/sound.rs` | Speaker audio output | `Sound` toggle queue, waveform synthesis, audio worker thread |
| `src/pulse.rs` | PulseAudio fallback | Minimal native-protocol playback client over the PulseAudio Unix socket |
| `src/disk_menu.rs` | Disk image picker | `disks/` discovery and shared menu selection state |
| `src/video.rs` | 560×192 framebuffer, terminal cell renderer, ANSI output | `render_framebuffer()`, `DOUBLE_7_BITS`, `ARTIFACT_LUT`, `draw_text/lores/hires`, `render_cells`, `screen_text`, `render_ansi` |
| `src/disk.rs` | Disk II and image conversion | `Drive`, `DiskII`, `convert_dsk_to_nib()`, tests for DOS/ProDOS round trip |
| `src/x11_frontend.rs` | X11 window and events | `X11Frontend::new/present/poll_events`, pixel mask encoding, key mapping |
| `src/terminal.rs` | Raw termios mode, input read, restore on Drop | `RawTerminal` |
| `src/generated.rs` | Generated constants from Due sources | `ROM` (12,288), `DISKII_ROM` (256), `DOSPOS`, `PRODOSPOS`, `DISKWIT`, `LUET`, `TICKTABLE`, `ARTIFACT_LUT`, `APPLE_FONT` |
| `disks/*.dsk` | Local untracked test disks | DOS 3.3 System Master, Apple LOGO (copyrighted, git-ignored) |

### 9.3 Rust memory ownership / borrowing

- `Cpu6502` owns CPU registers and cycle goal; bus operations take
  `&mut Machine`.
- `Machine` owns RAM, bank state, disk subsystem, display latches, I/O state.
- No global mutable state, no ISR; frontends borrow `&Machine` for video
  rendering and `&mut Cpu6502`/`&mut Machine` for input/execution.
- Framebuffer render allocates `Vec<[u8; 3]>` of 560×192 per rendered frame;
  `render_cells` for terminal re-renders a full framebuffer only for hires
  cell sampling.

---

## 10. Resource usage

### 10.1 Due SRAM budget

Due has 96 KB SRAM. Major static allocations:

| Allocation | Size |
|---|---:|
| `RAM[64 * 1024]` | 65,536 B |
| `video_ram_hires[8 * 1024]` | 8,192 B |
| `video_ram_lores[1024]` | 1,024 B |
| subtotal | 74,752 B |
| UTFT, USBHost/KeyboardController, SdFat, Button, Serial, stacks/heap | remaining ~23 KB |

`setup()` prints `freeMemory()` at 9600 baud. Disk conversion uses two 256-byte
buffers plus `diskwit`/`luet` in flash (`PROGMEM`); ROM `ROMD2F[12288]` and
`DISKIIROM[256]` are `PROGMEM`.

### 10.2 Rust resources

- RAM: 64 KB RAM + 560×192 framebuffer (322 KB as RGB bytes) + in-memory
  nibble buffers (233,472 bytes per loaded drive) + tiny CPU/state.
- Binary: prebuilt `apple2-rs` is ~760 KB dynamically linked to glibc/libgcc;
  dependencies are `libc` and pure-Rust `x11rb`/rustix.
- Display: default X11 window 1120×768 (scale 2) built from 560×192 fb;
  `--scale 1` is 560×384.

---

## 11. Known issues and differences

### 11.1 Due version issues (inherited / unfixed)

1. **ISR/main concurrency:** LCD and video caches shared between Timer1 ISR
   and main context without locks/volatile; mode switches can race with
   scanning.
2. **75 µs ISR doing LCD I/O:** likely overruns timer; scan throughput varies
   by mode (1 vs 8 bytes per tick).
3. **Display soft-switch bug:** `$C053`/`$C057` can switch scanner to graphics
   while `disp_mode` says text.
4. **`drivesave()` missing braces:** writes nothing, runs once out of range,
   never called; disk writes not persisted.
5. **`file_list()` OOB write:** `char f[13]; f[13] = '\0';`; also only lists
   `.DSK` (`.PO` handler unreachable).
6. **`driveempty()` byte-at-a-time SD write (233,472 writes) and `while(1)`
   hang** on failure; mutates filename extension in place assuming a dot.
7. **Serial debug prints in I/O hot paths:** e.g. `"Button1 pressed"`,
   `"High res on/off"`, all write-side display switches and `$C070` write,
   at 9600 baud.
8. **`button2`/`button3` not initialized** (`button1.begin()` only).
9. **`getdskfile()` zero-file handling** can copy uninitialized filename or
   index `iselect = -1`.
10. **Compiler pragmas:** `fast-math`, `lto`, unmatched `push_options`; no
    `pop_options`.
11. **Timing approximation:** fixed ticktable, no page-cross/branch extra
    cycles; no interrupts; disk I/O not cycle-accurate.
12. **Unused Z80 stubs/headers and backup files**; `test_ram.h` stale.

The Rust port resolves 1–3 by single-threaded rendering and latch-based
display mode, resolves 4–7 by in-memory disk buffers/error checks, and retains
explicit limitations for timing/Z80/write-back. Some issues (e.g. `.nib` write
back, host gamepad) remain future work.

### 11.2 Rust port limitations

- Z80 SoftCard is fixed in slot 3; its IRQ/NMI lines are not wired to any source.
- No audio output.
- No host joystick/button mapping; paddles centered, buttons released.
- Disk writes not persisted to host files; `.dsk`/`.po` only 143,360 bytes.
- ANSI terminal fallback has 40×24 resolution; X11 is required for full
  hi-res.
- X11 via `DISPLAY` only (XWayland works); no native Wayland backend.
- 6502 fixed ticktable and no page-cross/branch extra cycles; no NMI/IRQ.
- No disk selection UI; disks are mounted via CLI.
- No track-level disk caching needed on Linux (whole nibble image in memory),
  but raw writes not flushed.
- DOS/ProDOS image conversion validated by round-trip test; arbitrary
  copy-protected `.nib` images may still fail due to lack of rotational timing.

---

## 12. Building and deploying

### 12.1 Due build details

- Board: Arduino Due (SAM3X8E).
- Libraries: modified UTFT (HX8347I + AppleFont 7-bit plotting), DueTimer,
  Button, SdFat (`SD_SPI_CONFIGURATION >= 3`), USBHost/KeyboardController.
- Wiring: see root README pin table.
- SD: FAT filesystem with `.DSK` files at root (8.3 uppercase names).
- Serial monitor: 9600 baud prints free RAM and debug messages.
- Startup sequence in `setup()`:
  1. `Serial.begin(9600)`, print free RAM
  2. `button1.begin()`
  3. `BANK2RAM = &RAM[0xc000]`, `clearram()`
  4. `reset_graphics()`
  5. drive LED pin 13 low
  6. `driveinit()` (SD init)
  7. if `icardok`: `getdskfile(diskimage, 1)`, `driveload`; then optional
     `getdskfile(..., 2)`, `driveload`
  8. `reset_graphics()` again
  9. `soundinit()`, `joystickinit()`
  10. `dfswitch = BANK_ROM`, `dfswitchwr = BANK2`, `reset6502()`
  11. `Timer1.attachInterrupt(video_scanner)`, period 75 µs, start
  12. `tstart = millis()`
- `loop()` runs 6502 in 10,000-cycle chunks and services USB.

### 12.2 Rust build details

Requirements: Linux x86-64, Rust/cargo (edition 2021; built with rustc 1.100).

```sh
cd rust-apple2
cargo build --release
cargo test
```

Dependencies (`Cargo.toml`):

```toml
libc = "0.2"
x11rb = "0.13"
```

`.cargo/config.toml` sets `target-dir = "/tmp/apple2-rs-target"` for WSL 9p
mounts; remove it on normal filesystems. The prebuilt binary is copied to
`rust-apple2/apple2-rs` (not stripped; ~760 KB).

Tests (`cargo test`):

1. `disk::tests::converts_dos_sector_round_trip`
2. `disk::tests::converts_prodos_sector_round_trip`
3. `video::tests::hires_white_run_and_black`
4. `video::tests::hires_bit7_phase_and_color`
5. `video::tests::bracket_glyph_is_mapped_to_right_bracket`
6. `video::tests::mixed_hires_has_text_bottom`

---

## 13. Verification and testing

Validated on the Linux host:

- Headless boot reaches `APPLE ][` and Applesoft `]` prompt
  (`--headless --cycles 3000000`).
- Terminal pty test: typing `PRINT 2+2` prints `4`; F12 (xterm sequence
  `ESC [ 2 4 ~`) produces a soft reset prompt; Ctrl+] exits cleanly.
- DOS 3.3 System Master image boots (startup screen, Integer BASIC load,
  prompt).
- Apple LOGO disk boots to the Apple LOGO `?` prompt (slow load ~10–15 s).
- X11 window test (XTest key injection): `HGR`, `HCOLOR=3`,
  `HPLOT 0,0 TO 279,191` draws the diagonal hi-res line in the window.
- X11 window opens 560×384 at `--scale 1` (1120×768 default) with title
  `apple2-rs`; WM close and Ctrl+] exit.

Recommended additional tests:

- 6502 functional/decimal test suite on host CPU core.
- Full-screen hi-res test patterns against known Apple II reference colors.
- Disk read/write-back once implemented.
- Long-run performance profile on Due (Timer1 ISR timing with oscilloscope,
  free RAM headroom).

---

## 14. Extension guide

### 14.1 Completing the Z80 SoftCard

The original sketch has partial Z80 stubs and the `../test_z80` directory
contains a complete Lin Ke-Fong `z80emu` core (`z80emu.c/h/z80config.h/
z80user.h`, plus test-only `zextest.h/test_z80.ino`).

To finish SoftCard emulation in the Rust port:

1. Add a Z80 CPU core module/state (`Z80_STATE` equivalent) and shared bus.
2. Implement SoftCard address translation:
   - Z80 `$0000–$AFFF` → Apple `$1000–$BFFF` (`+$1000`)
   - `$B000–$DFFF` → Apple `$D000–$FFFF` (`+$2000`)
   - `$E000–$EFFF` → Apple `$C000–$CFFF` (`-$2000`)
   - `$F000–$FFFF` → Apple `$0000–$0FFF` (`-$F000`)
3. Route Z80 reads/writes through `Machine::read/write` so keyboard, speaker,
   display switches, Language Card, and Disk II side effects are shared.
4. Implement slot handoff switch (`$C400–$C4FF` in slot 4, Z80 `$E400–$E4FF`):
   complete the triggering instruction, preserve both CPU states, switch
   active CPU, and do not reset Z80 on each switch.
5. Implement Z80 reset/interrupts and a main-loop dispatcher; verify with
   CP/M 2.2 media and the bundled z80emu test harness.

### 14.2 Other desired features

- **Audio:** speaker toggles are now synthesized to 44.1 kHz output in
  `sound.rs` (ALSA with PulseAudio fallback); optional additions include
  selectable audio devices, volume control, and a more detailed speaker
  filter; Due could use DAC/PWM/timer.
- **Host input:** map gamepad axes/buttons in Rust; initialize button2/3 on
  Due; add joystick reads in `Machine`.
- **Disk write-back:** implement `.dsk`/`.po` encode from nibble buffer and
  flush on eject/quit; fix Due `drivesave()` braces.
- **CPU accuracy:** add page-crossing/branch cycles, NMI/IRQ sources, optional
  undocumented opcodes; test with Klaus Dormann suite.
- **Hi-res options:** allow MAME `ARTIFACT_LUT[1]`, monochrome/green/amber
  monitor modes, and 80-column/DHGR later.
- **Rust frontends:** native Wayland, save-state/screenshot PPM output, disk
  selection UI.

---

## 15. Troubleshooting

| Problem | Cause / fix |
|---|---|
| Rust binary won't build on `/mnt/d` WSL mount (`Operation not permitted`) | Cargo target-dir workaround; ensure `.cargo/config.toml` points to `/tmp` or set `CARGO_TARGET_DIR=/tmp/apple2-rs-target` |
| X11 window does not open | Check `DISPLAY`, X server/XWayland; use `--x11` to force or `--terminal` for ANSI fallback |
| Terminal shows escape garbage after quit | RawTerminal restores termios on Drop; if killed with SIGKILL run `reset` |
| Diskless boot hangs on Due | Empty Disk II controller ROM present when SD initialized; select a disk or disable card |
| Disk image rejected in Rust | Requires exactly 143,360 bytes (`dsk`/`.po`) or 233,472 bytes (`.nib`) |
| Apple LOGO loads slowly | Expected: Z80/Logo boot from emulated Disk II takes ~10–15 s real-time in the 60 Hz loop |
| `]` displayed as `_` in an older/forked build | Ensure Rust `glyph_byte()` remaps `]^_\`` due to AppleFont slot shift |
| Due F12 resets to weird address? | Soft reset jumps through `$03F2/$03F3`; if no DOS warm-start vector there it behaves as ROM-defined |

---

## 16. References and credits

- Original Arduino Due project: **Qi Ying** (`qi.ying@gmail.com`).
- Apple II+ ROM (`ROMD2F`) and Disk II ROM (`DISKIIROM`) embedded from the
  original sketch.
- `AppleFont.c` 8×8 font data from the original project.
- `z80emu` Z80 CPU core and headers (`z80emu.c/h`, `z80config.h`,
  `z80user.h`, `instructions.h`, `macros.h`, `tables.h`) — Lin Ke-Fong,
  used by the Rust port's slot-3 SoftCard.
- Hi-res artifact-color LUT and context-window technique adapted from MAME's
  Apple II video implementation (`artifact_color_lut`, BSD-3-Clause).
- Historical disk images in `rust-apple2/disks/` come from the Asimov Apple II
  archive mirror; they remain Apple-copyrighted material.
