"""S-9 agent round trip through the stub MCP server: an agent-written scene ->
check -> three queries, run twice; receipts must be bit-identical."""
import json, subprocess, sys
GX = sys.argv[1] if len(sys.argv) > 1 else "target/release/gx"

SCENE = r'''
(define o (point 0 0 #:ground #t #:name "O"))
(define q (point 0.4 0 #:ground #t #:name "Q"))
(define a (point 0.1 0 #:name "A"))
(define b (point 0.36 0.296 #:name "B"))
(define p (point 0.2 0.25 #:name "P"))
(define crank (bar o a #:name "crank"))
(bar a b #:length 0.35) (bar b q #:length 0.3) (bar a p) (bar b p)
(driver crank)
(make-bodies #:width 0.02)
'''

def session():
    proc = subprocess.Popen([GX, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    n = [0]
    def rpc(method, params=None):
        n[0] += 1
        proc.stdin.write(json.dumps({"jsonrpc": "2.0", "id": n[0], "method": method, "params": params or {}}) + "\n")
        proc.stdin.flush()
        return json.loads(proc.stdout.readline())
    def tool(name, **args):
        r = rpc("tools/call", {"name": name, "arguments": args})["result"]
        return r.get("structuredContent", r)
    rpc("initialize")
    tools = [t["name"] for t in rpc("tools/list")["result"]["tools"]]
    out = {"tools": tools}
    out["dry_run"] = tool("execute", lisp=SCENE, dry_run=True)
    out["execute"] = tool("execute", lisp=SCENE)
    out["check"] = tool("query", op="check")
    out["grashof"] = tool("query", op="grashof")
    out["range"] = tool("query", op="range-of-motion")
    body = out["execute"]["scene_hash"]
    out["rollout"] = tool("query", op="rollout", args="#:duration 2 #:record (P)")
    proc.stdin.close(); proc.wait()
    return out

a, b = session(), session()
for k in ("check", "grashof", "range", "rollout"):
    ra, rb = dict(a[k]), dict(b[k])
    for r in (ra, rb):
        if isinstance(r.get("result"), dict):
            r["result"] = {x: y for x, y in r["result"].items() if x not in ("ms", "wall_ms")}
    print(f"{k:8s} evaluator={a[k].get('evaluator')!s:22s} assumed={len(a[k].get('assumed', []))} identical_across_runs={ra == rb}")
print("tools:", a["tools"])
print("dry_run would_commit:", a["dry_run"]["would_commit"], "check.mobility:", a["dry_run"]["check"]["mobility"])
print("grashof:", a["grashof"]["result"]["class"], "transmission:", [round(x, 1) for x in a["grashof"]["result"]["transmission_deg"]])
print("rollout hashes:", a["rollout"]["provenance"]["state_hashes_per_s"], "==", b["rollout"]["provenance"]["state_hashes_per_s"])
print("journal:", a["execute"]["journal"][:160], "...")
