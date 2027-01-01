#!/usr/bin/env python3
"""Measures how an image split over Logos Chat messages gets across: pieces lost, the time it takes, and how many
pieces really went through the mixnet.

  measure.py                 on the public network logos.dev
  measure.py --network logos.test     there, each sender needs an RLN membership, which this doesn't get: it may not send
  measure.py --local         on a network of this computer alone, to try the script; says nothing of the real one
  measure.py --images 5 --kb 40 --chars 1300 --gap 0 --wait 120

Two people with throwaway accounts chat with each other, both on this computer. Each runs our fork of Logos' chat module, at
the version that Hurdling Cats uses, without Basecamp and without Hurdling Cats. One sends the other random text, in
as many messages as the images have pieces. A piece is as large as fits the mixnet, which is measured first. Everything is in a directory in /tmp, which is deleted at the end, and no
Basecamp, account or chat on this computer is touched. The result is printed, and kept in target/logos-images/.

With a public network, this computer's IP address shows to the nodes of that network, as with any use of Logos Chat there,
and the two accounts stay in Logos' public contact registry. Needs Linux, Nix with flakes, and the internet.
"""
import argparse, base64, datetime, json, math, os, re, secrets, shutil, signal, socket, statistics, subprocess, sys, tempfile, threading, time
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
OUT = REPO / "target/logos-images"
MODULES = ("phi_chat_module", "delivery_module", "rln_module", "rln_lez_module", "membership_allocation_client_module")
CLI = "github:logos-co/logos-logoscore-cli/fab1aa761b2f3ac728d487a7c9c35a28fb8ab3b9#ctl"  # 0.4.0, as in verify-hurdling-cats
RUN = secrets.token_hex(4)
ENVELOPE = 100  # Bytes of a piece that a typed message and the piece's number, count and hash take. A guess, on the high side.
# Node key, peer id, mix key and its public half. Test keys that Logos publishes, from logos-delivery's simulations/mixnet.
LOCAL = [
    ("f98e3fba96c32e8d1967d460f1b79457380e1a895f7971cecc8528abe733781a", "16Uiu2HAmPiEs2ozjjJF2iN2Pe2FYeMC9w4caRHKYdLdAfjgbWM6o", None, None),
    ("09e9d134331953357bd38bbfce8edb377f4b6308b4f3bfbe85c610497053d684", "16Uiu2HAmLtKaFaSWDohToWhWUZFLtqzYZGPFuXwKrojFVF6az5UF",
     "c86029e02c05a7e25182974b519d0d52fcbafeca6fe191fbb64857fb05be1a53", "9231e86da6432502900a84f867004ce78632ab52cd8e30b1ec322cd795710c2a"),
    ("ed54db994682e857d77cd6fb81be697382dc43aa5cd78e16b0ec8098549f860e", "16Uiu2HAmTEDHwAziWUSz6ZE23h5vxG2o4Nn7GazhMor4bVuMXTrA",
     "b858ac16bbb551c4b2973313b1c8c8f7ea469fca03f1608d200bbf58d388ec7f", "275cd6889e1f29ca48e5b9edb800d1a94f49f13d393a0ecf1a07af753506de6c"),
    ("42f96f29f2d6670938b0864aced65a332dcf5774103b4c44ec4d0ea4ef3c47d6", "16Uiu2HAmPwRKZajXtfb1Qsv45VVfRZgK3ENdfmnqzSrVm3BczF6f",
     "d8bd379bb394b0f22dd236d63af9f1a9bc45266beffc3fbbe19e8b6575f2535b", "e0ed594a8d506681be075e8e23723478388fb182477f7a469309a25e7076fc18"),
    ("3ce887b3c34b7a92dd2868af33941ed1dbec4893b054572cd5078da09dd923d4", "16Uiu2HAmRhxmCHBYdXt1RibXrjAUNJbduAhzaTHwFCZT4qWnqZAu",
     "780fff09e51e98df574e266bf3266ec6a3a1ddfcf7da826a349a29c137009d49", "8fd7a1a7c19b403d231452a9b1ea40eb1cc76f455d918ef8980e7685f9eeeb1f"),
]


class Failed(Exception):
    pass


