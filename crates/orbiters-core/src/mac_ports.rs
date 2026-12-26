//! Who holds which port of this Mac: the kernel's own list of its sockets, the one `netstat` prints. It is a plain read of a
//! system value: no process is opened, macOS asks the person nothing, and every user's sockets are in it.

use std::net::Ipv4Addr;

/// A port of IPv4 that is held, where, and by which process (the one that used the socket last).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub at: Ipv4Addr,
    pub port: u16,
    pub pid: u32,
}

/// Every UDP port held.
pub fn udp() -> Vec<Held> {
    read(&table(c"net.inet.udp.pcblist_n"), false)
}

/// Every TCP port listened on.
pub fn tcp() -> Vec<Held> {
    read(&table(c"net.inet.tcp.pcblist_n"), true)
}

fn table(name: &std::ffi::CStr) -> Vec<u8> {
    let mut size = 0usize;
    // SAFETY: a size query without a buffer, then a read into a buffer of ours, its length passed.
    unsafe {
        if libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 {
            return Vec::new();
        }
        // Sockets may come meanwhile.
        size += 64 * 1024;
        let mut buffer = vec![0u8; size];
        if libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) != 0 {
            return Vec::new();
        }
        buffer.truncate(size);
        buffer
    }
}

/// The records of the kernel's `pcblist_n` (`xinpcb_n` and `xsocket_n` of xnu, those `netstat` reads): after a head, each is its
/// length, its kind and its fields, and those of one socket follow each other, its port first. One of another shape says nothing.
fn read(bytes: &[u8], listening: bool) -> Vec<Held> {
    const PORT: u32 = 0x10;
    const SOCKET: u32 = 0x1;
    const ACCEPTS: u32 = 0x2;
    const IPV4: u8 = 0x1;
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
    let mut held = Vec::new();
    let mut port: Option<(Ipv4Addr, u16)> = None;
    let mut at = word(0).unwrap_or(0) as usize;
    // The end is a head again, as short as the first.
    while let (Some(length), Some(kind)) = (word(at), word(at + 4)) {
        let Some(record) = bytes.get(at..at + length as usize).filter(|r| r.len() > 24) else { break };
        match kind {
            PORT => {
                port = (record.len() >= 80 && record[44] & IPV4 != 0)
                    .then(|| (Ipv4Addr::new(record[76], record[77], record[78], record[79]), u16::from_be_bytes([record[18], record[19]])))
                    .filter(|(_, port)| *port != 0);
            }
            SOCKET if record.len() >= 72 => {
                let field = |from: usize| u32::from_ne_bytes([record[from], record[from + 1], record[from + 2], record[from + 3]]);
                if let Some((at, port)) = port.take().filter(|_| !listening || field(20) & ACCEPTS != 0) {
                    held.push(Held { at, port, pid: field(68) });
                }
            }
            _ => {}
        }
        at += (length as usize).next_multiple_of(8);
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream, UdpSocket};

    /// The kernel's records are read as they are: ours are found with their address and our number; a connection is no listener.
    #[test]
    fn the_kernel_says_who_holds_a_port() {
        let (udp, tcp) = (UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap(), TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
        let (at, pid) = (Ipv4Addr::LOCALHOST, std::process::id());
        let ours = |port: u16| Held { at, port, pid };
        assert!(super::udp().contains(&ours(udp.local_addr().unwrap().port())));
        assert!(super::tcp().contains(&ours(tcp.local_addr().unwrap().port())));
        let call = TcpStream::connect(tcp.local_addr().unwrap()).unwrap();
        assert!(!super::tcp().iter().any(|h| h.port == call.local_addr().unwrap().port()), "a call is not listened on");
        let port = udp.local_addr().unwrap().port();
        drop(udp);
        assert!(!super::udp().contains(&ours(port)));
    }

    #[test]
    fn a_list_of_another_shape_says_nothing() {
        for bytes in [&[][..], &[0; 24], &[0xff; 64], &[24; 200]] {
            assert!(read(bytes, false).is_empty());
        }
    }
}
