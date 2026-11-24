#!/usr/bin/env bash
# ==============================================================================
# Termshell (oxshell port) Module Definition — for ~/shell-switcher/shells/
# ==============================================================================

SHELL_ID="termshell-ox"
SHELL_NAME="Termshell (oxshell)"
SHELL_DESC="Termshell on oxshell: Rust core + Lua config, same look, ~1/3 the RAM of Quickshell"
SHELL_CONFIG_DIR="$HOME/.config/niri/shells/termshell-ox"
SHELL_NIRI_CONFIG="$HOME/.config/niri/shells/termshell-ox/config.kdl"
OXSHELL_BIN="${OXSHELL_BIN:-$(command -v oxshell || echo "$HOME/.cargo/bin/oxshell")}"
TERMSHELL_OX_PATTERN='(^|/)oxshell (.* )?-c termshell( |$)'

shell_is_active() {
    pgrep -f -- "$TERMSHELL_OX_PATTERN" >/dev/null 2>&1
}

shell_start() {
    local log_file="$SWITCHER_LOG_DIR/termshell-ox.log"
    mkdir -p "$HOME/.local/state/termshell"
    : > "$log_file"
    setsid "$OXSHELL_BIN" -c termshell >> "$log_file" 2>&1 &
    echo "$!" > "$SWITCHER_RUN_DIR/termshell-ox.pid"
    sleep 1
    shell_is_active
}

shell_stop() {
    "$OXSHELL_BIN" -c termshell msg shell quit >/dev/null 2>&1 || true
    for _ in {1..20}; do
        shell_is_active || break
        sleep 0.1
    done
    pkill -f -- "$TERMSHELL_OX_PATTERN" 2>/dev/null || true
    rm -f "$SWITCHER_RUN_DIR/termshell-ox.pid"
}

shell_restart() {
    shell_stop
    sleep 0.3
    shell_start
}

shell_get_pid() {
    pgrep -f -- "$TERMSHELL_OX_PATTERN" | head -n1
}

shell_logs() {
    tail -f -n 50 "$SWITCHER_LOG_DIR/termshell-ox.log"
}

shell_run_fg() {
    "$OXSHELL_BIN" -c termshell
}
