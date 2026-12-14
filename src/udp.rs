use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

use crate::model::TelemetryPayload;

pub const DEFAULT_UDP_PORT: u16 = 9876;

const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
const IF_TYPE_IEEE80211: u32 = 71;
const TARGET_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

const VIRTUAL_KEYWORDS: &[&str] = &[
    "virtual",
    "vmware",
    "vbox",
    "virtualbox",
    "hyper-v",
    "wsl",
    "tailscale",
    "wireguard",
    "wintun",
    "tap-",
    "npcap",
    "loopback",
    "bluetooth",
];

/// Broadcasts `TelemetryPayload` JSON packets over UDP to physical LAN subnets.
pub struct UdpBroadcaster {
    socket: UdpSocket,
    port: u16,
    enabled: bool,
    targets: Vec<SocketAddrV4>,
    last_refresh: Instant,
}

impl UdpBroadcaster {
    /// Creates a broadcaster bound to an ephemeral local UDP port targeting `port` on physical LANs.
    pub fn new(port: u16) -> io::Result<Self> {
        let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_broadcast(true)?;
        socket.set_nonblocking(true)?;

        let targets = discover_lan_broadcast_addrs(port);

        Ok(Self {
            socket,
            port,
            enabled: true,
            targets,
            last_refresh: Instant::now(),
        })
    }

    /// Enables or disables UDP broadcasting (used by the UI toggle in Step 2).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Returns whether UDP broadcasting is currently enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Returns the currently discovered broadcast targets.
    pub fn targets(&self) -> &[SocketAddrV4] {
        &self.targets
    }

    /// Overrides broadcast targets (useful for isolated unit/integration tests).
    pub fn set_targets(&mut self, targets: Vec<SocketAddrV4>) {
        self.targets = targets;
        self.last_refresh = Instant::now();
    }

    /// Serializes `payload` as compact JSON and sends it to all active physical LAN broadcast targets.
    pub fn broadcast(&mut self, payload: &TelemetryPayload) -> io::Result<usize> {
        if !self.enabled {
            return Ok(0);
        }

        if self.last_refresh.elapsed() >= TARGET_REFRESH_INTERVAL {
            self.targets = discover_lan_broadcast_addrs(self.port);
            self.last_refresh = Instant::now();
        }

        let bytes = serde_json::to_vec(payload)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

        let mut sent_count = 0usize;
        for &target in &self.targets {
            match self.socket.send_to(&bytes, target) {
                Ok(_) => sent_count += 1,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => {}
            }
        }

        Ok(sent_count)
    }
}

/// Discovers directed IPv4 broadcast addresses for physical Ethernet/Wi-Fi adapters that are up.
pub fn discover_lan_broadcast_addrs(port: u16) -> Vec<SocketAddrV4> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len: u32 = 16 * 1024;
    let mut buffer = vec![0u8; buf_len as usize];

    for _ in 0..3 {
        let ptr = buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        let ret = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(ptr), &mut buf_len) };
        if ret == ERROR_SUCCESS.0 {
            let mut addrs = Vec::new();
            let mut cur = ptr as *const IP_ADAPTER_ADDRESSES_LH;
            while !cur.is_null() {
                let adapter = unsafe { &*cur };
                if is_physical_up_lan_adapter(adapter) {
                    let mut unicast_ptr = adapter.FirstUnicastAddress;
                    while !unicast_ptr.is_null() {
                        let unicast = unsafe { &*unicast_ptr };
                        if let Some(bcast) =
                            ipv4_broadcast_from_unicast(unicast.Address.lpSockaddr, unicast.OnLinkPrefixLength)
                        {
                            addrs.push(SocketAddrV4::new(bcast, port));
                        }
                        unicast_ptr = unicast.Next;
                    }
                }
                cur = adapter.Next;
            }
            addrs.sort();
            addrs.dedup();
            if !addrs.is_empty() {
                return addrs;
            }
            break;
        } else if ret == ERROR_BUFFER_OVERFLOW.0 {
            buffer.resize(buf_len as usize, 0);
        } else {
            break;
        }
    }

    vec![SocketAddrV4::new(Ipv4Addr::BROADCAST, port)]
}

fn is_physical_up_lan_adapter(adapter: &IP_ADAPTER_ADDRESSES_LH) -> bool {
    if adapter.OperStatus != IfOperStatusUp {
        return false;
    }
    if adapter.IfType != IF_TYPE_ETHERNET_CSMACD && adapter.IfType != IF_TYPE_IEEE80211 {
        return false;
    }

    let desc = pwstr_to_string(adapter.Description).to_ascii_lowercase();
    let friendly = pwstr_to_string(adapter.FriendlyName).to_ascii_lowercase();

    !VIRTUAL_KEYWORDS
        .iter()
        .any(|kw| desc.contains(kw) || friendly.contains(kw))
}

