//! Network utilities: real physical LAN IP enumeration (filtering out virtual/VPN/TUN/container
//! adapters), mDNS advertisement, and QR URI builder.

use std::net::{IpAddr, Ipv4Addr};

use mdns_sd::{ServiceDaemon, ServiceInfo};
use serde::Serialize;

pub const SERVICE_TYPE: &str = "_palm._tcp.local.";

#[derive(Debug, Clone, Serialize)]
pub struct LanInterface {
    pub name: String,
    pub ip: String,
    /// "lan" (physical Wi-Fi / Ethernet), "vpn", or "other"
    pub kind: &'static str,
}

fn is_rfc1918(octets: [u8; 4]) -> bool {
    (octets[0] == 192 && octets[1] == 168)
        || octets[0] == 10
        || (octets[0] == 172 && (16..=31).contains(&octets[1]))
}

/// Returns true for non-LAN / virtual / proxy / tunnel IPv4 ranges.
fn is_virtual_ip(v4: Ipv4Addr) -> bool {
    if v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || v4.is_multicast() {
        return true;
    }
    let o = v4.octets();
    // 100.64.0.0/10 — CGNAT / Tailscale / Headscale / overlay VPNs
    if o[0] == 100 && (64..=127).contains(&o[1]) {
        return true;
    }
    // 198.18.0.0/15 — RFC 2544 benchmark range widely used by Clash / Mihomo / sing-box / v2rayN Fake-IP TUN
    if o[0] == 198 && (18..=19).contains(&o[1]) {
        return true;
    }
    false
}

/// Returns true if the MAC address is missing, zeroed, or matches a known hypervisor / virtual NIC OUI.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_virtual_mac(mac: &[u8]) -> bool {
    if mac.len() < 6 || mac.iter().all(|&b| b == 0) {
        return true;
    }
    let oui = [mac[0], mac[1], mac[2]];
    matches!(
        oui,
        [0x00, 0x15, 0x5D] // Hyper-V / WSL
            | [0x00, 0x50, 0x56] // VMware
            | [0x00, 0x0C, 0x29] // VMware
            | [0x00, 0x05, 0x69] // VMware
            | [0x08, 0x00, 0x27] // VirtualBox
            | [0x0A, 0x00, 0x27] // VirtualBox Host-Only
            | [0x00, 0x1C, 0x42] // Parallels
            | [0x52, 0x54, 0x00] // QEMU / KVM
            | [0x00, 0x16, 0x3E] // Xen
            | [0x00, 0xFF, _] // TAP-Windows / OpenVPN virtual MAC range
    )
}

