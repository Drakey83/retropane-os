"""The PC's half of the Wi-Fi receive test (R1151, docs/drivers/wifi.toml).

    python tools/wmbench/udp-send.py <the address on the X51v's screen>
    python tools/wmbench/udp-send.py --find <the first half of its Wi-Fi
        chip's own number, as aa-bb-cc>

With --find nobody reads an address out: every address of this PC's own
network is asked once a few seconds until a device whose number starts so
answers (this PC's own table of neighbors says which), and the bursts go to
it. It waits up to 20 minutes, so it can be started first.

It knocks ("rp?") every 2 s and starts the bursts only once the X51v answers
("rp!"), which it does only while it counts them. The answer carries the
X51v's own clock in whole seconds, so before the bursts it is asked over and
over for four seconds: the moment its second changes, seen here, says how far
its clock is from this PC's to a few hundredths. Two such readings a day or
more apart are its drift (docs/drivers/rtc.toml).

Three bursts of numbered 1,400-byte UDP datagrams, 7 s each with 3 s of
silence between, at 9 Mbit/s: more than either system has taken, so the
arrivals counted on the X51v are its own limit. Sends to that one address
on the local network only; nothing is received or kept.
"""

import ipaddress
import re
import socket
import subprocess
import sys
import time

PORT, SIZE, RATE = 47151, 1400, 9_000_000


def neighbor(prefix):
    """The address in this PC's neighbor table whose number starts so."""
    out = subprocess.run(["arp", "-a"], capture_output=True, text=True).stdout
    for ip, mac in re.findall(r"(\d+\.\d+\.\d+\.\d+)\s+([0-9a-f]{2}(?:-[0-9a-f]{2}){5})", out):
        if mac.startswith(prefix):
            return ip
    return None


def find(prefix):
    if not re.fullmatch(r"[0-9a-f]{2}(-[0-9a-f]{2}){2,5}", prefix):
        sys.exit("the chip's number as aa-bb-cc, please")
    probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    # (no packet goes out for this: it only picks this PC's own address)
    probe.connect(("192.0.2.1", 9))
    net = ipaddress.ip_network(probe.getsockname()[0] + "/24", strict=False)
    if not net.is_private:
        sys.exit("this PC isn't on a private network")
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    end = time.monotonic() + 20 * 60
    while time.monotonic() < end:
        for host in net.hosts():
            try:
                s.sendto(b"", (str(host), 9))  # asks who has the address
            except OSError:
                pass
        time.sleep(3)
        if ip := neighbor(prefix):
            return ip
    sys.exit("no such device answered in 20 minutes")


def knock(s, to):
    s.settimeout(2)
    for _ in range(600):
        s.sendto(b"rp?", (to, PORT))
        try:
            data, who = s.recvfrom(16)
            if data[:3] == b"rp!" and who == (to, PORT):
                return
        except OSError:
            pass  # nothing yet, or nobody there yet
    sys.exit("it never answered")


def clock(s, to):
    """How far its clock is ahead of this PC's, from its seconds' changes."""
    s.settimeout(0.1)
    was, asked, seen = None, 0.0, []
    end = time.monotonic() + 4.2
    while time.monotonic() < end:
        before = time.time()
        s.sendto(b"rp?", (to, PORT))
        try:
            data, who = s.recvfrom(16)
        except OSError:
            continue
        after = time.time()
        if who != (to, PORT) or len(data) != 7 or data[:3] != b"rp!":
            continue
        now = int.from_bytes(data[3:], "little")
        # changed between the last ask and this answer: no surer than that
        if was is not None and now == was + 1:
            seen.append((now - (asked + after) / 2, (after - asked) / 2))
        was, asked = now, before
        time.sleep(0.005)
    s.settimeout(0)
    try:  # (answers that came late)
        while True:
            s.recvfrom(16)
    except OSError:
        pass
    s.settimeout(None)
    if not seen:
        print("clock: its second was never seen to change")
        return
    ahead, sure = min(seen, key=lambda k: k[1])
    print(f"clock: {time.strftime('%Y-%m-%d %H:%M:%S', time.gmtime())} UTC, its clock {ahead:+.3f} s from this PC's, "
          f"within {sure:.3f} ({len(seen)} changes seen)")


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--find":
        to = ipaddress.ip_address(find(sys.argv[2].lower().replace(":", "-")))
    else:
        to = ipaddress.ip_address(sys.argv[1])
    if not to.is_private:
        sys.exit("not an address on the local network")
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    knock(s, str(to))
    clock(s, str(to))
    gap, number = SIZE * 8 / RATE, 0
    fill = bytes(SIZE - 4)
    for burst in range(3):
        start = time.perf_counter()
        sent = 0
        while (now := time.perf_counter() - start) < 7:
            while sent * gap <= now:
                s.sendto(number.to_bytes(4, "little") + fill, (str(to), PORT))
                number, sent = number + 1, sent + 1
            time.sleep(0.001)
        print(f"burst {burst + 1}: {sent} datagrams, {sent * SIZE * 8 / 7000:.0f} kbit/s")
        time.sleep(3)


if __name__ == "__main__":
    main()
