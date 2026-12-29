//! The link run over the port: called every couple of milliseconds.

use crate::{Station, Upper};
use rp_drv_pxa_uart::sir::Sir;
use rp_hal_api::RegisterBus;

/// Moves what bytes can be moved at `now`, and the link along.
pub fn pump<B: RegisterBus>(port: &mut Sir<B>, st: &mut Station, now: u32, up: &mut impl Upper) {
    if port.sending() {
        if !fill(port, st) || !port.drained() {
            return;
        }
        st.sent(now, up);
        port.listen();
    } else {
        while let Some(b) = port.read() {
            st.byte(now, b, up);
        }
    }
    if port.baud() != st.speed() {
        port.set_baud(st.speed());
    }
    st.run(now, up);
    fill(port, st);
}

/// Fills the port's transmitter: whether the frame is all in it.
fn fill<B: RegisterBus>(port: &mut Sir<B>, st: &mut Station) -> bool {
    while port.fits() {
        let Some(b) = st.wire() else {
            return true;
        };
        port.send(b);
    }
    false
}