/// Returns true if an adapter name or hardware description belongs to a virtual, VPN, TUN/TAP,
/// hypervisor, container, proxy, or Bluetooth PAN interface.
fn is_virtual_name(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();

    // Unmistakable substring indicators (work for both interface aliases and driver descriptions).
    const SUBSTRINGS: &[&str] = &[
        "vethernet",
        "hyper-v",
        "wsl",
        "vmware",
        "vmnet",
        "virtualbox",
        "vbox",
        "virtual",
        "parallels",
        "qemu",
        "docker",
        "podman",
        "tailscale",
        "zerotier",
        "wireguard",
        "wintun",
        "openvpn",
        "tap-windows",
        "clash",
        "mihomo",
        "sing-box",
        "singbox",
        "v2ray",
        "xray",
        "nekobox",
        "nekoray",
        "tun2socks",
        "sstap",
        "hev-socks5",
        "shadowsocks",
        "tunnel",
        "loopback",
        "npcap",
        "hamachi",
        "radmin",
        "sangfor",
        "easyconnect",
        "anyconnect",
        "fortinet",
        "globalprotect",
        "pulse secure",
        "bluetooth",
        "wi-fi direct",
        "km-test",
        "teredo",
        "isatap",
        "6to4",
        "pseudo",
        "vgate",
        "flannel",
        "calico",
        "cilium",
        "kube-",
        "container",
        "sandbox",
        "softether",
        "nebula",
        "easytier",
        "headscale",
        "netbird",
        "cloudflare",
        "warp",
        "mullvad",
        "protonvpn",
        "nordlynx",
        "surge",
        "loon",
        "shadowrocket",
        "verge",
        "flclash",
        "hiddify",
    ];
    if SUBSTRINGS.iter().any(|s| lower.contains(s)) {
        return true;
    }

    // Token-level checks for short virtual interface names (avoid false positives inside real vendor names).
    for tok in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
        if tok.is_empty() {
            continue;
        }
        if matches!(
            tok,
            "lo" | "tun"
                | "tap"
                | "wg"
                | "vpn"
                | "ppp"
                | "meta"
                | "bridge"
                | "veth"
                | "virbr"
                | "cni"
                | "br"
                | "zt"
                | "utun"
                | "awdl"
                | "llw"
                | "feth"
                | "anpi"
                | "gif"
                | "stf"
                | "podman"
                | "kvm"
        ) {
            return true;
        }
        // Prefix + digits (e.g. utun0, tun0, tap0, wg0, zt0, lo0, veth12, virbr0, feth0, anpi0, bridge0)
        for pfx in [
            "utun", "tun", "tap", "wg", "zt", "lo", "awdl", "llw", "feth", "anpi", "bridge",
            "veth", "virbr", "cni", "gif", "stf", "vmnet", "vboxnet", "vgate",
        ] {
            if let Some(rest) = tok.strip_prefix(pfx)
                && !rest.is_empty()
                && rest.bytes().all(|b| b.is_ascii_digit())
            {
                return true;
            }
        }
    }

    // Linux Docker bridge naming (`br-<12 hex chars>`)
    if let Some(rest) = lower.strip_prefix("br-")
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return true;
    }

    false
}

/// Enumerate reachable physical LAN IPv4 addresses sorted with primary Wi-Fi / Ethernet first.
/// Virtual adapters (Wintun/WireGuard/Clash/v2rayN/Tailscale/ZeroTier/VMware/Hyper-V/WSL/Docker/
/// VirtualBox/Bluetooth PAN/etc.) are filtered out.
pub fn enumerate_lan_ips() -> Vec<LanInterface> {
    #[cfg(target_os = "windows")]
    {
        if let Some(win_ips) = enumerate_lan_ips_windows() {
            return win_ips;
        }
    }
    enumerate_lan_ips_generic()
}

#[cfg(target_os = "windows")]
unsafe fn pwstr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
}

