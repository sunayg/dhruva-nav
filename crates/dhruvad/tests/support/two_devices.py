# SPDX-License-Identifier: GPL-3.0-or-later
"""Two network namespaces, "a" and "b", that stand for two devices. Each has a
VPN (ts0, a tun device) and a second network (other0, a tap, as a Wi-Fi). This
copies the packets between the pairs, and changes a's devices when a line on
standard input says so. The namespaces go away with this program."""

import ctypes
import fcntl
import os
import select
import socket
import struct
import sys

NEWNET = 0x40000000
libc = ctypes.CDLL(None, use_errno=True)


def new_namespace():
    if libc.unshare(NEWNET):
        raise OSError(ctypes.get_errno(), "unshare")
    for name in ("all", "default"):
        # The worst case: no check of where a packet comes from.
        with open(f"/proc/sys/net/ipv4/conf/{name}/rp_filter", "w") as f:
            f.write("0")
    return os.open("/proc/self/ns/net", os.O_RDONLY)


def enter(side):
    if libc.setns(namespaces[side], NEWNET):
        raise OSError(ctypes.get_errno(), "setns")


def interface(number, data):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        return fcntl.ioctl(s, number, data)


def address(name, value):
    packed = struct.pack(
        "16sH2x4s8x", name.encode(), socket.AF_INET, socket.inet_aton(value)
    )
    interface(0x8916, packed)
    mask = struct.pack(
        "16sH2x4s8x", name.encode(), socket.AF_INET, socket.inet_aton("255.255.255.0")
    )
    interface(0x891C, mask)


def up(name, on):
    ask = struct.pack("16sH14x", name.encode(), 0)
    flags = struct.unpack("16sH14x", interface(0x8913, ask))[1]
    flags = flags | 1 if on else flags & ~1
    interface(0x8914, struct.pack("16sH14x", name.encode(), flags))


def device(side, name, own):
    enter(side)
    fd = os.open("/dev/net/tun", os.O_RDWR)
    tap = name != "ts0"
    flags = (2 if tap else 1) | 0x1000
    fcntl.ioctl(fd, 0x400454CA, struct.pack("16sH22x", name.encode(), flags))
    address(name, own)
    up(name, True)
    devices[side, name] = fd


namespaces, devices = {}, {}
for side in "ab":
    namespaces[side] = new_namespace()
    up("lo", True)
device("a", "ts0", "100.64.0.1")
device("a", "other0", "192.168.9.1")
device("b", "ts0", "100.64.0.2")
device("b", "other0", "192.168.9.2")
me = os.getpid()
print(f"/proc/{me}/fd/{namespaces['a']} /proc/{me}/fd/{namespaces['b']}", flush=True)


def command(words):
    what, name = words[0], words[1]
    enter("a")
    if what == "down":
        up(name, False)
    elif what == "up":
        up(name, True)
    elif what == "address":
        address(name, words[2])
    elif what == "again":
        # The same name and address on a new device.
        os.close(devices["a", name])
        device("a", name, words[2])


pending = b""
while True:
    other = {fd: devices["b" if side == "a" else "a", name]
             for (side, name), fd in devices.items()}
    ready, _, _ = select.select([0, *other], [], [])
    if 0 in ready:
        read = os.read(0, 4096)
        if not read:
            sys.exit()
        pending += read
        while b"\n" in pending:
            line, pending = pending.split(b"\n", 1)
            command(line.decode().split())
            print("done", flush=True)
        continue
    for fd in ready:
        try:
            os.write(other[fd], os.read(fd, 65536))
        except OSError:
            # A device that is down takes nothing.
            pass