fn pwstr_to_string(pwstr: windows::core::PWSTR) -> String {
    if pwstr.is_null() {
        return String::new();
    }
    unsafe { pwstr.to_string().unwrap_or_default() }
}

fn ipv4_broadcast_from_unicast(
    sockaddr: *const windows::Win32::Networking::WinSock::SOCKADDR,
    prefix_len: u8,
) -> Option<Ipv4Addr> {
    if sockaddr.is_null() || prefix_len == 0 || prefix_len > 30 {
        return None;
    }

    let family = unsafe { (*sockaddr).sa_family };
    if family != AF_INET {
        return None;
    }

    let sin = unsafe { &*(sockaddr as *const SOCKADDR_IN) };
    let octets = unsafe { sin.sin_addr.S_un.S_un_b };
    let ip = Ipv4Addr::new(octets.s_b1, octets.s_b2, octets.s_b3, octets.s_b4);

    if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
        return None;
    }

    Some(compute_subnet_broadcast(ip, prefix_len))
}

/// Computes directed subnet broadcast address from an IPv4 address and CIDR prefix length.
pub fn compute_subnet_broadcast(ip: Ipv4Addr, prefix_len: u8) -> Ipv4Addr {
    if prefix_len == 0 {
        return Ipv4Addr::BROADCAST;
    }
    if prefix_len >= 32 {
        return ip;
    }
    let mask = !0u32 << (32 - prefix_len as u32);
    Ipv4Addr::from(u32::from(ip) | !mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DiskTelemetry;

    #[test]
    fn subnet_broadcast_calculation() {
        assert_eq!(
            compute_subnet_broadcast(Ipv4Addr::new(192, 168, 2, 17), 24),
            Ipv4Addr::new(192, 168, 2, 255)
        );
        assert_eq!(
            compute_subnet_broadcast(Ipv4Addr::new(10, 0, 5, 42), 16),
            Ipv4Addr::new(10, 0, 255, 255)
        );
    }

    #[test]
    fn udp_broadcast_sends_and_receives_valid_json() {
        let listener = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
            .expect("bind test UDP listener");
        listener
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set read timeout");
        let port = listener.local_addr().expect("listener local addr").port();

        let mut broadcaster = UdpBroadcaster::new(port).expect("create UdpBroadcaster");
        broadcaster.set_targets(vec![SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)]);

        let sample = TelemetryPayload {
            cpu_load: 15,
            cpu_clock_ghz: 3.85,
            gpu_load: 0,
            gpu_temp: 0,
            gpu_power_w: 0,
            gpu_clock_mhz: 0,
            vram_used_gb: 0.0,
            vram_total_gb: 0.0,
            ram_used_gb: 8.5,
            ram_total_gb: 16.0,
            net_down_mbps: 12.3,
            net_up_mbps: 2.1,
            disks: vec![DiskTelemetry {
                index: 0,
                letters: "C:, D:".to_string(),
                bus: "SATA".to_string(),
                used_gb: 120,
                total_gb: 222,
                free_gb: 102,
                used_pct: 54,
                read_mbs: 10.5,
                write_mbs: 4.2,
                health_pct: 96,
                health_status: "Good".to_string(),
            }],
        };

        let sent = broadcaster.broadcast(&sample).expect("broadcast payload");
        assert_eq!(sent, 1);

        let mut buf = [0u8; 8192];
        let (len, _) = listener.recv_from(&mut buf).expect("receive UDP packet");
        let decoded: TelemetryPayload =
            serde_json::from_slice(&buf[..len]).expect("deserialize received JSON");
        assert_eq!(decoded, sample);
    }

    #[test]
    fn disabled_broadcaster_sends_nothing() {
        let mut broadcaster = UdpBroadcaster::new(DEFAULT_UDP_PORT).expect("create UdpBroadcaster");
        broadcaster.set_enabled(false);
        let sample = TelemetryPayload {
            cpu_load: 0,
            cpu_clock_ghz: 0.0,
            gpu_load: 0,
            gpu_temp: 0,
            gpu_power_w: 0,
            gpu_clock_mhz: 0,
            vram_used_gb: 0.0,
            vram_total_gb: 0.0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            net_down_mbps: 0.0,
            net_up_mbps: 0.0,
            disks: Vec::new(),
        };
        assert_eq!(broadcaster.broadcast(&sample).expect("disabled send"), 0);
    }
}

