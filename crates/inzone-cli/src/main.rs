mod args;

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use inzone_core::capture;
use inzone_core::frame::{Frame, GetIndex};
use inzone_core::ids::Link;
use inzone_core::left_click;
use inzone_core::read::{self, ButtonMode, KeyAction, BUTTONS};
use inzone_core::settings::{Dpi, LiftOff, PollingRate, ProfileSlot};
use inzone_core::write;
use inzone_hid::{DeviceInfo, Hid};
use inzone_transport::fake::FakeMouse;
use inzone_transport::recording::RecordingPort;
use inzone_transport::{Mouse, Port};

/// Read and change the settings of a Sony INZONE Mouse-A without a browser.
///
/// `set` and `save` only print what they would send unless --allow-write is
/// given. Their byte layouts come from Sony's web app and have not been
/// checked on a real mouse yet.
#[derive(Parser)]
#[command(name = "inzone", version)]
struct Cli {
    /// Talk to a simulated mouse instead of real hardware. It answers the way
    /// docs/protocol.md says the mouse does.
    #[arg(long, global = true, value_name = "LINK")]
    fake: Option<FakeLink>,
    /// Write every report sent to and received from the mouse to a new file,
    /// for `inzone capture`. It will hold your profile names.
    #[arg(long, global = true, value_name = "FILE")]
    log: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

/// Which mouse to talk to and how, the same for every command.
struct Connection<'a> {
    fake: Option<FakeLink>,
    log: Option<&'a Path>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum FakeLink {
    Wired,
    Dongle,
}

