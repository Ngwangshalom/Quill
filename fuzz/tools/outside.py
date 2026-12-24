"""Sends broken requests and editor messages to a real Quill, and says when one hurts it.

    python3 fuzz/tools/outside.py path/to/quill folder [seconds] [seed]
"""
import json, pathlib, os, random, socket, subprocess, sys, threading, time

quill, folder = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2])
seconds = float(sys.argv[3]) if len(sys.argv) > 3 else 40
seed = int(sys.argv[4]) if len(sys.argv) > 4 else 1
here = pathlib.Path(__file__).resolve().parent.parent
SERVICE = (here / "targets/service.quill").read_text()
BAD = [b"\0", b"\r\n", b"\n", b"\xff", b"%", b"%a\xc3\xa9", b" ", b":", b"99999999999999999999", b"-1", b"\xf0\x9f\x98\x80",
       b"Transfer-Encoding: chunked\r\n", b"Content-Length: 5\r\n", b"Expect: 100-continue\r\n", b"A" * 9000, b"HTTP/9.9", b"{", b'"']


def mutate(rng, data):
    data = bytearray(data)
    for _ in range(rng.randint(0, 6)):
        at = rng.randint(0, len(data))
        kind = rng.randint(0, 4)
        if kind == 0 and at < len(data):
            data[at] = rng.randint(0, 255)
        elif kind == 1:
            data[at:at + rng.randint(1, 12)] = b""
        elif kind == 2:
            data[at:at] = rng.choice(BAD)
        elif kind == 3:
            data[at:at] = data[at:at + rng.randint(1, 60)]
        else:
            data = data[:at]
    return bytes(data)


REQUESTS = [
    b"GET /hello/Amina%20K HTTP/1.1\r\nHost: a\r\n\r\n",
    b"GET /items/a/b?page=2&x=%41+b HTTP/1.1\r\nHost: a\r\nCookie: session=abc\r\n\r\nGET / HTTP/1.1\r\nHost: a\r\n\r\n",
    b"GET /me HTTP/1.1\r\nHost: a\r\nCookie: session=\"abc\"; a=b\r\n\r\n",
    b'POST /orders HTTP/1.1\r\nHost: a\r\nContent-Length: 48\r\n\r\n{"item": "Pen", "quantity": 3, "price": "2.500"}',
    b'POST /orders HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{"ite\r\n0\r\n\r\n',
    b"OPTIONS * HTTP/1.1\r\nHost: a\r\nOrigin: https://a.b\r\n\r\n",
]


def server():
    (folder / "service.quill").write_text(SERVICE)
    with socket.socket() as free:
        free.bind(("127.0.0.1", 0))
        port = free.getsockname()[1]
    log = open(folder / "server.log", "wb")
    process = subprocess.Popen([quill, "run", "service.quill"], cwd=folder, stdout=log, stderr=log,
                               env={**os.environ, "PORT": str(port), "QUILL_WORKERS": "8"})

    def ask(data, wait=1.0, hang_up=True):
        with socket.create_connection(("127.0.0.1", port), 5) as call:
            call.sendall(data)
            # A caller that stops sending is taken to have left, so it may get no answer.
            if hang_up:
                call.shutdown(socket.SHUT_WR)
            call.settimeout(wait)
            got = b""
            try:
                while part := call.recv(65536):
                    got += part
            except (socket.timeout, ConnectionError):
                pass
            return got

    for _ in range(100):
        try:
            if ask(REQUESTS[0], 0.3, False):
                break
        except OSError:
            time.sleep(0.1)
    end, sent, bad, codes = time.time() + min(seconds, 60), [0], [], {}

    def caller(number):
        rng = random.Random(seed * 1000 + number)
        while time.time() < end and process.poll() is None:
            data = mutate(rng, rng.choice(REQUESTS))
            # A computer has about 16,000 ports for calls, and each is held for a while.
            time.sleep(0.02)
            try:
                got = ask(data, 0.3, rng.random() < 0.5)
            except OSError:
                continue
            sent[0] += 1
            code = got[9:12].decode("latin1") or "none"
            codes[code] = codes.get(code, 0) + 1
            if got and (not got.startswith(b"HTTP/1.") or b" 500 " in got[:20]):
                bad.append((data, got[:200]))

    threads = [threading.Thread(target=caller, args=(n,)) for n in range(6)]
    [t.start() for t in threads]
    [t.join() for t in threads]
    try:
        alive = process.poll() is None and b"Hello, Amina K!" in ask(REQUESTS[0], 2, False)
    except OSError as problem:
        alive = f"no ({problem})"
    process.terminate()
    try:
        ended = process.wait(20)
    except subprocess.TimeoutExpired:
        process.kill()
        ended = "had to be killed"
    log.close()
    said = (folder / "server.log").read_bytes()
    print(f"server: {sent[0]} requests, answers {dict(sorted(codes.items()))}, still answering: {alive}, "
          f"stopped with {ended}, panics: {said.count(b'panicked')}, bad answers: {len(bad)}")
    for case in bad[:5]:
        print("  ", case)
    return alive is True and not bad and b"panicked" not in said and ended == 0


def editor():
    rng = random.Random(seed)
    end, sessions, bad = time.time() + seconds, 0, []

    def message(body):
        return b"Content-Length: %d\r\n\r\n" % len(body) + body

    texts = ["say 1\n", SERVICE, "say \"é😀\" +\n", "x = list 1, 2\nsay x at 0\n", "bring web\nbring nothing\n"]
    while time.time() < end:
        data = b""
        for _ in range(8):
            text = mutate(rng, rng.choice(texts).encode()).decode("utf8", "replace")
            uri = mutate(rng, "file:///tmp/50%aé/a%20b.quill".encode()).decode("utf8", "replace")
            method = rng.choice(["didOpen", "didChange", "didClose"])
            document = {"uri": uri, "text": text}
            body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "textDocument/" + method,
                               "params": {"textDocument": document, "contentChanges": [{"text": text}]}},
                              ensure_ascii=False).encode()
            data += message(mutate(rng, body) if rng.random() < 0.3 else body)
        if rng.random() < 0.2:
            data = mutate(rng, data)
        try:
            done = subprocess.run([quill, "lsp"], input=data, capture_output=True, timeout=10, cwd=folder)
            hurt = done.returncode != 0 or b"panicked" in done.stderr
            why = done.stderr[-300:]
        except subprocess.TimeoutExpired:
            hurt, why = True, b"took more than 10 seconds"
        sessions += 1
        if hurt:
            bad.append(why)
            (folder / f"editor-{len(bad)}").write_bytes(data)
    print(f"editor: {sessions} sessions of 8 messages, hurt: {len(bad)}")
    for why in bad[:5]:
        print("  ", why.decode("utf8", "replace"))
    return not bad


folder.mkdir(parents=True, exist_ok=True)
results = {}
both = [threading.Thread(target=lambda f=f: results.update({f.__name__: f()})) for f in (server, editor)]
[t.start() for t in both]
[t.join() for t in both]
sys.exit(0 if results.get("server") and results.get("editor") else 1)
