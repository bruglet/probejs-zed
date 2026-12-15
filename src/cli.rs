use super::*;
use anyhow::{bail, ensure};
use std::{
    collections::BTreeSet,
    fs,
    process::{Command, Stdio},
};

fn pick(values: &[V], multi: bool) -> Result<Vec<String>> {
    ensure!(!values.is_empty(), "No entries available");
    let mut cmd = Command::new("fzf");
    if multi {
        cmd.args([
            "--multi",
            "--header=Tab selects multiple entries. Enter accepts.",
        ]);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("Install fzf for interactive selection")?;
    let mut input = io::BufWriter::new(child.stdin.take().unwrap());
    for value in values.iter().filter_map(V::as_str) {
        if !value.contains(['\n', '\r']) && writeln!(input, "{value}").is_err() {
            break;
        }
    }
    drop(input);
    let o = child.wait_with_output()?;
    ensure!(o.status.success(), "Selection cancelled");
    let result: Vec<_> = String::from_utf8(o.stdout)?
        .lines()
        .map(String::from)
        .collect();
    ensure!(!result.is_empty(), "Nothing selected");
    Ok(result)
}
fn highlight(g: &Game) -> Result<V> {
    use tungstenite::Message;
    let (port, _) = g.config()?;
    let stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(120)))?;
    let (mut ws, _) = tungstenite::client(format!("ws://127.0.0.1:{port}/api/updates"), stream)
        .map_err(|_| anyhow::anyhow!("Kubedex connection failed"))?;
    ws.send(Message::Text(
        json!({"type":"$","payload":{"tags":["highlight"],"source":"probejs"}})
            .to_string()
            .into(),
    ))?;
    eprintln!("Highlight items in Kubedex. Ctrl-C cancels.");
    loop {
        let msg = ws.read()?;
        if !msg.is_text() {
            continue;
        }
        let v: V = serde_json::from_str(msg.to_text()?)?;
        if v["type"] == "server/highlight/items"
            && let Some(items) = v["payload"]["items"].as_array()
        {
            let ids: Vec<_> = items
                .iter()
                .filter_map(|x| x["item"]["id"].as_str())
                .collect();
            if ids.len() == 1 {
                return Ok(json!(ids[0]));
            }
            if !ids.is_empty() {
                return Ok(json!(ids));
            }
        }
    }
}
pub fn run(mut g: Game, task: &str, file: Option<String>) -> Result<()> {
    let value = match task {
        "reload" | "diagnostics" => {
            let file = PathBuf::from(file.context("Pass the saved script path")?).canonicalize()?;
            for s in ["server", "client", "startup"] {
                if file.starts_with(g.root.join(format!("kubejs/{s}_scripts"))) {
                    if task == "diagnostics" {
                        for k in ["errors", "warnings"] {
                            println!(
                                "{k} {}",
                                serde_json::to_string_pretty(&g.console(s, k, 0)?)?
                            )
                        }
                        return Ok(());
                    }
                    println!("{}", g.post(&format!("reload/{s}"), V::Null)?);
                    return Ok(());
                }
            }
            bail!("Choose a script inside this instance")
        }
        "array" | "tags" => {
            let regs = g.get("registries")?;
            let reg = &pick(regs.as_array().context("Expected registries")?, false)?[0];
            let values = g.query(
                if task == "tags" {
                    "query_tags"
                } else {
                    "query_registry_objects"
                },
                reg,
                "",
            )?;
            let selected = pick(values.as_array().context("Expected IDs")?, true)?;
            if task == "array" {
                json!(selected)
            } else {
                let mut result = BTreeSet::new();
                for tag in selected {
                    let rows = g.query("query_tagged_objects", reg, &tag)?;
                    result.extend(
                        rows.as_array()
                            .context("Expected members")?
                            .iter()
                            .filter_map(V::as_str)
                            .map(String::from),
                    )
                }
                json!(result)
            }
        }
        "recipe" => {
            let (source, ids) = g.recipes()?;
            eprintln!("Recipe source: {source}");
            let key = &pick(json!(ids).as_array().unwrap(), false)?[0];
            g.recipe(key)?["recipe"].clone()
        }
        "missing-lang" => {
            let mut data = g
                .get("probejs/missing-lang-keys")
                .map(|v| v.as_ref().clone())
                .unwrap_or(json!({}));
            // Recover entries emitted by the translation action even without the old HTTP route.
            for side in ["server", "startup", "client"] {
                let dir = g.root.join(format!("kubejs/{side}_scripts"));
                if !dir.is_dir() {
                    continue;
                }
                game::walk(&dir, &mut |p| {
                    if p.extension().is_some_and(|x| x == "js")
                        && let Ok(text) = fs::read_to_string(p)
                    {
                        for part in text.split("/* ").skip(1) {
                            if let Some((entry, _)) = part.split_once(" */")
                                && entry.starts_with("\"kubejs.message.")
                                && let Ok(V::Object(m)) =
                                    serde_json::from_str(&format!("{{{entry}}}"))
                            {
                                for (k, v) in m {
                                    if v.is_string() {
                                        data[k] = v
                                    }
                                }
                            }
                        }
                    }
                    true
                })?;
            }
            if let Ok(entries) = fs::read_dir(g.root.join("kubejs/assets")) {
                for e in entries.flatten() {
                    if let Ok(bytes) = fs::read(e.path().join("lang/en_us.json"))
                        && let Ok(V::Object(m)) = serde_json::from_slice(&bytes)
                        && let Some(map) = data.as_object_mut()
                    {
                        map.retain(|key, _| !m.contains_key(key))
                    }
                }
            }
            let keys: Vec<_> = data
                .as_object()
                .context("Expected keys")?
                .keys()
                .map(|s| json!(s))
                .collect();
            let mut out = json!({});
            for k in pick(&keys, true)? {
                out[&k] = data[&k].clone()
            }
            out
        }
        "kubedex" => highlight(&g)?,
        "snippets" => snippets::load(&g.root)?,
        _ => bail!("Unknown task"),
    };
    let text = serde_json::to_string_pretty(&value)?;
    if env::var_os("PROBEJS_COPY").is_some() {
        #[cfg(windows)]
        let mut clipboard = Command::new("powershell.exe");
        #[cfg(windows)]
        clipboard.args(["-NoProfile","-NonInteractive","-Command",
            "[Console]::InputEncoding=[Text.Encoding]::UTF8; Set-Clipboard -Value ([Console]::In.ReadToEnd())"]);
        #[cfg(not(windows))]
        let mut clipboard = if env::var_os("WAYLAND_DISPLAY").is_some() {
            Command::new("wl-copy")
        } else {
            let mut cmd = Command::new("xclip");
            cmd.args(["-selection", "clipboard"]);
            cmd
        };
        let mut child = clipboard.stdin(Stdio::piped()).spawn().context(
            "Clipboard program unavailable. Run without PROBEJS_COPY to print the result",
        )?;
        child.stdin.take().unwrap().write_all(text.as_bytes())?;
        ensure!(child.wait()?.success(), "Clipboard failed");
        eprintln!("Copied. Paste into your editor.")
    } else {
        println!("{text}")
    }
    Ok(())
}
