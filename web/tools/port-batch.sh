#!/bin/sh
# The workbench batch: the gate state the port is walking towards.
#
#   sh web/tools/port-batch.sh          the errors left when the workbench is in the build
#   sh web/tools/port-batch.sh --keep   leave main.rs in that state (do not)
#
# `port-errors.sh` answers "how far is the whole crate", which is the wrong number for the workbench:
# `main.rs` gates `workbench` and the core it references each other, so the wholer-crate number counts
# files that are already out of the build. This script opens the set the shell needs - the workbench,
# its core, and the modules they both import - closes the five features v1 cuts, and reports what is
# left. That number is the work: every error in it is a reference to a cut feature that has to be
# cfg'd out, or a wasm arm that has to be written.
#
# Like `port-errors.sh`, it restores `main.rs` and `editor.rs` on the way out, including on Ctrl-C and
# on SIGPIPE from a `head` downstream.
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
git checkout native/crates/app/src/main.rs native/crates/app/src/editor.rs
main=$root/native/crates/app/src/main.rs
editor=$root/native/crates/app/src/editor.rs
backup_main=$(mktemp)
backup_editor=$(mktemp)
cp "$main" "$backup_main"
cp "$editor" "$backup_editor"
restore() {
    cp "$backup_main" "$main"
    cp "$backup_editor" "$editor"
    rm -f "$backup_main" "$backup_editor"
}
trap restore EXIT INT TERM
# Ignoring PIPE rather than trapping it: a shell killed by SIGPIPE while writing to a closed
# `head` never runs its EXIT trap, and the file stays lifted. Ignored, the write fails, `set -e`
# ends the script, and the EXIT trap restores.
trap '' PIPE
[ "$1" = "--keep" ] && trap - EXIT INT TERM

python3 - <<'PY'
import pathlib, re
open_mods = """
nls syntax extension_point_messages menus main_thread_quick_open file_icons product_icons
clipboard host_sync recently_opened policy workspace_trust power
command_palette editor languages main_thread_status_bar workbench backups brackets commands
default_settings diff_editor dialog file_dialog navigation explorer hierarchy_model
keybinding_editing keybindings_editor local_history main_thread_progress merge_editor
multi_diff_editor metered_connection output ps references_model search_editor search_model
semantic_tokens default_document_colors ghost_text settings_editor smart_snippet_inserter
snippets suggest symbol_icons theme undo_redo untitled x11
""".split()
p = pathlib.Path('native/crates/app/src/main.rs')
s = p.read_text()
for name in open_mods:
    s = re.sub(r'#\[cfg\(not\(target_family = "wasm"\)\)\]\n((?:pub(?:\(crate\))? )?mod %s;)' % name, r'\1', s)
p.write_text(s)

e = pathlib.Path('native/crates/app/src/editor.rs')
t = e.read_text()
t = t.replace('#[cfg(not(target_family = "wasm"))]\npub mod clipboard;', 'pub mod clipboard;', 1)
t = t.replace('#[cfg(not(target_family = "wasm"))]\npub mod commands;', 'pub mod commands;', 1)
e.write_text(t)
PY

errors=$(mktemp)
cd "$root/native"
VSCODE_SRC=${VSCODE_SRC:-$root/upstream} \
    cargo check -p app --target wasm32-unknown-unknown --message-format short 2>&1 \
    | grep -E '^crates/.*error\[|^error:' > "$errors" || true

total=$(wc -l < "$errors")
echo "errors with the workbench batch in: $total"
echo
echo "by file:"
sed 's/:.*//' "$errors" | sed 's|crates/app/src/||' | sort | uniq -c | sort -rn | sed -n '1,20p'
echo
echo "by what is missing:"
grep -o 'cannot find [a-z_ ]*`[a-z_0-9:]*`\|unresolved import `[a-z_0-9:]*`\|cannot find module or crate `[a-z_0-9]*`' "$errors" \
    | grep -o '`[a-z_0-9:]*`' | sort | uniq -c | sort -rn | sed -n '1,20p'
kept=${TMPDIR:-/tmp}/port-batch.txt
cp "$errors" "$kept"
rm -f "$errors"
echo
echo "all $total errors: $kept"
