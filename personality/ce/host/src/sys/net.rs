//! `ws2.dll` and `winsock.dll`: there is no network for old programs yet
//! (docs/design/legacy-layer.md "Network"), and they are told so the way
//! Windows Mobile says it with the radio off: `WSAStartup` is content, and
//! what then wants the network is told `WSAENETDOWN`. A game that plays
//! alone starts its network code all the same, and Cube ends if that fails.

use super::{Cx, library};

/// `WSAENETDOWN`: there is no network.
const DOWN: u32 = 10_050;

/// `SOCKET_ERROR`, `INVALID_SOCKET` and `INADDR_NONE`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn none(cx: &Cx<'_>) -> u64 {
    cx.m.error(DOWN);
    u64::from(u32::MAX)
}

/// No host, no address, no text.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn null(cx: &Cx<'_>) -> u64 {
    cx.m.error(DOWN);
    0
}

/// `WSAStartup`: the version asked for is there. Of its answer the versions
/// and two empty texts are written, all that is told.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn startup(cx: &Cx<'_>) -> u64 {
    let (asked, to) = (cx.n(0) & 0xFFFF, cx.n(1));
    if to != 0 {
        cx.put(to, &[asked << 16 | asked]);
        // (`szDescription`, 257 bytes, and `szSystemStatus`)
        cx.m.write(to + 4, &[0]);
        cx.m.write(to + 4 + 257, &[0]);
    }
    0
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn swap16(cx: &Cx<'_>) -> u64 {
    u64::from((cx.n(0) as u16).swap_bytes())
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn swap32(cx: &Cx<'_>) -> u64 {
    u64::from(cx.n(0).swap_bytes())
}

macro_rules! sockets {
    ($dll:expr, $list:ident, $funs:ident) => {
        library!(small $dll, $list, $funs, 0, {
            "WSAStartup" => startup,
            "WSACleanup" => |_| 0,
            "WSAGetLastError" => |_| u64::from(DOWN),
            "WSAIoctl" => none,
            "WSARecvFrom" => none,
            "WSASendTo" => none,
            "__WSAFDIsSet" => |_| 0,
            "accept" => none,
            "bind" => none,
            "closesocket" => none,
            "connect" => none,
            "getaddrinfo" => |_| u64::from(DOWN),
            "gethostbyaddr" => null,
            "gethostbyname" => null,
            "gethostname" => none,
            "getsockname" => none,
            "getsockopt" => none,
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
            assert_eq!(p.ask(dll, "WSAStartup", &[0x101, 0]), 0);
            assert_eq!(p.ask(dll, "WSAGetLastError", &[]), 10_050);
            assert_eq!(p.ask(dll, "socket", &[2, 2, 0]) as u32, u32::MAX);
            assert_eq!(p.ask(dll, "gethostbyname", &[0]), 0);
            assert_eq!(p.ask(dll, "htons", &[0x1234]), 0x3412);
            assert_eq!(p.ask(dll, "ntohl", &[0x1234_5678]), 0x7856_3412);
        }
    }
}
