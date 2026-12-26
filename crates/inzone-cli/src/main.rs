mod args;

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use inzone_backup::{Kept, Store};
use inzone_core::capture;
use inzone_core::frame::{Frame, GetIndex};
use inzone_core::ids::Link;
use inzone_core::left_click;
use inzone_core::read::{self, ButtonMode, KeyAction, BUTTONS};
use inzone_core::settings::{Dpi, LiftOff, PollingRate, ProfileSlot};
use inzone_core::write;
use inzone_hid::{DeviceInfo, Hid};
use inzone_transaction::{self as transaction, Applied, Keep, Restored};
use inzone_transport::fake::{FakeMouse, FakeState};
use inzone_transport::recording::RecordingPort;
use inzone_transport::{AnyMouse, TransportError};

/// Read and change the settings of a Sony INZONE Mouse-A without a browser.
///
/// `set`, `save` and `restore` only print what they would send unless
/// --allow-write is given. They have been checked on a real mouse with
/// firmware 1.1.1.0 only. Before anything is sent, the state of
/// all four profiles goes into a backup file.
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
    /// Folder for backups instead of the usual one, which `inzone backups`
    /// shows.
    #[arg(long, global = true, value_name = "DIR")]
    backup_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

/// Which mouse to talk to and how, the same for every command.
struct Connection<'a> {
    fake: Option<FakeLink>,
    log: Option<&'a Path>,
    backup_dir: Option<&'a Path>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum FakeLink {
    Wired,
    Dongle,
    /// The dongle, with the mouse switched off.
    DongleOff,
}

impl FakeLink {
    fn mouse(self) -> AnyMouse {
        let mut state = FakeState::new(match self {
            FakeLink::Wired => Link::Wired,
            FakeLink::Dongle | FakeLink::DongleOff => Link::Dongle,
        });
        state.wireless_connected = !matches!(self, FakeLink::DongleOff);
        FakeMouse::mouse_with(state).boxed()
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
        /// Save button does. Earlier changes that were not saved are undone.
        #[arg(long, global = true)]
        save: bool,
        /// Go on even if the profile ends up with no left click.
        #[arg(long, global = true)]
        allow_no_left_click: bool,
        /// Send without making a backup first, for when the mouse cannot be
        /// read, or holds something that a backup could not put back.
        #[arg(long, global = true)]
        no_backup: bool,
        #[command(subcommand)]
        what: SetWhat,
    },
    /// Write a profile to onboard memory again, the way `get` shows it.
    ///
    /// The mouse does not report changes that were sent without --save, so
    /// they are not in it, and saving the profile in use undoes them. To keep
    /// one, repeat it with `set --save`.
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
        /// Send without making a backup first, for when the mouse cannot be
        /// read, or holds something that a backup could not put back.
        #[arg(long)]
        no_backup: bool,
    },
    /// Put the settings, names and switches of all four profiles in a file.
    /// Only reads the mouse. Every write makes one first by itself.
    Backup {
        #[arg(long)]
        path: Option<String>,
    },
    /// List the backups, newest first.
    Backups,
    /// Put all four profiles back to how a backup has them. Prints the frames
    /// instead of sending them unless --allow-write is given.
    Restore {
        /// Backup file, from `inzone backups`. Defaults to the newest, which
        /// is from just before the last write.
        file: Option<PathBuf>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        allow_write: bool,
        /// Go on even if a profile in the backup has no left click.
        #[arg(long)]
        allow_no_left_click: bool,
        /// Send everything in the backup without reading the mouse or backing
        /// it up first, for when it cannot be read.
        #[arg(long)]
        no_backup: bool,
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
    /// Rename a profile (up to 64 Unicode characters). Ignores --save.
    ProfileName {
        name: String,
    },
    /// Enable or disable a profile slot. Ignores --save.
    ProfileEnable {
        state: OnOff,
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
        backup_dir: cli.backup_dir.as_deref(),
    };
    match cli.command {
        Command::List { all } => list(all),
        Command::Descriptor { path } => descriptor(&path),
        Command::Info { path } => info(&connection.open(path.as_deref(), false)?),
        Command::Get { profile, path } => {
            let requested = profile.map(ProfileSlot::new).transpose()?;
            get(&connection.connect(path.as_deref(), false)?, requested)
        }
        Command::Set {
            profile,
            path,
            allow_write,
            save,
            allow_no_left_click,
            no_backup,
            what,
        } => {
            let requested = profile.map(ProfileSlot::new).transpose()?;
            let permit = Permit {
                write: allow_write,
                no_left_click: allow_no_left_click,
                store: connection.store_for_write(allow_write && !no_backup)?,
            };
            let mouse = connection.connect(path.as_deref(), allow_write)?;
            set(&mouse, requested, &what, save, &permit)
        }
        Command::Save {
            profile,
            path,
            allow_write,
            allow_no_left_click,
            no_backup,
        } => {
            let requested = profile.map(ProfileSlot::new).transpose()?;
            let permit = Permit {
                write: allow_write,
                no_left_click: allow_no_left_click,
                store: connection.store_for_write(allow_write && !no_backup)?,
            };
            let mouse = connection.connect(path.as_deref(), allow_write)?;
            let slot = resolve_profile(&mouse, requested)?;
            let (modes, targets) = mouse.buttons(slot)?;
            check_left_click(slot, &modes, &targets, &permit)?;
            println!(
                "saving profile {} the way `inzone get` shows it, which undoes changes that were \
                 sent without --save; to keep one, repeat it with `inzone set --save`",
                slot.get()
            );
            run_write(&mouse, &permit, || {
                send(&mouse, &mouse.save_frames(slot)?, allow_write, None)
            })
        }
        Command::Backup { path } => {
            let store = connection.store()?;
            let mouse = connection.connect(path.as_deref(), false)?;
            let kept = store.keep(&mouse.back_up()?)?;
            println!("{}", kept.path.display());
            if let Err(err) = kept.backup.check_restorable() {
                eprintln!("warning: this backup cannot be restored: {err}");
            }
            Ok(())
        }
        Command::Backups => backups(&connection.store()?),
        Command::Restore {
            file,
            path,
            allow_write,
            allow_no_left_click,
            no_backup,
        } => {
            let kept = match file {
                Some(file) => inzone_backup::load(&file)?,
                None => newest(&connection.store()?)?,
            };
            let permit = Permit {
                write: allow_write,
                no_left_click: allow_no_left_click,
                store: connection.store_for_write(allow_write && !no_backup)?,
            };
            let mouse = connection.connect(path.as_deref(), allow_write)?;
            restore(&mouse, &kept, !no_backup, &permit)
        }
        Command::Capture { file, diff } => summarize_capture(&file, diff),
    }
}

