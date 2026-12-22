#[cfg(test)]
pub(crate) mod tests;

use crate::Error;
use std::{
    ffi::CString,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    num::NonZeroU32,
    str::FromStr,
};

#[derive(Debug, Clone)]
pub struct BindDevice {
    #[allow(unused)]
    index: NonZeroU32,
    #[allow(unused)]
    name: CString,
    #[allow(unused)]
    ipv4: Option<Ipv4Addr>,
    #[allow(unused)]
    ipv6: Option<Ipv6Addr>,
}

impl BindDevice {
    #[cfg(not(windows))]
    pub fn new_from_name(name: &str) -> crate::Result<Self> {
        let name = CString::new(name).map_err(|_| Error::BindDeviceInvalid)?;

        let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
        let index = NonZeroU32::new(index)
            .ok_or_else(|| Error::BindDeviceInvalidError(std::io::Error::last_os_error()))?;
        Ok(Self {
            index,
            name,
            ipv4: None,
            ipv6: None,
        })
    }

    #[cfg(windows)]
    pub fn new_from_name(name: &str) -> crate::Result<Self> {
        use network_interface::NetworkInterfaceConfig;

        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(Error::BindDeviceInvalid);
        }
        let cname = CString::new(trimmed).map_err(|_| Error::BindDeviceInvalid)?;

        let interfaces = network_interface::NetworkInterface::show()
            .map_err(|e| Error::BindDeviceInvalidError(std::io::Error::other(e.to_string())))?;

        let matched = if let Ok(parsed) = trimmed.parse::<u32>() {
            interfaces.iter().find(|nic| nic.index == parsed)
        } else {
            interfaces
                .iter()
                .find(|nic| nic.name == trimmed)
                .or_else(|| {
                    interfaces
                        .iter()
                        .find(|nic| nic.name.eq_ignore_ascii_case(trimmed))
                })
        };

        let matched = matched.ok_or_else(|| {
            Error::BindDeviceInvalidError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Windows network adapter '{trimmed}' not found"),
            ))
        })?;

        let index = NonZeroU32::new(matched.index).ok_or(Error::BindDeviceInvalid)?;
        let ipv4 = matched.addr.iter().find_map(|a| match a.ip() {
            IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified() => {
                Some(v4)
            }
            _ => None,
        });
        let ipv6 = matched.addr.iter().find_map(|a| match a.ip() {
            IpAddr::V6(v6)
                if !v6.is_loopback()
                    && !v6.is_unicast_link_local()
                    && !v6.is_unspecified()
                    && !v6.is_multicast() =>
            {
                Some(v6)
            }
            _ => None,
        });
        Ok(Self {
            index,
            name: cname,
            ipv4,
            ipv6,
        })
    }

    /// Rewrites an unspecified bind address (`0.0.0.0` / `[::]`) to the adapter's own local IP
    /// on Windows so outgoing TCP connections always carry the physical NIC's source IP.
    pub fn resolve_bind_addr(&self, addr: SocketAddr) -> crate::Result<SocketAddr> {
        #[cfg(windows)]
        {
            match addr {
                SocketAddr::V4(v4) if v4.ip().is_unspecified() => {
                    if let Some(ip) = self.ipv4 {
                        return Ok(SocketAddr::from((ip, v4.port())));
                    }
                }
                SocketAddr::V6(v6) if v6.ip().is_unspecified() => {
                    if let Some(ip) = self.ipv6 {
                        return Ok(SocketAddr::from((ip, v6.port())));
                    }
                }
                _ => {}
            }
        }
        Ok(addr)
    }

    pub fn index(&self) -> NonZeroU32 {
        self.index
    }

    pub fn name(&self) -> &str {
        // We constructed from a string so this can't fail
        unsafe { std::str::from_utf8_unchecked(self.name.to_bytes()) }
    }

    #[cfg(target_os = "macos")]
    pub fn bind_sref(&self, sref: &socket2::Socket, is_v6: bool) -> crate::Result<()> {
        if is_v6 {
            sref.bind_device_by_index_v6(Some(self.index))
                .map_err(Error::BindDeviceSetDeviceError)
        } else {
            sref.bind_device_by_index_v4(Some(self.index))
                .map_err(Error::BindDeviceSetDeviceError)
        }
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    pub fn bind_sref(&self, sref: &socket2::Socket, _is_v6: bool) -> crate::Result<()> {
        let name = self.name.as_bytes_with_nul();
        sref.bind_device(Some(name))
            .map_err(Error::BindDeviceSetDeviceError)
    }

    #[cfg(windows)]
    pub fn bind_sref(&self, sref: &socket2::Socket, is_v6: bool) -> crate::Result<()> {
        win_bind::bind_socket_to_index(sref, self.index, is_v6)
            .map_err(Error::BindDeviceSetDeviceError)
    }
}

#[cfg(windows)]
mod win_bind {
    use std::io;
    use std::num::NonZeroU32;
    use std::os::windows::io::AsRawSocket;

    const IPPROTO_IP: i32 = 0;
    const IP_UNICAST_IF: i32 = 31;
    const IPPROTO_IPV6: i32 = 41;
    const IPV6_UNICAST_IF: i32 = 31;

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn setsockopt(s: usize, level: i32, optname: i32, optval: *const u8, optlen: i32) -> i32;
        fn WSAGetLastError() -> i32;
    }

    pub fn bind_socket_to_index(
        sref: &socket2::Socket,
        index: NonZeroU32,
        is_v6: bool,
    ) -> io::Result<()> {
        let raw = sref.as_raw_socket() as usize;
        // Per WinSock2 documentation:
        // - IP_UNICAST_IF takes the interface index in network byte order (big-endian).
        // - IPV6_UNICAST_IF takes the interface index in host byte order.
        let idx_be = index.get().to_be().to_ne_bytes();
        let idx_host = index.get().to_ne_bytes();

        if is_v6 {
            let rc6 = unsafe {
                setsockopt(
                    raw,
                    IPPROTO_IPV6,
                    IPV6_UNICAST_IF,
                    idx_host.as_ptr(),
                    idx_host.len() as i32,
                )
            };
            if rc6 != 0 {
                let code = unsafe { WSAGetLastError() };
                return Err(io::Error::from_raw_os_error(code));
            }
            // Best-effort on dual-stack IPv6 sockets so IPv4-mapped traffic also uses the NIC.
            let _ = unsafe {
                setsockopt(
                    raw,
                    IPPROTO_IP,
                    IP_UNICAST_IF,
                    idx_be.as_ptr(),
                    idx_be.len() as i32,
                )
            };
        } else {
            let rc4 = unsafe {
                setsockopt(
                    raw,
                    IPPROTO_IP,
                    IP_UNICAST_IF,
                    idx_be.as_ptr(),
                    idx_be.len() as i32,
                )
            };
            if rc4 != 0 {
                let code = unsafe { WSAGetLastError() };
                return Err(io::Error::from_raw_os_error(code));
            }
        }
        Ok(())
    }
}

impl FromStr for BindDevice {
    type Err = crate::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new_from_name(s)
    }
}
