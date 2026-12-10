//! Remote access: who a client really is behind a reverse proxy (`trusted_proxies`), what counts
//! as the local network, the cap on remote bitrate, login rate limiting, and the reachability
//! self-test. See "Remote access" in `docs/api.md`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tachyon_playback::{ClientProfile, PlayRequest};

// ---- addresses ----------------------------------------------------------------------------

/// An address range such as `10.0.0.0/8` or `::1/128`. A bare address is a single host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    addr: IpAddr,
    prefix: u8,
}

impl Cidr {
    pub fn contains(&self, ip: &IpAddr) -> bool {
        let ip = ip.to_canonical();
        match (self.addr, ip) {
            (IpAddr::V4(n), IpAddr::V4(i)) => {
                mask_eq(u32::from(n) as u128, u32::from(i) as u128, self.prefix, 32)
            }
            (IpAddr::V6(n), IpAddr::V6(i)) => {
                mask_eq(u128::from(n), u128::from(i), self.prefix, 128)
            }
            _ => false,
        }
    }
}

fn mask_eq(a: u128, b: u128, prefix: u8, bits: u8) -> bool {
    if prefix == 0 {
        return true;
    }
    let shift = u32::from(bits - prefix);
    (a >> shift) == (b >> shift)
}

impl FromStr for Cidr {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim();
        let (host, prefix) = match s.split_once('/') {
            Some((h, p)) => (h, Some(p)),
            None => (s, None),
        };
        let addr: IpAddr = host
            .parse()
            .map_err(|_| format!("{s:?} is not an IP address or range"))?;
        let addr = addr.to_canonical();
        let max = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(p) => p
                .parse::<u8>()
                .ok()
                .filter(|p| *p <= max)
                .ok_or_else(|| format!("{s:?}: the prefix length must be 0 to {max}"))?,
            None => max,
        };
        Ok(Self { addr, prefix })
    }
}

impl std::fmt::Display for Cidr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.addr, self.prefix)
    }
}

/// The local network: loopback, RFC 1918 private ranges, link-local and IPv6 unique-local.
pub fn is_lan(ip: &IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// The settings that decide how remote clients are treated.
#[derive(Debug, Clone)]
pub struct RemoteConfig {
    /// Where people reach this server from outside (config `public_url`).
    pub public_url: Option<String>,
    /// Proxies whose `X-Forwarded-For` is believed. Default: this machine only.
    pub trusted_proxies: Vec<Cidr>,
    /// Bitrate cap (kbps) for clients outside the local network; 0 = no cap.
    pub remote_max_bitrate_kbps: u32,
    /// Look for new releases on GitHub (config `update_check`).
    pub update_check: bool,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            public_url: None,
            trusted_proxies: loopback_only(),
            remote_max_bitrate_kbps: 0,
            update_check: true,
        }
    }
}

pub fn loopback_only() -> Vec<Cidr> {
    vec![
        Cidr {
            addr: IpAddr::V4(Ipv4Addr::LOCALHOST),
            prefix: 8,
        },
        Cidr {
            addr: IpAddr::V6(Ipv6Addr::LOCALHOST),
            prefix: 128,
        },
    ]
}

/// Parses config `trusted_proxies`. `None` (not set) means loopback only; an empty list trusts no one.
pub fn parse_proxies(list: Option<&[String]>) -> Result<Vec<Cidr>, String> {
    match list {
        None => Ok(loopback_only()),
        Some(l) => l.iter().map(|s| s.parse()).collect(),
    }
}

/// The address a request really came from. `X-Forwarded-For` (then `X-Real-IP`) is only read when
/// the connection itself comes from a trusted proxy; then the chain is walked from the right,
/// skipping trusted proxies, so a client cannot make up its own address by sending the header.
/// No known peer (in-process calls and tests) counts as this machine.
pub fn client_ip(
    peer: Option<IpAddr>,
    forwarded_for: Option<&str>,
    real_ip: Option<&str>,
    trusted: &[Cidr],
) -> Option<IpAddr> {
    let peer = peer
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
        .to_canonical();
    if !trusted.iter().any(|c| c.contains(&peer)) {
        return Some(peer);
    }
    if let Some(chain) = forwarded_for.map(str::trim).filter(|s| !s.is_empty()) {
        let mut last = None;
        for hop in chain.rsplit(',') {
            let Ok(ip) = hop.trim().parse::<IpAddr>() else {
                return Some(peer);
            };
            let ip = ip.to_canonical();
            if !trusted.iter().any(|c| c.contains(&ip)) {
                return Some(ip);
            }
            last = Some(ip);
        }
        return last.or(Some(peer));
    }
    if let Some(ip) = real_ip.and_then(|v| v.trim().parse::<IpAddr>().ok()) {
        return Some(ip.to_canonical());
    }
    Some(peer)
}

