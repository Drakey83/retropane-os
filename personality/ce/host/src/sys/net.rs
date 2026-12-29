//! `ws2.dll` and `winsock.dll`: there is no network for old programs yet
//! (docs/design/legacy-layer.md "Network"), and they are told so the way
//! Windows says it, `WSASYSNOTREADY`, so a game goes on alone.

use super::{Cx, library};

/// `WSASYSNOTREADY`: the network isn't ready.
const NOT_READY: u32 = 10_091;

/// `SOCKET_ERROR`, `INVALID_SOCKET` and `INADDR_NONE`.
fn none(cx: &Cx<'_>) -> u64 {
    cx.m.error(NOT_READY);
    u64::from(u32::MAX)
}

/// No host, no address, no text.
fn null(cx: &Cx<'_>) -> u64 {
    cx.m.error(NOT_READY);
    0
}

fn swap16(cx: &Cx<'_>) -> u64 {
    u64::from((cx.n(0) as u16).swap_bytes())
}

fn swap32(cx: &Cx<'_>) -> u64 {
    u64::from(cx.n(0).swap_bytes())
}

macro_rules! sockets {
    ($dll:expr, $list:ident, $funs:ident) => {
        library!($dll, $list, $funs, 0, {
            "WSAStartup" => |_| u64::from(NOT_READY),
            "WSACleanup" => none,
            "WSAGetLastError" => |_| u64::from(NOT_READY),
            "WSAIoctl" => none,
            "WSARecvFrom" => none,
            "WSASendTo" => none,
            "__WSAFDIsSet" => |_| 0,
            "accept" => none,
            "bind" => none,
            "closesocket" => none,
            "connect" => none,
            "getaddrinfo" => |_| u64::from(NOT_READY),
            "gethostbyaddr" => null,
            "gethostbyname" => null,
            "gethostname" => none,
            "htonl" => swap32,
            "htons" => swap16,
            "inet_addr" => none,
            "inet_ntoa" => null,
            "ioctlsocket" => none,
            "listen" => none,
            "ntohl" => swap32,
            "ntohs" => swap16,
            "recv" => none,
            "recvfrom" => none,
            "select" => none,
            "send" => none,
            "sendto" => none,
            "setsockopt" => none,
            "shutdown" => none,
            "socket" => none,
        });
    };
}

sockets!(rp_ce_api::Dll::Ws2, LIST, FUNS);

/// The older of the two, the same.
pub mod winsock {
    use super::*;
    sockets!(rp_ce_api::Dll::Winsock, LIST, FUNS);
}

#[cfg(test)]
mod tests {
    use rp_ce_api::Dll;

    use super::super::pretend::Pretend;

    #[test]
    fn a_program_is_told_there_is_no_network() {
        let p = Pretend::new();
        for dll in [Dll::Ws2, Dll::Winsock] {
            assert_eq!(p.ask(dll, "WSAStartup", &[0x101, 0]), 10_091);
            assert_eq!(p.ask(dll, "socket", &[2, 2, 0]) as u32, u32::MAX);
            assert_eq!(p.ask(dll, "gethostbyname", &[0]), 0);
            assert_eq!(p.ask(dll, "htons", &[0x1234]), 0x3412);
            assert_eq!(p.ask(dll, "ntohl", &[0x1234_5678]), 0x7856_3412);
        }
    }
}
