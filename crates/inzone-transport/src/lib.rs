//! hidapi access to the mouse.
//!
//! The only request this crate can send is a get. Set commands exist in the
//! protocol but stay out until the read path has been checked on a real
//! mouse, because a wrong write changes the onboard profiles.

use std::thread;
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice, HidError};
use inzone_core::frame::{Frame, FrameError, GetIndex, RejectedField, FRAME_LEN};
use inzone_core::ids::{self, Link};
use thiserror::Error;

/// Gap before each request. Sony's web app waits 40 ms between packets to the
/// mouse (5 ms for its keyboard); going faster has not been tested.
const SEND_GAP: Duration = Duration::from_millis(40);
/// How long to wait for an answer before sending again. Matches the web app.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(1);
const ATTEMPTS: u32 = 3;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("start hidapi: {0}")]
    Init(#[source] HidError),
    #[error("open {path}: {source}")]
    Open {
        path: String,
        #[source]
        source: HidError,
    },
    #[error("read report descriptor of {path}: {source}")]
    Descriptor {
        path: String,
        #[source]
        source: HidError,
    },
    #[error("no INZONE Mouse-A found (is it plugged in, and can this user open hidraw?)")]
    NotFound,
    #[error("more than one Mouse-A interface matches; pick one with --path: {0:?}")]
    Ambiguous(Vec<String>),
    #[error("write request: {0}")]
    Write(#[source] HidError),
    #[error("read response: {0}")]
    Read(#[source] HidError),
    #[error("no answer after {ATTEMPTS} attempts")]
    Timeout,
    #[error("mouse refused the request ({0:?} field)")]
    Rejected(RejectedField),
    #[error("encode request: {0}")]
    Frame(#[from] FrameError),
}

/// One HID interface as the OS reports it. A single USB device usually shows
/// up as several of these, one per top-level collection.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    /// OS specific path, e.g. `/dev/hidraw3` on Linux.
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    /// -1 when the OS does not expose it.
    pub interface: i32,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub link: Option<Link>,
}

impl DeviceInfo {
    pub fn is_sony(&self) -> bool {
        self.vid == ids::SONY_VID
    }

    /// Vendor-defined usage pages are where the configuration reports live.
    /// The web app picks the interface whose only collection has one input
    /// and one output report; a vendor page is the closest thing hidapi
    /// exposes without parsing the report descriptor.
    pub fn is_vendor_page(&self) -> bool {
        self.usage_page >= 0xff00
    }
}

pub struct Hid {
    api: HidApi,
}

impl Hid {
    pub fn new() -> Result<Self, TransportError> {
        HidApi::new()
            .map(|api| Self { api })
            .map_err(TransportError::Init)
    }

    /// Lists HID interfaces, sorted by path so output is stable between runs.
    pub fn devices(&self) -> Vec<DeviceInfo> {
        let mut out: Vec<DeviceInfo> = self
            .api
            .device_list()
            .map(|d| DeviceInfo {
                path: d.path().to_string_lossy().into_owned(),
                vid: d.vendor_id(),
                pid: d.product_id(),
                usage_page: d.usage_page(),
                usage: d.usage(),
                interface: d.interface_number(),
                manufacturer: d.manufacturer_string().map(str::to_owned),
                product: d.product_string().map(str::to_owned),
                link: ids::link_for(d.vendor_id(), d.product_id()),
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn open_path(&self, path: &str) -> Result<HidDevice, TransportError> {
        let open_err = |source| TransportError::Open {
            path: path.to_owned(),
            source,
        };
        let c_path = std::ffi::CString::new(path).map_err(|_| {
            open_err(HidError::HidApiError {
                message: "path contains a NUL byte".to_owned(),
            })
        })?;
        self.api.open_path(&c_path).map_err(open_err)
    }

    /// Reads the raw HID report descriptor. This sends nothing to the mouse.
    pub fn report_descriptor(&self, path: &str) -> Result<Vec<u8>, TransportError> {
        let dev = self.open_path(path)?;
        let mut buf = [0u8; hidapi::MAX_REPORT_DESCRIPTOR_SIZE];
        let len =
            dev.get_report_descriptor(&mut buf)
                .map_err(|source| TransportError::Descriptor {
                    path: path.to_owned(),
                    source,
                })?;
        Ok(buf[..len].to_vec())
    }

    /// Opens the mouse's configuration interface: the one at `path` if given,
    /// otherwise the only Mouse-A interface on a vendor usage page.
    pub fn open_mouse(&self, path: Option<&str>) -> Result<Mouse, TransportError> {
        let info = match path {
            Some(p) => self
                .devices()
                .into_iter()
                .find(|d| d.path == p)
                .ok_or(TransportError::NotFound)?,
            None => {
                let mut found: Vec<DeviceInfo> = self
                    .devices()
                    .into_iter()
                    .filter(|d| d.link.is_some() && d.is_vendor_page())
                    .collect();
                match found.len() {
                    0 => return Err(TransportError::NotFound),
                    1 => found.remove(0),
                    _ => {
                        return Err(TransportError::Ambiguous(
                            found.into_iter().map(|d| d.path).collect(),
                        ))
                    }
                }
            }
        };
        let dev = self.open_path(&info.path)?;
        Ok(Mouse { dev, info })
    }
}

pub struct Mouse {
    dev: HidDevice,
    pub info: DeviceInfo,
}

impl Mouse {
    /// Sends one get request and returns its single answer's data.
    pub fn get(&self, index: GetIndex, profile: u8) -> Result<Vec<u8>, TransportError> {
        let mut frames = self.get_until(index, profile, |got| !got.is_empty())?;
        Ok(frames.remove(0).data)
    }

    /// Sends one get request and collects answers until `done` says the set is
    /// complete. Some answers span several frames (profile names), told apart
    /// by the low nibble of the packet byte.
    pub fn get_until(
        &self,
        index: GetIndex,
        profile: u8,
        done: impl Fn(&[Frame]) -> bool,
    ) -> Result<Vec<Frame>, TransportError> {
        let request = Frame::get(index, profile);
        let encoded = request.encode()?;
        // hidapi wants the report ID first; this device uses none, so 0.
        let mut out = [0u8; FRAME_LEN + 1];
        out[1..].copy_from_slice(&encoded);

        for _ in 0..ATTEMPTS {
            thread::sleep(SEND_GAP);
            self.dev.write(&out).map_err(TransportError::Write)?;
            let mut got = Vec::new();
            let deadline = Instant::now() + ANSWER_TIMEOUT;
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                let Some(raw) = self.read_report(left)? else {
                    break;
                };
                // Skip anything that is not a valid frame, as the web app does.
                let Ok(frame) = Frame::decode(&raw) else {
                    continue;
                };
                if !frame.answers(&request) {
                    continue;
                }
                if let Some(field) = frame.rejection() {
                    return Err(TransportError::Rejected(field));
                }
                got.push(frame);
                if done(&got) {
                    return Ok(got);
                }
            }
        }
        Err(TransportError::Timeout)
    }

    /// Reads one input report, or `None` on timeout.
    fn read_report(&self, timeout: Duration) -> Result<Option<Vec<u8>>, TransportError> {
        let mut buf = [0u8; FRAME_LEN];
        let ms = i32::try_from(timeout.as_millis())
            .unwrap_or(i32::MAX)
            .max(1);
        let n = self
            .dev
            .read_timeout(&mut buf, ms)
            .map_err(TransportError::Read)?;
        Ok((n > 0).then(|| buf[..n].to_vec()))
    }
}
