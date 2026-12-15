use super::*;
use anyhow::ensure;
use regex::Regex;
use std::{
    collections::HashMap,
    fs,
    io::BufRead,
    sync::{LazyLock, mpsc},
    thread,
};
use url::Url;

struct Doc {
    lines: Vec<String>,
    version: V,
}
fn byte(s: &str, n: usize) -> Option<usize> {
    let mut pos = 0;
    for (i, c) in s.char_indices() {
        if pos == n {
            return Some(i);
        }
        pos += c.len_utf16();
    }
    (pos == n).then_some(s.len())
}
fn point(lines: &[String], p: &V) -> Option<(usize, usize)> {
    let row = p["line"].as_u64()? as usize;
    Some((
        row,
        byte(lines.get(row)?, p["character"].as_u64()? as usize)?,
    ))
}
fn range(row: usize, s: &str, start: usize, end: usize) -> V {
    let pos = |i| json!({"line":row,"character":s[..i].encode_utf16().count()});
    json!({"start":pos(start),"end":pos(end)})
}
impl Doc {
    fn update(&mut self, c: &V) -> Option<()> {
        let text = c["text"].as_str()?;
        if c["range"].is_null() {
            self.lines = text.split('\n').map(String::from).collect();
            return Some(());
        }
        let (a, x) = point(&self.lines, &c["range"]["start"])?;
        let (b, y) = point(&self.lines, &c["range"]["end"])?;
        if (a, x) > (b, y) {
            return None;
        }
        let new = format!("{}{}{}", &self.lines[a][..x], text, &self.lines[b][y..]);
        self.lines.splice(a..=b, new.split('\n').map(String::from));
        Some(())
    }
}
static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"["'](#?[a-z0-9_.-]+(?::[a-z0-9_./-]+)?)["']"#).unwrap());
static LANG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:\b(Text|Component)\.of\(\s*(?:"([^"\\]*)"|'([^'\\]*)')\s*\)|\btext\s*:\s*(?:"([^"\\]*)"|'([^'\\]*)'))"#).unwrap()
});
static COLOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"["']#([a-fA-F0-9]{6}(?:[a-fA-F0-9]{2})?)["']"#).unwrap());

