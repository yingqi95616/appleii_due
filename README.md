# Apple II / II+ Emulator

An Apple II/II+ emulator originally written for the **Arduino Due** and ported
to **Rust for Linux**. Both versions share the same Apple II+ ROM, 6502 CPU
behavior, memory map, soft switches, Disk II nibble conversion, and video
memory layout.

- **Arduino Due version:** `test_ram.ino` and the surrounding `.ino`/`.h`/`.c`
  files (TFT display, USB keyboard, SD-card disk images, GPIO speaker/joystick).
- **Rust Linux port:** `rust-apple2/` (pixel-accurate X11 window, ANSI terminal
  fallback, headless mode, command-line disk mounting).

For the full design, memory maps, algorithms, timing, and file-by-file
reference, see [TECHNICAL.md](TECHNICAL.md).

---

## Feature comparison

| Feature | Arduino Due | Rust Linux port |
|---|---|---|
| CPU | 6502, official opcodes, cycle table | 6502 + 65C02 additions, decimal mode, cycle table |
| RAM / ROM | 64 KB RAM + 12 KB Apple II+ ROM | 64 KB RAM + 12 KB Apple II+ ROM |
| Language Card | Bank 1 / Bank 2 / ROM switching | Bank 1 / Bank 2 / ROM switching |
| Text video | 40×24 on HX8347I TFT | 40×24 in 560×192 framebuffer |
| Lo-res graphics | Yes | Yes |
| Hi-res graphics | Per-pixel approximate artifact colors | 560×192 half-dot framebuffer with artifact LUT |
| Mixed modes | Yes | Yes |
| Disk II | SD card `.dsk`/`.po`/`.nib`, two drives | In-memory `.dsk`/`.po`/`.nib`, two drives |
| Keyboard | USB Host via `KeyboardController` | X11 keyboard or raw terminal |
| Speaker | GPIO pin toggle | Timestamped $C030 toggles synthesized to ALSA/PulseAudio |
| Joystick / buttons | Analog joysticks + 3 buttons | Not mapped to host input |
| Disk write-back | Partial/incomplete (`drivesave()` broken) | In-memory only; not saved to host |
| Z80 SoftCard | Incomplete stubs | Microsoft SoftCard in slot 3 (`z80emu` core), CP/M boot |
| Quit / reset | F12 soft reset (reset key via USB) | Ctrl+] quits, F12 soft reset |

---

## Repository layout

```text
test_ram/
├── README.md                 ← this file
├── TECHNICAL.md              ← detailed technical documentation
│
├── Arduino Due version
│   ├── test_ram.ino          main sketch, setup/loop, USB keyboard, SD picker
│   ├── cpu6502.ino           6502 core, Apple II bus, soft switches, Disk II I/O
│   ├── video.ino             HX8347I LCD rendering, text/lores/hires scanners
│   ├── disk.ino / disk.h     SdFat disk image conversion and Disk II controller
│   ├── joystick.ino          analog joystick calibration
│   ├── sound.ino             GPIO speaker toggle
│   ├── AppleFont.c           8×8 Apple ][ font for UTFT
│   ├── test_ram.h            stale read6502 prototype
│   ├── macros.h              Z80-emulator headers (unused by Due sketch)
│   ├── instructions.h        Z80-emulator headers (unused by Due sketch)
│   ├── tables.h              Z80-emulator headers (unused by Due sketch)
│   └── *~                    backup copies (ignored by build)
│
├── z80/                      Original z80emu sources (reference; Rust uses vendored copy)
│   ├── z80emu.c / z80emu.h
│   ├── z80config.h / z80user.h
│   └── instructions.h / macros.h / tables.h
│
└── rust-apple2/
    ├── Cargo.toml            Rust package manifest
    ├── Cargo.lock            locked dependencies
    ├── README.md             Rust-port quick reference
    ├── build.rs              Compiles `csrc/z80/z80emu.c` via the C compiler
    ├── csrc/z80_glue.c       Bus-macro glue for the C Z80 core
    ├── apple2-rs             prebuilt x86-64 Linux executable
    ├── .cargo/config.toml    target-dir workaround for WSL 9p mounts
    ├── disks/
    │   ├── DOS33_System_Master.dsk
    │   └── Apple_LOGO.dsk
    └── src/
        ├── main.rs           CLI, dispatch loop, terminal/X11/headless frontends
        ├── cpu6502.rs        6502 CPU core
        ├── z80.rs            Z80 SoftCard wrapper and Apple bus translation
        ├── machine.rs        Apple II memory map, soft switches, peripherals
        ├── video.rs          560×192 text/lores/hires framebuffer
        ├── sound.rs          Speaker toggle synthesis (ALSA / PulseAudio output)
        ├── pulse.rs          Minimal PulseAudio native-protocol playback client
        ├── disk_menu.rs      Disk image discovery and selection menu state
        ├── disk.rs           Disk II controller and 6-and-2 nibble conversion
        ├── x11_frontend.rs   pixel-accurate X11 window via x11rb
        ├── terminal.rs       raw terminal/pseudo-TTY handling
        └── generated.rs      ROM, Disk II ROM, AppleFont, tables, timing table
```

