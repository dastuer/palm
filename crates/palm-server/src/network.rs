//! Network utilities: real LAN IP enumeration (no external internet probe), mDNS advertisement, and QR URI builder.

use std::net::IpAddr;

use mdns_sd::{ServiceDaemon, ServiceInfo};
use serde::Serialize;

pub const SERVICE_TYPE: &str = "_palm._tcp.local.";

#[derive(Debug, Clone, Serialize)]
pub struct LanInterface {
    pub name: String,
    pub ip: String,
    /// "lan" (Wi-Fi / Ethernet RFC1918), "vpn" (Tailscale/CGNAT/utun), or "other"
    pub kind: &'static str,
}

/// Enumerate reachable IPv4 addresses sorted with primary LAN (en0/Wi-Fi/Ethernet RFC1918) first.
pub fn enumerate_lan_ips() -> Vec<LanInterface> {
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
        if v4.is_link_local() || v4.is_unspecified() {
            continue;
        }
        let octets = v4.octets();
        let name = iface.name;
        let lower = name.to_ascii_lowercase();
        let is_virtual = lower.starts_with("utun")
            || lower.starts_with("awdl")
            || lower.starts_with("llw")
            || lower.starts_with("bridge")
            || lower.starts_with("docker")
            || lower.starts_with("veth")
            || lower.starts_with("br-")
            || lower.starts_with("virbr")
            || lower.starts_with("lo")
            || lower.contains("vethernet")
            || lower.contains("hyper-v")
            || lower.contains("wsl")
            || lower.contains("vmware")
            || lower.contains("virtualbox")
            || lower.contains("vbox")
            || lower.contains("tailscale")
            || lower.contains("zerotier")
            || lower.contains("loopback");
        let is_cgnat = octets[0] == 100 && (64..=127).contains(&octets[1]); // Tailscale
        let is_rfc1918 = octets[0] == 192 && octets[1] == 168
            || octets[0] == 10
            || (octets[0] == 172 && (16..=31).contains(&octets[1]));

        let (priority, kind) = if !is_virtual && is_rfc1918 {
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
        } else if is_cgnat || lower.starts_with("utun") {
            (10, "vpn")
        } else if !is_virtual {
            (5, "other")
        } else {
            continue;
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
    let info = ServiceInfo::new(
        SERVICE_TYPE,
        &instance,
        &host,
        "",
        port,
        Some(props.into_iter().collect()),
    )?
    .enable_addr_auto();
    let fullname = info.get_fullname().to_string();
    daemon.register(info)?;
    tracing::info!(%fullname, port, "mDNS advertised");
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
}
