//! A real mouse through hidapi: finding its interface, opening it, and the
//! [`Port`] that carries frames over it.

use std::time::Duration;

use hidapi::{HidApi, HidDevice, HidError};
use inzone_core::frame::FRAME_LEN;
use inzone_core::ids::{self, Link};
use inzone_transport::{Mouse, Port, PortError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OpenError {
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
    #[error("no INZONE Mouse-A configuration interface found (is the mouse or its dongle plugged in? `inzone list` shows what the system sees)")]
    NotFound,
    #[error("more than one Mouse-A interface matches; pick one with --path: {0:?}")]
    Ambiguous(Vec<String>),
}

/// One HID interface as the OS reports it. A single USB device usually shows
/// up as several of these, one per top-level collection.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    /// OS specific path, e.g. `/dev/hidraw3` on Linux or
    /// `DevSrvsID:4294969000` on macOS.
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
    pub fn new() -> Result<Self, OpenError> {
        HidApi::new()
            .map(|api| Self { api })
            .map_err(OpenError::Init)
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

    fn open_path(&self, path: &str) -> Result<HidDevice, OpenError> {
        let open_err = |source| OpenError::Open {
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
    pub fn report_descriptor(&self, path: &str) -> Result<Vec<u8>, OpenError> {
        let dev = self.open_path(path)?;
        let mut buf = [0u8; hidapi::MAX_REPORT_DESCRIPTOR_SIZE];
        let len = dev
            .get_report_descriptor(&mut buf)
            .map_err(|source| OpenError::Descriptor {
                path: path.to_owned(),
                source,
            })?;
        Ok(buf[..len].to_vec())
    }

    /// Opens the mouse's configuration interface: the one at `path` if given,
    /// otherwise the only Mouse-A interface on a vendor usage page.
    pub fn open_mouse(&self, path: Option<&str>) -> Result<Mouse<HidPort>, OpenError> {
        let info = match path {
            Some(p) => self
                .devices()
                .into_iter()
                .find(|d| d.path == p)
                .ok_or(OpenError::NotFound)?,
            None => {
                let mut found: Vec<DeviceInfo> = self
                    .devices()
                    .into_iter()
                    .filter(|d| d.link.is_some() && d.is_vendor_page())
                    .collect();
                match found.len() {
                    0 => return Err(OpenError::NotFound),
                    1 => found.remove(0),
                    _ => {
                        return Err(OpenError::Ambiguous(
                            found.into_iter().map(|d| d.path).collect(),
                        ))
                    }
                }
            }
        };
        let dev = self.open_path(&info.path)?;
        Ok(Mouse::new(HidPort(dev), info.path, info.link))
    }
}

pub struct HidPort(HidDevice);

impl Port for HidPort {
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
        // hidapi wants the report ID first; this device uses none, so 0.
        let mut out = [0u8; FRAME_LEN + 1];
        out[1..].copy_from_slice(frame);
        self.0.write(&out)?;
        Ok(())
    }

    fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
        let mut buf = [0u8; FRAME_LEN];
        let ms = i32::try_from(timeout.as_millis())
            .unwrap_or(i32::MAX)
            .max(1);
        let n = self.0.read_timeout(&mut buf, ms)?;
        Ok((n > 0).then(|| buf[..n].to_vec()))
    }
}
