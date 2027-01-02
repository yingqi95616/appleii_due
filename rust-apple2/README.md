# apple2-rs

A Rust port of the Arduino Due Apple II/II+ emulator in the parent directory.

See the root [README.md](../README.md) for the combined project overview and
[TECHNICAL.md](../TECHNICAL.md) for the detailed architecture and algorithms.
It runs on a normal Linux desktop with a pixel-accurate X11 window (or an ANSI
terminal fallback), with no Arduino/UTFT/USBHost/SdFat dependencies. It uses
the same Apple II+ ROM, 6502 behavior, memory map, soft switches, Disk II
nibble conversion, and display-memory layout.

High-resolution graphics are rendered as the Apple II's 560 x 192 half-dot
framebuffer using artifact-color decoding (including bit-7 half-pixel shifts
and byte-boundary context), then displayed in an X11 window at 560x384 logical
size (vertically doubled for correct aspect ratio).

## Build and run

```sh
cd rust-apple2

# Build release binary and copy it to ./apple2-rs
./build.sh

# Opens an X11 window when DISPLAY is available; falls back to ANSI terminal
cargo run --release

# With disk images (DOS-order .dsk, ProDOS-order .po, or raw .nib)
cargo run --release -- --disk1 /path/to/disk.dsk --disk2 /path/to/other.dsk

# Force the pixel-accurate X11 window / force terminal fallback
cargo run --release -- --x11 --scale 2
cargo run --release -- --terminal

# Headless run + text snapshot (useful for tests/CI)
cargo run --release -- --headless --cycles 3000000

# Headless boot with a mounted disk
cargo run --release -- --disk1 disk.dsk --headless --cycles 10000000
```

> Note: the `.cargo/config.toml` in this directory redirects the Cargo target
> directory to `/tmp/apple2-rs-target` because the source tree here is on a WSL
> 9p mount where Cargo cannot chmod/link executables. On a normal Linux
> filesystem you can delete that config or set `CARGO_TARGET_DIR` yourself.

Run tests:

```sh
cargo test
```

## Interactive controls

- Ordinary printable keys are sent to the Apple II keyboard (lowercase is
  converted to uppercase, matching the Apple II keyboard).
- Return sends Apple II CR (`$0D` with high bit set).
- Backspace sends Apple II left-arrow (`$88`).
- Left/Right arrows map to Apple II left/right arrow.
- **Ctrl+]** quits and restores the terminal; closing the X11 window also quits.
- **F2** toggles a green monochrome monitor rendering mode.
- **F10 / F11** open the disk-image selection menu for Drive 1 / Drive 2.
- Starting without `--disk1` shows the disk-image menu at startup (Drive 1,
  then optionally Drive 2); arrow keys or number keys 1–9 select an item,
  **Enter** loads it, and **Esc** skips loading.
- **F12** performs an Apple II soft reset (`softreset()` via the `$03F2` vector, matching the original Arduino sketch).
- The X11 window displays the full 560 x 192 framebuffer (scaled 2x by default,
  1120 x 768), including text, lo-res, hi-res, and mixed modes.
- The ANSI terminal fallback redraws at about 15 FPS while the CPU runs at
  ~1.023 MHz in 60 Hz frames. In the terminal fallback, hi-res is reduced to
  40x24 color blocks; use `--x11` for pixel-accurate hi-res graphics.

## What was ported

| Original file | Rust module | Notes |
|---|---|---|
| `cpu6502.ino` | `src/cpu6502.rs` | 6502 + 65C02 instruction set, flags, decimal mode, cycle table |
| `cpu6502.ino` I/O | `src/machine.rs` | RAM, ROM, Language Card, keyboard, speaker, display switches, paddles/buttons |
| `sound.ino` | `src/sound.rs` | Speaker pin toggle synthesis at 44.1 kHz (ALSA, or PulseAudio fallback via `src/pulse.rs`) |
| `getdskfile()` / SD picker | `src/disk_menu.rs` | Disk-image discovery and startup/F10/F11 selection menus |
| `disk.ino` / `disk.h` | `src/disk.rs` | Disk II controller, drive stepping, 6-and-2 `.dsk`/`.po` conversion, raw `.nib` |
| `video.ino` | `src/video.rs` | Text, lo-res, mixed, hi-res; 560x192 framebuffer with artifact-color decoding |
| `../AppleFont.c` | `src/generated.rs` (`APPLE_FONT`) | 7x8 text glyphs for the pixel framebuffer |
| `test_ram.ino` | `src/main.rs` | Reset/dispatch loop, disk loading, headless/interactive frontends |
| `csrc/z80/z80emu.c` | `src/z80.rs` + `csrc/z80_glue.c` | Lin Ke-Fong Z80 core wrapped as a Microsoft SoftCard in slot 3 |
| Embedded ROM/tables | `src/generated.rs` | Generated from `ROMD2F`, `DISKIIROM`, disk tables, and `ticktable` |

## Current limitations / intentional simplifications

- **Z80 SoftCard**: the Rust port emulates a Microsoft SoftCard in slot 3
  using the `csrc/z80/z80emu.c` core (fixed four-window Apple memory translation,
  slot-page CPU handoff at `$C300–$C3FF`/Z80 `$E300–$E3FF`, and ~2.044 MHz Z80
  clock). CP/M 2.20 boots on it. The Arduino Due sketch still has incomplete
  Z80 stubs, and Z80 IRQ/NMI sources are not wired up.
- **Sound**: `$C030` accesses toggle the speaker just like `sound.ino` on the
  Due, and the toggle timeline is synthesized to 44.1 kHz audio. Output tries
  ALSA first (loaded dynamically via `dlopen`) and falls back to a minimal
  PulseAudio native-protocol client, so it also works on WSLg and systems
  without an ALSA card. Pulse streams are opened lazily per sound burst to
  avoid WSLg RDP-sink latency accumulation. Headless runs stay silent.
- **Joysticks/buttons**: no host gamepad support yet; paddle timeouts default
  to centered values and buttons are unpressed.
- **Disk write-back**: in-memory nibble writes are tracked as `changed`, but
  writing sectors back to the original `.dsk`/`.po` file is not implemented
  (the original sketch's `drivesave()` was also broken/never called).
- **Hi-res graphics**: the X11 frontend is pixel-accurate at the Apple II
  560x192 half-dot framebuffer level using the artifact-color LUT. The ANSI
  terminal fallback remains a 40x24 color-block approximation because a normal
  terminal cannot show 560x192 pixels.
- **X11 only**: the graphical window uses x11rb over an X server/XWayland; a
  pure Wayland-native backend is not included. `--terminal` works over SSH or
  in a plain console.
- **No disk image loaded** means the Disk II slot ROM is hidden so a diskless
  boot reaches the Applesoft `]` prompt instead of spinning on an empty drive.
- Video is rendered directly from shared RAM every frame, avoiding the
  Arduino version's timer-ISR vs. main-loop concurrency issues.

## Verification performed

- `cargo test` passes DOS and ProDOS 6-and-2 sector conversion round-trip tests,
  hi-res framebuffer artifact-color/mixed-mode tests, and Z80 SoftCard address
  translation/CPU-handoff tests.
- Headless boot reaches the Apple II+ Applesoft prompt (`APPLE ][` / `]`).
- Headless boot of a CP/M 2.20 SoftCard disk reaches `APPLE ][ CP/M` / `A>`.
- Interactive pty test: typing `PRINT 2+2` prints `4` on the emulated screen.
- X11 window test: typing `HGR`, `HCOLOR=3`, `HPLOT 0,0 TO 279,191` via XTest
  visibly draws the diagonal hi-res line in the window.
