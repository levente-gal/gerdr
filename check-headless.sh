#!/bin/sh
# Check the gerdr with no window (docs/adr/0022): none of the window's
# libraries in it, it builds, and the tests that need no window pass.
set -eu
cd "$(dirname "$0")"

# First word only: the rest of a line has folders and features in it.
libs=$(cargo tree --no-default-features -e no-dev --prefix none --format '{p}')
if found=$(echo "$libs" | cut -d' ' -f1 | sort -u | grep -E 'smithay|wayland|winit'); then
    echo "check-headless: the gerdr with no window takes the window's libraries:" >&2
    echo "$found" >&2
    exit 1
fi

cargo build --no-default-features
cargo test --no-default-features --bin gerdr
echo "check-headless: ok"
