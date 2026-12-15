"""Print Zed settings and tasks for one Minecraft root without modifying it."""
from pathlib import Path
import argparse
import os
import shutil
import json

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("root", type=Path)
parser.add_argument("--tsgo", action="store_true", help="Use the separately installed Zed TypeScript Language Server extension")
parser.add_argument("--tasks", action="store_true", help="Print tasks.json instead of settings.json")
parser.add_argument("--exe", help="Absolute path to the native helper")
parser.add_argument("--windows", action="store_true", help="Generate tasks for PowerShell")
args = parser.parse_args()
windows = args.windows or os.name == "nt"
root = str(args.root.expanduser().resolve())
exe = args.exe or shutil.which("probejs-zed") or str(Path.home()/".var/app/dev.zed.Zed/data/zed/extensions/installed/probejs/probejs-zed")
if windows and not (args.exe or shutil.which("probejs-zed")):
    parser.error("Pass --exe with the full path to probejs-zed.exe")
servers = ["typescript-ls", "probejs"] if args.tsgo else ["probejs", "..."]
settings = {
    "lsp": {"probejs": {"binary": {"path": exe}}},
    "languages": {"JavaScript": {"language_servers": servers}},
    "context_servers": {"probejs": {"command": exe, "args": ["mcp", root]}}
}
tasks = []
for name, label in [
    ("reload", "Reload saved scripts for this side"),
    ("diagnostics", "Show game errors and warnings"),
    ("array", "Copy registry IDs as an array"),
    ("tags", "Copy combined tag members"),
    ("recipe", "Copy recipe JSON"),
    ("missing-lang", "Copy untranslated entries"),
    ("kubedex", "Copy next Kubedex item highlight"),
]:
    # Zed Flatpak tasks may run either on the host or in the application sandbox.
    file_task = name in ("reload", "diagnostics")
    command = 'if [ -x /app/bin/host-spawn ]; then set -- /app/bin/host-spawn; else set --; fi\n'
    command += '"$@" '
    if not file_task:
        command += 'env PROBEJS_COPY=1 '
    command += '"$PROBEJS_EXE" cli "$ZED_WORKTREE_ROOT" ' + name
    if file_task:
        command += ' "$ZED_FILE"'
    if windows:
        command = "" if file_task else "$env:PROBEJS_COPY='1'; "
        command += "& $env:PROBEJS_EXE cli $env:ZED_WORKTREE_ROOT " + name
        if file_task:
            command += " $env:ZED_FILE"
    tasks.append({"label":"ProbeJS · "+label, "command":command,
                  "env":{"PROBEJS_EXE":exe}, "reveal":"always", "hide":"never" if file_task else "on_success"})
print(json.dumps(tasks if args.tasks else settings, indent=2))
