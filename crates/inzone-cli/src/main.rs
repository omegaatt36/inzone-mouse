use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use inzone_core::capture;
use inzone_core::frame::GetIndex;
use inzone_core::ids::Link;
use inzone_core::read::{self, ButtonMode, KeyAction, BUTTONS};
use inzone_core::settings::ProfileSlot;
use inzone_transport::fake::FakeMouse;
use inzone_transport::{DeviceInfo, Hid, Mouse, Port};

/// Read the settings of a Sony INZONE Mouse-A without a browser.
///
/// Every command here only reads. Write commands come after the read path has
/// been checked on a real device.
#[derive(Parser)]
#[command(name = "inzone", version)]
struct Cli {
    /// Talk to a simulated mouse instead of real hardware. It answers the way
    /// docs/protocol.md says the mouse does.
    #[arg(long, global = true, value_name = "LINK")]
    fake: Option<FakeLink>,
    #[command(subcommand)]
    command: Command,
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
        /// Path from `inzone list`, e.g. /dev/hidraw3.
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
    /// Summarize a WebHID capture written by tools/webhid-logger.js.
    Capture {
        file: PathBuf,
        /// Also show which bytes changed between reports of the same command.
        #[arg(long)]
        diff: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::List { all } => list(all),
        Command::Descriptor { path } => descriptor(&path),
        Command::Info { path } => with_mouse(cli.fake, path.as_deref(), |m| info(m)),
        Command::Get { profile, path } => {
            let requested = profile.map(ProfileSlot::new).transpose()?;
            with_mouse(cli.fake, path.as_deref(), |m| get(m, requested))
        }
        Command::Capture { file, diff } => summarize_capture(&file, diff),
    }
}

/// Runs `f` against the fake when asked, otherwise against the real mouse.
/// Generic over the port so both paths share every line of command code.
fn with_mouse(
    fake: Option<FakeLink>,
    path: Option<&str>,
    f: impl FnOnce(&dyn Device) -> Result<()>,
) -> Result<()> {
    match fake {
        Some(link) => f(&FakeMouse::mouse(link.into())),
        None => f(&Hid::new()?.open_mouse(path)?),
    }
}

/// The calls the commands need, so they can take either kind of mouse.
trait Device {
    fn path(&self) -> &str;
    fn link(&self) -> Option<Link>;
    fn get(&self, index: GetIndex, profile: u8) -> Result<Vec<u8>>;
    fn profile_name(&self, profile: u8) -> Result<String>;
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