#[cfg(target_os = "windows")]
fn enumerate_lan_ips_windows() -> Option<Vec<LanInterface>> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211,
        IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER
        | GAA_FLAG_INCLUDE_GATEWAYS;

    let mut buf_len: u32 = 32 * 1024;
    let mut buf: Vec<u8> = vec![0u8; buf_len as usize];
    for _ in 0..3 {
        let rc = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut buf_len,
            )
        };
        if rc == ERROR_SUCCESS {
            break;
        }
        if rc == ERROR_BUFFER_OVERFLOW {
            buf.resize(buf_len as usize, 0);
            continue;
        }
        return None;
    }

    let mut scored: Vec<(u8, LanInterface)> = Vec::new();
    // Secondary fallback used ONLY when strict physical filtering finds zero NICs (e.g. Windows
    // running inside a Parallels / VMware / Hyper-V VM whose only NIC is a hypervisor adapter).
    let mut vm_fallback: Vec<(u8, LanInterface)> = Vec::new();
    let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !cur.is_null() {
        let adapter = unsafe { &*cur };
        cur = adapter.Next;

        // 1. Must be up and an Ethernet (6) or Wi-Fi (71) interface.
        //    This excludes Wintun/WireGuard/Clash/Tailscale (IF_TYPE_PROP_VIRTUAL=53),
        //    IP tunnels (131), PPP (23), loopback (24), and software virtual adapters.
        if adapter.OperStatus != IfOperStatusUp {
            continue;
        }
        if adapter.IfType != IF_TYPE_ETHERNET_CSMACD && adapter.IfType != IF_TYPE_IEEE80211 {
            continue;
        }

        let mac_len = (adapter.PhysicalAddressLength as usize).min(adapter.PhysicalAddress.len());
        let mac = &adapter.PhysicalAddress[..mac_len];
        let friendly = unsafe { pwstr_to_string(adapter.FriendlyName) };
        let desc = unsafe { pwstr_to_string(adapter.Description) };
        let is_virt = is_virtual_mac(mac) || is_virtual_name(&friendly) || is_virtual_name(&desc);

        let has_gateway = !adapter.FirstGatewayAddress.is_null();
        let is_wifi = adapter.IfType == IF_TYPE_IEEE80211;
        // A VM's primary bridged/NAT NIC always has a gateway and is NOT a proxy/VPN/WSL host-only switch.
        let allow_vm_fallback = is_virt
            && has_gateway
            && !is_vpn_or_proxy_name(&friendly)
            && !is_vpn_or_proxy_name(&desc);

        let mut ua = adapter.FirstUnicastAddress;
        while !ua.is_null() {
            let unicast = unsafe { &*ua };
            ua = unicast.Next;
            let sa = unicast.Address.lpSockaddr;
            if sa.is_null() {
                continue;
            }
            if unsafe { (*sa).sa_family } != AF_INET {
                continue;
            }
            let sin = unsafe { &*(sa as *const SOCKADDR_IN) };
            let raw_u32 = unsafe { sin.sin_addr.S_un.S_addr };
            let octets = raw_u32.to_ne_bytes();
            let v4 = Ipv4Addr::from(octets);
            if is_virtual_ip(v4) {
                continue;
            }

            let priority = match (is_rfc1918(octets), has_gateway, is_wifi) {
                (true, true, true) => 0,
                (true, true, false) => 1,
                (true, false, _) => 2,
                (false, true, true) => 3,
                (false, true, false) => 4,
                (false, false, _) => 5,
            };

            let display_name = if friendly.trim().is_empty() {
                desc.clone()
            } else {
                friendly.clone()
            };
            let entry = (
                priority,
                LanInterface {
                    name: display_name,
                    ip: v4.to_string(),
                    kind: "lan",
                },
            );
            if !is_virt {
                scored.push(entry);
            } else if allow_vm_fallback {
                vm_fallback.push(entry);
            }
        }
    }

    let mut chosen = if scored.is_empty() {
        vm_fallback
    } else {
        scored
    };
    chosen.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let mut out = Vec::new();
    for (_, item) in chosen {
        if !out.iter().any(|x: &LanInterface| x.ip == item.ip) {
            out.push(item);
        }
    }
    Some(out)
}

#[cfg(target_os = "windows")]
fn is_vpn_or_proxy_name(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    const BLOCKED: &[&str] = &[
        "tailscale",
        "zerotier",
        "wireguard",
        "wintun",
        "openvpn",
        "tap-windows",
        "clash",
        "mihomo",
        "sing-box",
        "singbox",
        "v2ray",
        "xray",
        "nekobox",
        "nekoray",
        "tun2socks",
        "sstap",
        "hev-socks5",
        "shadowsocks",
        "tunnel",
        "loopback",
        "npcap",
        "hamachi",
        "radmin",
        "sangfor",
        "easyconnect",
        "anyconnect",
        "fortinet",
        "globalprotect",
        "pulse secure",
        "bluetooth",
        "wi-fi direct",
        "wsl",
        "docker",
        "vgate",
        "warp",
        "mullvad",
        "protonvpn",
        "nordlynx",
        "flclash",
        "hiddify",
        "vpn",
    ];
    BLOCKED.iter().any(|s| lower.contains(s))
}