def sh(*args, **kw):
    done = subprocess.run(args, capture_output=True, text=True, **kw)
    if done.returncode:
        raise Failed(f"{' '.join(args[:6])}: {(done.stderr or done.stdout).strip()[-600:]}")
    return done.stdout.strip()


def build():
    print("Building, or fetching what Logos has built.", flush=True)
    (OUT / "builds").mkdir(parents=True, exist_ok=True)
    refs = {m: f"git+file://{REPO}?dir=protocols/logos/adapter#{m}-lgx" for m in MODULES} | {"logosctl": CLI}
    for name, ref in refs.items():
        sh("nix", "build", "--accept-flake-config", ref, "-o", str(OUT / "builds" / name))


class Daemon:
    """Logos without a window, in a home of its own."""

    def __init__(self, root, name, module, env=None):
        self.home = root / name
        self.home.mkdir()
        keep = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "LC_ALL", "USER", "LOGNAME", "NIX_SSL_CERT_FILE")}
        self.env = keep | {"HOME": str(self.home), "TMPDIR": str(root / "tmp"), "HC_MEASURE_RUN": RUN} | (env or {})
        self.ctl("daemon", "start", "--detach")
        for m in MODULES:
            package, = (OUT / "builds" / m).glob("*.lgx")
            self.ctl("install", str(package), "-y")
        self.ctl("module", "load", module)

    def ctl(self, *args):
        return sh(str(OUT / "builds/logosctl/bin/logosctl"), "--json", "--config-dir", str(self.home / "logos"), *args,
                  cwd=self.home, env=self.env, timeout=120)

    def call(self, module, method, *args):
        reply = json.loads(self.ctl("call", module, method, *args)).get("result")
        try:
            reply = json.loads(reply) if isinstance(reply, str) else reply
        except ValueError:
            pass
        if isinstance(reply, dict) and reply.get("success") is False:
            raise Failed(f"{self.home.name}: {method}: {reply.get('error')}")
        return reply["value"] if isinstance(reply, dict) and "success" in reply else reply


class Person(Daemon):
    def __init__(self, root, name, config, env):
        self.log = root / f"{name}.delivery.log"
        config = json.loads(json.dumps(config))
        # Its debug log is the only place that says if a message went through the mixnet.
        config["messagingOverrides"] |= {"logLevel": "DEBUG", "logFormat": "JSON", "logOutput": str(self.log)}
        path = root / f"{name}.json"
        path.write_text(json.dumps(config))
        super().__init__(root, name, "phi_chat_module", env | {"LOGOS_CHAT_DELIVERY_CONFIG_PATH": str(path)})

    def chat(self, method, *args):
        return self.call("phi_chat_module", method, *args)

    def connect(self):
        self.chat("init", "json:" + json.dumps({"delivery_preset": "logos.dev"}))
        until("not online", lambda: self.chat("status")["delivery_state"] == "online", 180)
        self.address = self.chat("get_address")

    def lines(self, since=0):
        with open(self.log, errors="replace") as f:
            f.seek(since)
            for line in f:
                try:
                    yield json.loads(line)
                except ValueError:
                    pass


def until(what, test, seconds):
    deadline = time.time() + seconds
    while not (got := test()):
        if time.time() > deadline:
            raise Failed(f"after {seconds} s: {what}")
        time.sleep(0.5)
    return got


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def registry(port):
    """What Logos' contact registry does: keeps what accounts publish. The same stand-in as in verify-hurdling-cats."""
    from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
    held = {}

    class Handler(BaseHTTPRequestHandler):
        def answer(self, code, body=b""):
            self.send_response(code)
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            self.answer(200, held[self.path]) if self.path in held else self.answer(404)

        def do_POST(self):
            body = self.rfile.read(int(self.headers["content-length"]))
            held[self.path + ("/" + json.loads(body)["device_id"] if self.path == "/v0/keypackage" else "")] = body
            self.answer(200)

        def log_message(self, *_):
            pass
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


