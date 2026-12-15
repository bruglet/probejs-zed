"""Linux-only stdio benchmark. This does not measure editor frame time."""
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

binary = Path(os.environ.get("PROBEJS_BIN", "target/release/probejs-zed")).resolve()


def send(method, params, request=False):
    payload = {"jsonrpc": "2.0", "method": method, "params": params}
    if request:
        payload["id"] = 1
    data = json.dumps(payload).encode()
    proc.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
    proc.stdin.flush()
    if request:
        assert receive()["id"] == 1


def receive():
    size = int(proc.stdout.readline().split(b":")[1])
    assert proc.stdout.readline() == b"\r\n"
    return json.loads(proc.stdout.read(size))


def rss():
    fields = Path(f"/proc/{proc.pid}/status").read_text().split("VmRSS:")[1]
    return round(int(fields.split()[0]) / 1024, 2)


def ticks():
    return sum(map(int, Path(f"/proc/{proc.pid}/stat").read_text().split()[13:15]))


with tempfile.TemporaryDirectory() as tmp:
    with subprocess.Popen([binary, "lsp", tmp], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        send("initialize", {}, True)
        print("Ready RSS MiB:", rss())
        file = Path(tmp)/"kubejs/server_scripts/a.js"
        file.parent.mkdir(parents=True)
        file.write_text("let item = 'pack:tin'\n" * 20000)
        doc = {"uri": file.as_uri()}
        send("textDocument/didOpen", {"textDocument": dict(doc, version=1, text=file.read_text())})
        assert receive()["method"] == "textDocument/publishDiagnostics"
        print("20k lines RSS MiB:", rss())
        initial = ticks()
        time.sleep(3)
        print("3s idle CPU seconds:", (ticks()-initial)/os.sysconf("SC_CLK_TCK"))
        samples = []
        position = {"line": 10000, "character": 4}
        for i in range(1000):
            change = {"range": {"start": position, "end": dict(position, character=5)}, "text": "is"[i%2]}
            start = time.perf_counter_ns()
            send("textDocument/didChange", {"textDocument":dict(doc, version=i+2), "contentChanges":[change]})
            send("textDocument/completion", {"textDocument":doc, "position":dict(position, character=5)}, True)
            samples.append((time.perf_counter_ns()-start)/1e6)
        print("Edit + completion round trip ms, median and p95:",
              round(statistics.median(samples), 3), round(sorted(samples)[949], 3))
        proc.stdin.close()
        assert proc.wait(timeout=3) == 0
