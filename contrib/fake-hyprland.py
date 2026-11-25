# Fake Hyprland IPC for tests: <rt>/hypr/<sig>/.socket.sock (requests) and .socket2.sock (events).
import json, os, socket, sys, threading, time
rt, sig, log = sys.argv[1], sys.argv[2], open(sys.argv[3], "w", buffering=1)
d = os.path.join(rt, "hypr", sig); os.makedirs(d, exist_ok=True)
st = {"active": 1, "title": "hello", "cls": "kitty"}
listeners = []
def ws():
    return [{"id": i, "name": str(i), "monitor": "winit", "windows": 1 if i == 1 else 0} for i in (1, 2, 3)]
def emit(line):
    for c in list(listeners):
        try: c.sendall((line + "\n").encode())
        except OSError: listeners.remove(c)
def req_server():
    p = os.path.join(d, ".socket.sock")
    if os.path.exists(p): os.unlink(p)
    s = socket.socket(socket.AF_UNIX); s.bind(p); s.listen(8)
    while True:
        c, _ = s.accept()
        data = b""
        while True:
            b = c.recv(4096)
            if not b: break
            data += b
            if not data.startswith(b"j/") and not data.startswith(b"dispatch"): continue
            if len(b) < 4096: break
        cmd = data.decode()
        log.write(cmd + "\n")
        if cmd == "j/workspaces": out = json.dumps(ws())
        elif cmd == "j/monitors": out = json.dumps([{"name": "winit", "focused": True, "activeWorkspace": {"id": st["active"], "name": str(st["active"])}}])
        elif cmd == "j/devices": out = json.dumps({"keyboards": [{"name": "power-button", "main": False, "active_keymap": "English (US)"},
                                                                 {"name": "at-translated-set-2-keyboard", "main": True, "active_keymap": "Czech"}]})
        elif cmd == "j/activewindow": out = json.dumps({"address": "0x1", "class": st["cls"], "title": st["title"]})
        elif cmd.startswith("dispatch workspace "):
            st["active"] = int(cmd.split()[-1]); out = "ok"
            threading.Timer(0.05, lambda: emit(f"workspace>>{st['active']}")).start()
        else: out = "unknown request"
        c.sendall(out.encode()); c.close()
def ev_server():
    p = os.path.join(d, ".socket2.sock")
    if os.path.exists(p): os.unlink(p)
    s = socket.socket(socket.AF_UNIX); s.bind(p); s.listen(8)
    while True:
        c, _ = s.accept(); listeners.append(c)
threading.Thread(target=req_server, daemon=True).start()
threading.Thread(target=ev_server, daemon=True).start()
time.sleep(3)
st["title"] = "renamed title"
emit("activewindow>>kitty,renamed title")
emit("activelayout>>at-translated-set-2-keyboard,German (Neo 2)")
while True: time.sleep(1)