fn enumerate_lan_ips_generic() -> Vec<LanInterface> {
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return vec![];
    };
    let mut scored: Vec<(u8, LanInterface)> = Vec::new();
    for iface in ifaces {
        if iface.is_loopback() {
            continue;
        }
        let IpAddr::V4(v4) = iface.ip() else {
            continue;
        };
        if is_virtual_ip(v4) {
            continue;
        }
        let name = iface.name;
        if is_virtual_name(&name) {
            continue;
        }
        let octets = v4.octets();
        let lower = name.to_ascii_lowercase();
        let (priority, kind) = if is_rfc1918(octets) {
            let bonus = if name == "en0" {
                0
            } else if lower.starts_with("en")
                || lower.starts_with("wl")
                || lower.starts_with("eth")
                || lower.contains("wi-fi")
                || lower.contains("wlan")
                || lower.contains("ethernet")
            {
                1
            } else if octets[0] == 192 && octets[1] == 168 {
                2
            } else {
                3
            };
            (bonus, "lan")
        } else {
            (5, "lan")
        };

        scored.push((
            priority,
            LanInterface {
                name,
                ip: v4.to_string(),
                kind,
            },
        ));
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let mut out = Vec::new();
    for (_, item) in scored {
        if !out.iter().any(|x: &LanInterface| x.ip == item.ip) {
            out.push(item);
        }
    }
    out
}

pub fn primary_lan_ip() -> String {
    enumerate_lan_ips()
        .into_iter()
        .next()
        .map(|x| x.ip)
        .unwrap_or_else(|| "127.0.0.1".into())
}

/// Build the deep-link pairing URI embedded inside App QR codes.
pub fn pair_uri(ip: &str, port: u16, token: &str, server_id: &str, server_name: &str) -> String {
    let encoded_name = url_encode(server_name);
    format!("palm://pair?h={ip}&p={port}&t={token}&id={server_id}&n={encoded_name}")
}

/// Build the zero-install Web PWA v2 pairing URL (token lives strictly in the URL fragment `#t=...`
/// so browsers never send it in HTTP requests or referrer headers).
pub fn web_pair_url(ip: &str, port: u16, token: &str) -> String {
    format!("http://{ip}:{port}/#t={token}")
}

pub fn render_qr_svg(content: &str) -> String {
    match qrcode::QrCode::new(content.as_bytes()) {
        Ok(code) => code
            .render::<qrcode::render::svg::Color>()
            .dark_color(qrcode::render::svg::Color("#0B0C0E"))
            .light_color(qrcode::render::svg::Color("#FFFFFF"))
            .quiet_zone(true)
            .build(),
        Err(_) => "<svg xmlns='http://www.w3.org/2000/svg'/>".to_string(),
    }
}