impl From<FakeLink> for Link {
    fn from(l: FakeLink) -> Self {
        match l {
            FakeLink::Wired => Link::Wired,
            FakeLink::Dongle => Link::Dongle,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// List HID interfaces. Shows Sony devices only unless --all is given.
    List {
        #[arg(long)]
        all: bool,
    },
    /// Print the HID report descriptor of one interface as hex.
    Descriptor {
        /// Path from `inzone list`, e.g. /dev/hidraw3 on Linux or
        /// DevSrvsID:4294969000 on macOS.
        path: String,
    },
    /// Show firmware versions, battery, current profile and profile names.
    Info {
        /// Interface to use when more than one matches.
        #[arg(long)]
        path: Option<String>,
    },
    /// Show DPI, polling rate, lift-off, LED and button mapping of a profile.
    Get {
        /// Profile 1 to 4. Defaults to the active one.
        #[arg(long)]
        profile: Option<u32>,
        #[arg(long)]
        path: Option<String>,
    },
    /// Change one setting. Prints the frames instead of sending them unless
    /// --allow-write is given.
    Set {
        /// Profile 1 to 4. Defaults to the active one.
        #[arg(long, global = true)]
        profile: Option<u32>,
        #[arg(long, global = true)]
        path: Option<String>,
        /// Send the command to the mouse.
        #[arg(long, global = true)]
        allow_write: bool,
        /// Afterwards, write the whole profile to onboard memory, as Sony's
        /// Save button does.
        #[arg(long, global = true)]
        save: bool,
        /// Go on even if the profile ends up with no left click.
        #[arg(long, global = true)]
        allow_no_left_click: bool,
        #[command(subcommand)]
        what: SetWhat,
    },
    /// Write a profile's current settings to onboard memory.
    Save {
        #[arg(long)]
        profile: Option<u32>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        allow_write: bool,
        /// Go on even if the profile has no left click.
        #[arg(long)]
        allow_no_left_click: bool,
    },
    /// Summarize a WebHID capture written by tools/webhid-logger.js.
    Capture {
        file: PathBuf,
        /// Also show which bytes changed between reports of the same command.
        #[arg(long)]
        diff: bool,
    },
}

#[derive(Subcommand, Clone)]
enum SetWhat {
    /// 100 to 30000 in steps of 50.
    Dpi {
        value: u32,
    },
    /// 500, 1000, 2000, 4000 or 8000.
    PollingRate {
        hz: u32,
    },
    LiftOff {
        distance: LiftOffArg,
    },
    MotionSync {
        state: OnOff,
    },
    AngleSnap {
        state: OnOff,
    },
    /// Status LED colour as rrggbb.
    Led {
        color: String,
        /// 0 to 100. Keeps the current brightness if left out.
        #[arg(long)]
        brightness: Option<u8>,
    },
    /// One of left, right, middle, side1, side2, and what it should do:
    /// default, off, mouse:<button>, key:[ctrl+shift+...]<key>, or
    /// media:<play-pause|stop|previous|next|mute|volume-down|volume-up>.
    Button {
        button: String,
        action: String,
    },
    /// Switch which profile is in use. Ignores --profile and --save.
    ActiveProfile {
        profile: u32,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum LiftOffArg {
    Short,
    Middle,
    Long,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum OnOff {
    On,
    Off,
}

impl OnOff {
    fn is_on(self) -> bool {
        matches!(self, OnOff::On)
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let connection = Connection {
        fake: cli.fake,
        log: cli.log.as_deref(),
    };
    match cli.command {
        Command::List { all } => list(all),
        Command::Descriptor { path } => descriptor(&path),
        Command::Info { path } => with_mouse(connection, path.as_deref(), |m| info(m)),
        Command::Get { profile, path } => {
            let requested = profile.map(ProfileSlot::new).transpose()?;
            with_mouse(connection, path.as_deref(), |m| get(m, requested))
        }
        Command::Set {
            profile,
            path,
            allow_write,
            save,
            allow_no_left_click,
            what,
        } => {
            let requested = profile.map(ProfileSlot::new).transpose()?;
            let permit = Permit {
                write: allow_write,
                no_left_click: allow_no_left_click,
            };
            with_mouse_writable(connection, path.as_deref(), allow_write, |m| {
                set(m, requested, &what, save, permit)
            })
        }
        Command::Save {
            profile,
            path,
            allow_write,
            allow_no_left_click,
        } => {
            let requested = profile.map(ProfileSlot::new).transpose()?;
            let permit = Permit {
                write: allow_write,
                no_left_click: allow_no_left_click,
            };
            with_mouse_writable(connection, path.as_deref(), allow_write, |m| {
                let slot = resolve_profile(m, requested)?;
                let (modes, targets) = buttons(m, slot)?;
                check_left_click(slot, &modes, &targets, permit)?;
                send(m, &save_frames(m, slot)?, allow_write)
            })
        }
        Command::Capture { file, diff } => summarize_capture(&file, diff),
    }
}

/// Runs `f` against the fake when asked, otherwise against the real mouse,
/// with writes locked.
fn with_mouse(
    connection: Connection,
    path: Option<&str>,
    f: impl FnOnce(&dyn Device) -> Result<()>,
) -> Result<()> {
    with_mouse_writable(connection, path, false, f)
}

fn with_mouse_writable(
    connection: Connection,
    path: Option<&str>,
    allow_write: bool,
    f: impl FnOnce(&dyn Device) -> Result<()>,
) -> Result<()> {
    fn run<P: Port>(
        mouse: Mouse<P>,
        allow_write: bool,
        log: Option<&Path>,
        f: impl FnOnce(&dyn Device) -> Result<()>,
    ) -> Result<()> {
        let mouse = if allow_write {
            mouse.allow_writes()
        } else {
            mouse
        };
        let Some(log) = log else {
            return f(&mouse);
        };
        // A recording of a real mouse is worth keeping, so never overwrite one.
        let file = File::create_new(log).with_context(|| format!("create {}", log.display()))?;
        f(&mouse.map_port(|port| RecordingPort::new(port, file)))
    }
    match connection.fake {
        Some(link) => run(
            FakeMouse::mouse(link.into()),
            allow_write,
            connection.log,
            f,
        ),
        None => run(
            Hid::new()?.open_mouse(path)?,
            allow_write,
            connection.log,
            f,
        ),
    }
}

/// The calls the commands need, so they can take either kind of mouse.
trait Device {
    fn path(&self) -> &str;
    fn link(&self) -> Option<Link>;
    fn get(&self, index: GetIndex, profile: u8) -> Result<Vec<u8>>;
    fn profile_name(&self, profile: u8) -> Result<String>;
    fn set(&self, frames: &[Frame]) -> Result<()>;
}

impl<P: Port> Device for Mouse<P> {
    fn path(&self) -> &str {
        Mouse::path(self)
    }
    fn link(&self) -> Option<Link> {
        Mouse::link(self)
    }
    fn get(&self, index: GetIndex, profile: u8) -> Result<Vec<u8>> {
        Ok(Mouse::get(self, index, profile)?)
    }
    fn profile_name(&self, profile: u8) -> Result<String> {
        Ok(Mouse::profile_name(self, profile)?)
    }
    fn set(&self, frames: &[Frame]) -> Result<()> {
        Ok(Mouse::set(self, frames)?)
    }
}

fn resolve_profile(mouse: &dyn Device, requested: Option<ProfileSlot>) -> Result<ProfileSlot> {
    match requested {
        Some(slot) => Ok(slot),
        None => {
            let dev = read::device_info(&mouse.get(GetIndex::DeviceInformation, 0)?)?;
            Ok(ProfileSlot::new(u32::from(dev.current_profile))?)
        }
    }
}

/// Sends `frames`, or prints them when writes are not allowed.
fn send(mouse: &dyn Device, frames: &[Frame], allow_write: bool) -> Result<()> {
    if !allow_write {
        println!("not sent (add --allow-write to send); frames without zero padding:");
        for f in frames {
            let bytes = f.encode()?;
            println!("  {}", capture::encode_hex(&bytes[..4 + f.data.len()]));
        }
        return Ok(());
    }
    mouse.set(frames)?;
    println!("sent {} frame(s), all acknowledged", frames.len());
    Ok(())
}

/// What the user allowed on the command line.
#[derive(Clone, Copy)]
struct Permit {
    write: bool,
    no_left_click: bool,
}

fn buttons(mouse: &dyn Device, slot: ProfileSlot) -> Result<([ButtonMode; 5], [KeyAction; 5])> {
    let p = slot.get();
    Ok((
        read::button_modes(&mouse.get(GetIndex::ButtonsType, p)?)?,
        read::key_actions(&mouse.get(GetIndex::ButtonsRedefinedKey, p)?)?,
    ))
}

/// Warns when the profile would end up with these buttons and none of them is
/// a left click, and stops a real write unless the user allowed it.
fn check_left_click(
    slot: ProfileSlot,
    modes: &[ButtonMode; 5],
    targets: &[KeyAction; 5],
    permit: Permit,
) -> Result<()> {
    if left_click::has_left_click(modes, targets) {
        return Ok(());
    }
    let problem = format!(
        "no button would left-click in profile {}. To undo that without a mouse, run:\n  {}",
        slot.get(),
        left_click::undo_command(slot)
    );
    if permit.write && !permit.no_left_click {
        bail!("{problem}\nNothing was sent. Add --allow-no-left-click to go on.");
    }
    eprintln!("warning: {problem}");
    Ok(())
}

/// The save frames for a profile, built from what the mouse reports now.
fn save_frames(mouse: &dyn Device, slot: ProfileSlot) -> Result<Vec<Frame>> {
    let p = slot.get();
    let pf = read::profile_function(&mouse.get(GetIndex::ProfileFunction, p)?)?;
    let (modes, targets) = buttons(mouse, slot)?;
    Ok(write::save_profile(slot, &pf, &modes, &targets)?)
}

fn set(
    mouse: &dyn Device,
    requested: Option<ProfileSlot>,
    what: &SetWhat,
    save: bool,
    permit: Permit,
) -> Result<()> {
    let allow_write = permit.write;
    if let SetWhat::ActiveProfile { profile } = what {
        let slot = ProfileSlot::new(*profile)?;
        let (modes, targets) = buttons(mouse, slot)?;
        check_left_click(slot, &modes, &targets, permit)?;
        let frame = write::active_profile(slot);
        return send(mouse, &[frame], allow_write);
    }

    let slot = resolve_profile(mouse, requested)?;
    let frame = match what {
        SetWhat::Dpi { value } => write::dpi(slot, Dpi::new(*value)?),
        SetWhat::PollingRate { hz } => {
            let rate = PollingRate::from_hz(*hz)?;
            if mouse.link() == Some(Link::Wired) && rate.hz() > 1000 {
                eprintln!("note: Sony lists 1000 Hz as the wired maximum");
            }
            write::polling_rate(slot, rate)
        }
        SetWhat::LiftOff { distance } => write::lift_off(
            slot,
            match distance {
                LiftOffArg::Short => LiftOff::Short,
                LiftOffArg::Middle => LiftOff::Middle,
                LiftOffArg::Long => LiftOff::Long,
            },
        ),
        SetWhat::MotionSync { state } => write::motion_sync(slot, state.is_on()),
        SetWhat::AngleSnap { state } => write::angle_snap(slot, state.is_on()),
        SetWhat::Led { color, brightness } => {
            let brightness = match brightness {
                Some(b) => *b,
                None => {
                    read::profile_function(&mouse.get(GetIndex::ProfileFunction, slot.get())?)?
                        .led
                        .brightness
                }
            };
            write::led(slot, args::led(color, brightness)?)?
        }
        SetWhat::Button { button, action } => {
            let (mode, target) = args::button_action(action)?;
            let number = args::button_number(button)?;
            let frame = write::button(slot, number, mode, target)?;
            let i = usize::from(number - 1);
            let with_change = |(mut modes, mut targets): ([_; 5], [_; 5])| {
                modes[i] = mode;
                targets[i] = target.unwrap_or(KeyAction::None);
                (modes, targets)
            };
            // Giving a button the left click is always fine, so the way back
            // does not depend on the mouse reporting its buttons properly.
            let (modes, targets) = with_change(([ButtonMode::Off; 5], [KeyAction::None; 5]));
            if !left_click::has_left_click(&modes, &targets) {
                let (modes, targets) = with_change(buttons(mouse, slot)?);
                check_left_click(slot, &modes, &targets, permit)?;
            }
            frame
        }
        SetWhat::ActiveProfile { .. } => unreachable!("handled above"),
    };
    if save && !matches!(what, SetWhat::Button { .. }) {
        // Saving also writes the buttons as they are now.
        let (modes, targets) = buttons(mouse, slot)?;
        check_left_click(slot, &modes, &targets, permit)?;
    }
    send(mouse, &[frame], allow_write)?;

    if save {
        if allow_write {
            send(mouse, &save_frames(mouse, slot)?, true)?;
        } else {
            println!(
                "then save profile {} (built from what the mouse reports after the change)",
                slot.get()
            );
        }
    }
    Ok(())
}

fn list(all: bool) -> Result<()> {
    let devices: Vec<DeviceInfo> = Hid::new()?
        .devices()
        .into_iter()
        .filter(|d| all || d.is_sony())
        .collect();
    if devices.is_empty() {
        println!("no matching HID devices (try --all, or check permissions on Linux)");
    }
    for d in &devices {
        println!(
            "{}  {:04x}:{:04x}  page {:04x} usage {:04x}  if {}  {}{}{}",
            d.path,
            d.vid,
            d.pid,
            d.usage_page,
            d.usage,
            d.interface,
            d.product.as_deref().unwrap_or("?"),
            d.link
                .map(|l| format!("  [Mouse-A {l:?}]"))
                .unwrap_or_default(),
            if d.is_vendor_page() {
                "  [vendor page]"
            } else {
                ""
            },
        );
    }
    Ok(())
}

fn descriptor(path: &str) -> Result<()> {
    let bytes = Hid::new()?.report_descriptor(path)?;
    println!("{}", capture::encode_hex(&bytes));
    Ok(())
}

fn info(mouse: &dyn Device) -> Result<()> {
    println!("interface      {}", mouse.path());

    let dev = read::device_info(&mouse.get(GetIndex::DeviceInformation, 0)?)?;
    println!("model          {:?}", dev.model);
    println!("usb id         {:04x}:{:04x}", dev.vid, dev.pid);
    println!("firmware       {}", dev.firmware);
    println!(
        "dongle fw      {} (usb) / {} (rf)",
        dev.usb_dongle_firmware, dev.rf_dongle_firmware
    );
    println!("active profile {}", dev.current_profile);

    if mouse.link() == Some(Link::Dongle) {
        let linked = read::wireless_connected(&mouse.get(GetIndex::WirelessStatus, 0)?)?;
        println!(
            "wireless       {}",
            if linked {
                "connected"
            } else {
                "mouse not seen"
            }
        );
        if !linked {
            return Ok(());
        }
    }

    let battery = read::battery(&mouse.get(GetIndex::Battery, 0)?)?;
    let charging = read::charging(&mouse.get(GetIndex::ChargeStatus, 0)?)?;
    println!(
        "battery        about {}%{}",
        battery.percent_label(),
        if charging { ", charging" } else { "" }
    );

    let enabled = read::profile_enable(&mouse.get(GetIndex::ProfileEnable, 0)?)?;
    for slot in ProfileSlot::all() {
        let name = mouse.profile_name(slot.get())?;
        let on = enabled[usize::from(slot.get() - 1)];
        println!(
            "profile {}      {}{}",
            slot.get(),
            if name.is_empty() { "(no name)" } else { &name },
            if on { "" } else { "  [disabled]" }
        );
    }
    Ok(())
}

fn get(mouse: &dyn Device, requested: Option<ProfileSlot>) -> Result<()> {
    let slot = match requested {
        Some(slot) => slot,
        None => {
            let dev = read::device_info(&mouse.get(GetIndex::DeviceInformation, 0)?)?;
            ProfileSlot::new(u32::from(dev.current_profile))?
        }
    };
    let p = slot.get();

    let pf = read::profile_function(&mouse.get(GetIndex::ProfileFunction, p)?)?;
    println!("profile        {p}");
    println!("dpi            {}", pf.dpi);
    println!("polling rate   {} Hz", pf.polling_rate.hz());
    println!("lift-off       {:?}", pf.lift_off);
    println!("motion sync    {}", on_off(pf.motion_sync));
    println!("angle snap     {}", on_off(pf.angle_snap));
    println!(
        "led            #{:02x}{:02x}{:02x} at {}%",
        pf.led.red, pf.led.green, pf.led.blue, pf.led.brightness
    );

    let modes = read::button_modes(&mouse.get(GetIndex::ButtonsType, p)?)?;
    let keys = read::key_actions(&mouse.get(GetIndex::ButtonsRedefinedKey, p)?)?;
    for ((name, mode), key) in BUTTONS.iter().zip(modes).zip(keys) {
        let what = match mode {
            ButtonMode::Default => "default".to_owned(),
            ButtonMode::Off => "off".to_owned(),
            ButtonMode::Remapped => describe_key(key),
        };
        println!("button {name:<7} {what}");
    }
    Ok(())
}

fn on_off(b: bool) -> &'static str {
    if b {
        "on"
    } else {
        "off"
    }
}

fn describe_key(key: KeyAction) -> String {
    match key {
        KeyAction::None => "remapped to nothing".to_owned(),
        KeyAction::Mouse(b) => format!(
            "mouse {}",
            BUTTONS
                .get(usize::from(b).wrapping_sub(1))
                .copied()
                .unwrap_or("?")
        ),
        KeyAction::Keyboard { modifiers, usage } => {
            format!("key usage {usage:#04x} with modifiers {modifiers:#010b}")
        }
        KeyAction::Media(u) => format!("media usage {u:#06x}"),
    }
}

fn summarize_capture(file: &PathBuf, show_diff: bool) -> Result<()> {
    let text = fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
    let entries = capture::parse(&text)?;

    for (i, e) in entries.iter().enumerate() {
        println!(
            "#{i:<4} {:>10.1}ms  {:<8} id {:02x}  len {:<3} {}{}",
            e.t,
            e.op.to_string(),
            e.report_id,
            e.data.len(),
            capture::encode_hex(&e.data),
            e.label
                .as_deref()
                .map(|l| format!("  # {l}"))
                .unwrap_or_default(),
        );
    }

    if show_diff {
        println!();
        for (from, to, changes) in capture::changes_between_similar(&entries) {
            let parts: Vec<String> = changes
                .iter()
                .map(|c| {
                    format!(
                        "[{}] {} -> {}",
                        c.offset,
                        hex_or_dash(c.before),
                        hex_or_dash(c.after)
                    )
                })
                .collect();
            println!("#{from} -> #{to}: {}", parts.join(", "));
        }
    }
    Ok(())
}

fn hex_or_dash(b: Option<u8>) -> String {
    b.map(|b| format!("{b:02x}"))
        .unwrap_or_else(|| "--".to_owned())
}

#[cfg(test)]
mod tests {
    use inzone_transport::fake::FakeState;

    use super::*;

    /// A mouse whose second profile has its left button switched off.
    fn no_click_in_profile_2() -> Mouse<FakeMouse> {
        let mut state = FakeState::new(Link::Wired);
        state.profiles[1].button_modes[0] = 0x00;
        FakeMouse::mouse_with(state).allow_writes()
    }

    fn run(mouse: &dyn Device, what: SetWhat, save: bool, no_left_click: bool) -> Result<()> {
        let permit = Permit {
            write: true,
            no_left_click,
        };
        set(mouse, Some(ProfileSlot::new(2)?), &what, save, permit)
    }

    fn button(button: &str, action: &str) -> SetWhat {
        SetWhat::Button {
            button: button.into(),
            action: action.into(),
        }
    }

    #[test]
    fn switching_to_a_profile_without_left_click_needs_the_flag() {
        let mouse = no_click_in_profile_2();
        let switch = SetWhat::ActiveProfile { profile: 2 };
        let err = run(&mouse, switch.clone(), false, false).unwrap_err();
        assert!(err.to_string().contains("profile 2"), "{err}");
        assert_eq!(resolve_profile(&mouse, None).unwrap().get(), 1);

        run(&mouse, switch, false, true).unwrap();
        assert_eq!(resolve_profile(&mouse, None).unwrap().get(), 2);
    }

    #[test]
    fn saving_a_profile_without_left_click_needs_the_flag() {
        let mouse = no_click_in_profile_2();
        let dpi = SetWhat::Dpi { value: 800 };
        assert!(run(&mouse, dpi.clone(), true, false).is_err());
        // Without the save, the DPI does not touch the buttons.
        run(&mouse, dpi, false, false).unwrap();
    }

    #[test]
    fn the_way_back_needs_no_flag() {
        let mouse = no_click_in_profile_2();
        assert!(run(&mouse, button("side1", "off"), false, false).is_err());
        run(&mouse, button("left", "default"), true, false).unwrap();
        run(&mouse, button("side1", "off"), true, false).unwrap();
    }
}
