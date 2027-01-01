mod cpu6502;
mod disk;
mod generated;
mod machine;
mod pulse;
mod sound;
mod terminal;
mod video;
mod x11_frontend;

use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use cpu6502::Cpu6502;
use machine::Machine;
use terminal::RawTerminal;
use x11_frontend::X11Frontend;

struct Options {
    disk1: Option<PathBuf>,
    disk2: Option<PathBuf>,
    headless: bool,
    cycles: u64,
    frames: Option<u64>,
    force_x11: bool,
    force_terminal: bool,
    scale: u32,
    help: bool,
}

const USAGE: &str = "apple2-rs - Apple II/II+ emulator (port of the Arduino Due sketch)

Usage: apple2-rs [OPTIONS]

Options:
  --disk1 PATH       Mount disk image in Drive 1 (.dsk/.po/.nib)
  --disk2 PATH       Mount disk image in Drive 2 (.dsk/.po/.nib)
  --headless         Run for --cycles and print a text snapshot
  --cycles N         Cycles to run headless (default 2000000)
  --frames N         Exit after N display frames
  --x11              Use the pixel-accurate X11 window (560x192 source)
  --terminal         Force the 40x24 ANSI terminal fallback
  --scale N          X11 window integer scale (default 2 -> 1120x768)
  -h, --help         Show this help

Interactive keys:
  Type to send Apple II keys; Return and Backspace work normally.
  Left/Right arrows map to Apple II left/right arrow.
  F2 toggles green monochrome monitor mode.
  Ctrl-] quits.  F12 performs an Apple II soft reset.
  In the X11 window, closing the window also quits.

By default the emulator opens an X11 window when DISPLAY is available and
falls back to the colored terminal otherwise.

Disk images use Apple II DOS 3.3 physical sector order for .dsk and
ProDOS order for .po; raw 35-track .nib images are also accepted.";

fn usage() {
    eprintln!("{USAGE}");
}

fn parse_args() -> Options {
    let mut opts = Options {
        disk1: None,
        disk2: None,
        headless: false,
        cycles: 2_000_000,
        frames: None,
        force_x11: false,
        force_terminal: false,
        scale: 2,
        help: false,
    };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--disk1" => opts.disk1 = args.next().map(PathBuf::from),
            "--disk2" => opts.disk2 = args.next().map(PathBuf::from),
            "--headless" => opts.headless = true,
            "--x11" => opts.force_x11 = true,
            "--terminal" => opts.force_terminal = true,
            "--scale" => {
                if let Some(v) = args.next() {
                    opts.scale = v.parse::<u32>().unwrap_or(2).clamp(1, 8);
                }
            }
            "--cycles" => {
                if let Some(v) = args.next() {
                    opts.cycles = v.parse().unwrap_or(2_000_000);
                }
            }
            "--frames" => {
                if let Some(v) = args.next() {
                    opts.frames = v.parse().ok();
                }
            }
            "-h" | "--help" => opts.help = true,
            other => {
                eprintln!("unknown option: {other}");
                opts.help = true;
            }
        }
    }
    opts
}

fn load_disks(machine: &mut Machine, opts: &Options) {
    if let Some(path) = &opts.disk1 {
        match machine.disk.load(0, path) {
            Ok(()) => println!("Drive 1: loaded {}", path.display()),
            Err(e) => eprintln!("Drive 1: {e}"),
        }
    }
    if let Some(path) = &opts.disk2 {
        match machine.disk.load(1, path) {
            Ok(()) => println!("Drive 2: loaded {}", path.display()),
            Err(e) => eprintln!("Drive 2: {e}"),
        }
    }
}

fn run_headless(machine: &mut Machine, cpu: &mut Cpu6502, mut cycles: u64) {
    cpu.reset(machine);
    while cycles > 0 {
        let chunk = cycles.min(1_000_000) as i32;
        cpu.exec(machine, chunk);
        cycles -= chunk as u64;
    }
    print!("{}", video::screen_text(machine, true));
    println!(
        "PC=${:04X} A=${:02X} X=${:02X} Y=${:02X} SP=${:02X} P=${:02X}",
        cpu.pc, cpu.a, cpu.x, cpu.y, cpu.sp, cpu.p
    );
}

