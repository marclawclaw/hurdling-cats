#!/usr/bin/env bash
# Runs a command in a network of its own that has loopback and nothing else. ALSO=<IPv4 address> gives loopback that one too,
# for programs that refuse 127.0.0.1.
exec unshare -rn python3 -I -c '
import fcntl, os, socket, struct, sys
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
SIOCSIFFLAGS, SIOCSIFADDR, IFF_UP_RUNNING = 0x8914, 0x8916, 0x41
fcntl.ioctl(s, SIOCSIFFLAGS, struct.pack("16sH14s", b"lo", IFF_UP_RUNNING, b""))
if also := os.environ.get("ALSO"):
    fcntl.ioctl(s, SIOCSIFADDR, struct.pack("16sHH4s8s", b"lo:1", socket.AF_INET, 0, socket.inet_aton(also), b""))
os.execvp(sys.argv[1], sys.argv[1:])' "$@"
