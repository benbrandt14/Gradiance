"""S-9 agent round trip through the stub MCP server: an agent-written scene ->
check -> three queries, run twice; receipts must be bit-identical."""
import json, subprocess, sys
GX = sys.argv[1] if len(sys.argv) > 1 else "target/release/gx"

CALLS = [
    {"op": "point", "args": [0, 0], "kwargs": {"ground": True, "name": "O"}},
    {"op": "point", "args": [0.4, 0], "kwargs": {"ground": True, "name": "Q"}},
    {"op": "point", "args": [0.1, 0], "kwargs": {"name": "A"}},
    {"op": "point", "args": [0.36, 0.296], "kwargs": {"name": "B"}},
    {"op": "point", "args": [0.2, 0.25], "kwargs": {"name": "P"}},
    {"op": "bar", "args": ["O", "A"], "kwargs": {"name": "crank"}},
    {"op": "bar", "args": ["A", "B"], "kwargs": {"length": 0.35}},
    {"op": "bar", "args": ["B", "Q"], "kwargs": {"length": 0.3}},
    {"op": "bar", "args": ["A", "P"]},
    {"op": "bar", "args": ["B", "P"]},
    {"op": "driver", "args": ["crank"]},
    {"op": "make-bodies", "kwargs": {"width": 0.02}},
]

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
    out["dry_run"] = tool("batch", calls=CALLS, dry_run=True)
    out["execute"] = tool("batch", calls=CALLS)
    out["check"] = tool("query", op="check")
    out["grashof"] = tool("query", op="grashof")
    out["range"] = tool("query", op="range-of-motion")
    body = out["execute"]["scene_hash"]
    out["rollout"] = tool("query", op="rollout", kwargs={"duration": 2, "record": ["P"]})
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