// ---- remote bitrate cap -------------------------------------------------------------------

/// A play request with the remote bitrate cap applied: the client's own cap (if any) or `cap`,
/// whichever is lower. A client that sent no request is given an otherwise empty profile, which
/// sends the decision through the same path as any other client (so a file above the cap is
/// transcoded). No cap (`0`) leaves the request alone.
pub fn cap_for_remote(req: Option<PlayRequest>, cap_kbps: u32) -> Option<PlayRequest> {
    if cap_kbps == 0 {
        return req;
    }
    let cap = i64::from(cap_kbps);
    let mut req = req.unwrap_or_default();
    let profile = req.profile.get_or_insert_with(ClientProfile::default);
    profile.max_bitrate_kbps =
        Some(
            profile
                .max_bitrate_kbps
                .map_or(cap, |m| if m > 0 { m.min(cap) } else { cap }),
        );
    Some(req)
}

// ---- login rate limit ---------------------------------------------------------------------

/// Failures allowed before the first lock-out, per address and user name.
const FREE_PER_USER: u32 = 5;
/// Failures allowed from one address across all user names.
const FREE_PER_IP: u32 = 20;
const BASE_LOCK: Duration = Duration::from_secs(5);
const MAX_LOCK: Duration = Duration::from_secs(15 * 60);
/// A quiet entry is forgotten after this long.
const FORGET_AFTER: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, Copy)]
struct Strikes {
    fails: u32,
    locked_until: Option<Instant>,
    last: Instant,
}

/// Throttles sign-in attempts. After a few wrong passwords for one user from one address, that pair
/// is locked out for 5 s, then 10 s, 20 s and so on (up to 15 minutes); an address that fails
/// across many user names is locked out the same way after more failures. A correct password
/// clears the pair. In memory: a restart starts clean.
#[derive(Debug, Default)]
pub struct LoginLimiter {
    inner: Mutex<Buckets>,
}

#[derive(Debug, Default)]
struct Buckets {
    pairs: HashMap<(String, String), Strikes>,
    ips: HashMap<String, Strikes>,
}

fn lock_for(fails: u32, free: u32) -> Option<Duration> {
    let over = fails.checked_sub(free)?;
    Some(
        BASE_LOCK
            .saturating_mul(1u32.checked_shl(over.min(16)).unwrap_or(u32::MAX))
            .min(MAX_LOCK),
    )
}

fn norm_user(u: &str) -> String {
    u.trim().to_lowercase().chars().take(64).collect()
}

impl LoginLimiter {
    /// `Err(seconds to wait)` when this address or pair is locked out.
    pub fn check(&self, ip: &str, user: &str, now: Instant) -> Result<(), u64> {
        let b = self.inner.lock().expect("limiter lock");
        let wait = |s: Option<&Strikes>| {
            s.and_then(|s| s.locked_until)
                .and_then(|u| u.checked_duration_since(now))
        };
        let left = [
            wait(b.pairs.get(&(ip.to_owned(), norm_user(user)))),
            wait(b.ips.get(ip)),
        ]
        .into_iter()
        .flatten()
        .max();
        match left {
            Some(d) => Err(d.as_secs() + u64::from(d.subsec_nanos() > 0)),
            None => Ok(()),
        }
    }

    pub fn failure(&self, ip: &str, user: &str, now: Instant) {
        let mut b = self.inner.lock().expect("limiter lock");
        if b.pairs.len() + b.ips.len() > 4096 {
            b.pairs
                .retain(|_, s| now.duration_since(s.last) < FORGET_AFTER);
            b.ips
                .retain(|_, s| now.duration_since(s.last) < FORGET_AFTER);
        }
        let strike = |s: &mut Strikes, free: u32| {
            if now.duration_since(s.last) > FORGET_AFTER {
                s.fails = 0;
            }
            s.fails += 1;
            s.last = now;
            s.locked_until = lock_for(s.fails, free).map(|d| now + d);
        };
        let fresh = || Strikes {
            fails: 0,
            locked_until: None,
            last: now,
        };
        strike(
            b.pairs
                .entry((ip.to_owned(), norm_user(user)))
                .or_insert_with(fresh),
            FREE_PER_USER,
        );
        strike(
            b.ips.entry(ip.to_owned()).or_insert_with(fresh),
            FREE_PER_IP,
        );
    }