impl Connection<'_> {
    fn store(&self) -> Result<Store> {
        match self.backup_dir {
            Some(dir) => Ok(Store::new(dir)),
            None => Store::usual(self.fake.is_some())
                .context("no home folder to keep backups in; give one with --backup-dir"),
        }
    }

    fn store_for_write(&self, wanted: bool) -> Result<Option<Store>> {
        wanted.then(|| self.store()).transpose()
    }

    /// Opens the mouse and stops here if the dongle says it has none, for
    /// everything that needs the mouse itself.
    fn connect(&self, path: Option<&str>, allow_write: bool) -> Result<AnyMouse> {
        let mouse = self.open(path, allow_write)?;
        mouse.check_seen()?;
        Ok(mouse)
    }

    /// Opens the fake when asked for, otherwise the real mouse, with writes
    /// locked unless `allow_write`.
    fn open(&self, path: Option<&str>, allow_write: bool) -> Result<AnyMouse> {
        let mut mouse = match self.fake {
            Some(fake) => fake.mouse(),
            None => Hid::new()?.open_mouse(path)?.boxed(),
        };
        if allow_write {
            mouse = mouse.allow_writes();
        }
        if let Some(log) = self.log {
            // A recording of a real mouse is worth keeping, so never overwrite
            // one.
            let file =
                File::create_new(log).with_context(|| format!("create {}", log.display()))?;
            mouse = mouse
                .map_port(|port| RecordingPort::new(port, file))
                .boxed();
        }
        Ok(mouse)
    }
}

fn list_unreadable(unreadable: &[(PathBuf, String)]) {
    for (path, why) in unreadable {
        eprintln!("warning: cannot read {}: {why}", path.display());
    }
}

fn backups(store: &Store) -> Result<()> {
    let listing = store.list()?;
    println!("{}", store.dir().display());
    if listing.kept.is_empty() {
        println!("no backups yet");
    }
    for kept in &listing.kept {
        let names: Vec<_> = kept
            .backup
            .profiles
            .iter()
            .map(|p| if p.name.is_empty() { "-" } else { &p.name })
            .collect();
        println!(
            "{}  {}  active {}  {}",
            kept.label(),
            kept.path.file_name().unwrap_or_default().to_string_lossy(),
            kept.backup.active.get(),
            names.join(", ")
        );
    }
    list_unreadable(&listing.unreadable);
    Ok(())
}

