# ProbeJS for Zed

Unofficial Rust integration for Minecraft 1.21.1, KubeJS 2101.7.2 and ProbeJS 8.0.3. It connects Zed and MCP clients to the public mods. No Minecraft fork is required.

The implementation uses the public interfaces described by [ProbeJS](https://github.com/Prunoideae/ProbeJS), the [VS Code extension](https://github.com/Prunoideae/ProbeJS-Extension) and KubeJS. This repository contains an independent Rust implementation. It does not redistribute either upstream project.

## Install from source

Use stable Rust and Python 3. Linux and Windows builds use the same sources. The Windows tasks assume PowerShell. Actual Zed sessions connected to Minecraft still need validation on both platforms.

1. Run `cargo build --release --locked` from the repository root. Keep the resulting `target/release/probejs-zed` or `target/release/probejs-zed.exe` in a permanent location.
2. Run `rustup target add wasm32-wasip2`. In Zed, run **Install Dev Extension** and select the `extension` directory. Zed needs access to the Rust toolchain. Flatpak users can instead build with `./package.sh` and place the resulting `dist/probejs` folder under `~/.var/app/dev.zed.Zed/data/zed/extensions/installed/` before restarting Zed.
3. Install fzf for pickers. Linux clipboard support uses wl-copy on Wayland or xclip on X11. Windows uses PowerShell Set-Clipboard. For agent type checks, put tsgo on PATH or set PROBEJS_TSGO to the native executable. The Flatpak packaging script can bundle the compiler.
4. Run `python examples/config.py /path/to/minecraft --exe /absolute/path/to/probejs-zed` and repeat with `--tasks`. On Windows use Windows paths and the .exe suffix. The generator prints JSON without modifying any files.

## Use with a Minecraft instance

1. Quit and reopen Zed if ProbeJS is missing from the installed extensions list. Open the Minecraft root containing `kubejs/`, `.probe/` and `logs/`. For a fresh instance, install compatible mods and generate a ProbeJS dump in Minecraft. Keep the KubeJS web server enabled for live lookups. Regenerate stale dumps after changing mods. Avoid the dump cleanup option if you have customized generated files.
2. Merge the generated settings ([example](examples/settings.json)) into the instance's `.zed/settings.json`. Check both absolute paths. This activates the agent tools and keeps the current JavaScript language server. For native TypeScript editor support, install [TypeScript Language Server](https://zed.dev/extensions/tsgo) in Zed and use `["typescript-ls", "probejs"]` as the JavaScript language server list. The standalone checker handles on-demand agent checks independently.
3. Merge the generated tasks ([Linux example](examples/tasks.json)) into the instance's `.zed/tasks.json` and add the relevant [agent guidance](examples/AGENTS.md) to the root instructions. Add `--tsgo` to the settings generator for native TypeScript editor settings.
4. In Zed, confirm the ProbeJS MCP server is enabled and ask the agent to look up a known item ID and check the server scripts. If offline, try a declaration lookup in a generated dump. Save changes before type checking or reloading.

## Interactive features

- Hover over a quoted object ID for its tags or a quoted tag for members. The preview shows up to 24 members per registry. Metadata comments and English translation keys have text hovers. No image overlays.
- Open code actions on `"#c:ores/tin"` to expand the item, block or fluid tag in the editor. A versioned workspace edit targets the original document. The task picker is an alternative when an editor cannot apply the action.
- Use the translation action on a simple single-line `Text.of("Hello")`, `Component.of("Hello")` or `text: "Hello"` literal. It leaves the mapping in a comment. Save and run **Copy untranslated entries**, then merge the copied object into the appropriate English lang file. Review generated keys for conflicts. This lightweight pattern check can miss escaped strings or match code in comments.
- Run a **ProbeJS** task from the task picker. Select multiple IDs or tags with Tab in fzf. Paste the result where you want it. The picker copies results only after selection. The Kubedex task waits for the next item highlight and copies IDs only. There is no idle listener. The reload task operates on the whole side of the saved file. Check errors and warnings separately after the game finishes. Startup registrations can require a restart.
- Generated snippets load from `.vscode/probejs.code-snippets` at language server startup. Restart the language server after another dump. Quoted hex colors support RGB and ARGB. Hardcoded text warnings refresh on open and save.

## Agent tools and limits

Use `probejs-zed mcp ROOT` with any stdio MCP client. The default tools are read-only with respect to Minecraft. Append `--reload` to allow side reloads. Append `--commands` only for trusted agents that should run arbitrary in-game commands as a player. Never share the auth token. Requests use the configured loopback port with redirects and HTTP proxies disabled. If Minecraft changes ports, verify the instance configuration.

- Search registry objects, tags, tag members, reverse tags, commands and recipes with regex filters, offset and limit. Lists default to 40 results and cap at 100. Use refresh after external changes. Separate server processes cache results for up to 20 seconds.
- Recipe tools try the legacy live endpoints and fall back to `kubejs/data/<namespace>/recipe/**/*.json`. The fallback excludes mod jars, generated recipes and other datapacks. Missing-language lookup also falls back to the generated translation comments.
- Search side declarations or a specific package without scanning @special. Check types with the side's jsconfig, overriding checkJs for that invocation. The checker searches PROBEJS_TSGO, the bundled preview, tsgo and tsc. TypeScript cannot prove that Rhino or a mod will accept the result.
- Read current console errors or warnings with runtime_diagnostics or inspect recent_log. These can include old messages. Runtime issues are available on request and do not automatically become editor squiggles.

## Build and verify

Use stable Rust with the wasm32-wasip2 target. Run `./package.sh` to build into dist/probejs. Pass a different absolute install directory as its argument to embed that helper path. The script only builds. It bundles the Linux x64 checker when present in .build/node_modules from `npm install --prefix .build --ignore-scripts @typescript/native-preview`. The TypeScript package includes its license and notices.

Run `PROBEJS_BIN=dist/probejs/probejs-zed python3 tests/integration.py` with loopback sockets available. The suite uses a temporary workspace, a mock KubeJS server, real stdio clients, fzf in filter mode when installed, and a real compiler when available. It checks request limits, permissions, tag expansion, UTF-16 edits, snippets, offline fallbacks, reloads, diagnostics, caching and responsiveness under a delayed hover. Timings measure the helper and test harness. No Minecraft world or graphical editor is exercised.

For a local Linux performance sample run `python3 tests/benchmark.py`. It measures the helper process RSS and 1,000 edit and completion round trips over stdio on a 20,000-line synthetic file. The measurements exclude Zed, TypeScript, Minecraft and live networking.

The [Zed MCP documentation](https://zed.dev/docs/ai/mcp) describes custom server registration. The [native TypeScript extension manifest](https://github.com/zed-extensions/tsgo/blob/main/extension.toml) defines the editor server ID.
