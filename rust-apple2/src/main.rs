mod cpu6502;
mod disk;
mod disk_menu;
mod generated;
mod machine;
mod pulse;
mod sound;
mod terminal;
mod video;
mod x11_frontend;
mod z80;

use std::env;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use cpu6502::Cpu6502;
use disk_menu::{DiskMenu, MenuInput, MenuKey, MenuOutcome};
use machine::Machine;
use terminal::RawTerminal;
use x11_frontend::X11Frontend;
use z80::Z80;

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
  F10 selects Drive 1 disk image; F11 selects Drive 2 disk image.
  Ctrl-] quits.  F12 performs an Apple II soft reset.
  In the X11 window, closing the window also quits.
  If started without --disk1, a disk-image menu is shown at startup.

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

/// Run up to `cycles` Apple II bus cycles on whichever CPU currently owns the
/// bus, switching processors as the Z80 SoftCard slot-page flip-flop changes.
fn exec_cycles(machine: &mut Machine, cpu: &mut Cpu6502, z80: &mut Z80, mut cycles: u64) {
    while cycles > 0 {
        if machine.z80_active {
            // The SoftCard's Z80 runs at about twice the Apple II clock.
            // Use short chunks so speaker timestamps and CPU switches stay
            // responsive.
            let budget = (cycles.saturating_mul(2)).min(512) as i32;
            let ran = z80.exec(machine, budget);
            if ran <= 0 {
                break;
            }
            let ran = ran as u64;
            let total_z80 = ran + machine.z80_cycle_residual;
            let apple_cycles = total_z80 / 2;
            machine.z80_cycle_residual = total_z80 % 2;
            machine.cycles = machine.cycles.wrapping_add(apple_cycles);
            cycles = cycles.saturating_sub(apple_cycles.max(1));
        } else {
            let ran = cpu.exec(machine, cycles.min(i32::MAX as u64) as i32);
            if ran <= 0 {
                break;
            }
            cycles = cycles.saturating_sub(ran as u64);
        }
    }
}

fn run_headless(machine: &mut Machine, cpu: &mut Cpu6502, z80: &mut Z80, mut cycles: u64) {
    cpu.reset(machine);
    while cycles > 0 {
        let chunk = cycles.min(1_000_000);
        exec_cycles(machine, cpu, z80, chunk);
        cycles -= chunk;
    }
    print!("{}", video::screen_text(machine, true));
    if machine.z80_active {
        println!(
            "Z80 PC=${:04X} A=${:02X} BC=${:04X} DE=${:04X} HL=${:04X} SP=${:04X}",
            z80.pc(),
            z80.a(),
            z80.reg_word(z80::REG_BC),
            z80.reg_word(z80::REG_DE),
            z80.reg_word(z80::REG_HL),
            z80.reg_word(z80::REG_SP)
        );
    } else {
        println!(
            "PC=${:04X} A=${:02X} X=${:02X} Y=${:02X} SP=${:02X} P=${:02X}",
            cpu.pc, cpu.a, cpu.x, cpu.y, cpu.sp, cpu.p
        );
    }
}

