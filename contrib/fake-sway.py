# Fake sway IPC for tests: python3 fake-sway.py SOCKET_PATH LOG
# Speaks the i3-ipc framing: RUN_COMMAND, GET_WORKSPACES, SUBSCRIBE, GET_OUTPUTS, GET_TREE;
# "workspace number N" moves the focus and emits a workspace event; after 3 s a window
# title event arrives.
import json, os, socket, struct, sys, threading, time
path, log = sys.argv[1], open(sys.argv[2], "w", buffering=1)
if os.path.exists(path): os.unlink(path)
st = {"ws": 1, "title": "hello"}
conns = []
def frame(ty, obj): b = json.dumps(obj).encode(); return b"i3-ipc" + struct.pack("=II", len(b), ty) + b
def workspaces(): return [{"num": i, "name": str(i), "output": "winit", "focused": i == st["ws"], "visible": i == st["ws"]} for i in (1, 2, 3)]
def tree():
    leaf = {"id": 7, "type": "con", "focused": True, "name": st["title"], "app_id": "foot", "pid": 123, "nodes": []}
    return {"id": 1, "type": "root", "focused": False, "nodes": [{"id": 2, "type": "workspace", "focused": False, "nodes": [leaf]}]}
def emit(ty, obj):
    for c in list(conns):
        try: c.sendall(frame(0x80000000 | ty, obj))
        except OSError: conns.remove(c)
def serve(c):
    conns.append(c)
    while True:
        h = b""
        while len(h) < 14:
            b = c.recv(14 - len(h))
            if not b: return
            h += b
        n, ty = struct.unpack("=II", h[6:14])
        body = b""
        while len(body) < n: body += c.recv(n - len(body))
        log.write(f"{ty} {body.decode()}\n")
        if ty == 0:
            cmd = body.decode()
            if cmd.startswith("workspace number "):
                st["ws"] = int(cmd.split()[-1])
                threading.Timer(0.05, lambda: emit(0, {"change": "focus", "current": {"num": st["ws"], "name": str(st["ws"])}})).start()
            c.sendall(frame(0, [{"success": True}]))
        elif ty == 1: c.sendall(frame(1, workspaces()))
        elif ty == 2: c.sendall(frame(2, {"success": True}))
        elif ty == 3: c.sendall(frame(3, [{"name": "winit", "active": True}]))
        elif ty == 4: c.sendall(frame(4, tree()))
s = socket.socket(socket.AF_UNIX); s.bind(path); s.listen(8)
def late():
    time.sleep(3); st["title"] = "renamed title"
    emit(3, {"change": "title", "container": {"id": 7, "name": st["title"], "app_id": "foot", "pid": 123}})
threading.Thread(target=late, daemon=True).start()
while True:
    c, _ = s.accept(); threading.Thread(target=serve, args=(c,), daemon=True).start()
