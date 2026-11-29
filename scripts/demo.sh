#!/usr/bin/env bash
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TMP_DIR="$(mktemp -d -t ebpf_sched_demo_XXXXXX)"
WORKLOAD_PID=""
TARGET_COMM="svm_sleeper"
MIN_SWITCHES=1000

cleanup() {
    if [[ -n "$WORKLOAD_PID" ]] && kill -0 "$WORKLOAD_PID" 2>/dev/null; then
        kill -9 "$WORKLOAD_PID" 2>/dev/null || true
    fi
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

if ! sudo -n true 2>/dev/null; then
    echo "error: passwordless sudo required" >&2
    exit 1
fi

echo "--- Building ebpf-sched-toy ---"
cd "$REPO_DIR"
cargo build

LOADER_BIN="$REPO_DIR/target/debug/ebpf-sched-toy"
if [[ ! -x "$LOADER_BIN" ]]; then
    echo "error: loader binary not found at $LOADER_BIN" >&2
    exit 1
fi

echo "--- Starting sleep workload in background with comm '$TARGET_COMM' ---"
python3 -c "import ctypes,time; ctypes.CDLL(None).prctl(15, b'svm_sleeper', 0, 0, 0); [time.sleep(0.001) for _ in range(2000)]" &
WORKLOAD_PID=$!
echo "Workload running with PID $WORKLOAD_PID and comm '$TARGET_COMM'"

OUTPUT_FILE="$TMP_DIR/loader_output.txt"
echo "--- Running loader with tracepoint sampling ---"
sudo "$LOADER_BIN" --seconds 5 --comm "$TARGET_COMM" --top 5 | tee "$OUTPUT_FILE"

wait "$WORKLOAD_PID" 2>/dev/null || true

echo "--- Verifying assertions ---"
if ! grep -q "Top 5 Processes" "$OUTPUT_FILE"; then
    echo "error: expected top-k process list in output, but was not found" >&2
    exit 1
fi

COMM_LINE=$(grep -E "^COMM $TARGET_COMM switches=[0-9]+" "$OUTPUT_FILE" || true)
if [[ -z "$COMM_LINE" ]]; then
    echo "error: expected line 'COMM $TARGET_COMM switches=<n>', found none" >&2
    exit 1
fi

SWITCHES=$(echo "$COMM_LINE" | sed -E 's/.*switches=([0-9]+)/\1/')

if (( SWITCHES < MIN_SWITCHES )); then
    echo "error: assertion failed: expected switches >= $MIN_SWITCHES for comm '$TARGET_COMM', found $SWITCHES" >&2
    exit 1
fi

echo "ok: workload comm '$TARGET_COMM' recorded $SWITCHES switches (>= $MIN_SWITCHES threshold)"
echo "ok: top-k processes reported successfully"
echo "PASS"
