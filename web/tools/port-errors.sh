#!/bin/sh
# What does the port cost, in compile errors, right now?
#
#   sh web/tools/port-errors.sh              total, then by cause, then the worst files
#   sh web/tools/port-errors.sh --keep       leave main.rs with the gates lifted (do not)
#   sh web/tools/port-errors.sh --filter out # only the errors in files whose path has "out"
#
# The whole crate does not compile for wasm yet, so the useful number is not "does it build" but
# "how many errors are left, and of what kind". `main.rs` gates the modules that do not compile
# today; lifting *every* gate in one go shows the true distance to the whole app building, which is
# the number the port is driven by (`web/port-plan.md`). The gates are restored on the way out, even
# if cargo fails, even on Ctrl-C: the file never stays lifted.
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
main=$root/native/crates/app/src/main.rs
backup=$(mktemp)
cp "$main" "$backup"
restore() {
    cp "$backup" "$main"
    rm -f "$backup"
}
# PIPE is in the list because the failure mode is silent: piping this script into `head` kills it
# with SIGPIPE, and a shell that dies on a signal it does not trap never runs its EXIT trap, so the
# gates stay lifted. The body prints through `sed` rather than `head` for the same reason.
trap restore EXIT INT TERM
# Ignoring PIPE rather than trapping it: a shell killed by SIGPIPE while writing to a closed
# `head` never runs its EXIT trap, and the file stays lifted. Ignored, the write fails, `set -e`
# ends the script, and the EXIT trap restores.
trap '' PIPE

[ "$1" = "--keep" ] && trap - EXIT INT TERM
filter=""
[ "$1" = "--filter" ] && filter=$2

python3 - "$main" <<'PY'
import re, sys, pathlib
p = pathlib.Path(sys.argv[1])
lines = p.read_text().splitlines(keepends=True)
out, i = [], 0
while i < len(lines):
    if 'not(target_family = "wasm")' in lines[i] and i + 1 < len(lines) and re.match(r'^mod\s+[a-z_]+;', lines[i + 1]):
        i += 1
        continue
    out.append(lines[i])
    i += 1
p.write_text(''.join(out))
PY

errors=$(mktemp)
cd "$root/native"
VSCODE_SRC=${VSCODE_SRC:-$root/upstream} \
    cargo check -p app --target wasm32-unknown-unknown --message-format short 2>&1 \
    | grep -E '^crates/.*error\[|^error:' > "$errors" || true

total=$(wc -l < "$errors")
echo "errors with every gate lifted: $total"
echo
echo "by cause:"
for cause in exthost textmate treesitter storage ghostty_vt onig libc "not found in this scope" "crate::"; do
    printf '  %-26s %s\n' "$cause" "$(grep -c "$cause" "$errors" || true)"
done
echo
echo "worst files:"
if [ -n "$filter" ]; then
    sed 's/:.*//' "$errors" | grep "$filter" | sort | uniq -c | sort -rn | sed -n '1,15p'
else
    sed 's/:.*//' "$errors" | sort | uniq -c | sort -rn | sed -n '1,15p'
fi
echo
echo "the errors themselves:"
if [ -n "$filter" ]; then
    grep "$filter" "$errors" | sed -n '1,40p'
else
    sed -n '1,40p' "$errors"
fi
kept=${TMPDIR:-/tmp}/port-errors.txt
cp "$errors" "$kept"
rm -f "$errors"
echo
echo "all $total errors: $kept"