fn newest(store: &Store) -> Result<Kept> {
    let listing = store.list()?;
    list_unreadable(&listing.unreadable);
    match listing.kept.into_iter().next() {
        Some(kept) => Ok(kept),
        None => bail!("no backups in {}", store.dir().display()),
    }
}

/// Puts the mouse back to how `kept` has it. With `read_first` only profiles
/// that differ are saved to onboard memory, otherwise all.
fn restore(mouse: &AnyMouse, kept: &Kept, read_first: bool, permit: &Permit) -> Result<()> {
    println!("restoring {} ({})", kept.path.display(), kept.label());
    for (slot, s) in kept.backup.settings()? {
        check_left_click(slot, &s.modes, &s.targets, permit)?;
    }
    let plan = transaction::plan_restore(mouse, &kept.backup, read_first).context(
        "plan restore; add --no-backup to send the whole backup without reading it first",
    )?;
    if plan.same {
        println!(
            "the mouse has this saved already, so this only undoes changes that were not saved; \
             `inzone backups` lists older ones"
        );
    }
    if let Some(before) = transaction::checkpoint(
        mouse,
        permit.write,
        permit.store.as_ref(),
        plan.current.as_ref(),
        Keep::AsIs,
    )? {
        println!("backup made: {}", before.path.display());
    }
    match transaction::restore(mouse, permit.write, &kept.backup, &plan)? {
        Restored::Preview { frames } => print_preview(&frames),
        Restored::Sent { frames, left } => {
            print_sent(frames);
            if left > 0 {
                bail!("the mouse took every frame but still differs from the backup in {left}");
            }
            println!("checked: the mouse now reports what the backup holds");
        }
    }
    Ok(())
}

/// Runs a write after the shared checkpoint and prints its recovery path.
fn run_write(
    mouse: &AnyMouse,
    permit: &Permit,
    execute: impl FnOnce() -> Result<()>,
) -> Result<()> {
    transaction::with_checkpoint(
        mouse,
        permit.write,
        permit.store.as_ref(),
        Keep::Restorable,
        |kept| {
            if let Some(kept) = kept {
                println!("backup made: {}", kept.path.display());
            }
        },
        execute,
    )?;
    Ok(())
}

fn resolve_profile(mouse: &AnyMouse, requested: Option<ProfileSlot>) -> Result<ProfileSlot> {
    match requested {
        Some(slot) => Ok(slot),
        None => {
            let dev = read::device_info(&mouse.get(GetIndex::DeviceInformation, 0)?)?;
            Ok(ProfileSlot::new(u32::from(dev.current_profile))?)
        }
    }
}

fn print_preview(frames: &[String]) {
    println!("not sent (add --allow-write to send); frames without zero padding:");
    for frame in frames {
        println!("  {frame}");
    }
}

fn print_sent(frames: usize) {
    println!("sent {frames} frame(s), all acknowledged");
}

/// Runs the common write operation and presents its outcome.
fn send(
    mouse: &AnyMouse,
    frames: &[Frame],
    allow_write: bool,
    save: Option<ProfileSlot>,
) -> Result<()> {
    match transaction::apply(mouse, allow_write, frames, save)? {
        Applied::Preview { frames, then_save } => {
            print_preview(&frames);
            if let (true, Some(slot)) = (then_save, save) {
                println!(
                    "then save profile {} (built from the mouse's current settings with this change)",
                    slot.get()
                );
            }
        }
        Applied::Sent {
            frames,
            save_frames,
        } => {
            print_sent(frames);
            if save_frames > 0 {
                print_sent(save_frames);
            }
        }
    }
    Ok(())
}

/// What the user allowed on the command line.
struct Permit {
    write: bool,
    no_left_click: bool,
    /// Where the mouse is backed up before a write. `None` leaves that out.
    store: Option<Store>,
}