    pub fn success(&self, ip: &str, user: &str) {
        self.inner
            .lock()
            .expect("limiter lock")
            .pairs
            .remove(&(ip.to_owned(), norm_user(user)));
    }
}

// ---- reachability self-test ---------------------------------------------------------------

const NONCE_TTL: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
struct Nonce {
    issued: Instant,
    /// When, for which host and from where a request carrying it arrived.
    seen: Option<(Instant, String, String)>,
}

/// Nonces for the reachability test: the server issues one, the admin's browser fetches
/// `<public_url>/api/v1/health?nonce=...`, and the server notes that the request arrived.
#[derive(Debug, Default)]
pub struct Nonces {
    inner: Mutex<HashMap<String, Nonce>>,
}

impl Nonces {
    pub fn issue(&self, now: Instant) -> String {
        let nonce = hex::encode(rand::random::<[u8; 16]>());
        let mut m = self.inner.lock().expect("nonce lock");
        m.retain(|_, n| now.duration_since(n.issued) < NONCE_TTL);
        if m.len() >= 16 {
            if let Some(oldest) = m
                .iter()
                .min_by_key(|(_, n)| n.issued)
                .map(|(k, _)| k.clone())
            {
                m.remove(&oldest);
            }
        }
        m.insert(
            nonce.clone(),
            Nonce {
                issued: now,
                seen: None,
            },
        );
        nonce
    }

    /// A request carrying `nonce` arrived (`host` is what it asked for, `from` who sent it).
    /// Whether it was issued and is still fresh.
    pub fn seen(&self, nonce: &str, host: &str, from: &str, now: Instant) -> bool {
        let mut m = self.inner.lock().expect("nonce lock");
        match m.get_mut(nonce) {
            Some(n) if now.duration_since(n.issued) < NONCE_TTL => {
                n.seen = Some((now, host.to_owned(), from.to_owned()));
                true
            }
            _ => false,
        }
    }

    /// `(host, from)` of the request that carried this nonce, if one arrived.
    pub fn arrival(&self, nonce: &str, now: Instant) -> Option<(String, String)> {
        let m = self.inner.lock().expect("nonce lock");
        let n = m
            .get(nonce)
            .filter(|n| now.duration_since(n.issued) < NONCE_TTL)?;
        n.seen.as_ref().map(|(_, h, f)| (h.clone(), f.clone()))
    }
}

// ---- guidance -----------------------------------------------------------------------------

