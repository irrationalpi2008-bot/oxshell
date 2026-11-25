#!/usr/bin/env bash
# Screenshot regression for static examples, inside the nested sandbox.
#   contrib/nested.sh start        # once
#   contrib/regress.sh             # compare against tests/golden/*.png
#   contrib/regress.sh --update    # accept the current rendering
# Each case crops the example's panel (fixed position) so the nested window
# size doesn't matter. Pass = at most 0.2 % of pixels differ by more than 8.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
N=contrib/nested.sh
SB=${OXSHELL_SANDBOX:-/tmp/oxshell-sb-$(id -u)}
update=${1:-}
# other shells in the sandbox (exclusive zones!) shift panels: refuse
others=$(XDG_RUNTIME_DIR="$SB/run" target/release/oxshell list 2>/dev/null || true)
if [ -n "$others" ]; then
  echo "regress.sh: other oxshell instances are running in the sandbox ($others); stop them first" >&2
  exit 2
fi
# name | example | crop x0,y0,x1,y1 | optional pointer action before the shot
cases=(
  "render|examples/render|40,40,560,370|"
  "widgets|examples/widgets|40,40,500,680|"
  "windows-menu|examples/windows|0,0,400,240|click 40 14"
  "settings|examples/settings|0,0,480,420|"
  "drawing|examples/drawing|40,40,560,370|"
)
fail=0
for c in "${cases[@]}"; do
  IFS='|' read -r name ex crop action <<<"$c"
  $N run -p "$ex" >/dev/null
  for _ in $(seq 60); do $N msg -p "$ex" msg shell ping >/dev/null 2>&1 && break; sleep 0.5; done
  sleep 1
  if [ -n "$action" ]; then $N pointer $action >/dev/null; sleep 1; fi
  $N pointer move 900 1000 >/dev/null   # no hover effects
  sleep 1
  $N shot "$SB/regress-$name.png" >/dev/null
  $N msg -p "$ex" msg shell quit >/dev/null 2>&1 || true
  sleep 0.5
  python3 - "$SB/regress-$name.png" "tests/golden/$name.png" "$crop" "$update" <<'PY' || fail=1
import sys
from PIL import Image, ImageChops
shot, gold, crop, update = sys.argv[1], sys.argv[2], tuple(int(v) for v in sys.argv[3].split(",")), sys.argv[4]
img = Image.open(shot).convert("RGB").crop(crop)
if update == "--update":
    img.save(gold); print(f"updated {gold}"); sys.exit(0)
ref = Image.open(gold).convert("RGB")
if ref.size != img.size:
    print(f"FAIL {gold}: size {img.size} vs {ref.size}"); sys.exit(1)
d = ImageChops.difference(img, ref).convert("L")
bad = sum(d.histogram()[9:])
share = bad / (img.size[0] * img.size[1])
print(f"{'ok  ' if share <= 0.002 else 'FAIL'} {gold}: {bad} px differ ({share:.4%})")
if share > 0.002:
    img.save(shot.replace(".png", "-actual.png")); sys.exit(1)
PY
done
exit $fail
