//! USB identifiers.

/// Sony's USB vendor ID.
pub const SONY_VID: u16 = 0x054c;

/// INZONE Mouse-A on a USB-C cable.
pub const PID_WIRED: u16 = 0x0fae;

/// The INZONE Mouse-A 2.4 GHz dongle (model YY2994).
pub const PID_DONGLE: u16 = 0x0faf;

/// How the mouse reaches the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Wired,
    Dongle,
}

/// Returns the link for a USB ID pair, or `None` if it is not a Mouse-A.
pub fn link_for(vid: u16, pid: u16) -> Option<Link> {
    match (vid, pid) {
        (SONY_VID, PID_WIRED) => Some(Link::Wired),
        (SONY_VID, PID_DONGLE) => Some(Link::Dongle),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_for_known_and_unknown_ids() {
        assert_eq!(link_for(SONY_VID, PID_WIRED), Some(Link::Wired));
        assert_eq!(link_for(SONY_VID, PID_DONGLE), Some(Link::Dongle));
        assert_eq!(link_for(SONY_VID, 0x0fb0), None);
        assert_eq!(link_for(0x046d, PID_WIRED), None);
    }
}
