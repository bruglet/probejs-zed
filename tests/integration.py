"""Run after cargo build --release. Uses a temporary Minecraft tree and loopback fixture."""
import json, os, subprocess, tempfile, threading, time, statistics, shutil
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

binary = Path(os.getenv("PROBEJS_BIN","target/release/probejs-zed.exe" if os.name=="nt" else "target/release/probejs-zed")).resolve()
calls = []
blocked = threading.Event()
release = threading.Event()
ids = [f"pack:item_{n}" for n in range(100000)]

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        calls.append(self.path)
        if self.path.startswith("/api/console/"):
            assert self.headers.get("Authorization") == "Bearer fixture"
        if self.path.endswith("/pack/slow"):
            blocked.set()
            release.wait(2)
        data = {
            "/api/registries": ["minecraft:item"],
            "/api/registries/minecraft/item/keys": ids,
            "/api/tags/minecraft/item/values/c/ores%2Ftin": ["pack:tin"],
            "/api/tags/minecraft/item/keys/pack/tin": ["c:ores/tin"],
            "/api/console/server/warnings": [],
            "/api/console/server/errors": [{"message":"Oops","script_source_lines":[{"source":"a.js","line":4}]}]
        }.get(self.path)
        self.send_response(200 if data is not None else 404)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_POST(self):
        calls.append(self.path)
        assert self.headers.get("Authorization") == "Bearer fixture"
        assert self.path == "/api/reload/server"
        self.send_response(204)
        self.end_headers()

class Client:
    def __init__(self, mode, *flags):
        self.lsp = mode == "lsp"
        self.p = subprocess.Popen([binary,mode,root,*flags], stdin=subprocess.PIPE,stdout=subprocess.PIPE)
        self.seq = 0
        self.request("initialize", {"protocolVersion":"2025-06-18"})

    def send(self, method, params, **kwargs):
        data = json.dumps(dict(jsonrpc="2.0",method=method,params=params,**kwargs)).encode()
        stream = self.p.stdin
        stream.write((f"Content-Length: {len(data)}\r\n\r\n".encode()+data) if self.lsp else data+b"\n")
        stream.flush()

    def read(self):
        stream = self.p.stdout
        if self.lsp:
            n=int(stream.readline().split(b":")[1])
            assert stream.readline()==b"\r\n"
            return json.loads(stream.read(n))
        return json.loads(stream.readline())

    def request(self, method, params):
        self.seq += 1
        self.send(method, params, id=self.seq)
        msg=self.read()
        assert msg.get("id")==self.seq,msg
        return msg["result"]

    def tool(self,name,**args):
        out=self.request("tools/call",dict(name=name,arguments=args))
        assert not out["isError"],out
        return json.loads(out["content"][0]["text"])

    def close(self):
        self.p.stdin.close()
        assert self.p.wait(timeout=3)==0

