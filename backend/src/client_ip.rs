use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use axum::http::HeaderMap;

pub fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
    }
}

/// Normalizes an address for rate-limit and throttle buckets: IPv4-mapped IPv6 addresses
/// (`::ffff:a.b.c.d`) are unmapped to IPv4, loopback `::1` stays intact, and routable IPv6
/// addresses are masked to `/64` to defeat host-bit rotation.
pub fn normalize_ip_for_rate_limit(ip: IpAddr) -> IpAddr {
    match canonical_ip(ip) {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return IpAddr::V6(v6);
            }
            let segs = v6.segments();
            IpAddr::V6(Ipv6Addr::new(
                segs[0], segs[1], segs[2], segs[3], 0, 0, 0, 0,
            ))
        }
    }
}

/// Best-effort client address. When the deployment trusts its reverse proxy, optionally honors
/// `CF-Connecting-IP` (only when `TRUST_CLOUDFLARE_HEADER=true` alongside `TRUST_PROXY=true`) and
/// otherwise inspects only the rightmost comma-delimited entry of the last `X-Forwarded-For`
/// header (never skipping past non-ASCII bytes or trailing empty segments into earlier
/// attacker-controlled entries).
pub fn parse_client_ip_with_options(
    headers: &HeaderMap,
    peer: SocketAddr,
    trust_proxy: bool,
    trust_cloudflare_header: bool,
) -> IpAddr {
    let fallback = canonical_ip(peer.ip());
    if !trust_proxy {
        return fallback;
    }

    if trust_cloudflare_header
        && let Some(cf_ip) = headers
            .get("cf-connecting-ip")
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .and_then(|entry| entry.parse::<IpAddr>().ok())
            .map(canonical_ip)
    {
        return cf_ip;
    }

    let Some(last_header) = headers.get_all("x-forwarded-for").iter().next_back() else {
        return fallback;
    };
    let Some(rightmost) = last_header.as_bytes().rsplit(|&b| b == b',').next() else {
        return fallback;
    };

    std::str::from_utf8(rightmost)
        .ok()
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .and_then(|entry| entry.parse::<IpAddr>().ok())
        .map(canonical_ip)
        .unwrap_or(fallback)
}

pub fn parse_client_ip(headers: &HeaderMap, peer: SocketAddr, trust_proxy: bool) -> IpAddr {
    parse_client_ip_with_options(headers, peer, trust_proxy, false)
}

pub fn client_ip_with_options(
    headers: &HeaderMap,
    peer: SocketAddr,
    trust_proxy: bool,
    trust_cloudflare_header: bool,
) -> String {
    parse_client_ip_with_options(headers, peer, trust_proxy, trust_cloudflare_header).to_string()
}

pub fn rate_limit_ip_with_options(
    headers: &HeaderMap,
    peer: SocketAddr,
    trust_proxy: bool,
    trust_cloudflare_header: bool,
) -> String {
    normalize_ip_for_rate_limit(parse_client_ip_with_options(
        headers,
        peer,
        trust_proxy,
        trust_cloudflare_header,
    ))
    .to_string()
}

pub fn client_ip(headers: &HeaderMap, peer: SocketAddr, trust_proxy: bool) -> String {
    client_ip_with_options(headers, peer, trust_proxy, false)
}

pub fn rate_limit_ip(headers: &HeaderMap, peer: SocketAddr, trust_proxy: bool) -> String {
    rate_limit_ip_with_options(headers, peer, trust_proxy, false)
}

/// Resolved once at startup (fail-closed): only `TRUST_PROXY=true|1` trusts `X-Forwarded-For`.
/// An unset or false value uses the socket peer IP directly.
pub fn trust_proxy_from_environment() -> bool {
    match std::env::var("TRUST_PROXY") {
        Ok(value) => matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1"),
        Err(_) => false,
    }
}

/// Resolved once at startup (fail-closed): only `TRUST_CLOUDFLARE_HEADER=true|1` honors
/// `CF-Connecting-IP` (only effective when `TRUST_PROXY=true`). Enable only when the edge
/// rejects non-Cloudflare origin traffic.
pub fn trust_cloudflare_header_from_environment() -> bool {
    match std::env::var("TRUST_CLOUDFLARE_HEADER") {
        Ok(value) => matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1"),
        Err(_) => false,
    }
}