fn lint(uri: &str, d: &Doc) {
    let mut results = vec![];
    for (i, s) in d.lines.iter().enumerate() {
        if s.trim_start().starts_with("//") {
            continue;
        }
        for m in LANG.find_iter(s) {
            results.push(json!({"range":range(i,s,m.start(),m.end()),"severity":2,"source":"ProbeJS","message":"Hardcoded text. Consider a translation key."}));
            if results.len() == 100 {
                break;
            }
        }
        if results.len() == 100 {
            break;
        }
    }
    send(
        true,
        json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":uri,"version":d.version,"diagnostics":results}}),
    )
}
fn colors(d: &Doc) -> V {
    let mut out = vec![];
    for (i, s) in d.lines.iter().enumerate() {
        for c in COLOR.captures_iter(s) {
            let m = c.get(1).unwrap();
            let n = u32::from_str_radix(m.as_str(), 16).unwrap();
            let channel = |shift: u32| ((n >> shift) & 255) as f64 / 255.;
            out.push(json!({"range":range(i,s,m.start()-1,m.end()),"color":{"red":channel(16),"green":channel(8),"blue":channel(0),"alpha":if m.len()==8{channel(24)}else{1.0}}}));
            if out.len() == 512 {
                return json!(out);
            }
        }
    }
    json!(out)
}
fn actions(uri: &str, d: &Doc, row: usize, at: usize) -> V {
    let s = &d.lines[row];
    let mut out = vec![];
    if s.trim_start().starts_with("//") {
        return json!([]);
    }
    for cap in LANG.captures_iter(s) {
        let m = cap.get(0).unwrap();
        if !(m.start()..=m.end()).contains(&at) {
            continue;
        }
        let val = cap.iter().skip(2).flatten().next().unwrap().as_str();
        let hash = val
            .bytes()
            .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
        let key = format!("kubejs.message.{hash:08x}");
        let expr = if let Some(ty) = cap.get(1) {
            format!("{}.translate(\"{key}\")", ty.as_str())
        } else {
            format!("translate: \"{key}\"")
        };
        let mapping = format!("{}: {}", json!(key), json!(val)).replace("*/", "*\\/");
        let new = format!("{expr} /* {mapping} */");
        out.push(json!({"title":"ProbeJS: Extract translation key with lang entry in comment","kind":"refactor.extract","edit":{"changes":{(uri):[{"range":range(row,s,m.start(),m.end()),"newText":new}]}}}))
    }
    for cap in LITERAL.captures_iter(s) {
        let m = cap.get(0).unwrap();
        if cap[1].starts_with('#') && cap[1].contains(':') && (m.start()..=m.end()).contains(&at) {
            for reg in ["item", "block", "fluid"] {
                out.push(json!({"title":format!("ProbeJS: Expand {reg} tag to array"),"command":{"title":"Expand tag","command":"probejs.expand","arguments":[uri,d.version,range(row,s,m.start(),m.end()),reg,&cap[1]]}}))
            }
        }
    }
    json!(out)
}
fn hover(g: &mut Game, key: &str) -> Result<String> {
    if !key.contains(':') {
        let dir = g.root.join("kubejs/assets");
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten().take(64) {
                let path = e.path().join("lang/en_us.json");
                if path.metadata().is_ok_and(|m| m.len() < 2 << 20)
                    && let Ok(data) = fs::read(path)
                    && let Ok(v) = serde_json::from_slice::<V>(&data)
                    && let Some(t) = v[key].as_str()
                {
                    return Ok(t.into());
                }
            }
        }
        return Ok(g.get("probejs/lang-keys")?[key]
            .as_str()
            .unwrap_or_default()
            .into());
    }
    let mut lines = vec![];
    let kind = if key.starts_with('#') {
        "query_tagged_objects"
    } else {
        "get_object_tags"
    };
    for reg in ["item", "block", "fluid"] {
        if let Ok(v) = g.query(kind, reg, key)
            && let Some(a) = v.as_array()
            && !a.is_empty()
        {
            lines.push(format!(
                "**{reg} ({})**  \n{}",
                a.len(),
                a.iter()
                    .filter_map(V::as_str)
                    .take(24)
                    .map(|id| format!("`{id}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
    }
    Ok(lines.join("\n\n"))
}
fn worker(mut g: Game, rx: mpsc::Receiver<(V, V)>) {
    let mut serial = 0;
    for (id, arg) in rx {
        if let Some(key) = arg.as_str() {
            let result = hover(&mut g, key)
                .ok()
                .filter(|s| !s.is_empty())
                .map(|s| json!({"contents":{"kind":"markdown","value":s}}));
            reply(true, id, json!(result))
        } else {
            match g.query(
                "query_tagged_objects",
                arg[3].as_str().unwrap_or(""),
                arg[4].as_str().unwrap_or(""),
            ) {
                Ok(rows) if rows.as_array().is_some_and(|a| !a.is_empty()) => {
                    serial += 1;
                    let edit = json!({"documentChanges":[{"textDocument":{"uri":arg[0],"version":arg[1]},"edits":[{"range":arg[2],"newText":rows.to_string()}]}]});
                    send(
                        true,
                        json!({"jsonrpc":"2.0","id":format!("apply-{serial}"),"method":"workspace/applyEdit","params":{"edit":edit}}),
                    );
                    reply(true, id, V::Null)
                }
                _ => error(
                    true,
                    id,
                    -32603,
                    "Tag empty or unavailable. Check the game and registry.",
                ),
            }
        }
    }
}
fn read(input: &mut impl BufRead) -> Result<Option<V>> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("Content-Length")
        {
            len = Some(value.trim().parse::<usize>()?)
        }
    }
    let n = len.context("No Content-Length")?;
    ensure!(n <= 32 << 20, "Frame too large");
    let mut data = vec![0; n];
    input.read_exact(&mut data)?;
    Ok(Some(serde_json::from_slice(&data)?))
}
pub fn serve(game: Game) -> Result<()> {
    let root = game.root.clone();
    let items = snippets::index(&root);
    let (tx, rx) = mpsc::sync_channel(2);
    thread::spawn(move || worker(game, rx));
    let mut input = io::stdin().lock();
    let mut docs = HashMap::<String, Doc>::new();
    while let Some(req) = read(&mut input)? {
        let Some(method) = req["method"].as_str() else {
            if req["id"].as_str().is_some_and(|s| s.starts_with("apply-"))
                && req["result"]["applied"] != true
            {
                send(
                    true,
                    json!({"jsonrpc":"2.0","method":"window/showMessage","params":{"type":2,"message":"Tag edit refused. Check the document and try again."}}),
                )
            }
            continue;
        };
        let id = req["id"].clone();
        let p = &req["params"];
        let t = &p["textDocument"];
        let uri = t["uri"].as_str().unwrap_or_default();
        let result = match method {
            "initialize" => {
                json!({"capabilities":{"textDocumentSync":{"openClose":true,"change":2,"save":true},"completionProvider":{},"hoverProvider":true,"colorProvider":true,"codeActionProvider":true,"executeCommandProvider":{"commands":["probejs.expand"]}}})
            }
            "exit" => break,
            "shutdown" => V::Null,
            "textDocument/didOpen" => {
                if let Ok(url) = Url::parse(uri)
                    && let Ok(path) = url.to_file_path()
                    && path.extension().is_some_and(|s| s == "js")
                    // Windows canonical paths carry a verbatim prefix absent in file URIs.
                    && let Some(path) = if cfg!(windows) {path.canonicalize().ok()}else{Some(path)}
                    && ["server", "client", "startup"]
                        .iter()
                        .any(|s| path.starts_with(root.join(format!("kubejs/{s}_scripts"))))
                {
                    let mut d = Doc {
                        lines: vec![],
                        version: t["version"].clone(),
                    };
                    if d.update(t).is_some() {
                        lint(uri, &d);
                        docs.insert(uri.into(), d);
                    }
                }
                continue;
            }
            "textDocument/didChange" => {
                if let Some(d) = docs.get_mut(uri)
                    && let Some(changes) = p["contentChanges"].as_array()
                {
                    d.version = t["version"].clone();
                    if changes.iter().any(|c| d.update(c).is_none()) {
                        docs.remove(uri);
                    }
                }
                continue;
            }
            "textDocument/didSave" => {
                if let Some(d) = docs.get(uri) {
                    lint(uri, d)
                }
                continue;
            }
            "textDocument/didClose" => {
                if docs.remove(uri).is_some() {
                    send(
                        true,
                        json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":uri,"diagnostics":[]}}),
                    )
                }
                continue;
            }
            "workspace/executeCommand" => {
                let a = &p["arguments"];
                if p["command"] != "probejs.expand"
                    || !a[0]
                        .as_str()
                        .and_then(|u| docs.get(u))
                        .is_some_and(|d| d.version == a[1])
                {
                    error(true, id, -32602, "Stale or invalid action");
                    continue;
                }
                if tx.try_send((id.clone(), a.clone())).is_err() {
                    error(true, id, -32603, "Game busy. Retry shortly.")
                }
                continue;
            }
            "textDocument/completion" => {
                if let Some(d) = docs.get(uri)
                    && let Some((i, n)) = point(&d.lines, &p["position"])
                {
                    snippets::complete(&items, &d.lines[i][..n])
                } else {
                    json!([])
                }
            }
            "textDocument/documentColor" => docs.get(uri).map(colors).unwrap_or(json!([])),
            "textDocument/colorPresentation" => json!([]),
            "textDocument/hover" | "textDocument/codeAction" => {
                let action = method.ends_with("codeAction");
                let pos = if action {
                    &p["range"]["start"]
                } else {
                    &p["position"]
                };
                let Some((d, (row, at))) = docs
                    .get(uri)
                    .and_then(|d| point(&d.lines, pos).map(|x| (d, x)))
                else {
                    reply(true, id, V::Null);
                    continue;
                };
                let s = &d.lines[row];
                if action {
                    actions(uri, d, row, at)
                } else if let Some((meta, _)) = s
                    .trim()
                    .strip_prefix("//")
                    .and_then(|s| s.trim().split_once(':'))
                {
                    match meta {
                        "priority" => json!({"contents":"Higher priorities load first."}),
                        "enabled" => json!({"contents":"Controls whether the script loads."}),
                        "requires" => json!({"contents":"Required mods for this script."}),
                        "packmode" => json!({"contents":"Restricts the script to a pack mode."}),
                        _ => V::Null,
                    }
                } else if let Some(c) = LITERAL.captures_iter(s).find(|c| {
                    let m = c.get(0).unwrap();
                    (m.start()..=m.end()).contains(&at)
                }) && (c[1].contains(':') || c[1].contains('.'))
                {
                    if tx.try_send((id.clone(), json!(&c[1]))).is_ok() {
                        continue;
                    }
                    V::Null
                } else {
                    V::Null
                }
            }
            _ if id.is_null() => continue,
            _ => {
                error(true, id, -32601, "Unsupported method");
                continue;
            }
        };
        reply(true, id, result)
    }
    Ok(())
}
