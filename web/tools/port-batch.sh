#!/bin/sh
# The workbench batch: the gate state the port is walking towards.
#
#   sh web/tools/port-batch.sh          the errors left when the workbench is in the build
#   sh web/tools/port-batch.sh --keep   leave main.rs in that state (do not)
#
# `port-errors.sh` answers "how far is the whole crate", which is the wrong number for the workbench:
# `main.rs` gates `workbench` and the core it references each other, so the wholer-crate number counts
# files that are already out of the build. This script opens the set the shell needs - the workbench,
# its core, and the modules they both import - and reports what is left. That number is the work.
#
# One feature is closed: the terminal. `webview` used to be closed too, until it grew the wasm arm its
# three desktops already had, and `webview_panels` and `webview_views` compile against it.
#
# Like `port-errors.sh`, it restores `main.rs` and `editor.rs` on the way out, including on Ctrl-C and
# on SIGPIPE from a `head` downstream.
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
git checkout native/crates/app/src/main.rs native/crates/app/src/editor.rs native/crates/app/src/workbench.rs
main=$root/native/crates/app/src/main.rs
editor=$root/native/crates/app/src/editor.rs
workbench=$root/native/crates/app/src/workbench.rs
backup_main=$(mktemp)
backup_editor=$(mktemp)
backup_workbench=$(mktemp)
cp "$main" "$backup_main"
cp "$editor" "$backup_editor"
cp "$workbench" "$backup_workbench"
restore() {
    cp "$backup_main" "$main"
    cp "$backup_editor" "$editor"
    cp "$backup_workbench" "$workbench"
    rm -f "$backup_main" "$backup_editor" "$backup_workbench"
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
clipboard host_sync recently_opened policy workspace_trust power webview profile_template ansi
command_palette editor languages main_thread_status_bar workbench backups brackets commands
default_settings diff_editor dialog file_dialog navigation explorer hierarchy_model debug notebook update scm
main_thread_commands main_thread_github main_thread_errors main_thread_message main_thread_output
extension_enablement extensions_model extension_recommendations no_extensions main_thread
user_keybindings user_data_profile encoding_guess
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

# The views of the five cut features, and of the extension surface, come out of the workbench with
# them: a view is the first thing that names a crate the web build does not have.
w = pathlib.Path('native/crates/app/src/workbench.rs')
lines = w.read_text().splitlines(keepends=True)
out = []
for line in lines:
    m = re.match(r'\s*(pub(?:\(crate\)|\(super\))? )?mod ([a-z_0-9]+);\s*$', line)
    cut = m and any(key in m.group(2) for key in ('terminal',))
    if cut and not (out and 'not(target_family' in out[-1]):
        out.append('#[cfg(not(target_family = "wasm"))]\n')
    out.append(line)
w.write_text(''.join(out))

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
