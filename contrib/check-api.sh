#!/usr/bin/env bash
# Compare the ox.* functions that exist at runtime with types/ox.lua.
# Needs the nested sandbox (contrib/nested.sh start). Exit 1 on differences.
set -euo pipefail
cd "$(dirname "$0")/.."
SB=${OXSHELL_SANDBOX:-/tmp/oxshell-sb-$(id -u)}
cfg="$SB/api-probe"
mkdir -p "$cfg" && echo 'ox.every(60000, function() end)' > "$cfg/shell.lua"
contrib/nested.sh run -p "$cfg" >/dev/null
for _ in $(seq 60); do contrib/nested.sh msg -p "$cfg" msg shell ping >/dev/null 2>&1 && break; sleep 0.5; done
contrib/nested.sh msg -p "$cfg" msg shell eval 'local t = {} for k, v in pairs(ox) do if type(v) == "function" then t[#t+1] = "ox." .. k elseif type(v) == "table" then for k2, v2 in pairs(v) do if type(v2) == "function" then t[#t+1] = "ox." .. k .. "." .. k2 end end end end table.sort(t) return table.concat(t, " ")' >"$SB/runtime_api.txt"
contrib/nested.sh msg -p "$cfg" msg shell quit >/dev/null 2>&1 || true
python3 - "$SB/runtime_api.txt" <<'PY'
import re, sys
rt = set(open(sys.argv[1]).read().split())
ty = open("types/ox.lua").read()
annot = set(re.findall(r"^function (ox\.[\w.]+)", ty, re.M)) | set(re.findall(r"^(ox\.[\w.]+) = ", ty, re.M))
skip = ("ox.ease.", "ox.te.", "ox.json.")
missing = sorted(n for n in rt if n not in annot and not n.split(".")[1].startswith("_") and not n.startswith(skip))
print("not annotated:", missing or "none")
sys.exit(1 if missing else 0)
PY
