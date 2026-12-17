#!/usr/bin/env bash
# Runs the checks of one part of the project, or all of them.
# Usage: tools/accept.sh lint|value|regex|ext|format|parser|suite [group...]|precision|e2e|all
set -uo pipefail
cd "$(dirname "$0")/.."
T=${CARGO_TARGET_DIR:-target}
fail=0
run() { "$@" || { echo "FAILED: $*"; fail=1; }; }
crate() { # format, lints, tests, documentation and no unsafe code
	run cargo fmt -p "$1" --check
	run cargo clippy -q -p "$1" --all-targets --locked -- -D warnings
	run cargo test -q -p "$1" --locked
	grep -rq 'forbid(unsafe_code)' "crates/$1/src" || grep -q 'unsafe_code = "forbid"' Cargo.toml || { echo "$1: unsafe code is not forbidden"; fail=1; }
}
bin() { mkdir -p bin; cargo build -q --release --locked -p "$1" && cp "$T/release/$2" "bin/$2" || exit 1; }
cli() { bin jsonata-cli jsonata; }
what=${1:-all}; shift || true
case $what in
lint) run cargo fmt --all --check; run cargo clippy -q --workspace --all-targets --locked -- -D warnings; run cargo test -q --workspace --locked ;;
value|regex|ext|format) crate "jsonata-$what" ;;
parser) crate jsonata-parser; cli; run node tools/check-ast.mjs bin/jsonata "$@" ;;
suite) cli; run node tools/check-suite.mjs bin/jsonata "$@" ;;
precision) cli; run node tools/check-precision.mjs bin/jsonata ;;
e2e) crate jsonatad; bin jsonatad jsonatad; run node tools/e2e.mjs bin/jsonatad ;;
all) "$0" lint || fail=1; cli
	run node tools/check-ast.mjs bin/jsonata
	run node tools/check-suite.mjs bin/jsonata
	run node tools/check-precision.mjs bin/jsonata ;;
*) echo "unknown check $what"; exit 2 ;;
esac
[ $fail = 0 ] && echo "ACCEPTED: $what" || { echo "REJECTED: $what"; exit 1; }