---

## Quick start — Rust Linux port

The locally built executable is `rust-apple2/apple2-rs` (x86-64 Linux; build
artifacts and prebuilt binaries are not committed to git).

```sh
cd rust-apple2

# Interactive: opens X11 when DISPLAY is set, otherwise ANSI terminal
./apple2-rs

# Boot a disk image
./apple2-rs --disk1 disks/DOS33_System_Master.dsk
./apple2-rs --disk1 disks/Apple_LOGO.dsk

# Two drives
./apple2-rs --disk1 disks/DOS33_System_Master.dsk --disk2 disks/Apple_LOGO.dsk

# Force X11 / force terminal / choose window scale
./apple2-rs --x11 --scale 2
./apple2-rs --terminal

# Headless run with text snapshot
./apple2-rs --headless --cycles 3000000
./apple2-rs --disk1 disks/DOS33_System_Master.dsk --headless --cycles 12000000
```

Build from source:

```sh
cd rust-apple2
./build.sh          # release build -> ./apple2-rs
./build.sh --test   # run cargo test, then build
cargo test
```

The Rust port depends on `libc` and `x11rb` (pure-Rust X11 client). See
[rust-apple2/README.md](rust-apple2/README.md) for the shorter Rust-specific
guide.

### Why is the Cargo target in `/tmp`?

`rust-apple2/.cargo/config.toml` sets `build.target-dir = "/tmp/apple2-rs-target"`.
This checkout is on a WSL `/mnt/d` 9p mount where Cargo cannot change the
permissions of a newly linked executable during its final copy step. On a
normal Linux filesystem you can delete that file or override it with
`CARGO_TARGET_DIR=target`.

---

## Quick start — Arduino Due version

### Hardware and libraries

Target board: **Arduino Due** (SAM3X8E, 84 MHz, 96 KB SRAM, 512 KB flash).

Required Arduino libraries:

- `UTFT` — HX8347I TFT driver, with the project's modified build that plots
  the first 7 bits of `AppleFont` glyphs
- `DueTimer`
- `Button`
- `SdFat` — configure `SdFatConfig.h` with `SD_SPI_CONFIGURATION >= 3` for
  soft SPI
- `USBHost` / `KeyboardController`

### Pin assignments

| Function | Due pin |
|---|---|
| TFT control | 38, 39, 40, 41 (HX8347I via UTFT) |
| Speaker | 8 |
| Button 1 / 2 / 3 | 9 / 10 / 11 |
| Drive LED | 13 |
| SD card CS / SCK / MOSI / MISO | 53 / 52 / 51 / 50 |
| Joystick 0 X / Y | A1 / A0 |
| Joystick 1 X / Y | A3 / A2 |
| Joystick 3.3 V reference | A7 |

### Build and flash

1. Open `test_ram/test_ram.ino` in the Arduino IDE with the **Arduino Due**
   board selected.
2. Install the libraries above, including the modified UTFT build.
3. Copy `.DSK` disk images (DOS-order 143,360-byte files) to the root of the
   SD card.
4. Upload to the Due. On startup the sketch:
   - prints free RAM on Serial at 9600 baud
   - initializes the TFT and clears screen
   - selects disk images for Drive 1 and Drive 2 using the on-screen picker
   - initializes the keyboard, sound, joystick, and 6502
   - starts Timer1 (75 µs period) for video scanning
   - runs `exec6502(10000)` in a loop

### On-screen disk picker and keys

- **Arrows** select an image; **Enter** loads it; **Esc** skips loading.
- **F9** toggles the CPU frequency display.
- **F10** changes the disk in Drive 1.
- **F11** changes the disk in Drive 2.
- **F12** performs an Apple II soft reset (`softreset()` via `$03F2`).

---

## Controls — Rust port

