#!/usr/bin/env bash
# Install oxshell + the termshell port side by side with the Quickshell version.
# Nothing existing is modified: everything new is called termshell-ox.
#
#   1. cargo install oxshell              -> ~/.cargo/bin/oxshell
#   2. ~/.config/oxshell/termshell        -> symlink to examples/termshell
#   3. ~/.local/bin/termshell-ox          -> the CLI (panels, theme, audio, ...)
#   4. ~/.config/niri/shells/termshell-ox -> copy of shells/termshell with binds
#                                            calling `termshell-ox` instead of `termshell`
#   5. ~/shell-switcher/shells/termshell-ox.sh (if the switcher exists)
#
# Then:  s switch termshell-ox     (or: oxshell -c termshell)
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
say() { printf '\033[1;32m==>\033[0m %s\n' "$*"; }

say "building + installing oxshell"
cargo install --path "$here" --locked --quiet

say "linking config ~/.config/oxshell/termshell"
mkdir -p "$HOME/.config/oxshell"
if [ ! -e "$HOME/.config/oxshell/termshell" ]; then
    ln -s "$here/examples/termshell" "$HOME/.config/oxshell/termshell"
fi

say "installing ~/.local/bin/termshell-ox"
mkdir -p "$HOME/.local/bin"
install -m 755 "$here/examples/termshell/termshell-ox" "$HOME/.local/bin/termshell-ox"

src="$HOME/.config/niri/shells/termshell"
dst="$HOME/.config/niri/shells/termshell-ox"
if [ -d "$src" ] && [ ! -e "$dst" ]; then
    say "creating niri config $dst"
    cp -r "$src" "$dst"
    sed -i 's/spawn "termshell"/spawn "termshell-ox"/g' "$dst"/*.kdl
fi

if [ -d "$HOME/shell-switcher/shells" ] && [ ! -e "$HOME/shell-switcher/shells/termshell-ox.sh" ]; then
    say "registering with shell-switcher"
    install -m 644 "$here/contrib/shell-switcher/termshell-ox.sh" "$HOME/shell-switcher/shells/termshell-ox.sh"
fi

say "done — try:  oxshell -c termshell   or   s switch termshell-ox"