pub fn print_terminal_qr(content: &str) {
    if let Ok(code) = qrcode::QrCode::new(content.as_bytes()) {
        let img = code
            .render::<qrcode::render::unicode::Dense1x2>()
            .dark_color(qrcode::render::unicode::Dense1x2::Dark)
            .light_color(qrcode::render::unicode::Dense1x2::Light)
            .quiet_zone(true)
            .build();
        println!("{img}");
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub struct MdnsHandle {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsHandle {
    pub fn start(server_id: &str, server_name: &str, port: u16, os: &str) -> anyhow::Result<Self> {
        let daemon = ServiceDaemon::new()?;
        let fullname = register_service(&daemon, server_id, server_name, port, os)?;
        Ok(Self { daemon, fullname })
    }

    pub fn update(
        &mut self,
        server_id: &str,
        server_name: &str,
        port: u16,
        os: &str,
    ) -> anyhow::Result<()> {
        let _ = self.daemon.unregister(&self.fullname);
        self.fullname = register_service(&self.daemon, server_id, server_name, port, os)?;
        Ok(())
    }
}

impl Drop for MdnsHandle {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

fn register_service(
    daemon: &ServiceDaemon,
    server_id: &str,
    server_name: &str,
    port: u16,
    os: &str,
) -> anyhow::Result<String> {
    let short_id = &server_id[..server_id.len().min(6)];
    let clean_instance: String = server_name
        .chars()
        .filter(|c| !c.is_control() && *c != '.')
        .take(40)
        .collect();
    let instance = if clean_instance.trim().is_empty() {
        format!("Palm-{short_id}")
    } else {
        format!("{clean_instance} ({short_id})")
    };
    let host = format!("palm-{short_id}.local.");
    let props = [
        ("id".to_string(), server_id.to_string()),
        ("name".to_string(), server_name.to_string()),
        ("os".to_string(), os.to_string()),
        (
            "proto".to_string(),
            palm_protocol::PROTOCOL_VERSION.to_string(),
        ),
        ("ver".to_string(), env!("CARGO_PKG_VERSION").to_string()),
    ];

    // Advertise ONLY filtered physical LAN IPs so mobile discovery never dials virtual TUN/VPN IPs.
    let lan_ips: Vec<String> = enumerate_lan_ips().into_iter().map(|x| x.ip).collect();
    let info = if lan_ips.is_empty() {
        ServiceInfo::new(
            SERVICE_TYPE,
            &instance,
            &host,
            "",
            port,
            Some(props.into_iter().collect()),
        )?
        .enable_addr_auto()
    } else {
        let ip_refs: Vec<&str> = lan_ips.iter().map(String::as_str).collect();
        ServiceInfo::new(
            SERVICE_TYPE,
            &instance,
            &host,
            ip_refs.as_slice(),
            port,
            Some(props.into_iter().collect()),
        )?
    };

    let fullname = info.get_fullname().to_string();
    daemon.register(info)?;
    tracing::info!(%fullname, port, ips = ?lan_ips, "mDNS advertised");
    Ok(fullname)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_uri_encodes_spaces_and_unicode() {
        let u = pair_uri("192.168.1.9", 8787, "deadbeef", "srv123", "Huah's MacBook");
        assert!(u.starts_with("palm://pair?h=192.168.1.9&p=8787&t=deadbeef&id=srv123&n="));
        assert!(u.contains("Huah%27s%20MacBook"));
    }

    #[test]
    fn virtual_adapter_filters_block_vpn_tun_vm_and_keep_physical() {
        for bad in [
            "vgate0",
            "Rust Wintun Tunnel Tunnel",
            "vEthernet (WSL (Hyper-V firewall))",
            "VMware Virtual Ethernet Adapter for VMnet8",
            "VirtualBox Host-Only Ethernet Adapter",
            "Tailscale",
            "ZeroTier One [a84ac5c10a]",
            "Mihomo",
            "Clash",
            "Meta",
            "sing-box tun",
            "TAP-Windows Adapter V9",
            "Bluetooth Device (Personal Area Network)",
            "Microsoft Wi-Fi Direct Virtual Adapter",
            "utun3",
            "wg0",
            "tun0",
            "docker0",
            "br-9c12ab34ef01",
            "Npcap Loopback Adapter",
            "NekoRay TUN",
            "tun2socks",
            "SSTap 1",
        ] {
            assert!(is_virtual_name(bad), "should filter virtual adapter: {bad}");
        }

        for good in [
            "WLAN",
            "Wi-Fi",
            "Ethernet",
            "以太网",
            "en0",
            "eth0",
            "wlan0",
            "wlp2s0",
            "enp3s0",
            "Intel(R) Wi-Fi 6 AX200 160MHz",
            "Realtek PCIe GbE Family Controller",
            "Apple USB Ethernet Adapter",
        ] {
            assert!(!is_virtual_name(good), "should keep physical adapter: {good}");
        }

        assert!(is_virtual_ip(Ipv4Addr::new(100, 64, 1, 2)));
        assert!(is_virtual_ip(Ipv4Addr::new(198, 18, 0, 1)));
        assert!(is_virtual_ip(Ipv4Addr::new(169, 254, 10, 1)));
        assert!(!is_virtual_ip(Ipv4Addr::new(192, 168, 1, 10)));
        assert!(!is_virtual_ip(Ipv4Addr::new(99, 11, 231, 189)));

        assert!(is_virtual_mac(&[]));
        assert!(is_virtual_mac(&[0, 0, 0, 0, 0, 0]));
        assert!(is_virtual_mac(&[0x00, 0x15, 0x5D, 0x01, 0x02, 0x03]));
        assert!(is_virtual_mac(&[0x00, 0x50, 0x56, 0xAA, 0xBB, 0xCC]));
        assert!(is_virtual_mac(&[0x08, 0x00, 0x27, 0x11, 0x22, 0x33]));
        assert!(!is_virtual_mac(&[0x08, 0x5B, 0xD6, 0xC8, 0x22, 0x4C]));
    }
}
