use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::*,
    Networking::WinSock::{AF_INET, AF_INET6},
};

pub fn listener(address: SocketAddr) -> io::Result<Option<u32>> {
    let family = if address.is_ipv4() { AF_INET } else { AF_INET6 };
    let mut bytes = 0;
    let mut buffer = Vec::<u32>::new();
    for _ in 0..4 {
        let data = if buffer.is_empty() {
            null_mut()
        } else {
            buffer.as_mut_ptr().cast()
        };
        let result = unsafe {
            GetExtendedTcpTable(
                data,
                &mut bytes,
                0,
                family.into(),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        match result {
            ERROR_INSUFFICIENT_BUFFER => buffer.resize((bytes as usize).div_ceil(4), 0),
            NO_ERROR if !buffer.is_empty() => {
                let stride = if address.is_ipv4() {
                    size_of::<MIB_TCPROW_OWNER_PID>()
                } else {
                    size_of::<MIB_TCP6ROW_OWNER_PID>()
                };
                for entry in buffer[1..]
                    .chunks_exact(stride / 4)
                    .take(buffer[0] as usize)
                {
                    let (ip, port, pid) = if address.is_ipv4() {
                        let row = unsafe {
                            entry
                                .as_ptr()
                                .cast::<MIB_TCPROW_OWNER_PID>()
                                .read_unaligned()
                        };
                        (
                            IpAddr::V4(Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes())),
                            row.dwLocalPort,
                            row.dwOwningPid,
                        )
                    } else {
                        let row = unsafe {
                            entry
                                .as_ptr()
                                .cast::<MIB_TCP6ROW_OWNER_PID>()
                                .read_unaligned()
                        };
                        (
                            IpAddr::V6(Ipv6Addr::from(row.ucLocalAddr)),
                            row.dwLocalPort,
                            row.dwOwningPid,
                        )
                    };
                    if (ip.is_unspecified() || ip == address.ip())
                        && u16::from_be(port as u16) == address.port()
                    {
                        return Ok(Some(pid));
                    }
                }
                return Ok(None);
            }
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
    Err(io::Error::other(
        "The listener list changed during inspection.",
    ))
}

#[test]
fn identifies_owned_test_listener_without_closing_it() {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = socket.local_addr().unwrap();
    assert_eq!(listener(address).unwrap(), Some(std::process::id()));
    assert!(std::net::TcpStream::connect(address).is_ok());
}