def stop():
    """Ends what this run started, children included: they carry its id in their environment."""
    def mine():
        for d in Path("/proc").glob("[0-9]*"):
            try:
                if f"HC_MEASURE_RUN={RUN}".encode() in (d / "environ").read_bytes().split(b"\0") and int(d.name) != os.getpid():
                    yield int(d.name)
            except OSError:
                pass
    for sig, seconds in ((signal.SIGTERM, 10), (signal.SIGKILL, 5)):
        for pid in mine():
            try:
                os.kill(pid, sig)
            except ProcessLookupError:
                pass
        deadline = time.time() + seconds
        while list(mine()) and time.time() < deadline:
            time.sleep(0.2)


def text(tag, chars):
    """As many bytes as a piece has. It is text, because released versions of Logos Chat send nothing else."""
    head = f"{RUN} {tag} "
    return head + base64.b64encode(secrets.token_bytes(chars)).decode()[:chars - len(head)]


def local_network(root):
    """A contact registry and five nodes of Logos' delivery module: one to meet at that keeps messages, four that mix."""
    port = free_port()
    registry(port)
    ports = [free_port() for _ in LOCAL]
    address = [f"/ip4/127.0.0.1/tcp/{p}/p2p/{peer}" for p, (_, peer, _, _) in zip(ports, LOCAL)]
    common = {"clusterId": 198, "numShardsInCluster": 8, "discv5Discovery": False, "nat": "none", "mixAllowAllAddresses": True, "logLevel": "ERROR"}
    mixers = [f"{a}:{public}" for a, (*_, public) in zip(address, LOCAL) if public]
    for n, (node_key, _, mix_key, _) in enumerate(LOCAL):
        own = {"nodekey": node_key, "tcp-port": ports[n], "entryNodes": address[:n]}
        own |= {"mix": True, "mixkey": mix_key, "mixnode": [m for m in mixers if not m.startswith(address[n])]} if mix_key else {"store": True}
        node = Daemon(root, f"node{n}", "delivery_module")
        node.call("delivery_module", "createNode", json.dumps({"mode": "Core", "messagingOverrides": common | own}))
        node.call("delivery_module", "start")
    people = common | {"entryNodes": address, "storenode": address[0], "anonymityLevel": "Preferred", "mixnode": mixers}
    return {"mode": "Core", "messagingOverrides": people}, {"LOGOS_CHAT_CONTACT_REGISTRY_URL": f"http://127.0.0.1:{port}"}


def routes(person, since):
    """How many of the messages that left since then went each way. A message that is tried twice counts where it got through."""
    way = {}
    for line in person.lines(since):
        said = re.fullmatch(r"Message propagated via (Mix|Relay|Lightpush)", line.get("msg", ""))
        if said:
            way[line.get("msgHash")] = "mixnet" if said[1] == "Mix" else "direct"
    return {k: list(way.values()).count(k) for k in ("mixnet", "direct")}


