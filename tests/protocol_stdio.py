"""Black-box stdio protocol smoke test. Run after `cargo build`."""
import json
import subprocess
import sys

binary = sys.argv[1] if len(sys.argv) > 1 else "target/debug/mcpfs"
p = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.PIPE, text=True, bufsize=1)
def send(obj):
    p.stdin.write(json.dumps(obj) + "\n")
    p.stdin.flush()
    line = p.stdout.readline()
    if not line:
        raise AssertionError("server closed stdout without a response")
    return json.loads(line)

try:
    init = send({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"mcpfs-test","version":"1"}}})
    assert init["result"]["serverInfo"]["name"] == "mcpfs"
    p.stdin.write(json.dumps({"jsonrpc":"2.0","method":"notifications/initialized","params":{}}) + "\n")
    p.stdin.flush()
    tools = send({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}})
    names = {x["name"] for x in tools["result"]["tools"]}
    required = {"list_directory","read_file","write_file","create_file","edit_file","delete_file",
                "create_directory","move_path","copy_file","search_files","search_content","get_metadata"}
    assert required <= names, required - names
    ping = send({"jsonrpc":"2.0","id":3,"method":"ping","params":{}})
    assert ping["result"] == {}
    print("stdio protocol smoke test: PASS")
finally:
    p.stdin.close()
    p.terminate()
    p.wait(timeout=5)