def run():
    c=Client("mcp")
    tools={t["name"] for t in c.request("tools/list",{})["tools"]}
    assert not tools.intersection({"reload_scripts","run_command"})
    c.send("tools/call",{"name":"run_command","arguments":{"command":"test"}},id=99)
    assert c.read()["error"]["code"]==-32602 and not calls
    assert c.tool("list_registries")["items"]==["minecraft:item"]
    query=dict(registry="minecraft:item",pattern="item_9",limit=3,offset=1)
    assert c.tool("query_registry_objects",**query)["items"]==ids[90:93]
    times=[]
    for _ in range(50):
        start=time.perf_counter()
        assert c.tool("query_registry_objects",**query)["total"]==11111
        times.append((time.perf_counter()-start)*1000)
    assert len(calls)==2
    print(f"100k cached IDs, 50 MCP regex round trips, median {statistics.median(times):.2f} ms")
    assert c.tool("query_tagged_objects",registry="item",id="#c:ores/tin")["items"]==["pack:tin"]
    assert c.tool("runtime_diagnostics",side="server")["items"][0]["locations"][0]["line"]==4
    assert c.tool("get_recipe_json",id="pack:one")["source"]=="local"
    assert c.tool("list_recipes")["items"]==["pack:one"]
    assert c.tool("search_types",side="server",text="ServerEvents")["matches"][0]["line"]==1
    if (binary.parent/"typescript/lib/tsgo").exists() or os.getenv("PROBEJS_TSGO") or shutil.which("tsgo") or shutil.which("tsc"):
        bad=c.tool("check_types",side="server")
        assert not bad["ok"] and "2345" in bad["diagnostics"],bad
        script.write_text('ServerEvents.recipes("ok")')
        good=c.tool("check_types",side="server")
        assert good["ok"],good
        print("Type check caught TS2345 and accepted the fix")
    else:
        print("SKIP type checker unavailable")
    c.close()
    c=Client("mcp","--reload")
    assert c.tool("reload_scripts",side="server")["accepted"]
    c.close()
    subprocess.run([binary,"cli",root,"diagnostics",script],stdout=subprocess.PIPE,check=True)
    c=Client("lsp")
    doc=dict(uri=script.as_uri())
    text='😀 Text.of("Hi")\n"#c:ores/tin"\n"pack:tin"\n"#112233"\n"pack:slow"\n'+"// filler\n"*20000
    c.send("textDocument/didOpen",dict(textDocument=dict(doc,text=text,version=1)))
    assert c.read()["params"]["diagnostics"][0]["range"]["start"]["character"]==3
    def action(row,col):
        return c.request("textDocument/codeAction",dict(textDocument=doc,range={"start":{"line":row,"character":col}}))
    extraction=action(0,6)[0]["edit"]["changes"][doc["uri"]][0]["newText"]
    assert "translate" in extraction
    script.write_text(extraction)
    if shutil.which("fzf"):
        env=dict(os.environ,FZF_DEFAULT_OPTS="--filter=kubejs.message.")
        output=subprocess.check_output([binary,"cli",root,"missing-lang"],env=env)
        assert list(json.loads(output).values())==["Hi"]
        env["FZF_DEFAULT_OPTS"]="--filter=pack:one"
        assert json.loads(subprocess.check_output([binary,"cli",root,"recipe"],env=env))["type"]=="pack:test"
    c.send("textDocument/didChange",dict(textDocument=dict(doc,version=2),contentChanges=[dict(text="forlet")]))
    suggestions=c.request("textDocument/completion",dict(textDocument=doc,position=dict(line=0,character=6)))
    assert suggestions["items"][0]["label"]=="forletof"
    c.send("textDocument/didChange",dict(textDocument=dict(doc,version=3),contentChanges=[dict(text=text)]))
    assert len(c.request("textDocument/documentColor",dict(textDocument=doc)))==1
    command=action(1,2)[0]["command"]
    c.send("workspace/executeCommand",command,id=300)
    edit=c.read()["params"]["edit"]["documentChanges"][0]
    assert edit["textDocument"]["version"]==3 and edit["edits"][0]["newText"]=='["pack:tin"]'
    assert c.read()["id"]==300
    assert "c:ores/tin" in c.request("textDocument/hover",dict(textDocument=doc,position=dict(line=2,character=3)))["contents"]["value"]
    before=len(calls)
    start=time.perf_counter()
    for i in range(1000):
        pos=dict(line=0,character=3)
        c.send("textDocument/didChange",dict(textDocument=dict(doc,version=i+4),contentChanges=[dict(range=dict(start=pos,end=dict(pos,character=4)),text="T")]))
    assert action(0,5) and len(calls)==before
    print(f"20k lines, 1000 incremental changes + action {1000*(time.perf_counter()-start):.1f} ms, zero HTTP")
    c.send("workspace/executeCommand",command,id=301)
    assert c.read()["error"]["code"]==-32602
    c.send("textDocument/hover",dict(textDocument=doc,position=dict(line=4,character=3)),id=302)
    assert blocked.wait(1)
    assert action(0,5) and not release.is_set()
    release.set()
    assert c.read()["id"]==302
    c.close()
    print("MCP, CLI and LSP checks passed")

with tempfile.TemporaryDirectory() as tmp:
    root=Path(tmp)
    server=ThreadingHTTPServer(("127.0.0.1",0),Handler)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    for name,data in {
        "kubejs/config/web_server.json":json.dumps(dict(enabled=True,auth="fixture",port=server.server_port)),
        "kubejs/data/pack/recipe/one.json":'{"type":"pack:test"}',
        ".probe/@side-only/server/index.d.ts":"declare const ServerEvents: {recipes(arg:string):void}",
        "kubejs/server_scripts/jsconfig.json":'{"compilerOptions":{"checkJs":false,"skipLibCheck":true},"include":["*.js","../../.probe/@side-only/server/**/*.d.ts"]}',
        "kubejs/server_scripts/a.js":"ServerEvents.recipes(42)"
    }.items():
        path=root/name
        path.parent.mkdir(parents=True,exist_ok=True)
        path.write_text(data)
    script=root/"kubejs/server_scripts/a.js"
    run()
    server.shutdown()
