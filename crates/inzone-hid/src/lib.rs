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
    #[error("found a Mouse-A, but none of its interfaces is on a vendor usage page; try one with --path: {0:?}")]
    NoVendorPage(Vec<String>),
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

    /// Opens the interface that [`pick_interface`] chooses.
    pub fn open_mouse(&self, path: Option<&str>) -> Result<Mouse<HidPort>, OpenError> {
        let devices = self.devices();
        let info = pick_interface(&devices, path)?;
        let dev = self.open_path(&info.path)?;
        Ok(Mouse::new(HidPort(dev), &info.path, info.link))
    }
}

/// Chooses the interface that takes the configuration reports: the one at
/// `path` if given, otherwise the only Mouse-A interface on a vendor usage
/// page. That is ff00 on the cable and ff90 on the dongle, seen on Linux.
fn pick_interface<'a>(
    devices: &'a [DeviceInfo],
    path: Option<&str>,
) -> Result<&'a DeviceInfo, OpenError> {
    if let Some(path) = path {
        return devices
            .iter()
            .find(|d| d.path == path)
            .ok_or(OpenError::NotFound);
    }

    let mice: Vec<&DeviceInfo> = devices.iter().filter(|d| d.link.is_some()).collect();
    let mut found: Vec<&DeviceInfo> = mice
        .iter()
        .copied()
        .filter(|d| d.is_vendor_page())
        .collect();
    // hidapi lists an interface once for each of its top-level collections,
    // all with the same path.
    found.sort_by_key(|d| &d.path);
    found.dedup_by_key(|d| &d.path);
    match found[..] {
        [one] => Ok(one),
        [] if mice.is_empty() => Err(OpenError::NotFound),
        [] => Err(OpenError::NoVendorPage(paths(&mice))),
        _ => Err(OpenError::Ambiguous(paths(&found))),
    }
}

fn paths(devices: &[&DeviceInfo]) -> Vec<String> {
    let mut paths: Vec<String> = devices.iter().map(|d| d.path.clone()).collect();
    paths.sort();
    paths.dedup();
    paths
}

/// The mouse's reports are not numbered. hidapi wants a 0 in place of the
/// number when writing, and leaves it out when reading.
const REPORT_ID: u8 = 0;

fn output_report(frame: &[u8; FRAME_LEN]) -> [u8; FRAME_LEN + 1] {
    let mut out = [REPORT_ID; FRAME_LEN + 1];
    out[1..].copy_from_slice(frame);
    out
}

pub struct HidPort(HidDevice);

impl Port for HidPort {
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
        self.0.write(&output_report(frame))?;
        Ok(())
    }

    fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
        // One byte more than a frame: if the reports are numbered after all,
        // the number comes first, and a cut-off report would hide that.
        let mut buf = [0u8; FRAME_LEN + 1];
        let ms = i32::try_from(timeout.as_millis())
            .unwrap_or(i32::MAX)
            .max(1);
        let n = self.0.read_timeout(&mut buf, ms)?;
        Ok((n > 0).then(|| buf[..n].to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface(path: &str, pid: u16, usage_page: u16) -> DeviceInfo {
        DeviceInfo {
            path: path.to_owned(),
            vid: ids::SONY_VID,
            pid,
            usage_page,
            usage: 1,
            interface: 0,
            manufacturer: None,
            product: None,
            link: ids::link_for(ids::SONY_VID, pid),
        }
    }

    /// What a gaming mouse usually looks like: pointer, keyboard, vendor.
    fn mouse() -> Vec<DeviceInfo> {
        vec![
            interface("/dev/hidraw0", ids::PID_WIRED, 0x0001),
            interface("/dev/hidraw1", ids::PID_WIRED, 0x000c),
            interface("/dev/hidraw2", ids::PID_WIRED, 0xff00),
        ]
    }

    #[test]
    fn it_picks_the_only_vendor_interface_of_a_mouse_a() {
        let mut devices = mouse();
        // A Sony keyboard has a vendor page too.
        devices.insert(0, interface("/dev/hidraw9", 0x0fb0, 0xff00));
        let picked = pick_interface(&devices, None).unwrap();
        assert_eq!(picked.path, "/dev/hidraw2");
        assert_eq!(picked.link, Some(Link::Wired));
    }

    #[test]
    fn one_interface_with_two_vendor_collections_is_not_ambiguous() {
        let mut devices = mouse();
        devices.push(interface("/dev/hidraw2", ids::PID_WIRED, 0xff01));
        assert_eq!(pick_interface(&devices, None).unwrap().path, "/dev/hidraw2");
    }

    #[test]
    fn cable_and_dongle_together_need_a_choice() {
        let mut devices = mouse();
        devices.push(interface("/dev/hidraw5", ids::PID_DONGLE, 0xff00));
        match pick_interface(&devices, None) {
            Err(OpenError::Ambiguous(paths)) => {
                assert_eq!(paths, ["/dev/hidraw2", "/dev/hidraw5"]);
            }
            other => panic!("{other:?}"),
        }
        let picked = pick_interface(&devices, Some("/dev/hidraw5")).unwrap();
        assert_eq!(picked.link, Some(Link::Dongle));
    }

    #[test]
    fn a_mouse_without_a_vendor_page_is_told_apart_from_no_mouse() {
        let devices = &mouse()[..2];
        match pick_interface(devices, None) {
            Err(OpenError::NoVendorPage(paths)) => {
                assert_eq!(paths, ["/dev/hidraw0", "/dev/hidraw1"]);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            pick_interface(&[], None),
            Err(OpenError::NotFound)
        ));
        // The way out: any interface can be named.
        assert!(pick_interface(devices, Some("/dev/hidraw1")).is_ok());
        assert!(matches!(
            pick_interface(devices, Some("/dev/hidraw7")),
            Err(OpenError::NotFound)
        ));
    }

    #[test]
    fn a_frame_goes_out_behind_the_report_id() {
        let mut frame = [0u8; FRAME_LEN];
        frame[0] = 0xa0;
        frame[63] = 0x77;
        let report = output_report(&frame);
        assert_eq!(report.len(), 65);
        assert_eq!((report[0], report[1], report[64]), (0, 0xa0, 0x77));
    }
}