fn handle_input(
    machine: &mut Machine,
    cpu: &mut Cpu6502,
    buf: &[u8],
    quit: &mut bool,
    disk_request: &mut Option<usize>,
) {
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
                                b"21~" => *disk_request = Some(0),  // F10 -> Drive 1
                                b"23~" => *disk_request = Some(1),  // F11 -> Drive 2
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

fn terminal_disk_menu(
    term: &RawTerminal,
    disks: &[PathBuf],
    drive: usize,
) -> io::Result<MenuOutcome> {
    let mut menu = DiskMenu::new(disks, drive);
    let mut stdout = io::stdout();
    let mut drawn_selected = usize::MAX;
    let mut buf = [0u8; 64];
    let mut pending: Vec<u8> = Vec::new();

    loop {
        if drawn_selected != menu.selected() {
            let mut screen = String::new();
            screen.push_str("\x1b[2J\x1b[H");
            let _ = writeln!(screen, "{:<40}\r", menu.title());
            screen.push_str("\r\n");
            for (i, row) in menu.rows().iter().enumerate() {
                let line = format!("{:<40}", row);
                if i == menu.selected() {
                    let _ = write!(screen, "\x1b[7m{}\x1b[0m\r\n", line);
                } else {
                    let _ = write!(screen, "{}\r\n", line);
                }
            }
            stdout.write_all(screen.as_bytes())?;
            stdout.flush()?;
            drawn_selected = menu.selected();
        }

        let n = term.read_input(&mut buf);
        if n > 0 {
            pending.extend_from_slice(&buf[..n]);
        }
        if pending.is_empty() {
            thread::sleep(Duration::from_millis(10));
            continue;
        }

        // A lone ESC may be a prefix of an arrow-key escape sequence.
        if pending.len() == 1 && pending[0] == 0x1b {
            let deadline = Instant::now() + Duration::from_millis(20);
            while Instant::now() < deadline && pending.len() < 2 {
                let n = term.read_input(&mut buf);
                if n > 0 {
                    pending.extend_from_slice(&buf[..n]);
                } else {
                    thread::sleep(Duration::from_millis(1));
                }
            }
        }

        let b = pending[0];
        let (key, consume) = if b == 0x1b {
            if pending.len() >= 2 && (pending[1] == b'[' || pending[1] == b'O') {
                let mut j = 2;
                while j < pending.len() && !(0x40..=0x7E).contains(&pending[j]) {
                    j += 1;
                }
                if j >= pending.len() {
                    if pending.len() > 16 {
                        (None, pending.len())
                    } else {
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                } else {
                    let seq = &pending[2..=j];
                    let key = match seq {
                        b"A" => Some(MenuKey::Up),
                        b"B" => Some(MenuKey::Down),
                        b"C" => Some(MenuKey::Right),
                        b"D" => Some(MenuKey::Left),
                        _ => None,
                    };
                    (key, j + 1)
                }
            } else {
                (Some(MenuKey::Escape), 1)
            }
        } else if b == b'\r' || b == b'\n' {
            (Some(MenuKey::Enter), 1)
        } else if b == 0x1d {
            stdout.write_all(b"\x1b[0m\x1b[2J\x1b[H")?;
            stdout.flush()?;
            return Ok(MenuOutcome::Quit);
        } else if (b'1'..=b'9').contains(&b) {
            (Some(MenuKey::Digit(b - b'0')), 1)
        } else {
            (None, 1)
        };

        pending.drain(..consume);
        if let Some(key) = key {
            if let Some(outcome) = menu.handle_key(key) {
                stdout.write_all(b"\x1b[0m\x1b[2J\x1b[H")?;
                stdout.flush()?;
                return Ok(outcome);
            }
        }
    }
}

fn x11_disk_menu(
    frontend: &mut X11Frontend,
    disks: &[PathBuf],
    drive: usize,
) -> Result<MenuOutcome, String> {
    let mut menu = DiskMenu::new(disks, drive);
    let mut presented_selected = usize::MAX;
    let mut last_fb: Vec<video::Rgb> = Vec::new();

    loop {
        if presented_selected != menu.selected() {
            let title = menu.title();
            let rows = menu.rows();
            last_fb = video::render_disk_menu(&title, &rows, menu.selected());
            frontend.present(&last_fb)?;
            presented_selected = menu.selected();
        } else if frontend.force_present() {
            frontend.present(&last_fb)?;
        }

        match frontend.poll_menu_input()? {
            Some(MenuInput::Quit) => return Ok(MenuOutcome::Quit),
            Some(MenuInput::Key(key)) => {
                if let Some(outcome) = menu.handle_key(key) {
                    return Ok(outcome);
                }
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn run_interactive(
    machine: &mut Machine,
    cpu: &mut Cpu6502,
    z80: &mut Z80,
    max_frames: Option<u64>,
    disk_images: &[PathBuf],
    show_startup_menu: bool,
    ask_drive2: bool,
) -> io::Result<()> {
    let term = RawTerminal::new()?;
    if show_startup_menu && !disk_images.is_empty() {
        match terminal_disk_menu(&term, disk_images, 1)? {
            MenuOutcome::Quit => return Ok(()),
            MenuOutcome::Skipped => {}
            MenuOutcome::Selected(path) => {
                disk_menu::load_selected(machine, 0, &path);
                if ask_drive2 {
                    match terminal_disk_menu(&term, disk_images, 2)? {
                        MenuOutcome::Quit => return Ok(()),
                        MenuOutcome::Skipped => {}
                        MenuOutcome::Selected(path2) => {
                            disk_menu::load_selected(machine, 1, &path2);
                        }
                    }
                }
            }
        }
    }
    machine.enable_sound();
    cpu.reset(machine);
    let mut stdout = io::stdout();
    let mut last_frame = String::new();
    let mut input = [0u8; 128];
    let mut quit = false;
    let mut disk_request: Option<usize> = None;
    let mut frame: u64 = 0;
    let target = Duration::from_nanos(16_666_667); // 60 Hz
    let mut next = Instant::now() + target;

    while !quit {
        let n = term.read_input(&mut input);
        if n > 0 {
            handle_input(machine, cpu, &input[..n], &mut quit, &mut disk_request);
        }

        if let Some(drive_index) = disk_request.take() {
            if disk_images.is_empty() {
                eprintln!("No disk images found in disks/");
            } else {
                match terminal_disk_menu(&term, disk_images, drive_index + 1)? {
                    MenuOutcome::Quit => {
                        break;
                    }
                    MenuOutcome::Skipped => {}
                    MenuOutcome::Selected(path) => {
                        disk_menu::load_selected(machine, drive_index, &path);
                    }
                }
                last_frame.clear();
            }
        }

        // Apple II ~1.023 MHz / 60 Hz = ~17030 cycles per frame.
        exec_cycles(machine, cpu, z80, 17030);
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
    z80: &mut Z80,
    max_frames: Option<u64>,
    scale: u32,
    disk_images: &[PathBuf],
    show_startup_menu: bool,
    ask_drive2: bool,
) -> Result<(), String> {
    let mut frontend = X11Frontend::new("apple2-rs", scale)?;
    if show_startup_menu && !disk_images.is_empty() {
        match x11_disk_menu(&mut frontend, disk_images, 1)? {
            MenuOutcome::Quit => return Ok(()),
            MenuOutcome::Skipped => {}
            MenuOutcome::Selected(path) => {
                disk_menu::load_selected(machine, 0, &path);
                if ask_drive2 {
                    match x11_disk_menu(&mut frontend, disk_images, 2)? {
                        MenuOutcome::Quit => return Ok(()),
                        MenuOutcome::Skipped => {}
                        MenuOutcome::Selected(path2) => {
                            disk_menu::load_selected(machine, 1, &path2);
                        }
                    }
                }
            }
        }
    }
    machine.enable_sound();
    cpu.reset(machine);
    let mut last_frame: Vec<video::Rgb> = Vec::new();
    let mut quit = false;
    let mut disk_request: Option<usize> = None;
    let mut frame: u64 = 0;
    let target = Duration::from_nanos(16_666_667);
    let mut next = Instant::now() + target;

    while !quit {
        if frontend.poll_events(machine, cpu, &mut disk_request)? {
            quit = true;
        }
        if quit {
            break;
        }
        if let Some(drive_index) = disk_request.take() {
            if disk_images.is_empty() {
                eprintln!("No disk images found in disks/");
            } else {
                match x11_disk_menu(&mut frontend, disk_images, drive_index + 1)? {
                    MenuOutcome::Quit => {
                        break;
                    }
                    MenuOutcome::Skipped => {}
                    MenuOutcome::Selected(path) => {
                        disk_menu::load_selected(machine, drive_index, &path);
                    }
                }
                last_frame.clear();
            }
        }
        exec_cycles(machine, cpu, z80, 17030);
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
    let mut z80 = Z80::new();

    if opts.headless {
        run_headless(&mut machine, &mut cpu, &mut z80, opts.cycles);
        return;
    }

    let display_available = env::var_os("DISPLAY").is_some();
    let use_x11 = opts.force_x11 || (!opts.force_terminal && display_available);
    let disk_images = disk_menu::discover_disk_images();
    let show_startup_menu = opts.disk1.is_none();
    let ask_drive2 = opts.disk2.is_none();
    if use_x11 {
        match run_x11(
            &mut machine,
            &mut cpu,
            &mut z80,
            opts.frames,
            opts.scale,
            &disk_images,
            show_startup_menu,
            ask_drive2,
        ) {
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

    if let Err(e) = run_interactive(
        &mut machine,
        &mut cpu,
        &mut z80,
        opts.frames,
        &disk_images,
        show_startup_menu,
        ask_drive2,
    ) {
        eprintln!("interactive terminal failed: {e}");
        eprintln!("Try --headless --cycles N to run without a terminal UI, or --x11 for a window.");
        std::process::exit(1);
    }
}
