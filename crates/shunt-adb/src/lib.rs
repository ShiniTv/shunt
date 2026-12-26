#![forbid(unsafe_code)]

//! Android Wireless Debugging mDNS service constants, QR pairing payload, and ADB client.

pub mod client;

pub use client::{
    AdbClient, AdbDevice, DeviceTransport, MdnsService, extract_ip, load_last_ip, save_last_ip,
};

/// mDNS service type advertised while Android's Wireless Debugging pairing dialog is open.
pub const MDNS_ADB_TLS_PAIRING: &str = "_adb-tls-pairing._tcp.local.";

/// mDNS service type advertised while Android Wireless Debugging is enabled.
pub const MDNS_ADB_TLS_CONNECT: &str = "_adb-tls-connect._tcp.local.";

/// Payload rendered as a QR code for Android 11+ Wireless Debugging pairing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrPairingPayload {
    pub service_name: String,
    pub password: String,
}

impl QrPairingPayload {
    pub fn new(service_name: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            service_name: service_name.into(),
            password: password.into(),
        }
    }

    /// Formats using Android's standard `WIFI:T:ADB;S:<service>;P:<password>;;` URI.
    pub fn to_qr_string(&self) -> String {
        format!("WIFI:T:ADB;S:{};P:{};;", self.service_name, self.password)
    }
}

/// Trust boundary of the active Windows network profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkTrust {
    Private,
    Public,
    Unknown,
}

impl NetworkTrust {
    /// Auto-connecting over Wi-Fi is only permitted on private networks.
    pub fn allows_wireless_auto_connect(self) -> bool {
        matches!(self, Self::Private)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_payload_matches_android_wireless_debugging_format() {
        let payload = QrPairingPayload::new("veloz-9f2a", "secret42");
        assert_eq!(payload.to_qr_string(), "WIFI:T:ADB;S:veloz-9f2a;P:secret42;;");
    }

    #[test]
    fn public_network_blocks_auto_connect() {
        assert!(NetworkTrust::Private.allows_wireless_auto_connect());
        assert!(!NetworkTrust::Public.allows_wireless_auto_connect());
        assert!(!NetworkTrust::Unknown.allows_wireless_auto_connect());
    }
}