fn handle_input(machine: &mut Machine, cpu: &mut Cpu6502, buf: &[u8], quit: &mut bool) {
    let mut i = 0usize;
    while i < buf.len() {
        let b = buf[i];
        match b {
            b'\x1b' => {
                // Parse ANSI CSI/SS3 sequences (arrows, function keys, etc.).
                if i + 1 < buf.len() && (buf[i + 1] == b'[' || buf[i + 1] == b'O') {
                    let mut j = i + 2;
                    while j < buf.len() && !(0x40..=0x7E).contains(&buf[j]) {
                        j += 1;
                    }
                    if j < buf.len() {
                        let seq = &buf[i + 2..=j];
                        if buf[i + 1] == b'[' {
                            match seq {
                                b"12~" => machine.toggle_monitor(), // F2 -> green monitor
                                b"24~" => cpu.soft_reset(machine),  // F12 -> soft reset
                                b"D" => machine.set_key(0x08),      // Apple left arrow -> $88
                                b"C" => machine.set_key(0x15),      // Apple right arrow -> $95
                                _ => {}
                            }
                        } else if buf[i + 1] == b'O' && seq == b"Q" {
                            machine.toggle_monitor(); // F2 (SS3 form)
                        }
                        i = j + 1;
                        continue;
                    }
                    // Incomplete escape sequence at end of this read; drop it.
                    break;
                }
                machine.set_key(0x1B); // Apple ESC -> $9B
            }
            0x1D => {
                // Ctrl-] quits.
                *quit = true;
            }
            b'\r' | b'\n' => machine.set_key(0x0D),
            0x7F | 0x08 => machine.set_key(0x08), // Backspace/left arrow
            0x20..=0x7E => {
                let c = if b.is_ascii_lowercase() { b - 0x20 } else { b };
                machine.set_key(c);
            }
            _ => machine.set_key(b),
        }
        i += 1;
    }
}

fn run_interactive(machine: &mut Machine, cpu: &mut Cpu6502, max_frames: Option<u64>) -> io::Result<()> {
    let term = RawTerminal::new()?;
    machine.enable_sound();
    cpu.reset(machine);
    let mut stdout = io::stdout();
    let mut last_frame = String::new();
    let mut input = [0u8; 128];
    let mut quit = false;
    let mut frame: u64 = 0;
    let target = Duration::from_nanos(16_666_667); // 60 Hz
    let mut next = Instant::now() + target;

    while !quit {
        let n = term.read_input(&mut input);
        if n > 0 {
            handle_input(machine, cpu, &input[..n], &mut quit);
        }

        // Apple II ~1.023 MHz / 60 Hz = ~17030 cycles per frame.
        cpu.exec(machine, 17030);
        machine.render_sound();
        frame += 1;

        // Redraw at ~15 FPS; the Apple II text flashing toggles slowly.
        if frame % 4 == 0 {
            let flash_on = ((frame / 32) & 1) != 0;
            let screen = video::render_ansi(machine, flash_on);
            if screen != last_frame {
                stdout.write_all(screen.as_bytes())?;
                stdout.flush()?;
                last_frame = screen;
            }
        }

        if let Some(limit) = max_frames {
            if frame >= limit {
                break;
            }
        }

        let now = Instant::now();
        if now < next {
            thread::sleep(next - now);
        } else if now > next + target * 2 {
            // We fell behind; avoid trying to catch up forever.
            next = now + target;
        }
        next += target;
    }
    Ok(())
}

fn run_x11(
    machine: &mut Machine,
    cpu: &mut Cpu6502,
    max_frames: Option<u64>,
    scale: u32,
) -> Result<(), String> {
    let mut frontend = X11Frontend::new("apple2-rs", scale)?;
    machine.enable_sound();
    cpu.reset(machine);
    let mut last_frame: Vec<video::Rgb> = Vec::new();
    let mut quit = false;
    let mut frame: u64 = 0;
    let target = Duration::from_nanos(16_666_667);
    let mut next = Instant::now() + target;

    while !quit {
        if frontend.poll_events(machine, cpu)? {
            quit = true;
        }
        cpu.exec(machine, 17030);
        machine.render_sound();
        frame += 1;

        if frame % 2 == 0 {
            let flash_on = ((frame / 32) & 1) != 0;
            let fb = video::render_framebuffer(machine, flash_on);
            if fb != last_frame || frontend.force_present() {
                frontend.present(&fb)?;
                last_frame = fb;
            }
        }

        if let Some(limit) = max_frames {
            if frame >= limit {
                break;
            }
        }

        let now = Instant::now();
        if now < next {
            thread::sleep(next - now);
        } else if now > next + target * 2 {
            next = now + target;
        }
        next += target;
    }
    Ok(())
}

fn main() {
    let opts = parse_args();
    if opts.help {
        usage();
        return;
    }

    let mut machine = Machine::new();
    load_disks(&mut machine, &opts);
    let mut cpu = Cpu6502::new();

    if opts.headless {
        run_headless(&mut machine, &mut cpu, opts.cycles);
        return;
    }

    let display_available = env::var_os("DISPLAY").is_some();
    let use_x11 = opts.force_x11 || (!opts.force_terminal && display_available);
    if use_x11 {
        match run_x11(&mut machine, &mut cpu, opts.frames, opts.scale) {
            Ok(()) => return,
            Err(e) => {
                eprintln!("X11 frontend failed: {e}");
                if opts.force_x11 || !display_available {
                    std::process::exit(1);
                }
                eprintln!("Falling back to terminal frontend.");
            }
        }
    }

    if let Err(e) = run_interactive(&mut machine, &mut cpu, opts.frames) {
        eprintln!("interactive terminal failed: {e}");
        eprintln!("Try --headless --cycles N to run without a terminal UI, or --x11 for a window.");
        std::process::exit(1);
    }
}