/// Warns when the profile would end up with these buttons and none of them is
/// a left click, and stops a real write unless the user allowed it.
fn check_left_click(
    slot: ProfileSlot,
    modes: &[ButtonMode; 5],
    targets: &[KeyAction; 5],
    permit: &Permit,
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

fn set(
    mouse: &AnyMouse,
    requested: Option<ProfileSlot>,
    what: &SetWhat,
    save: bool,
    permit: &Permit,
) -> Result<()> {
    let allow_write = permit.write;
    if let SetWhat::ActiveProfile { profile } = what {
        let slot = ProfileSlot::new(*profile)?;
        let (modes, targets) = mouse.buttons(slot)?;
        check_left_click(slot, &modes, &targets, permit)?;
        let frame = write::active_profile(slot);
        return run_write(mouse, permit, || send(mouse, &[frame], allow_write, None));
    }

    let slot = resolve_profile(mouse, requested)?;
    let frames = match what {
        SetWhat::Dpi { value } => vec![write::dpi(slot, Dpi::new(*value)?)],
        SetWhat::PollingRate { hz } => {
            let rate = PollingRate::from_hz(*hz)?;
            if mouse.link() == Some(Link::Wired) && rate.hz() > 1000 {
                eprintln!("note: Sony lists 1000 Hz as the wired maximum");
            }
            vec![write::polling_rate(slot, rate)]
        }
        SetWhat::LiftOff { distance } => vec![write::lift_off(
            slot,
            match distance {
                LiftOffArg::Short => LiftOff::Short,
                LiftOffArg::Middle => LiftOff::Middle,
                LiftOffArg::Long => LiftOff::Long,
            },
        )],
        SetWhat::MotionSync { state } => vec![write::motion_sync(slot, state.is_on())],
        SetWhat::AngleSnap { state } => vec![write::angle_snap(slot, state.is_on())],
        SetWhat::Led { color, brightness } => {
            let brightness = match brightness {
                Some(b) => *b,
                None => {
                    read::profile_function(&mouse.get(GetIndex::ProfileFunction, slot.get())?)?
                        .led
                        .brightness
                }
            };
            vec![write::led(slot, args::led(color, brightness)?)?]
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
                let (modes, targets) = with_change(mouse.buttons(slot)?);
                check_left_click(slot, &modes, &targets, permit)?;
            }
            vec![frame]
        }
        SetWhat::ProfileName { name } => write::profile_name(slot, name)?,
        SetWhat::ProfileEnable { state } => {
            vec![mouse.profile_enable_frame(slot, state.is_on())?]
        }
        SetWhat::ActiveProfile { .. } => unreachable!("handled above"),
    };
    let save = save
        && !matches!(
            what,
            SetWhat::ProfileName { .. } | SetWhat::ProfileEnable { .. }
        );
    if save && !matches!(what, SetWhat::Button { .. }) {
        // Saving also writes the buttons as they are now.
        let (modes, targets) = mouse.buttons(slot)?;
        check_left_click(slot, &modes, &targets, permit)?;
    }
    run_write(mouse, permit, || {
        send(mouse, &frames, allow_write, save.then_some(slot))
    })?;
    if allow_write && !save && frames.iter().any(Frame::is_single_setting) {
        if matches!(what, SetWhat::Led { .. }) {
            println!("not saved: the LED only changes with --save");
        } else {
            println!(
                "not saved: `inzone get` still shows the old value, and it is back once the \
                 mouse is switched off; add --save to keep the change"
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

fn info(mouse: &AnyMouse) -> Result<()> {
    println!("interface      {}", mouse.path());

    let dev = match mouse.get(GetIndex::DeviceInformation, 0) {
        Err(TransportError::MouseNotSeen) => {
            println!("wireless       mouse not seen");
            return Ok(());
        }
        answer => read::device_info(&answer?)?,
    };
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

fn get(mouse: &AnyMouse, requested: Option<ProfileSlot>) -> Result<()> {
    let slot = resolve_profile(mouse, requested)?;
    let p = slot.get();

    // The buttons are read after this is printed, so that it still shows if
    // they cannot be decoded.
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

    let (modes, targets) = mouse.buttons(slot)?;
    for ((name, mode), key) in BUTTONS.iter().zip(modes).zip(targets) {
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
    use std::time::Duration;

    use inzone_core::frame::FRAME_LEN;
    use inzone_transport::{Port, PortError};

    use super::*;

    /// A mouse whose second profile has its left button switched off.
    fn no_click_in_profile_2() -> AnyMouse {
        let mut state = FakeState::new(Link::Wired);
        state.profiles[1].button_modes[0] = 0x00;
        FakeMouse::mouse_with(state).allow_writes().boxed()
    }

    fn run(mouse: &AnyMouse, what: SetWhat, save: bool, no_left_click: bool) -> Result<()> {
        let permit = Permit {
            write: true,
            no_left_click,
            store: None,
        };
        set(mouse, Some(ProfileSlot::new(2)?), &what, save, &permit)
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
    fn a_write_can_be_restored_from_the_backup_it_made() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let permit = Permit {
            write: true,
            no_left_click: false,
            store: Some(store.clone()),
        };
        let mouse = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        let before = mouse.back_up().unwrap();
        set(&mouse, None, &SetWhat::Dpi { value: 2400 }, true, &permit).unwrap();
        let after = mouse.back_up().unwrap();

        restore(&mouse, &newest(&store).unwrap(), true, &permit).unwrap();
        assert_eq!(mouse.back_up().unwrap(), before);
        // The restore was a write too, so it can be taken back the same way.
        restore(&mouse, &newest(&store).unwrap(), true, &permit).unwrap();
        assert_eq!(mouse.back_up().unwrap(), after);
    }

    #[test]
    fn nothing_is_sent_when_the_backup_fails() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let permit = Permit {
            write: true,
            no_left_click: false,
            store: Some(Store::new(file.path().join("sub"))),
        };
        let mouse = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        let before = mouse.back_up().unwrap();
        let what = SetWhat::Dpi { value: 2400 };
        let err = set(&mouse, None, &what, true, &permit).unwrap_err();
        assert!(err.to_string().contains("nothing was sent"), "{err}");
        assert_eq!(mouse.back_up().unwrap(), before);
    }

    #[test]
    fn a_new_colour_keeps_the_brightness() {
        let mut state = FakeState::new(Link::Wired);
        state.profiles[1].function[6] = 35;
        let mouse = FakeMouse::mouse_with(state).allow_writes().boxed();
        let colour = |brightness| SetWhat::Led {
            color: "010203".into(),
            brightness,
        };
        let led = || {
            let answer = mouse.get(GetIndex::ProfileFunction, 2).unwrap();
            read::profile_function(&answer).unwrap().led
        };
        run(&mouse, colour(None), true, false).unwrap();
        assert_eq!(led(), args::led("010203", 35).unwrap());
        run(&mouse, colour(Some(60)), true, false).unwrap();
        assert_eq!(led(), args::led("010203", 60).unwrap());
    }

    /// Takes every polling rate, but goes no higher than 1000 Hz.
    struct CapsPollingRate(Box<dyn Port>);

    impl Port for CapsPollingRate {
        fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
            let mut frame = *frame;
            // Set polling rate, and part 0 of a save.
            if matches!(frame[..2], [0x20, 0x10 | 0x50]) && frame[2] & 0x0f == 0 {
                frame[4] = frame[4].min(1);
            }
            self.0.write(&frame)
        }

        fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
            self.0.read(timeout)
        }
    }

    #[test]
    fn a_restore_that_did_not_take_is_an_error() {
        let mut state = FakeState::new(Link::Wired);
        state.profiles[2].function[0] = 3;
        let kept = Kept {
            path: "x.json".into(),
            backup: FakeMouse::mouse_with(state).back_up().unwrap(),
        };
        let permit = Permit {
            write: true,
            no_left_click: false,
            store: None,
        };
        let mouse = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        let caps = mouse.map_port(CapsPollingRate).boxed();
        let err = restore(&caps, &kept, true, &permit).unwrap_err();
        assert!(err.to_string().contains("still differs"), "{err}");

        let mouse = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        restore(&mouse, &kept, true, &permit).unwrap();
    }

    #[test]
    fn restoring_a_profile_without_left_click_needs_the_flag() {
        let kept = Kept {
            path: "x.json".into(),
            backup: no_click_in_profile_2().back_up().unwrap(),
        };
        let mouse = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        let mut permit = Permit {
            write: true,
            no_left_click: false,
            store: None,
        };
        let err = restore(&mouse, &kept, true, &permit).unwrap_err();
        assert!(err.to_string().contains("profile 2"), "{err}");
        permit.no_left_click = true;
        restore(&mouse, &kept, true, &permit).unwrap();
        assert_eq!(mouse.back_up().unwrap(), kept.backup);
    }

    #[test]
    fn the_way_back_needs_no_flag() {
        let mouse = no_click_in_profile_2();
        assert!(run(&mouse, button("side1", "off"), false, false).is_err());
        run(&mouse, button("left", "default"), true, false).unwrap();
        run(&mouse, button("side1", "off"), true, false).unwrap();
    }
}