def measure(options, root, report):
    config, env = local_network(root) if options.local else ({"mode": "Core", "preset": options.network, "messagingOverrides": {}}, {})
    alice, bob = Person(root, "alice", config, env), Person(root, "bob", config, env)
    for person in (alice, bob):
        person.connect()
        print(f"{person.home.name} is online.", flush=True)
    chat = alice.chat("create_conversation", bob.address)
    # Each message names up to the last ten before it, 135 bytes each, so only after ten does it have its full size.
    for n in range(11):
        alice.chat("send_message", chat, text(f"hello/{n}", 100))
    got = lambda: {m["content"]: m["timestamp_ms"] for c in bob.chat("list_conversations") for m in bob.chat("get_messages", c["convo_id"]) if not m["from_self"]}
    until("bob didn't get the first messages", lambda: len(got()) == 11, 120)
    time.sleep(options.settle)

    # One that can't fit: the log then has its size on the wire and the limit.
    since = alice.log.stat().st_size
    alice.chat("send_message", chat, text("too-large", 6000))
    large = lambda: next((l for l in alice.lines(since) if l.get("msg", "").startswith("Message too large for mix")), None)
    try:
        line = until("the log doesn't say that 6,000 characters are too large for the mixnet", large, 30)
        report["largest_text_for_mixnet"] = int(line["limit"]) - (int(line["size"]) - 6000)
    except Failed as e:
        report["largest_text_for_mixnet"] = None
        print(e, flush=True)
    time.sleep(3)  # So that it has left before the first image is counted.
    chars = options.chars or (report["largest_text_for_mixnet"] or 1300) - 50
    count = math.ceil(options.kb * 1024 / (chars - ENVELOPE))
    report |= {"chars": chars, "pieces": count}
    print(f"{options.kb} KB in {count} pieces of {chars} bytes.", flush=True)

    for n in range(options.images):
        pieces = [text(f"{n}/{i}", chars) for i in range(count)]
        since, start, refused = alice.log.stat().st_size, time.time(), []
        for piece in pieces:
            try:
                alice.chat("send_message", chat, piece)
            except Failed as e:
                refused.append(str(e))
            time.sleep(options.gap)
        sent = time.time() - start
        here = {}
        while len(here) < len(pieces) and time.time() < start + sent + options.wait:
            time.sleep(1)
            here = {t: at for t, at in got().items() if t in pieces}
        if len(here) == len(pieces):
            time.sleep(3)  # For the log to say how the last ones went.
        arrived = [here[p] / 1000 - start for p in pieces if p in here]
        image = {"pieces": len(pieces), "arrived": len(here), "refused": refused, "handed_over_s": round(sent, 1),
                 "first_s": round(min(arrived), 1) if arrived else None, "last_s": round(max(arrived), 1) if arrived else None,
                 "out_of_order": sum(b < a for a, b in zip(arrived, arrived[1:])), "ways": routes(alice, since)}
        report["images"].append(image)
        print(f"image {n + 1}: {image['arrived']} of {image['pieces']} pieces, the last after {image['last_s']} s, "
              f"{image['out_of_order']} out of order, {image['ways']['mixnet']} by mixnet, {image['ways']['direct']} direct", flush=True)
        if refused:
            print(f"  {len(refused)} were refused: {refused[0]}", flush=True)


def main():
    parse = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parse.add_argument("--local", action="store_true")
    parse.add_argument("--network", choices=("logos.dev", "logos.test"), default="logos.dev")
    parse.add_argument("--images", type=int, default=5)
    parse.add_argument("--kb", type=int, default=40, help="the size of an image")
    parse.add_argument("--chars", type=int, help="bytes in a piece; if not given, 50 less than what fits the mixnet")
    parse.add_argument("--gap", type=float, default=0, help="seconds between pieces")
    parse.add_argument("--wait", type=int, default=120, help="seconds after the last one is sent until a missing piece counts as lost")
    parse.add_argument("--settle", type=int, default=20, help="seconds for the nodes to find each other first")
    parse.add_argument("--keep", action="store_true", help="keep the directory in /tmp, with all logs")
    options = parse.parse_args()
    report = {"at": datetime.datetime.now().astimezone().isoformat(timespec="seconds"), "network": "local" if options.local else options.network,
              "options": vars(options), "images": []}
    root = Path(tempfile.mkdtemp(prefix="hc-measure-"))
    (root / "tmp").mkdir()
    bad = None
    try:
        build()
        measure(options, root, report)
    except (Failed, subprocess.TimeoutExpired, KeyboardInterrupt) as e:
        bad = report["failed"] = str(e) or "stopped"
    finally:
        stop()
        if options.keep:
            print(f"Logs: {root}")
        else:
            shutil.rmtree(root, ignore_errors=True)
    images = report["images"]
    if images:
        whole = [i["last_s"] for i in images if i["arrived"] == i["pieces"]]
        sent, arrived = (sum(i[k] for i in images) for k in ("pieces", "arrived"))
        report["lost"] = sent - arrived
        print(f"\n{len(whole)} of {len(images)} images arrived whole" + (f", in {statistics.median(whole)} s (median)" if whole else "") +
              f". {sent - arrived} of {sent} pieces were lost.")
    if report.get("largest_text_for_mixnet"):
        print(f"The longest text that fits the mixnet: {report['largest_text_for_mixnet']} characters.")
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"{report['network']}-{RUN}.json"
    path.write_text(json.dumps(report, indent=2) + "\n")
    print(f"Written to {path}")
    if bad:
        sys.exit(f"FAILED: {bad}")


if __name__ == "__main__":
    main()