| Input | Action |
|---|---|
| Printable keys | Sent to Apple II keyboard (lowercase converted to uppercase) |
| Return / Enter | Apple II CR (`$0D`, with high bit set) |
| Backspace | Apple II left-arrow (`$88`) |
| Left / Right arrows | Apple II left/right arrow (`$88` / `$95`) |
| Escape | Apple II Esc (`$9B`) |
| **F2** | Toggle green monochrome monitor mode |
| **F10** | Open disk-image menu for Drive 1 |
| **F11** | Open disk-image menu for Drive 2 |
| Menu arrows / 1–9 / Enter / Esc | Navigate or select a disk / skip menu |
| **F12** | Apple II soft reset (`$03F2` vector) |
| **Ctrl+]** | Quit and restore terminal / close window |
| X11 window close | Quit |
| Ctrl + letter | Sent as Apple II control code |

### Rust CLI options

```text
--disk1 PATH   Mount disk image in Drive 1 (.dsk/.po/.nib)
--disk2 PATH   Mount disk image in Drive 2 (.dsk/.po/.nib)
--headless     Run for --cycles and print a text snapshot
--cycles N     Cycles to run headless (default 2000000)
--frames N     Exit after N display frames
--x11          Force the pixel-accurate X11 window
--terminal     Force the 40x24 ANSI terminal fallback
--scale N      X11 integer scale (default 2 -> 1120x768)
-h, --help     Show help
```

When `DISPLAY` is available the Rust port opens an X11 window by default. If
X11 connection fails it falls back to the ANSI terminal. In a pty/SSH session
use `--terminal`.

---

## Supported disk images

| Format | Size | Sector order |
|---|---:|---|
| `.dsk` | 143,360 bytes | DOS 3.3 order (mapped with `dospos`) |
| `.po` | 143,360 bytes | ProDOS order (mapped with `prodospos`) |
| `.nib` | 233,472 bytes (35 × 0x1A00) | Raw nibble stream |

Both implementations convert `.dsk`/`.po` images into 6-and-2 nibble tracks.
The Rust port performs the conversion in memory; the Due version caches a
converted `.nib` file on the SD card.

The local working tree contains two downloaded historical images under
`rust-apple2/disks/` (`DOS33_System_Master.dsk` and `Apple_LOGO.dsk`). They are
Apple-copyrighted historical software and are intentionally ignored by git;
place your own legally obtained images in that directory to run the examples
above.

---

## Known limitations

- **Z80 SoftCard:** the Rust port emulates a Microsoft SoftCard in slot 3 with
  the bundled Lin Ke-Fong `z80emu` core (4-window Apple memory translation,
  slot-page CPU handoff, CP/M 2.20 boot). The Due sketch still has incomplete
  stubs, and Z80 IRQ/NMI sources are not modeled.
- **Audio:** Due toggles speaker pin 8 directly; Rust mirrors the same
  `$C030` toggles and synthesizes them at 44.1 kHz to ALSA, with a built-in
  PulseAudio native-protocol fallback for systems (such as WSLg) where no ALSA
  card is available.
- **Disk write-back:** Due's `drivesave()` is incomplete and never called; Rust
  keeps disk writes in memory only.
- **Joystick/buttons:** Due reads analog joysticks and buttons; Rust has no
  host gamepad mapping yet (paddles default to centered values, buttons stay
  released).
- **Hi-res terminal fallback:** the ANSI terminal renderer reduces hi-res to
  40×24 color blocks. Use the X11 window for the full 560×192 artifact-color
  framebuffer.
- **Due video concurrency:** the Due version draws LCD output inside Timer1's
  75 µs interrupt and shares video buffers with main-loop mode switches; the
  Rust port avoids this by rendering from shared RAM in one main thread.
- **Timing accuracy:** the 6502 uses the original sketch's fixed per-opcode
  cycle table; page-crossing and branch extra cycles, CPU interrupts, and
  cycle-exact Disk II rotation are not modeled.

See [TECHNICAL.md](TECHNICAL.md) for details, root causes, and extension notes.

---

## Credits

- Original Arduino Due Apple II/II+ emulator by **Qi Ying**
  (`qi.ying@gmail.com`).
- `z80emu` Z80 CPU core and headers (`z80emu.c/h`, `z80config.h`,
  `z80user.h`, `instructions.h`, `macros.h`, `tables.h`) by **Lin Ke-Fong** —
  used by the Rust port's slot-3 Z80 SoftCard.
- Hi-res artifact-color approach/table inspired by MAME's Apple II video
  implementation (BSD-3-Clause).
- Apple II+ ROM, Disk II ROM, and `AppleFont` are from the original sketch.
