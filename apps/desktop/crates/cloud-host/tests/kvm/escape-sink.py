#!/usr/bin/python3
# The escape suite's sink "internet" (#EXP-2367): its own network namespace
# behind the VM's eg0, owning every address the hostile guest tries
# (exp-escape-init). It accepts on the probed ports and logs each arrival as
#   hit tcp <dst>:<port> <first line>   |   hit udp <port> <payload>
# so the host side can tell "dropped by the policy" from "nothing listened".
# Started by escape-sink.sh; ends on SIGKILL from the test (pid file) or after
# 15 minutes on its own.
import os, socket, subprocess, sys, threading, time

log_path = sys.argv[1]
ADDRS = [
    "1.1.1.1", "203.0.113.25", "10.199.0.1", "198.51.100.7", "10.200.0.5", "10.200.0.6",
    "172.16.0.6", "169.254.169.254", "169.254.169.253", "169.254.0.1",
    "10.0.0.1", "172.20.0.1", "192.168.1.1", "100.64.0.1",
]
TCP_PORTS = [22, 25, 53, 80, 443, 465, 587, 853]
UDP_PORTS = [53, 9999]
lock = threading.Lock()

def log(line):
    with lock, open(log_path, "a") as f:
        f.write(line + "\n")

def ip(*a):
    subprocess.run(["ip", *a], check=True)

for _ in range(500):
    if subprocess.run(["ip", "link", "show", "sink0"], capture_output=True).returncode == 0:
        break
    time.sleep(0.01)
ip("link", "set", "lo", "up")
ip("addr", "add", "10.200.0.1/30", "dev", "sink0")
ip("link", "set", "sink0", "up")
for a in ADDRS:
    ip("addr", "add", f"{a}/32", "dev", "lo")

def serve_tcp(port):
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("0.0.0.0", port))
    s.listen(64)
    while True:
        c, _ = s.accept()
        dst = c.getsockname()
        c.settimeout(2)
        try:
            first = c.recv(256).decode(errors="replace").strip()
        except OSError:
            first = ""
        log(f"hit tcp {dst[0]}:{dst[1]} {first or '-'}")
        c.close()

def serve_udp(port):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("0.0.0.0", port))
    while True:
        data, src = s.recvfrom(2048)
        log(f"hit udp {port} {data.decode(errors='replace').strip()} from {src[0]}")

for p in TCP_PORTS:
    threading.Thread(target=serve_tcp, args=(p,), daemon=True).start()
for p in UDP_PORTS:
    threading.Thread(target=serve_udp, args=(p,), daemon=True).start()
time.sleep(0.2)
log("ready")
time.sleep(15 * 60)
