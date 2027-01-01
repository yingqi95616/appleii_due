#!/usr/bin/env bash
# Build the Rust Apple II emulator and install the binary as ./apple2-rs.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

profile="release"
run_tests=0
clean=0
cargo_extra=()

usage() {
    cat <<'EOF'
Usage: ./build.sh [OPTIONS]

Build apple2-rs and copy the resulting binary to ./apple2-rs.

Options:
  --debug       Build the unoptimized debug binary instead of release
  --release     Build the optimized release binary (default)
  --test        Run `cargo test` before building
  --clean       Run `cargo clean` first
  -h, --help    Show this help
  --            Pass all remaining arguments to `cargo build`
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --debug)   profile="debug"; shift ;;
        --release) profile="release"; shift ;;
        --test)    run_tests=1; shift ;;
        --clean)   clean=1; shift ;;
        -h|--help) usage; exit 0 ;;
        --)        shift; cargo_extra=("$@"); break ;;
        *)
            echo "build.sh: unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if ! command -v cargo >/dev/null 2>&1; then
    echo "build.sh: cargo not found; install Rust from https://rustup.rs/" >&2
    exit 1
fi

if (( clean )); then
    cargo clean
fi

if (( run_tests )); then
    test_args=(test)
    if [[ "$profile" == "release" ]]; then
        test_args+=(--release)
    fi
    cargo "${test_args[@]}"
fi

build_args=(build --message-format=json-render-diagnostics)
if [[ "$profile" == "release" ]]; then
    build_args+=(--release)
fi
if (( ${#cargo_extra[@]} > 0 )); then
    build_args+=("${cargo_extra[@]}")
fi

# Capture Cargo's JSON progress on stdout while diagnostics still go to stderr.
json_log="$(mktemp)"
trap 'rm -f "$json_log"' EXIT

echo "==> cargo ${build_args[*]}"
cargo "${build_args[@]}" >"$json_log"

bin_path="$(
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' "$json_log" | tail -n 1
)"
if [[ -z "$bin_path" || ! -x "$bin_path" ]]; then
    echo "build.sh: could not locate built executable in Cargo output" >&2
    exit 1
fi

tmp_dest="$SCRIPT_DIR/apple2-rs.tmp"
cp "$bin_path" "$tmp_dest"
chmod 755 "$tmp_dest"
mv -f "$tmp_dest" "$SCRIPT_DIR/apple2-rs"

echo "==> Built $SCRIPT_DIR/apple2-rs (${profile})"