/// The primary LAN address of this machine, found without sending anything (a UDP "connect"
/// only picks a route).
pub fn primary_lan_ip() -> Option<IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:9").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// Copy-paste reverse proxy and Tailscale configuration for `host` forwarding to `upstream`.
pub fn snippets(host: &str, upstream: &str) -> Value {
    let caddy = format!(
        "{host} {{\n    reverse_proxy {upstream} {{\n        # Stream bytes as they arrive; never buffer a movie.\n        flush_interval -1\n    }}\n}}\n"
    );
    let nginx = format!(
        "server {{\n    listen 443 ssl http2;\n    server_name {host};\n    # ssl_certificate / ssl_certificate_key: e.g. from certbot\n\n    # Large uploads are not used, but long streams are.\n    client_max_body_size 20m;\n\n    location / {{\n        proxy_pass http://{upstream};\n        proxy_http_version 1.1;\n\n        # Where the client really is (set trusted_proxies in tachyon.toml to this machine).\n        proxy_set_header Host $host;\n        proxy_set_header X-Real-IP $remote_addr;\n        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n        proxy_set_header X-Forwarded-Proto $scheme;\n\n        # WebSocket and server-sent events.\n        proxy_set_header Upgrade $http_upgrade;\n        proxy_set_header Connection $connection_upgrade;\n\n        # Byte ranges are what makes seeking work.\n        proxy_set_header Range $http_range;\n        proxy_set_header If-Range $http_if_range;\n\n        # Stream, do not buffer.\n        proxy_buffering off;\n        proxy_request_buffering off;\n        proxy_read_timeout 3600s;\n        proxy_send_timeout 3600s;\n    }}\n}}\n\n# In the http {{ }} block:\nmap $http_upgrade $connection_upgrade {{\n    default upgrade;\n    ''      close;\n}}\n"
    );
    let traefik = format!(
        "# Dynamic configuration (file provider). Traefik forwards WebSocket upgrades, Range and\n# X-Forwarded-For by default; the transport below keeps long streams open.\nhttp:\n  routers:\n    tachyon:\n      rule: \"Host(`{host}`)\"\n      entryPoints: [websecure]\n      tls:\n        certResolver: letsencrypt\n      service: tachyon\n  services:\n    tachyon:\n      loadBalancer:\n        servers:\n          - url: \"http://{upstream}\"\n        responseForwarding:\n          flushInterval: \"-1ms\"\n        serversTransport: tachyon\n  serversTransports:\n    tachyon:\n      forwardingTimeouts:\n        responseHeaderTimeout: \"0s\"\n        idleConnTimeout: \"600s\"\n"
    );
    let port = upstream.rsplit(':').next().unwrap_or("8790");
    let tailscale = format!(
        "# Reachable only from your own devices (and shared ones), with HTTPS:\ntailscale serve --bg {port}\n\n# Or open it to the whole internet (a public https://<machine>.<tailnet>.ts.net URL):\ntailscale funnel --bg {port}\n\n# Then set public_url in tachyon.toml to the https://...ts.net URL it prints.\n# Tailscale addresses (100.64.0.0/10) are not on your LAN, so remote_max_bitrate_kbps applies to them.\n"
    );
    json!({ "caddy": caddy, "nginx": nginx, "traefik": traefik, "tailscale": tailscale })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    fn cidrs(l: &[&str]) -> Vec<Cidr> {
        l.iter().map(|s| s.parse().unwrap()).collect()
    }

    #[test]
    fn cidr_parsing_and_matching() {
        let c: Cidr = "10.1.0.0/16".parse().unwrap();
        assert!(c.contains(&ip("10.1.200.3")));
        assert!(!c.contains(&ip("10.2.0.1")));
        assert!(!c.contains(&ip("::1")));
        let host: Cidr = "192.168.1.5".parse().unwrap();
        assert!(host.contains(&ip("192.168.1.5")) && !host.contains(&ip("192.168.1.6")));
        let v6: Cidr = "fd00::/8".parse().unwrap();
        assert!(v6.contains(&ip("fd12::1")) && !v6.contains(&ip("fe80::1")));
        assert!("0.0.0.0/0"
            .parse::<Cidr>()
            .unwrap()
            .contains(&ip("8.8.8.8")));
        assert!("10.0.0.0/33".parse::<Cidr>().is_err());
        assert!("not-an-ip".parse::<Cidr>().is_err());
        // an IPv4 address in its IPv6-mapped form matches IPv4 ranges
        assert!(c.contains(&ip("::ffff:10.1.2.3")));
        assert_eq!(c.to_string(), "10.1.0.0/16");
    }

    #[test]
    fn lan_ranges() {
        for lan in [
            "10.0.0.1",
            "172.16.5.5",
            "172.31.255.255",
            "192.168.0.9",
            "127.0.0.1",
            "169.254.1.1",
            "::1",
            "fd00::1",
            "fc00::1",
            "fe80::1",
            "::ffff:192.168.1.1",
        ] {
            assert!(is_lan(&ip(lan)), "{lan} is LAN");
        }
        for wan in [
            "8.8.8.8",
            "172.32.0.1",
            "172.15.0.1",
            "100.64.0.1",
            "203.0.113.5",
            "2001:db8::1",
            "2606:4700::1111",
        ] {
            assert!(!is_lan(&ip(wan)), "{wan} is not LAN");
        }
    }

    #[test]
    fn forwarded_for_is_only_believed_from_trusted_proxies() {
        let trusted = cidrs(&["127.0.0.1/32", "10.0.0.2/32"]);
        // a stranger cannot claim to be anyone
        assert_eq!(
            client_ip(
                Some(ip("203.0.113.9")),
                Some("192.168.1.50"),
                None,
                &trusted
            ),
            Some(ip("203.0.113.9"))
        );
        assert_eq!(
            client_ip(
                Some(ip("203.0.113.9")),
                None,
                Some("192.168.1.50"),
                &trusted
            ),
            Some(ip("203.0.113.9"))
        );
        // a trusted proxy is believed
        assert_eq!(
            client_ip(Some(ip("127.0.0.1")), Some("198.51.100.7"), None, &trusted),
            Some(ip("198.51.100.7"))
        );
        assert_eq!(
            client_ip(Some(ip("127.0.0.1")), None, Some("198.51.100.7"), &trusted),
            Some(ip("198.51.100.7"))
        );
        // a forged left-hand entry is ignored: the rightmost untrusted hop wins
        assert_eq!(
            client_ip(
                Some(ip("127.0.0.1")),
                Some("192.168.1.50, 198.51.100.7"),
                None,
                &trusted
            ),
            Some(ip("198.51.100.7"))
        );
        // chained proxies are skipped
        assert_eq!(
            client_ip(
                Some(ip("127.0.0.1")),
                Some("198.51.100.7, 10.0.0.2"),
                None,
                &trusted
            ),
            Some(ip("198.51.100.7"))
        );
        // garbage falls back to the peer
        assert_eq!(
            client_ip(Some(ip("127.0.0.1")), Some("nonsense"), None, &trusted),
            Some(ip("127.0.0.1"))
        );
        // no header: the proxy itself
        assert_eq!(
            client_ip(Some(ip("127.0.0.1")), None, None, &trusted),
            Some(ip("127.0.0.1"))
        );
        // all hops trusted: the leftmost
        assert_eq!(
            client_ip(Some(ip("127.0.0.1")), Some("10.0.0.2"), None, &trusted),
            Some(ip("10.0.0.2"))
        );
        // no trusted proxies at all: headers never count
        assert_eq!(
            client_ip(Some(ip("127.0.0.1")), Some("198.51.100.7"), None, &[]),
            Some(ip("127.0.0.1"))
        );
        // unknown peer counts as this machine
        assert_eq!(
            client_ip(None, Some("198.51.100.7"), None, &loopback_only()),
            Some(ip("198.51.100.7"))
        );
        assert_eq!(
            client_ip(
                Some(ip("::ffff:127.0.0.1")),
                Some("198.51.100.7"),
                None,
                &loopback_only()
            ),
            Some(ip("198.51.100.7"))
        );
    }

    #[test]
    fn proxies_parse_from_config() {
        assert_eq!(parse_proxies(None).unwrap().len(), 2);
        assert!(parse_proxies(Some(&[])).unwrap().is_empty());
        assert_eq!(
            parse_proxies(Some(&["172.18.0.0/16".into()]))
                .unwrap()
                .len(),
            1
        );
        assert!(parse_proxies(Some(&["bogus".into()])).is_err());
    }

    #[test]
    fn remote_cap_applies_to_the_decision() {
        assert_eq!(cap_for_remote(None, 0), None, "no cap, no change");
        let r = cap_for_remote(None, 4000).unwrap();
        assert_eq!(r.profile.unwrap().max_bitrate_kbps, Some(4000));
        let own = PlayRequest {
            profile: Some(ClientProfile {
                max_bitrate_kbps: Some(2000),
                ..Default::default()
            }),
            audio_index: Some(2),
            ..Default::default()
        };
        let r = cap_for_remote(Some(own), 4000).unwrap();
        assert_eq!(
            r.profile.unwrap().max_bitrate_kbps,
            Some(2000),
            "the lower cap wins"
        );
        assert_eq!(r.audio_index, Some(2), "the rest of the request is kept");
        let big = PlayRequest {
            profile: Some(ClientProfile {
                max_bitrate_kbps: Some(40_000),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            cap_for_remote(Some(big), 4000)
                .unwrap()
                .profile
                .unwrap()
                .max_bitrate_kbps,
            Some(4000)
        );
        let none = PlayRequest {
            profile: Some(ClientProfile::default()),
            ..Default::default()
        };
        assert_eq!(
            cap_for_remote(Some(none), 4000)
                .unwrap()
                .profile
                .unwrap()
                .max_bitrate_kbps,
            Some(4000)
        );
    }

    #[test]
    fn lock_out_grows_exponentially() {
        assert_eq!(lock_for(4, 5), None);
        assert_eq!(lock_for(5, 5), Some(Duration::from_secs(5)));
        assert_eq!(lock_for(6, 5), Some(Duration::from_secs(10)));
        assert_eq!(lock_for(8, 5), Some(Duration::from_secs(40)));
        assert_eq!(lock_for(500, 5), Some(MAX_LOCK), "capped, no overflow");
    }

    #[test]
    fn limiter_locks_unlocks_and_isolates() {
        let l = LoginLimiter::default();
        let t0 = Instant::now();
        for i in 0..4 {
            assert!(l.check("1.2.3.4", "joe", t0).is_ok());
            l.failure("1.2.3.4", "joe", t0 + Duration::from_millis(i));
        }
        assert!(
            l.check("1.2.3.4", "joe", t0).is_ok(),
            "four failures are free"
        );
        l.failure("1.2.3.4", "joe", t0);
        assert_eq!(
            l.check("1.2.3.4", "Joe ", t0),
            Err(5),
            "fifth failure locks, names are case-insensitive"
        );
        assert!(
            l.check("1.2.3.4", "joe", t0 + Duration::from_secs(6))
                .is_ok(),
            "unlocked after the wait"
        );
        l.failure("1.2.3.4", "joe", t0 + Duration::from_secs(6));
        assert_eq!(
            l.check("1.2.3.4", "joe", t0 + Duration::from_secs(6)),
            Err(10),
            "the wait doubles"
        );
        // other users and other addresses are unaffected
        assert!(l.check("1.2.3.4", "maya", t0).is_ok());
        assert!(l.check("5.6.7.8", "joe", t0).is_ok());
        // a good sign-in clears the pair
        l.success("1.2.3.4", "joe");
        assert!(l
            .check("1.2.3.4", "joe", t0 + Duration::from_secs(6))
            .is_ok());
    }

    #[test]
    fn limiter_catches_name_guessing_from_one_address() {
        let l = LoginLimiter::default();
        let t0 = Instant::now();
        for i in 0..20 {
            assert!(l.check("9.9.9.9", &format!("user{i}"), t0).is_ok());
            l.failure("9.9.9.9", &format!("user{i}"), t0);
        }
        assert!(
            l.check("9.9.9.9", "someone-new", t0).is_err(),
            "the address is locked whatever the name"
        );
        assert!(l.check("8.8.8.8", "someone-new", t0).is_ok());
    }

    #[test]
    fn nonces_are_issued_seen_and_expire() {
        let n = Nonces::default();
        let t0 = Instant::now();
        let a = n.issue(t0);
        assert_eq!(a.len(), 32);
        assert!(n.arrival(&a, t0).is_none());
        assert!(!n.seen("made-up", "h", "f", t0), "only issued nonces count");
        assert!(n.seen(&a, "tachyon.example.com", "203.0.113.1", t0));
        assert_eq!(
            n.arrival(&a, t0),
            Some(("tachyon.example.com".into(), "203.0.113.1".into()))
        );
        assert!(
            !n.seen(&a, "h", "f", t0 + NONCE_TTL + Duration::from_secs(1)),
            "expired"
        );
        for _ in 0..40 {
            n.issue(t0);
        }
        assert!(n.inner.lock().unwrap().len() <= 16, "bounded");
    }

    #[test]
    fn snippets_carry_the_essentials() {
        let s = snippets("tachyon.example.com", "127.0.0.1:8790");
        let (caddy, nginx, traefik, ts) = (
            s["caddy"].as_str().unwrap(),
            s["nginx"].as_str().unwrap(),
            s["traefik"].as_str().unwrap(),
            s["tailscale"].as_str().unwrap(),
        );
        assert!(
            caddy.contains("tachyon.example.com") && caddy.contains("reverse_proxy 127.0.0.1:8790")
        );
        for need in [
            "Upgrade $http_upgrade",
            "proxy_set_header Range $http_range",
            "X-Forwarded-For",
            "proxy_buffering off",
            "127.0.0.1:8790",
        ] {
            assert!(nginx.contains(need), "nginx has {need}");
        }
        assert!(
            traefik.contains("Host(`tachyon.example.com`)")
                && traefik.contains("http://127.0.0.1:8790")
        );
        assert!(ts.contains("tailscale serve --bg 8790"));
    }
}
