//! Where the server connects for a mailbox. The host is what a user typed, so for a member it
//! must be on the internet: else the answers would tell what runs on the network of the server.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use anyhow::{Context, bail};

use crate::auth::Network;

/// What a member reads whatever failed before the sign-in, so that it tells nothing about a
/// host or a port.
pub const UNREACHABLE: &str = "cannot reach a mail server there: check the host, the port and the security. A server that \
	 is not on the internet is for an admin to allow";

const PORTS: [u16; 2] = [143, 993];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
	Anywhere,
	/// The IMAP ports of the internet, and these networks.
	Internet(Vec<Network>),
}

impl Reach {
	fn allows(&self, address: &SocketAddr) -> bool {
		let ip = address.ip();
		match self {
			Self::Anywhere => true,
			Self::Internet(also) => {
				public(ip) && PORTS.contains(&address.port())
					|| also.iter().any(|network| network.contains(ip))
			}
		}
	}

	/// The addresses of `host` to connect to. Connecting to these and not to the name keeps a
	/// name that changes its address meanwhile from getting around the check.
	pub async fn addresses(&self, host: &str, port: u16) -> anyhow::Result<Vec<SocketAddr>> {
		let bare = host
			.strip_prefix('[')
			.and_then(|host| host.strip_suffix(']'))
			.unwrap_or(host);
		let found: Vec<SocketAddr> = tokio::net::lookup_host((bare, port))
			.await
			.with_context(|| format!("cannot find {host}"))?
			.collect();
		if found.iter().any(|address| !self.allows(address)) {
			bail!("{host}:{port} is not an IMAP port of the internet");
		}
		Ok(found)
	}
}

/// Whether an address is one of the internet's: not of a private, local or special range, nor
/// an IPv6 one that carries an IPv4 address in it.
fn public(ip: IpAddr) -> bool {
	match ip.to_canonical() {
		IpAddr::V4(v4) => {
			let [a, b, c, _] = v4.octets();
			!(v4.is_private()
				|| v4.is_loopback()
				|| v4.is_link_local()
				|| v4.is_multicast()
				|| v4.is_documentation()
				|| v4 == Ipv4Addr::BROADCAST
				|| a == 0
				|| a >= 240
				|| (a == 100 && (64..128).contains(&b))
				|| (a == 198 && (18..20).contains(&b))
				|| (a, b, c) == (192, 0, 0)
				|| (a, b, c) == (192, 88, 99))
		}
		IpAddr::V6(v6) => {
			let [a, b, ..] = v6.segments();
			a & 0xe000 == 0x2000
				&& a != 0x2002
				&& a != 0x3fff
				&& !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_addresses_of_the_internet_are_public() {
		for ip in [
			"8.8.8.8",
			"100.128.0.1",
			"198.20.0.1",
			"172.32.0.1",
			"2606:4700::1111",
		] {
			assert!(public(ip.parse().unwrap()), "{ip}");
		}
		for ip in [
			"0.0.0.0",
			"10.0.0.12",
			"127.0.0.1",
			"127.8.8.8",
			"169.254.169.254",
			"172.16.3.4",
			"192.168.1.1",
			"100.64.0.1",
			"192.0.0.8",
			"192.0.2.1",
			"198.18.0.1",
			"224.0.0.1",
			"240.0.0.1",
			"255.255.255.255",
			"::",
			"::1",
			"::ffff:10.0.0.12",
			"::10.0.0.12",
			"64:ff9b::a00:c",
			"2001::1",
			"2001:db8::1",
			"2002:a00:c::1",
			"fc00::1",
			"fd12::1",
			"fe80::1",
			"ff02::1",
		] {
			assert!(!public(ip.parse().unwrap()), "{ip}");
		}
	}

	#[tokio::test]
	async fn a_member_reaches_the_internet_and_the_allowed_networks_only() {
		let internet = Reach::Internet(Vec::new());
		for host in [
			"127.0.0.1",
			"localhost",
			"::1",
			"[::1]",
			"0x7f.1",
			"2130706433",
		] {
			assert!(internet.addresses(host, 143).await.is_err(), "{host}");
		}
		assert!(internet.addresses("8.8.8.8", 25).await.is_err());
		assert_eq!(
			internet.addresses("8.8.8.8", 993).await.unwrap(),
			["8.8.8.8:993".parse().unwrap()]
		);
		assert_eq!(
			Reach::Anywhere.addresses("[::1]", 143).await.unwrap(),
			["[::1]:143".parse().unwrap()]
		);
		let allowed = Reach::Internet(vec!["127.0.0.0/8".parse().unwrap()]);
		assert!(allowed.addresses("127.0.0.1", 143).await.is_ok());
		assert!(allowed.addresses("10.0.0.12", 143).await.is_err());
	}
}
