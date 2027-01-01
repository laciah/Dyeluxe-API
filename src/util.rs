use std::{
    net::{IpAddr, Ipv6Addr},
    time::Duration,
};

use actix_web::{HttpRequest, dev::ServiceRequest};
use ureq::Agent;

pub const VISITOR_HEADER: &str = "cf-connecting-ip";

const LONGEST_REQUEST: Duration = Duration::from_secs(15);

pub fn get_http_agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(LONGEST_REQUEST))
        .build()
        .new_agent()
}

pub fn get_request_ip(request: &ServiceRequest) -> String {
    let cloudflare_ip = request
        .headers()
        .get(VISITOR_HEADER)
        .and_then(|header| header.to_str().ok());
    if let Some(ip) = cloudflare_ip {
        return ip.to_owned();
    }
    request
        .connection_info()
        .peer_addr()
        .unwrap_or("unknown")
        .to_owned()
}

pub fn get_visitor(request: &HttpRequest) -> Option<IpAddr> {
    request
        .headers()
        .get(VISITOR_HEADER)?
        .to_str()
        .ok()?
        .parse()
        .ok()
}

pub fn find_network(address: IpAddr, kept_bits: u32) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => {
            let dropped = u128::MAX.checked_shr(kept_bits).unwrap_or_default();
            Ipv6Addr::from_bits(address.to_bits() & !dropped).into()
        }
        address => address,
    }
}

pub fn is_same_secret(given: &str, expected: &str) -> bool {
    given.len() == expected.len()
        && given
            .bytes()
            .zip(expected.bytes())
            .fold(0, |difference, (left, right)| difference | (left ^ right))
            == 0
}
